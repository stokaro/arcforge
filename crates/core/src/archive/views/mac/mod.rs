//! Envelopes that carry one classic Mac file through systems without
//! resource forks: BinHex 4.0, MacBinary I to III and AppleSingle, and the
//! AppleDouble file that keeps a resource fork beside its data. Each opens as
//! that one file. Its resource fork and Finder information are an AppleDouble
//! item `._name` beside it, as for files on an HFS volume.
//!
//! None of them compresses. The forks of MacBinary and AppleSingle are read
//! where they are in the source; BinHex is text and is decoded as it is read.

mod apple;
mod binhex;
mod classic;
pub(in crate::archive) mod macbinary;
pub(in crate::archive) mod stuffit;

pub(in crate::archive::views) use binhex::Fork as BinHexFork;
pub(in crate::archive) use classic::mac_roman;
pub(in crate::archive::views) use classic::{EPOCH, code, local_time};
pub(in crate::archive::views) use stuffit::Fork as StuffItFork;

use super::index::{Index, Piece, Span, bad};
use crate::archive::registry::{
    ArchiveProvider, OpenedArchive, ProviderSource, SignatureProbe, SignatureRank,
};
use crate::archive::source::{HostFile, ReadSource};
use crate::archive::zip_metadata::policy::{EXTRACT_DEFAULT, RESTORE_TIMES};
use crate::archive::{
    ArchiveCapability, ArchiveError, ArchiveLimits, ArchivePassword, CancellationToken, EntryId,
    EntryKind, FilenamePolicy, FormatCapabilities, FormatDetail, MetadataOperation, MetadataPolicy,
    ModifiedTime, OpenProgressSink, ProviderDescriptor, apple_double,
};
use std::sync::Arc;

pub(in crate::archive) const PROVIDER: &str = "mac-files-rs";
pub(in crate::archive) const BINHEX: &str = "binhex";
pub(in crate::archive) const MACBINARY: &str = "macbinary";
pub(in crate::archive) const APPLESINGLE: &str = "applesingle";
pub(in crate::archive) const APPLEDOUBLE: &str = "appledouble";

const POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Extract,
    "Export the data fork with filesystem defaults. A date is restored only when selected. The resource fork and the Finder information follow the choice for macOS metadata.",
    &[EXTRACT_DEFAULT],
);

/// The longest name kept from an envelope. A name in BinHex or MacBinary has
/// at most 63 bytes, and one that macOS stores in AppleSingle at most 255.
const MAX_NAME: u64 = 1024;

pub(in crate::archive) struct MacFileProvider;

impl MacFileProvider {
    pub(in crate::archive) fn describe() -> ProviderDescriptor {
        let variant = |id: &str, label: &str, codec: &str| FormatCapabilities {
            id: id.into(),
            label: label.into(),
            extension: String::new(),
            operations: vec![
                ArchiveCapability::List,
                ArchiveCapability::Info,
                ArchiveCapability::Preview,
                ArchiveCapability::Extract,
                ArchiveCapability::Test,
                ArchiveCapability::Hash,
            ],
            preview_compression: vec![codec.into()],
            extraction_compression: vec![codec.into()],
            write_compression: Vec::new(),
            write_encryption: Vec::new(),
            encrypted_content: false,
            encrypted_headers: false,
            multi_disk: false,
            solid_streams: false,
            metadata_policies: vec![POLICY, RESTORE_TIMES],
            write: false,
        };
        ProviderDescriptor {
            id: PROVIDER.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            variants: vec![
                variant(BINHEX, "BinHex", binhex::CODEC),
                variant(MACBINARY, "MacBinary", "stored"),
                variant(APPLESINGLE, "AppleSingle", "stored"),
                variant(APPLEDOUBLE, "AppleDouble", "stored"),
            ],
        }
    }
}

/// What a file that starts with `prefix` is by a signature or a checksum.
fn variant(prefix: &[u8]) -> Option<&'static str> {
    if let Some(double) = apple::kind(prefix) {
        return Some(if double { APPLEDOUBLE } else { APPLESINGLE });
    }
    if macbinary::checked(prefix) {
        return Some(MACBINARY);
    }
    // A message with BinHex text in it is mail first.
    (binhex::marker(prefix).is_some() && super::mail::label(prefix).is_none()).then_some(BINHEX)
}

/// What `prefix` holds, for a diagnosis of a file that does not open.
pub(in crate::archive) fn label(prefix: &[u8]) -> Option<&'static str> {
    if stuffit::recognizes(prefix) {
        return Some("StuffIt");
    }
    variant(prefix).map(|format| match format {
        BINHEX => "BinHex",
        MACBINARY => "MacBinary",
        APPLESINGLE => "AppleSingle",
        _ => "AppleDouble",
    })
}

/// Whether `format` keeps its forks as plain bytes of the source.
pub(in crate::archive::views) fn stores_forks(format: &str) -> bool {
    matches!(format, MACBINARY | APPLESINGLE)
}

fn has_binhex_name(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| matches!(ext.to_ascii_lowercase().as_str(), "hqx" | "hcx"))
}

impl ArchiveProvider for MacFileProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        Self::describe()
    }
    fn recognizes(&self, prefix: &[u8]) -> bool {
        variant(prefix).is_some()
    }
    /// MacBinary I has no signature. The last byte of both forks must be in
    /// the file before a header that follows its rules counts as one.
    fn signature_at(&self, prefix: &[u8]) -> Option<SignatureProbe> {
        if variant(prefix).is_some() {
            return None;
        }
        Some(SignatureProbe {
            offset: macbinary::first_version_end(prefix)? - 1,
            length: 1,
            identify: |_| Some(MACBINARY),
        })
    }
    fn signature_rank(&self, prefix: &[u8]) -> SignatureRank {
        match variant(prefix) {
            // An archive can store a BinHex file near its start.
            Some(BINHEX) => SignatureRank::Weak,
            Some(APPLEDOUBLE) => SignatureRank::Usual,
            _ => SignatureRank::Envelope,
        }
    }
    fn recognizes_name(&self, name: &str, prefix: &[u8]) -> bool {
        has_binhex_name(name) && !prefix.is_empty() && !prefix.contains(&0)
    }
    fn recognized_format(&self, name: &str, prefix: &[u8]) -> Option<String> {
        variant(prefix)
            .or_else(|| has_binhex_name(name).then_some(BINHEX))
            .map(Into::into)
    }
    fn meters_reads(&self) -> bool {
        true
    }
    fn open(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
    ) -> Result<OpenedArchive, ArchiveError> {
        self.open_with_progress(
            source,
            policy,
            limits,
            cancel,
            password,
            &OpenProgressSink::default(),
        )
    }
    fn open_with_progress(
        &self,
        source: ProviderSource,
        _policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        cancel.check()?;
        let own_name = source
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let marked = source.file.try_clone()?;
        let host = Arc::new(HostFile::from_open(source.path, source.file, None, true)?);
        let whole = Span::whole(host.len());
        let mut ix = Index::new(host, source.meter, limits, cancel, progress);
        let prefix = ix.read(whole.part(0, whole.len.min(512))?)?;
        let format = variant(&prefix)
            .or_else(|| macbinary::first_version_end(&prefix).map(|_| MACBINARY))
            .or_else(|| has_binhex_name(&own_name).then_some(BINHEX))
            .ok_or_else(|| bad("not a BinHex, MacBinary, AppleSingle or AppleDouble file"))?;
        let file = match format {
            BINHEX => binhex::read(&mut ix, whole)?,
            MACBINARY => macbinary::read(&mut ix, whole, &prefix)?,
            _ => apple::read(&mut ix, whole, format == APPLEDOUBLE)?,
        };
        file.publish(&mut ix, &own_name)?;
        ix.finish(marked, format)
    }
}

/// One fork: where its bytes are, or why they cannot be read.
struct Fork {
    size: u64,
    pieces: Vec<Piece>,
}

impl Fork {
    /// `size` bytes at `at`. A fork that the file is too short for keeps its
    /// size and says so, and the other fork stays readable.
    fn stored(whole: Span, at: u64, size: u64, name: &str) -> Self {
        match whole.part(at, size) {
            Ok(span) => Self {
                size,
                pieces: vec![Piece::Source(span)],
            },
            Err(_) => Self::unreadable(
                size,
                format!("The {name} is cut off. The file ends before it does."),
            ),
        }
    }
    fn unreadable(size: u64, reason: String) -> Self {
        Self {
            size,
            pieces: vec![Piece::NotRead {
                reason,
                size: Some(size),
                damaged: true,
            }],
        }
    }
    fn at(&self) -> u64 {
        self.pieces
            .iter()
            .find_map(|piece| match piece {
                Piece::Source(span) => Some(span.at),
                _ => None,
            })
            .unwrap_or(0)
    }
}

/// A file as classic Mac OS had it: the one file of an envelope, or one of
/// the files and folders of a StuffIt archive.
#[derive(Default)]
struct MacFile {
    /// The stored name's bytes, and the name they spell.
    raw_name: Vec<u8>,
    name: Option<String>,
    /// Type, creator, flags, position and folder, then the extended part.
    finder_info: [u8; 32],
    data: Option<Fork>,
    resource: Option<Fork>,
    /// Extended attributes, by name, and where their values are.
    attributes: Vec<(String, Span)>,
    /// A folder, which has Finder information and no forks.
    directory: bool,
    /// An AppleDouble file, which has no data fork.
    only_metadata: bool,
    /// An AppleDouble file that is already what `._name` should be.
    sidecar: Option<Span>,
    modified: Option<(ModifiedTime, Option<String>)>,
    details: Vec<FormatDetail>,
}

impl MacFile {
    fn detail(&mut self, label: &'static str, value: impl Into<String>) {
        self.details.push(FormatDetail::new(label, value.into()));
    }

    /// Add the file of an envelope. An AppleDouble file gives only `._name`:
    /// an empty file under the name could replace the one that has the data.
    fn publish(mut self, ix: &mut Index<'_>, own_name: &str) -> Result<(), ArchiveError> {
        let name = match self.name.take().filter(|name| usable(name)) {
            Some(name) => name,
            None => {
                let name = name_without_envelope(own_name);
                if !self.raw_name.is_empty() {
                    ix.warnings.push(format!(
                        "The stored name cannot name a file. ArcForge shows the file as “{name}”."
                    ));
                }
                name
            }
        };
        if self.only_metadata {
            ix.warnings.push(format!(
                "This AppleDouble file holds only metadata. The data is in “{name}”, which belongs beside it."
            ));
            self.details.extend(finder_details(&self.finder_info));
            return self.publish_metadata(ix, "", &name);
        }
        self.publish_forks(ix, "", &name).map(|_| ())
    }

    /// Add the file or folder as `name`, and `._name` beside it when there is
    /// something for it. `folder` is empty or ends with a slash.
    fn publish_forks(
        mut self,
        ix: &mut Index<'_>,
        folder: &str,
        name: &str,
    ) -> Result<EntryId, ArchiveError> {
        self.details.extend(finder_details(&self.finder_info));
        let data = self.data.take().unwrap_or(Fork {
            size: 0,
            pieces: Vec::new(),
        });
        let id = ix.add(
            format!("{folder}{name}"),
            &self.raw_name,
            data.at(),
            data.pieces,
            std::mem::take(&mut self.details),
        )?;
        let row = ix.row_mut(id);
        if self.directory {
            row.kind = EntryKind::Directory;
            row.is_directory = true;
        }
        if let Some((time, text)) = self.modified.take() {
            row.modified_time = time;
            row.modified = text;
        }
        self.publish_metadata(ix, folder, name)?;
        Ok(id)
    }

    fn publish_metadata(
        mut self,
        ix: &mut Index<'_>,
        folder: &str,
        name: &str,
    ) -> Result<(), ArchiveError> {
        let resource = self.resource.take().filter(|fork| fork.size > 0);
        let size = resource.as_ref().map_or(0, |fork| fork.size);
        let holds = sidecar_detail(&self.finder_info, size, self.attributes.len(), name);
        if holds.is_none() && !self.only_metadata {
            return Ok(());
        }
        let sizes: Vec<(&str, u64)> = self
            .attributes
            .iter()
            .map(|(name, value)| (name.as_str(), value.len))
            .collect();
        let pieces = if let Some(span) = self.sidecar {
            vec![Piece::Source(span)]
        } else {
            match apple_double::layout(self.finder_info, &sizes, size) {
                Err(reason) => vec![Piece::NotRead {
                    reason: format!("AppleDouble metadata was not read. {reason}"),
                    size: None,
                    damaged: false,
                }],
                Ok(header) => match resource.map(|fork| fork.pieces) {
                    // An entry is readable as a whole or not at all.
                    Some(pieces) if matches!(pieces[..], [Piece::NotRead { .. }]) => pieces,
                    fork => std::iter::once(Piece::Ready(header))
                        .chain(
                            self.attributes
                                .iter()
                                .map(|(_, value)| Piece::Source(*value)),
                        )
                        .chain(fork.unwrap_or_default())
                        .collect(),
                },
            }
        };
        // The file has the details, when there is one.
        let mut details = std::mem::take(&mut self.details);
        details.extend(holds);
        let id = ix.add(
            format!("{folder}._{name}"),
            &self.raw_name,
            0,
            pieces,
            details,
        )?;
        if let Some((time, text)) = self.modified {
            let row = ix.row_mut(id);
            row.modified_time = time;
            row.modified = text;
        }
        Ok(())
    }
}

/// What the inspector shows of the Finder information.
pub(in crate::archive) fn finder_details(info: &[u8; 32]) -> Vec<FormatDetail> {
    let mut details = Vec::new();
    if let Some(kind) = code(&info[..4]) {
        details.push(FormatDetail::new("File type", kind));
    }
    if let Some(creator) = code(&info[4..8]) {
        details.push(FormatDetail::new("Creator", creator));
    }
    let flags = u16::from_be_bytes([info[8], info[9]]);
    if flags != 0 {
        details.push(FormatDetail::new("Finder flags", format!("0x{flags:04X}")));
    }
    details
}

/// What the `._name` item of a file holds, or `None` when the file has
/// nothing for one.
pub(in crate::archive) fn sidecar_detail(
    finder_info: &[u8; 32],
    resource: u64,
    attributes: usize,
    name: &str,
) -> Option<FormatDetail> {
    let mut holds = Vec::new();
    if *finder_info != [0; 32] {
        holds.push("Finder info".to_owned());
    }
    if resource > 0 {
        holds.push(format!("a {resource}-byte resource fork"));
    }
    if attributes > 0 {
        holds.push(format!("{attributes} extended attributes"));
    }
    (!holds.is_empty()).then(|| {
        FormatDetail::new(
            "Mac metadata",
            format!("The {} of {name}, as AppleDouble.", holds.join(", ")),
        )
    })
}

/// Whether a stored name can be one path component.
fn usable(name: &str) -> bool {
    !name.is_empty() && !matches!(name, "." | "..") && !name.contains(['/', '\0'])
}

/// The name of a file without the envelope's own suffix or prefix, for an
/// envelope that stores none.
fn name_without_envelope(own: &str) -> String {
    let own = own.strip_prefix("._").unwrap_or(own);
    let stem = match own.rsplit_once('.') {
        Some((stem, ext))
            if matches!(
                ext.to_ascii_lowercase().as_str(),
                "hqx" | "hcx" | "bin" | "macbin" | "as" | "ad"
            ) =>
        {
            stem
        }
        _ => own,
    };
    if usable(stem) {
        stem.to_owned()
    } else {
        "Mac file".to_owned()
    }
}

/// A stored name as one path component. A slash is an ordinary character on
/// classic Mac OS and is shown as a colon, as macOS does.
fn shown_name(name: String) -> String {
    name.replace('/', ":")
}

fn be16(bytes: &[u8], at: usize) -> u64 {
    u16::from_be_bytes([bytes[at], bytes[at + 1]]).into()
}

fn be32(bytes: &[u8], at: usize) -> u64 {
    u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]).into()
}

/// CRC-16 with polynomial 0x1021 and a zero start, as MacBinary and BinHex
/// use it, continued from `crc`.
fn crc16(crc: u16, bytes: &[u8]) -> u16 {
    const TABLE: [u16; 256] = {
        let mut table = [0; 256];
        let mut index = 0;
        while index < 256 {
            let mut value = (index as u16) << 8;
            let mut bit = 0;
            while bit < 8 {
                value = (value << 1) ^ if value & 0x8000 != 0 { 0x1021 } else { 0 };
                bit += 1;
            }
            table[index] = value;
            index += 1;
        }
        table
    };
    bytes.iter().fold(crc, |crc, &byte| {
        (crc << 8) ^ TABLE[usize::from((crc >> 8) as u8 ^ byte)]
    })
}

#[cfg(test)]
mod tests {
    use super::{crc16, name_without_envelope};

    #[test]
    fn the_checksum_is_the_one_of_the_xmodem_protocol() {
        assert_eq!(crc16(0, b"123456789"), 0x31c3);
        assert_eq!(crc16(crc16(0, b"1234"), b"56789"), 0x31c3);
        assert_eq!(crc16(0, b""), 0);
    }

    #[test]
    fn an_envelope_without_a_name_gives_its_own() {
        for (own, shown) in [
            ("Font.bin", "Font"),
            ("Font.HQX", "Font"),
            ("._photo.jpg", "photo.jpg"),
            ("archive.sit.hqx", "archive.sit"),
            ("no suffix", "no suffix"),
            (".bin", "Mac file"),
            ("", "Mac file"),
            ("...bin", "Mac file"),
        ] {
            assert_eq!(name_without_envelope(own), shown, "{own}");
        }
    }
}
