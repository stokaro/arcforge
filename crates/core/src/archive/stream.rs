//! Single-file compressed streams (#80).
//!
//! A gzip, zlib, bzip2, XZ, LZMA, lzip, Zstandard, LZ4, lzop, Brotli, Unix
//! compress or SZDD file holds one payload and no directory. [`StreamProvider`] opens it as a
//! document with one file entry. The entry's name comes from the file's own
//! name without the format's suffix, as `gzip -d` names its output; a name
//! stored inside the stream is shown as metadata and never chooses an output
//! path. The files that the games of Egosoft pack (`.pck`, `.pbd` and `.pbb`)
//! get the name that the games look for (#1032). The entry's size is recorded
//! only where the format records it for the whole payload and the decoder
//! checks it (an XZ index, lzip trailers, an LZMA header). Otherwise it is
//! unknown, never zero.
//! Raw Deflate and raw LZMA2 require an explicit choice and decode exactly
//! one payload. Neither format supplies a check value.
//!
//! Decoding is bounded by the caller's output, input and time limits. A
//! dictionary or window takes what the data needs: the declared size, or
//! the payload's recorded size where that is smaller, checked against the
//! caller's [`DecoderMemory`](super::DecoderMemory) before anything is
//! allocated for it ([`StreamFailure::Memory`]). Every family decodes
//! every concatenated member or frame up to the end of the file and checks
//! what the format records. For [`decode`], bytes after the last member are
//! [`StreamFailure::TrailingData`], except XZ stream padding, which the
//! format defines. A file opened as an archive can have padding or other data
//! there. Each failure is a [`StreamFailure`] variant, so a
//! damaged input has one deterministic result.

use std::io::Read;
use std::path::Path;

use flate2::read::GzDecoder;
use serde::Serialize;

use super::ArchiveError;

mod decode;
mod encode;
#[cfg(not(arcforge_variant = "unpacker-free"))]
pub(super) mod lzw;
mod provider;
#[cfg(test)]
mod tests;

pub use decode::{DecodeBudget, Decoded, StreamFacts, decode, read_facts};
pub(super) use decode::{
    GzipFields, Point, Points, StreamHeader, XzWindows, declared_memory, decode_part, decode_with,
    is_padding, read_facts_with_xz_windows,
};
#[cfg(not(arcforge_variant = "unpacker-free"))]
pub(super) use decode::{
    ZstdFrame, lzma_lc_lp, lzma_memory, lzma_memory_for, lzma2_memory_for, lzma2_window,
    zstd_memory,
};
#[cfg(all(test, not(arcforge_variant = "unpacker-free")))]
pub(super) use decode::{lz4_tests, lzop_tests};
pub(super) use encode::deflate::{
    Backend as DeflateBackend, MinizWriter, zip_way as zip_deflate_way, zlib_flevel,
};
#[cfg(not(arcforge_variant = "unpacker-free"))]
pub(super) use encode::zip_lzma_dictionary;
pub(super) use encode::{
    CompressWriter, KeptHeader, MAX_KEPT_DICTIONARY, ZipEncoder, check_write_options,
    create_stream_at, create_stream_parts, gzip_extra_flags, new_stream_destination,
    write_gzip_header, writes_xz_check, zip_encoder_memory,
};
pub use encode::{STREAM_CREATE_POLICY, StreamWriteOptions, check_stream_creation, create_stream};
pub(super) use provider::StreamProvider;

/// Pictures that have a suffix of their own when they are packed with gzip.
const PICTURES: [(&str, &str); 3] = [("svgz", "svg"), ("emz", "emf"), ("wmz", "wmf")];

/// The provider ID in descriptors and support records.
pub const STREAM_PROVIDER: &str = "stream-rs";

/// A single-file compressed stream family. The IDs are the support record
/// IDs in `docs/formats.md`.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum StreamFormat {
    Gzip,
    Zlib,
    Bzip2,
    Xz,
    LzmaAlone,
    Zstd,
    Brotli,
    Lzip,
    Lz4,
    Lzop,
    Compress,
    Szdd,
    DeflateRaw,
    Lzma2Raw,
}

impl StreamFormat {
    /// The formats this build decodes.
    #[cfg(not(arcforge_variant = "unpacker-free"))]
    pub const ALL: [Self; 14] = [
        Self::Gzip,
        Self::Zlib,
        Self::Bzip2,
        Self::Xz,
        Self::LzmaAlone,
        Self::Zstd,
        Self::Brotli,
        Self::Lzip,
        Self::Lz4,
        Self::Lzop,
        Self::Compress,
        Self::Szdd,
        Self::DeflateRaw,
        Self::Lzma2Raw,
    ];
    #[cfg(arcforge_variant = "unpacker-free")]
    pub const ALL: [Self; 1] = [Self::Gzip];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Gzip => "gzip",
            Self::Zlib => "zlib",
            Self::Bzip2 => "bzip2",
            Self::Xz => "xz",
            Self::LzmaAlone => "lzma-alone",
            Self::Zstd => "zstd",
            Self::Brotli => "brotli",
            Self::Lzip => "lzip",
            Self::Lz4 => "lz4",
            Self::Lzop => "lzop",
            Self::Compress => "compress",
            Self::Szdd => "szdd",
            Self::DeflateRaw => "deflate-raw",
            Self::Lzma2Raw => "lzma2-raw",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Gzip => "gzip stream",
            Self::Zlib => "zlib stream",
            Self::Bzip2 => "bzip2 stream",
            Self::Xz => "XZ stream",
            Self::LzmaAlone => "LZMA (.lzma) stream",
            Self::Zstd => "Zstandard stream",
            Self::Brotli => "Brotli stream",
            Self::Lzip => "LZIP stream",
            Self::Lz4 => "LZ4 stream",
            Self::Lzop => "lzop file",
            Self::Compress => "Unix compress (.Z) stream",
            Self::Szdd => "SZDD file",
            Self::DeflateRaw => "Raw Deflate stream",
            Self::Lzma2Raw => "Raw LZMA2 stream",
        }
    }

    /// The short name in menus and buttons.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Gzip => "gzip",
            Self::Zlib => "zlib",
            Self::Bzip2 => "bzip2",
            Self::Xz => "XZ",
            Self::LzmaAlone => "LZMA",
            Self::Zstd => "Zstandard",
            Self::Brotli => "Brotli",
            Self::Lzip => "lzip",
            Self::Lz4 => "LZ4",
            Self::Lzop => "lzop",
            Self::Compress => "compress",
            Self::Szdd => "SZDD",
            Self::DeflateRaw => "Raw Deflate",
            Self::Lzma2Raw => "Raw LZMA2",
        }
    }

    /// The suffix a new file gets, without the dot.
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Gzip => "gz",
            Self::Zlib => "zz",
            Self::Bzip2 => "bz2",
            Self::Xz => "xz",
            Self::LzmaAlone => "lzma",
            Self::Zstd => "zst",
            Self::Brotli => "br",
            Self::Lzip => "lz",
            Self::Lz4 => "lz4",
            Self::Lzop => "lzo",
            Self::Compress => "Z",
            Self::Szdd => "_",
            Self::DeflateRaw => "deflate",
            Self::Lzma2Raw => "lzma2",
        }
    }

    /// Suffixes that name the payload without the format's own suffix,
    /// compared without case.
    pub(crate) const fn suffixes(self) -> &'static [&'static str] {
        match self {
            Self::Gzip => &["gz"],
            Self::Zlib => &["zz"],
            Self::Bzip2 => &["bz2", "bz"],
            Self::Xz => &["xz"],
            Self::LzmaAlone => &["lzma"],
            Self::Zstd => &["zst", "zstd"],
            Self::Brotli => &["br"],
            Self::Lzip => &["lz"],
            Self::Lz4 => &["lz4"],
            Self::Lzop => &["lzo"],
            Self::Compress => &["z"],
            // The suffix loses its last letter: see `szdd_name`.
            Self::Szdd => &[],
            Self::DeflateRaw => &["deflate"],
            Self::Lzma2Raw => &["lzma2"],
        }
    }

    /// Short TAR suffixes: `name.tgz` holds `name.tar`.
    pub(crate) const fn tar_suffixes(self) -> &'static [&'static str] {
        match self {
            Self::Gzip => &["tgz"],
            Self::Bzip2 => &["tbz", "tbz2", "tb2"],
            Self::Xz => &["txz"],
            Self::Zstd => &["tzst"],
            Self::Lz4 => &["tlz4"],
            Self::Lzop => &["tzo"],
            Self::Compress => &["taz"],
            // GNU tar gives the name to LZMA, and lzip to its own format.
            Self::LzmaAlone | Self::Lzip => &["tlz"],
            Self::Zlib | Self::Brotli | Self::Szdd | Self::DeflateRaw | Self::Lzma2Raw => &[],
        }
    }

    /// The format whose files end in `suffix`, also as a short TAR suffix.
    pub(crate) fn of_suffix(suffix: &str) -> Option<Self> {
        let suffix = suffix.to_ascii_lowercase();
        Self::automatic().find(|format| {
            let mut own = format.suffixes().iter().chain(format.tar_suffixes());
            own.any(|own| *own == suffix)
        })
    }

    /// The codec in the format's support record.
    pub const fn codec(self) -> &'static str {
        match self {
            Self::Gzip | Self::Zlib | Self::DeflateRaw => "deflate",
            Self::Bzip2 => "bzip2",
            Self::Xz | Self::Lzma2Raw => "lzma2",
            Self::LzmaAlone | Self::Lzip => "lzma",
            Self::Zstd => "zstd",
            Self::Brotli => "brotli",
            Self::Lz4 => "lz4",
            Self::Lzop => "lzo",
            Self::Compress => "lzw",
            Self::Szdd => "lzss",
        }
    }

    /// Whether this build writes the format.
    pub const fn writes(self) -> bool {
        !self.explicit_only()
            && !matches!(
                self,
                Self::LzmaAlone | Self::Lz4 | Self::Lzop | Self::Compress | Self::Szdd
            )
    }

    /// The suffix can name a decoded payload, but cannot select a raw decoder.
    pub(crate) const fn explicit_only(self) -> bool {
        matches!(self, Self::DeflateRaw | Self::Lzma2Raw)
    }

    /// Stream formats with an automatic recognition path in this build.
    pub fn automatic() -> impl Iterator<Item = Self> {
        Self::ALL
            .into_iter()
            .filter(|format| !format.explicit_only())
    }

    /// The format whose signature starts `prefix`. Brotli, zlib and LZMA have
    /// no reliable signature and are never chosen from content alone.
    pub fn from_signature(prefix: &[u8]) -> Option<Self> {
        let format = match prefix {
            // ID1, ID2 and CM 8: the only method RFC 1952 defines.
            [0x1f, 0x8b, 0x08, ..] => Some(Self::Gzip),
            [b'B', b'Z', b'h', b'1'..=b'9', ..] => Some(Self::Bzip2),
            [0xfd, b'7', b'z', b'X', b'Z', 0x00, ..] => Some(Self::Xz),
            [b'L', b'Z', b'I', b'P', ..] => Some(Self::Lzip),
            [0x28, 0xb5, 0x2f, 0xfd, ..] => Some(Self::Zstd),
            [0x04, 0x22, 0x4d, 0x18, ..] => Some(Self::Lz4),
            [0x02, 0x21, 0x4c, 0x18, rest @ ..] => {
                decode::lz4_legacy_start(rest).then_some(Self::Lz4)
            }
            // A skippable frame (0x184D2A50 to 0x184D2A5F) can start a file of
            // either format. The frame after it says which.
            [0x50..=0x5f, 0x2a, 0x4d, 0x18, ..] => Self::after_skippable(prefix)
                .and_then(Self::from_signature)
                .filter(|format| *format == Self::Lz4)
                .or(Some(Self::Zstd)),
            [0x1f, 0x9d, ..] => Some(Self::Compress),
            _ if prefix.starts_with(&decode::LZOP_MAGIC) => Some(Self::Lzop),
            _ if prefix.starts_with(&decode::SZDD_MAGIC) => Some(Self::Szdd),
            _ => None,
        };
        format.filter(|format| Self::ALL.contains(format))
    }

    /// What follows the skippable frames that start `prefix`, or `None` when
    /// `prefix` ends before them.
    fn after_skippable(mut prefix: &[u8]) -> Option<&[u8]> {
        while let [0x50..=0x5f, 0x2a, 0x4d, 0x18, rest @ ..] = prefix {
            let (size, rest) = rest.split_first_chunk()?;
            prefix = rest.get(usize::try_from(u32::from_le_bytes(*size)).ok()?..)?;
        }
        (prefix.len() >= 4).then_some(prefix)
    }

    /// The format of a file with this name and start: by its signature, or
    /// by its name where the format has none. A name also decides between
    /// Zstandard and LZ4 when `prefix` holds only a skippable frame, which
    /// both can start with.
    pub(crate) fn detect(name: &str, prefix: &[u8]) -> Option<Self> {
        let format = Self::from_signature(prefix).or_else(|| Self::from_name(name, prefix));
        let undecided = format == Some(Self::Zstd) && Self::after_skippable(prefix).is_none();
        if undecided
            && let Some((_, suffix)) = name.rsplit_once('.')
            && Self::of_suffix(suffix) == Some(Self::Lz4)
        {
            return Some(Self::Lz4);
        }
        format
    }

    /// A format without a signature, chosen by the file's suffix, when
    /// `prefix` is a plausible start for it.
    pub fn from_name(name: &str, prefix: &[u8]) -> Option<Self> {
        let suffix = name.rsplit_once('.')?.1.to_ascii_lowercase();
        let format = [Self::Brotli, Self::Zlib, Self::LzmaAlone]
            .into_iter()
            .filter(|format| Self::ALL.contains(format))
            .find(|format| {
                let mut own = format.suffixes().iter().chain(format.tar_suffixes());
                own.any(|own| *own == suffix)
            })?;
        decode::plausible_start(format, prefix).then_some(format)
    }

    /// The payload's name: the file's name without the format's suffix, with
    /// `.tar` for a short TAR suffix or the one of a packed picture, or with
    /// `.out` added when the file has none of them. A number of a part, as in
    /// `name.gz.001`, is no suffix. Bounded to 255 bytes.
    pub fn payload_name(self, source: &Path) -> String {
        let file = super::source::SplitName::parse(source)
            .map(|part| part.joined())
            .filter(|joined| {
                joined.rsplit_once('.').is_some_and(|(_, suffix)| {
                    let suffix = suffix.to_ascii_lowercase();
                    self.suffixes().contains(&suffix.as_str())
                        || self.tar_suffixes().contains(&suffix.as_str())
                })
            })
            .or_else(|| Some(source.file_name()?.to_string_lossy().into_owned()))
            .unwrap_or_default();
        let name = match file.rsplit_once('.') {
            Some((stem, suffix)) if !stem.is_empty() => {
                let suffix = suffix.to_ascii_lowercase();
                if self.suffixes().contains(&suffix.as_str()) {
                    stem.to_owned()
                } else if self.tar_suffixes().contains(&suffix.as_str()) {
                    format!("{stem}.tar")
                } else if self == Self::Gzip
                    && let Some((_, inner)) = PICTURES.iter().find(|(own, _)| *own == suffix)
                {
                    format!("{stem}.{inner}")
                } else {
                    format!("{file}.out")
                }
            }
            _ if file.is_empty() || file.starts_with('.') => "payload".to_owned(),
            _ => format!("{file}.out"),
        };
        bounded_name(name)
    }
}

/// The name of the file in the SZDD file `name`, which starts with `head`.
/// COMPRESS.EXE puts an underscore in the place of the last letter and keeps
/// that letter in the header, and `mscompress` adds an underscore.
pub(super) fn szdd_name(name: &str, head: &[u8]) -> Option<String> {
    let stem = name.strip_suffix('_').filter(|stem| !stem.is_empty())?;
    let letter = head.get(9).copied().filter(u8::is_ascii_graphic);
    let lower = stem.ends_with(|last: char| last.is_ascii_lowercase());
    let letter = letter.map(|letter| match lower {
        true => letter.to_ascii_lowercase(),
        false => letter,
    });
    Some(bounded_name(match letter {
        Some(letter) => format!("{stem}{}", char::from(letter)),
        None => stem.to_owned(),
    }))
}

/// The name of a file that the archive at `source` has no name for: that of
/// the archive without its extension, as 7-Zip names it. `7z a -si` makes such
/// archives.
pub(super) fn unnamed_file(source: &Path) -> String {
    let file = source.file_name().unwrap_or_default().to_string_lossy();
    let name = match file.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => &file,
    };
    bounded_name(name.to_owned())
}

/// The name of the file in the gzip stream `packed`, when `name` is one that
/// the games of Egosoft give such a file. They look for a `.bod` in a `.pbd`
/// and for a `.bob` in a `.pbb`. A `.pck` can be one of three kinds, which its
/// first bytes tell.
pub(super) fn packed_game_name(name: &str, packed: impl Read) -> Option<String> {
    let (stem, suffix) = name.rsplit_once('.').filter(|(stem, _)| !stem.is_empty())?;
    let extension = match suffix.to_ascii_lowercase().as_str() {
        "pbd" => "bod",
        "pbb" => "bob",
        "pck" => {
            let mut start = Vec::new();
            // The input is only the start of the stream, so it ends early.
            let _ends = GzDecoder::new(packed).take(64).read_to_end(&mut start);
            let text = start.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&start);
            let control = |byte: &u8| *byte < 0x20 && !b"\t\r\n".contains(byte);
            match text.trim_ascii_start() {
                [] => return None,
                [b'<', ..] => "xml",
                [b'D', b'D', b'S', b' ', ..] => "dds",
                _ if text.iter().any(control) => return None,
                _ => "txt",
            }
        }
        _ => return None,
    };
    Some(bounded_name(format!("{stem}.{extension}")))
}

/// Make the payload name one extraction accepts on every system: at most
/// 255 bytes cut on a character boundary, `_` for control characters, path
/// separators and the characters Windows reserves, no trailing dot or space,
/// and a leading `_` before a Windows device name. The name is ArcForge's
/// own, so changing it never refuses an extraction.
fn bounded_name(name: String) -> String {
    let clean: String = name
        .chars()
        .map(|character| {
            if character.is_control()
                || matches!(
                    character,
                    '/' | '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*'
                )
            {
                '_'
            } else {
                character
            }
        })
        .collect();
    let mut name = if super::extraction::reserved_device_name(&clean) {
        format!("_{clean}")
    } else {
        clean
    };
    let mut end = name.len().min(255);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    name.truncate(end);
    name.truncate(name.trim_end_matches(['.', ' ']).len());
    if name.is_empty() {
        "payload".to_owned()
    } else {
        name
    }
}

/// Why decoding a stream stopped. Each damaged input has one of these, so
/// tests and callers can tell a truncated file from a bad check.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StreamFailure {
    /// The input ended inside a member, frame or trailer.
    Truncated,
    /// Bytes after the last complete member are not another member. The
    /// offset is known where the decoder reports where the member ended.
    TrailingData {
        offset: Option<u64>,
    },
    /// A check the format records does not match the decoded data.
    CheckMismatch {
        check: &'static str,
    },
    /// The decoder rejected the data.
    Damaged {
        detail: String,
    },
    /// A frame needs a preset dictionary, which this build does not take.
    NeedsDictionary {
        id: Option<u32>,
    },
    /// Valid input that uses a feature this build does not decode.
    Unsupported {
        detail: String,
    },
    /// A worker discovered the particular decoder it needs after reading
    /// the first bytes of a compressed chunk. Its known-answer check failed.
    ProviderUnavailable {
        provider: &'static str,
        reason: String,
    },
    /// A limit stopped decoding before the end.
    Limit {
        limit: String,
    },
    /// A member's dictionary or window needs more memory than the caller
    /// allows. Nothing was allocated for it.
    Memory {
        needed: u64,
        limit: super::MemoryLimit,
    },
    Cancelled,
    SourceChanged,
    /// The destination stopped the write while `reserve` bytes were still
    /// free on its volume.
    InsufficientSpace {
        available: u64,
        reserve: u64,
    },
    Io {
        detail: String,
    },
}

impl StreamFailure {
    pub(super) fn damaged(detail: impl Into<String>) -> Self {
        Self::Damaged {
            detail: detail.into(),
        }
    }

    /// Whether bytes that were decoded before this can be wrong. A stream that
    /// is only cut off gives the right ones up to there.
    pub(super) fn leaves_doubt(&self) -> bool {
        matches!(self, Self::CheckMismatch { .. } | Self::Damaged { .. })
    }

    pub(super) fn limit(limit: impl Into<String>) -> Self {
        Self::Limit {
            limit: limit.into(),
        }
    }
}

impl std::fmt::Display for StreamFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Truncated => {
                formatter.write_str("the stream ends before its last member is complete")
            }
            Self::TrailingData {
                offset: Some(offset),
            } => {
                write!(
                    formatter,
                    "data that is not part of the stream follows it at byte {offset}"
                )
            }
            Self::TrailingData { offset: None } => {
                formatter.write_str("data that is not part of the stream follows it")
            }
            Self::CheckMismatch { check } => {
                write!(formatter, "the stream's {check} does not match its data")
            }
            Self::Damaged { detail } => write!(formatter, "the stream's data is damaged: {detail}"),
            Self::NeedsDictionary { id: Some(id) } => write!(
                formatter,
                "the stream needs preset dictionary {id}, which ArcForge does not have"
            ),
            Self::NeedsDictionary { id: None } => formatter
                .write_str("the stream needs a preset dictionary, which ArcForge does not have"),
            Self::ProviderUnavailable { reason, .. } => formatter.write_str(reason),
            Self::Unsupported { detail } => formatter.write_str(detail),
            Self::Limit { limit } => formatter.write_str(limit),
            Self::Memory { .. } => write!(formatter, "{}", ArchiveError::from(self.clone())),
            Self::Cancelled => formatter.write_str("canceled"),
            Self::SourceChanged => formatter.write_str("the file changed while it was read"),
            Self::InsufficientSpace { .. } => {
                write!(formatter, "{}", ArchiveError::from(self.clone()))
            }
            Self::Io { detail } => formatter.write_str(detail),
        }
    }
}

impl From<StreamFailure> for ArchiveError {
    fn from(failure: StreamFailure) -> Self {
        match failure {
            StreamFailure::Truncated
            | StreamFailure::TrailingData { .. }
            | StreamFailure::CheckMismatch { .. }
            | StreamFailure::Damaged { .. } => Self::InvalidArchive(failure.to_string()),
            StreamFailure::NeedsDictionary { .. } | StreamFailure::Unsupported { .. } => {
                Self::Unsupported(failure.to_string())
            }
            StreamFailure::ProviderUnavailable { provider, reason } => Self::ProviderUnavailable {
                provider: provider.into(),
                reason,
            },
            StreamFailure::Limit { limit } => Self::LimitExceeded(limit),
            StreamFailure::Memory { needed, limit } => Self::MemoryNeeded { needed, limit },
            StreamFailure::Cancelled => Self::Cancelled,
            StreamFailure::SourceChanged => Self::SourceChanged,
            StreamFailure::InsufficientSpace { available, reserve } => Self::InsufficientSpace {
                available,
                needed: None,
                reserve,
            },
            StreamFailure::Io { detail } => Self::Io(detail),
        }
    }
}
