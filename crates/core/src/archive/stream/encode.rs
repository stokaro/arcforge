//! Writing one file as a single-file stream, through the same input checks,
//! private stage, verification and exclusive publication as a new ZIP.
//!
//! The writer reads the selected file once with the ZIP writer's
//! [`open_as_found`]. A file that changes is stored as it was read, and the
//! report says it (#1154).
//! The stage is then decoded with ArcForge's own decoder and must give back
//! exactly the bytes that were read, by size and SHA-256, before it is
//! linked to the chosen name. Output is deterministic: no header gets a name
//! or a time, so the same file and settings always give the same bytes.

use std::io::{self, BufWriter, Seek as _, Write};
use std::ops::RangeInclusive;
use std::path::Path;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

use same_file::Handle;
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::super::creation::parts::{PartsTarget, PartsWriter, PublishedParts, joined, publish};
use super::super::destination::DestinationParent;
use super::super::free_space::SpaceChecked;
use super::super::metadata_policy::{
    MetadataAction, MetadataField, MetadataOperation, MetadataPolicy, MetadataRule,
    MetadataRuleGroup, MetadataScope,
};
use super::super::provider::{OpenInput, StagingZip, check_zip_destination, open_as_found};
use super::super::registry::{ArchiveProvider, ProviderSource, hold_published, snapshot_id};
use super::super::source::SourceFile;
use super::super::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, CreatePhase, CreateProgress,
    CreateReport, CreatedArchive, FilenamePolicy, InputAction, NewArchiveInputs, StagedInput,
};
use super::decode::{GzipFields, HeaderText};
use super::{DecodeBudget, StreamFormat, StreamProvider, decode};

#[cfg_attr(arcforge_variant = "unpacker-free", path = "encode/absent.rs")]
mod codecs;
#[cfg(not(arcforge_variant = "unpacker-free"))]
pub(in crate::archive) use codecs::zip_lzma_dictionary;
pub(in crate::archive) use codecs::{ZipEncoder, zip_encoder_memory};
pub(in crate::archive) mod deflate;
mod parallel;

/// The format and level a new stream is written with.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct StreamWriteOptions {
    pub format: StreamFormat,
    pub level: u32,
}

impl StreamFormat {
    /// The levels the writer accepts, where it writes the format. XZ and
    /// lzip stop at 6: presets 7 to 9 need 186 to 674 MiB to encode.
    /// Zstandard's 1 is ruzstd's fastest level, and 2 and 3 are zstd-codec's
    /// Better and Best (#380), not the reference tool's level numbers.
    pub const fn levels(self) -> Option<RangeInclusive<u32>> {
        match self {
            Self::Gzip | Self::Zlib | Self::Bzip2 => Some(1..=9),
            Self::Xz | Self::Lzip => Some(0..=6),
            Self::Zstd => Some(1..=3),
            Self::Brotli => Some(0..=11),
            Self::LzmaAlone
            | Self::Lz4
            | Self::Lzop
            | Self::Compress
            | Self::Szdd
            | Self::DeflateRaw
            | Self::Lzma2Raw => None,
        }
    }

    /// The level used when none is chosen: the command-line tool's default,
    /// except Brotli, whose 11 is too slow for large files, and Zstandard,
    /// whose level 1 is the one ArcForge has always written.
    pub const fn default_level(self) -> Option<u32> {
        match self {
            Self::Gzip | Self::Zlib | Self::Xz | Self::Lzip => Some(6),
            Self::Bzip2 => Some(9),
            Self::Zstd => Some(1),
            Self::Brotli => Some(9),
            Self::LzmaAlone
            | Self::Lz4
            | Self::Lzop
            | Self::Compress
            | Self::Szdd
            | Self::DeflateRaw
            | Self::Lzma2Raw => None,
        }
    }
}

const DISK_RULES: &[MetadataRule] = &[
    MetadataRule {
        field: MetadataField::ModificationTime,
        action: MetadataAction::Drop,
        description: "Not stored: the stream holds only the file's data.",
    },
    MetadataRule {
        field: MetadataField::Permissions,
        action: MetadataAction::Drop,
        description: "Not stored.",
    },
    MetadataRule {
        field: MetadataField::OwnershipAndAcls,
        action: MetadataAction::Drop,
        description: "Not stored.",
    },
    MetadataRule {
        field: MetadataField::ExtendedAttributesAndResourceForks,
        action: MetadataAction::Drop,
        description: "Not stored.",
    },
    MetadataRule {
        field: MetadataField::LinksAndSpecialFiles,
        action: MetadataAction::Unsupported,
        description: "Only a regular file can be written as a stream.",
    },
];

const EXTRACT_RULES: &[MetadataRule] = &[
    MetadataRule {
        field: MetadataField::ModificationTime,
        action: MetadataAction::Drop,
        description: "The file gets the time it is written. The time in a gzip header is restored only when selected.",
    },
    MetadataRule {
        field: MetadataField::Permissions,
        action: MetadataAction::Drop,
        description: "Default output permissions.",
    },
    MetadataRule {
        field: MetadataField::Comments,
        action: MetadataAction::Drop,
        description: "A gzip header comment is shown, not written.",
    },
];

pub const STREAM_CREATE_POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Create,
    "A stream stores the file's data only, with no name, time or permissions, so the same file and settings always give the same bytes.",
    &[MetadataRuleGroup {
        scope: MetadataScope::DiskInputs,
        rules: DISK_RULES,
    }],
);

pub(in crate::archive) const STREAM_EXTRACT_POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Extract,
    "The decompressed file gets the permissions of any new file, and the time in a gzip header if there is one. The name in it is shown.",
    &[MetadataRuleGroup {
        scope: MetadataScope::ExtractionOutputs,
        rules: EXTRACT_RULES,
    }],
);

/// Whether this build writes `options`: a format it writes, at a level
/// the format's encoder takes.
pub(in crate::archive) fn check_write_options(
    options: &StreamWriteOptions,
) -> Result<(), ArchiveError> {
    let StreamWriteOptions { format, level } = *options;
    let Some(levels) = format.levels() else {
        return Err(ArchiveError::Unsupported(format!(
            "ArcForge reads {}s and does not write them",
            format.label()
        )));
    };
    if !levels.contains(&level) {
        return Err(ArchiveError::Unsupported(
            if levels.start() == levels.end() {
                format!("{} offers level {} only", format.name(), levels.start())
            } else {
                format!(
                    "{} level must be {} through {}",
                    format.name(),
                    levels.start(),
                    levels.end()
                )
            },
        ));
    }
    Ok(())
}

/// The one file a stream can hold, after the same plan checks as a ZIP.
fn single_input<'a>(
    inputs: &'a NewArchiveInputs,
    options: &StreamWriteOptions,
    skip_problems: bool,
    cancel: &CancellationToken,
) -> Result<&'a StagedInput, ArchiveError> {
    cancel.check()?;
    check_write_options(options)?;
    super::super::backends::require_stream(options.format)?;
    let format = options.format;
    if !skip_problems
        && let Some(problem) = inputs.preview().problems().next()
        && let InputAction::Skip { reason } = &problem.action
    {
        return Err(ArchiveError::InputUnavailable {
            path: problem.source.as_ref().map_or_else(
                || problem.path.clone(),
                |path| path.to_string_lossy().into_owned(),
            ),
            reason: reason.to_string(),
        });
    }
    let mut staged = inputs.staged();
    let only = match (staged.next(), staged.next()) {
        (Some((_, input)), None) if !input.directory => input,
        _ => {
            return Err(ArchiveError::Unsupported(format!(
                "a {} holds one file; choose exactly one file, or ZIP for several",
                format.label()
            )));
        }
    };
    Ok(only)
}

/// Check a confirmed plan and the stream options before choosing an output.
/// The ZIP write limits do not apply: the input is the user's own file, the
/// writer has no time limit and stops when cancelled, and verification is
/// bounded by the staged file and the input's size.
pub fn check_stream_creation(
    inputs: &NewArchiveInputs,
    options: &StreamWriteOptions,
    skip_problems: bool,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    single_input(inputs, options, skip_problems, cancel).map(|_| ())
}

pub(in crate::archive) fn new_stream_destination(
    destination: &Path,
) -> Result<DestinationParent, ArchiveError> {
    let target =
        DestinationParent::open_file(destination, "choose a filename under an existing parent")?;
    check_zip_destination(&target)?;
    Ok(target)
}

/// A writer that keeps the first error, for encoders that hide them.
pub(in crate::archive) struct Recorded<W: Write> {
    inner: W,
    error: Option<io::Error>,
}

impl<W: Write> Write for Recorded<W> {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        if self.error.is_some() {
            return Ok(buffer.len());
        }
        match self.inner.write_all(buffer) {
            Ok(()) => Ok(buffer.len()),
            Err(error) => {
                self.error = Some(error);
                Ok(buffer.len())
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.error.is_none()
            && let Err(error) = self.inner.flush()
        {
            self.error = Some(error);
        }
        Ok(())
    }
}

impl<W: Write> Recorded<W> {
    fn into_result(self) -> io::Result<W> {
        match self.error {
            Some(error) => Err(error),
            None => Ok(self.inner),
        }
    }
}

pub(in crate::archive) enum Encoder<W: Write> {
    /// The Deflate data and trailer of a gzip member, compressed on several
    /// threads. Its header is written when the encoder is made, or by the
    /// caller with [`write_gzip_header`] when a rewrite keeps the source's.
    Gzip(Box<parallel::ParallelDeflate<W>>),
    Zlib(flate2::write::ZlibEncoder<W>),
    /// A zlib stream at a level [`deflate::way`] gives to miniz_oxide.
    MinizZlib(deflate::MinizWriter<W>),
    Other(codecs::Encoder<W>),
}

/// What a stream written again keeps of the one it replaces, when a TAR
/// inside it is saved: the gzip header, the XZ check and the LZMA2 or
/// lzip dictionary.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(in crate::archive) struct KeptHeader {
    /// The gzip header, which the caller writes with [`write_gzip_header`]
    /// before the compressed data: its name and comment are copied from the
    /// source file, as they can be of any length.
    pub gzip: Option<GzipFields>,
    pub xz_check: Option<u8>,
    pub dictionary: Option<u32>,
}

/// Whether the writer computes the XZ check type with `id`.
pub(in crate::archive) const fn writes_xz_check(id: u8) -> bool {
    matches!(id, 0x01 | 0x04 | 0x0a)
}

/// The largest dictionary a stream written again keeps: preset 6's, which
/// the levels the writer offers stop at. A larger one would need hundreds
/// of MiB to encode.
pub(in crate::archive) const MAX_KEPT_DICTIONARY: u32 = 8 << 20;

impl KeptHeader {
    fn dictionary(&self) -> Option<u32> {
        self.dictionary
            .filter(|size| (4096..=MAX_KEPT_DICTIONARY).contains(size))
    }
}

impl<W: Write> Encoder<W> {
    fn new(
        format: StreamFormat,
        level: u32,
        inner: W,
        kept: Option<&KeptHeader>,
    ) -> Result<Self, ArchiveError> {
        Ok(match format {
            StreamFormat::Gzip => {
                let mut deflate = parallel::ParallelDeflate::new(inner, level);
                // No name, no time and an "unknown" operating system, as
                // `gzip -n` writes, so the bytes depend only on the data,
                // unless a rewrite keeps the source's header.
                if !kept.is_some_and(|kept| kept.gzip.is_some()) {
                    let header = [0x1f, 0x8b, 8, 0, 0, 0, 0, 0, gzip_extra_flags(level), 255];
                    deflate.sink_mut().write_all(&header)?;
                }
                Self::Gzip(Box::new(deflate))
            }
            StreamFormat::Zlib => {
                let way = deflate::way(level);
                match way.backend {
                    deflate::Backend::MinizOxide => Self::MinizZlib(deflate::MinizWriter::new(
                        inner,
                        miniz_oxide::DataFormat::Zlib,
                        way.level,
                    )),
                    deflate::Backend::ZlibRs => Self::Zlib(flate2::write::ZlibEncoder::new(
                        inner,
                        flate2::Compression::new(u32::from(way.level)),
                    )),
                }
            }
            StreamFormat::Bzip2
            | StreamFormat::Xz
            | StreamFormat::LzmaAlone
            | StreamFormat::Zstd
            | StreamFormat::Brotli
            | StreamFormat::Lzip
            | StreamFormat::Lz4
            | StreamFormat::Lzop
            | StreamFormat::Compress
            | StreamFormat::Szdd
            | StreamFormat::DeflateRaw
            | StreamFormat::Lzma2Raw => {
                Self::Other(codecs::Encoder::new(format, level, inner, kept)?)
            }
        })
    }

    fn writer(&mut self) -> &mut dyn Write {
        match self {
            Self::Gzip(deflate) => deflate.as_mut(),
            Self::Zlib(encoder) => encoder,
            Self::MinizZlib(encoder) => encoder,
            Self::Other(encoder) => encoder.writer(),
        }
    }

    fn finish(self) -> io::Result<W> {
        match self {
            Self::Gzip(deflate) => {
                // The trailer: the CRC-32 and the size modulo 2^32 of what
                // was written.
                let (mut inner, crc, size) = deflate.finish()?;
                inner.write_all(&crc.to_le_bytes())?;
                inner.write_all(&size.to_le_bytes())?;
                Ok(inner)
            }
            Self::Zlib(encoder) => encoder.finish(),
            Self::MinizZlib(encoder) => encoder.finish(),
            Self::Other(encoder) => encoder.finish(),
        }
    }
}

/// The extra flags byte gzip and flate2 write for `level`: 2 for the best
/// compression, 4 for the fastest.
pub(in crate::archive) const fn gzip_extra_flags(level: u32) -> u8 {
    match level {
        9.. => 2,
        0 | 1 => 4,
        _ => 0,
    }
}

/// Write the header of a gzip member that keeps `fields`, as flate2 writes
/// one at `level`: the time, the operating system, the extra field, and the
/// name and comment copied from `source`, where `fields` says they are, a
/// buffer at a time. The copy checks Cancel between buffers and fails when
/// a text no longer has the length and CRC-32 the open read, or does not end
/// where it did.
pub(in crate::archive) fn write_gzip_header(
    sink: &mut dyn Write,
    fields: &GzipFields,
    level: u32,
    source: &mut (impl io::Read + io::Seek),
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    let mut flags = 0;
    if fields.extra.is_some() {
        flags |= 0x04;
    }
    if fields.name.is_some() {
        flags |= 0x08;
    }
    if fields.comment.is_some() {
        flags |= 0x10;
    }
    let mut fixed = [
        0x1f,
        0x8b,
        8,
        flags,
        0,
        0,
        0,
        0,
        gzip_extra_flags(level),
        fields.os,
    ];
    fixed[4..8].copy_from_slice(&fields.modified.to_le_bytes());
    sink.write_all(&fixed)?;
    if let Some(extra) = &fields.extra {
        let length = u16::try_from(extra.len())
            .map_err(|_| ArchiveError::InvalidArchive("gzip extra field over 64 KiB".into()))?;
        sink.write_all(&length.to_le_bytes())?;
        sink.write_all(extra)?;
    }
    let mut buffer = vec![0; 64 * 1024];
    for text in [&fields.name, &fields.comment].into_iter().flatten() {
        copy_header_text(sink, text, source, &mut buffer, cancel)?;
    }
    Ok(())
}

/// The end of a file that was longer when it was opened. Any other error is one of the
/// disk.
fn cut(error: io::Error) -> ArchiveError {
    if error.kind() == io::ErrorKind::UnexpectedEof {
        ArchiveError::SourceChanged
    } else {
        error.into()
    }
}

fn copy_header_text(
    sink: &mut dyn Write,
    text: &HeaderText,
    source: &mut (impl io::Read + io::Seek),
    buffer: &mut [u8],
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    source.seek(io::SeekFrom::Start(text.offset))?;
    let mut digest = crc32fast::Hasher::new();
    let mut left = text.length;
    while left > 0 {
        cancel.check()?;
        let take = buffer
            .len()
            .min(usize::try_from(left).unwrap_or(usize::MAX));
        source.read_exact(&mut buffer[..take]).map_err(cut)?;
        if buffer[..take].contains(&0) {
            return Err(ArchiveError::SourceChanged);
        }
        digest.update(&buffer[..take]);
        sink.write_all(&buffer[..take])?;
        left -= take as u64;
    }
    let mut end = [1];
    source.read_exact(&mut end).map_err(cut)?;
    if end != [0] || digest.finalize() != text.crc32 {
        return Err(ArchiveError::SourceChanged);
    }
    sink.write_all(&[0])?;
    Ok(())
}

/// A writer that compresses what it is given into a sink, for a TAR
/// written inside a stream. Zstandard's level 1 encoder pulls its input, so
/// it runs on a thread fed through a channel.
pub(in crate::archive) enum CompressWriter<W: Write + Send + 'static> {
    Push(Encoder<Recorded<W>>),
    Zstd {
        sender: Option<SyncSender<Vec<u8>>>,
        thread: Option<std::thread::JoinHandle<io::Result<W>>>,
        buffer: Vec<u8>,
    },
}

/// What the Zstandard thread gets at a time.
const ZSTD_CHUNK: usize = 256 * 1024;

impl<W: Write + Send + 'static> CompressWriter<W> {
    pub(in crate::archive) fn new(
        options: &StreamWriteOptions,
        sink: W,
        kept: Option<&KeptHeader>,
    ) -> Result<Self, ArchiveError> {
        check_write_options(options)?;
        if !pulls_input(options) {
            return Ok(Self::Push(Encoder::new(
                options.format,
                options.level,
                Recorded {
                    inner: sink,
                    error: None,
                },
                kept,
            )?));
        }
        let (sender, receiver) = sync_channel::<Vec<u8>>(4);
        let thread = std::thread::Builder::new()
            .name("zstd-encode".into())
            .spawn(move || {
                let mut source = ChannelReader {
                    receiver,
                    chunk: Vec::new(),
                    offset: 0,
                };
                let mut target = Recorded {
                    inner: sink,
                    error: None,
                };
                codecs::zstd(&mut source, &mut target);
                target.into_result()
            })
            .map_err(|error| ArchiveError::Io(format!("could not start the encoder: {error}")))?;
        Ok(Self::Zstd {
            sender: Some(sender),
            thread: Some(thread),
            buffer: Vec::with_capacity(ZSTD_CHUNK),
        })
    }

    /// End the stream and return the sink, or the first error writing it.
    pub(in crate::archive) fn finish(self) -> Result<W, ArchiveError> {
        match self {
            Self::Push(encoder) => Ok(encoder.finish()?.into_result()?),
            Self::Zstd {
                sender,
                thread,
                buffer,
            } => {
                let sender = sender.expect("open until finished");
                if !buffer.is_empty() {
                    sender
                        .send(buffer)
                        .map_err(|_| ArchiveError::Io("the Zstandard encoder stopped".into()))?;
                }
                drop(sender);
                thread
                    .expect("joined once")
                    .join()
                    .map_err(|_| ArchiveError::Io("the Zstandard encoder stopped".into()))?
                    .map_err(ArchiveError::from)
            }
        }
    }
}

impl<W: Write + Send + 'static> Write for CompressWriter<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self {
            Self::Push(encoder) => encoder.writer().write(bytes),
            Self::Zstd { sender, buffer, .. } => {
                let taken = bytes.len().min(ZSTD_CHUNK - buffer.len());
                buffer.extend_from_slice(&bytes[..taken]);
                if buffer.len() == ZSTD_CHUNK {
                    let chunk = std::mem::replace(buffer, Vec::with_capacity(ZSTD_CHUNK));
                    sender
                        .as_ref()
                        .ok_or_else(|| io::Error::other("the Zstandard encoder is finished"))?
                        .send(chunk)
                        .map_err(|_| io::Error::other("the Zstandard encoder stopped"))?;
                }
                Ok(taken)
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// What reading the input produced: its size and SHA-256.
struct InputDigest {
    size: u64,
    sha256: [u8; 32],
}

/// Whether the encoder of `options` pulls its input: ruzstd's, for
/// Zstandard level 1. Every other encoder is written to.
fn pulls_input(options: &StreamWriteOptions) -> bool {
    options.format == StreamFormat::Zstd && options.level == 1
}

/// Encode `input` into `sink`. Zstandard's level 1 encoder pulls its input,
/// so it runs against a channel fed by the verified reader on another
/// thread.
fn encode_input<W: Write + Send>(
    input: &StagedInput,
    options: &StreamWriteOptions,
    sink: W,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(u64),
) -> Result<(W, InputDigest), ArchiveError> {
    let file = open_as_found(input)?.ok_or_else(|| ArchiveError::InputUnavailable {
        path: input.source.to_string_lossy().into_owned(),
        reason: "no longer exists".into(),
    })?;
    let mut sha = Sha256::new();
    let mut size = 0_u64;
    let sink = if pulls_input(options) {
        let (sender, receiver) = sync_channel::<Vec<u8>>(4);
        let (sink, read) = std::thread::scope(|scope| {
            let encoder = scope.spawn(move || {
                let mut source = ChannelReader {
                    receiver,
                    chunk: Vec::new(),
                    offset: 0,
                };
                let mut target = Recorded {
                    inner: sink,
                    error: None,
                };
                codecs::zstd(&mut source, &mut target);
                target.into_result()
            });
            let read = feed(file, &sender, cancel, &mut |chunk| {
                sha.update(chunk);
                size += chunk.len() as u64;
                progress(size);
            });
            drop(sender);
            let sink = encoder
                .join()
                .map_err(|_| ArchiveError::Io("the Zstandard encoder stopped".into()));
            (sink, read)
        });
        read?;
        sink??
    } else {
        let mut encoder = Encoder::new(
            options.format,
            options.level,
            Recorded {
                inner: sink,
                error: None,
            },
            None,
        )?;
        file.copy(cancel, |chunk| {
            encoder.writer().write_all(chunk)?;
            sha.update(chunk);
            size += chunk.len() as u64;
            progress(size);
            Ok(())
        })?;
        encoder.finish()?.into_result()?
    };
    Ok((
        sink,
        InputDigest {
            size,
            sha256: sha.finalize().into(),
        },
    ))
}

/// Read the input with the ZIP writer's checks into the channel.
fn feed(
    file: OpenInput<'_>,
    sender: &SyncSender<Vec<u8>>,
    cancel: &CancellationToken,
    observe: &mut dyn FnMut(&[u8]),
) -> Result<(), ArchiveError> {
    file.copy(cancel, |chunk| {
        observe(chunk);
        sender
            .send(chunk.to_vec())
            .map_err(|_| io::Error::other("the Zstandard encoder stopped"))
    })
    .map(|_| ())
}

/// A reader over the channel. A closed channel is the end of the input;
/// the reader thread reports its own errors, so the encoder never sees one.
struct ChannelReader {
    receiver: Receiver<Vec<u8>>,
    chunk: Vec<u8>,
    offset: usize,
}

impl io::Read for ChannelReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        while self.offset == self.chunk.len() {
            match self.receiver.recv() {
                Ok(chunk) => {
                    self.chunk = chunk;
                    self.offset = 0;
                }
                Err(_) => return Ok(0),
            }
        }
        let count = buffer.len().min(self.chunk.len() - self.offset);
        buffer[..count].copy_from_slice(&self.chunk[self.offset..self.offset + count]);
        self.offset += count;
        Ok(count)
    }
}

/// A sink that hashes and counts what it is given.
struct Digest256 {
    sha: Sha256,
    size: u64,
}

impl Write for Digest256 {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.sha.update(buffer);
        self.size += buffer.len() as u64;
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Write the one planned file as a new stream at an unused `destination`,
/// verify the stage by decoding it, then publish it with an exclusive link.
/// There is no time limit: progress reports each phase, and cancellation
/// stops the work and removes the stage.
pub fn create_stream(
    inputs: &NewArchiveInputs,
    destination: &Path,
    options: &StreamWriteOptions,
    skip_problems: bool,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreatedArchive, ArchiveError> {
    let input = single_input(inputs, options, skip_problems, cancel)?;
    let target = new_stream_destination(destination)?;
    write_stream(inputs, input, &target, options, cancel, progress)
}

/// [`create_stream`] at a destination the caller checked with the others
/// of Separate Outputs (#379): the same input checks, stage, decoding
/// verification and exclusive publication, one output at a time.
pub(in crate::archive) fn create_stream_at(
    inputs: &NewArchiveInputs,
    target: &DestinationParent,
    options: &StreamWriteOptions,
    skip_problems: bool,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreatedArchive, ArchiveError> {
    let input = single_input(inputs, options, skip_problems, cancel)?;
    write_stream(inputs, input, target, options, cancel, progress)
}

fn write_stream(
    inputs: &NewArchiveInputs,
    input: &StagedInput,
    target: &DestinationParent,
    options: &StreamWriteOptions,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreatedArchive, ArchiveError> {
    let staging = StagingZip::new(target)?;
    let file = staging.create_file()?.into_std();
    let mut sample = CreateProgress {
        phase: CreatePhase::Writing,
        entries_done: 0,
        entries_total: 1,
        bytes_done: 0,
        bytes_total: input.size,
    };
    progress(sample);
    // With no size limit, the stage keeps the free-space reserve of its
    // volume, as a ZIP, TAR or 7z stage does.
    let sink = BufWriter::new(SpaceChecked::new(file));
    let (writer, read) = encode_input(input, options, sink, cancel, &mut |bytes| {
        sample.bytes_done = bytes;
        progress(sample);
    })?;
    let file = writer
        .into_inner()
        .map_err(|error| ArchiveError::from(error.into_error()))?
        .finish()?;
    crate::durable::sync_all(&file)?;
    let bytes_written = file.metadata()?.len();
    // Taken after writing, through the handle written: see create_file.
    let written_identity = Handle::from_file(file.try_clone()?)?;
    let identity = Handle::from_file(staging.open_file()?)?;
    if identity != written_identity {
        return Err(ArchiveError::DestinationChanged);
    }
    drop(written_identity);
    drop(file);

    sample.phase = CreatePhase::Verifying;
    sample.entries_done = 0;
    sample.bytes_done = 0;
    progress(sample);
    let mut staged = staging.open_file()?;
    if Handle::from_file(staged.try_clone()?)? != identity {
        return Err(ArchiveError::DestinationChanged);
    }
    verify_stream(
        options.format,
        &mut staged,
        &read,
        bytes_written,
        cancel,
        &mut |bytes| {
            sample.bytes_done = bytes;
            progress(sample);
        },
    )?;
    // Open the verified stage under its new name before publishing, as the
    // ZIP writer does, so nothing after publication can fail or be cancelled.
    staged.rewind()?;
    let mut snapshot = open_created(ProviderSource::new(target.path.clone(), staged), cancel)?;

    sample.phase = CreatePhase::Publishing;
    sample.entries_done = 1;
    progress(sample);
    cancel.check()?;
    staging.publish(&identity)?;
    let post_commit_warnings = staging.finish(identity, &mut |file| {
        hold_published(&mut snapshot.session, file)
    });
    Ok(CreatedArchive {
        report: CreateReport {
            destination: target.path.to_string_lossy().into_owned(),
            format: options.format.id().into(),
            files: 1,
            links: 0,
            folders: 0,
            skipped: inputs.preview().summary().skipped,
            left_out: Vec::new(),
            notes: Vec::new(),
            bytes_written,
            post_commit_warnings,
            volumes: Vec::new(),
            recovery_volumes: Vec::new(),
            self_extracting: None,
        },
        metadata_policy: STREAM_CREATE_POLICY,
        snapshot,
    })
}

/// Decode the staged stream, which must give back what was read from the
/// input and end where its bytes do.
fn verify_stream(
    format: StreamFormat,
    staged: &mut dyn io::Read,
    read: &InputDigest,
    bytes_written: u64,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(u64),
) -> Result<(), ArchiveError> {
    let mut digest = Digest256 {
        sha: Sha256::new(),
        size: 0,
    };
    let decoded = decode(
        format,
        staged,
        &mut digest,
        &DecodeBudget {
            // One byte more than the input shows a longer result.
            max_output: read.size.saturating_add(1),
            output_limit: "stream verification output bytes",
            // The stage is complete: its length bounds the reads.
            max_input: bytes_written,
            input_limit: "stream verification input bytes",
            deadline: None,
            time_limit: "stream verification time",
            cancel,
            // ArcForge's own stream, with the dictionary or window its
            // writer chose: what the work may take is no bound here.
            memory: super::super::DecoderMemory::Available,
            recorded_size: None,
        },
        progress,
    )
    .map_err(ArchiveError::from)?;
    if digest.size != read.size || <[u8; 32]>::from(digest.sha.finalize()) != read.sha256 {
        return Err(ArchiveError::InvalidArchive(
            "the written stream does not decode to the selected file".into(),
        ));
    }
    if decoded.input_bytes != bytes_written {
        return Err(ArchiveError::InvalidArchive(
            "the written stream has bytes its decoder did not read".into(),
        ));
    }
    Ok(())
}

/// [`create_stream`] in numbered parts at `place`. The parts are decoded
/// where they are, as one file, and are not opened again.
pub(in crate::archive) fn create_stream_parts(
    inputs: &NewArchiveInputs,
    place: &PartsTarget,
    options: &StreamWriteOptions,
    skip_problems: bool,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreateReport, ArchiveError> {
    let input = single_input(inputs, options, skip_problems, cancel)?;
    let staging = StagingZip::new(&place.target)?;
    let mut sample = CreateProgress {
        phase: CreatePhase::Writing,
        entries_done: 0,
        entries_total: 1,
        bytes_done: 0,
        bytes_total: input.size,
    };
    progress(sample);
    let sink = PartsWriter::new(&staging, &place.set, place.size);
    let (writer, read) = encode_input(input, options, sink, cancel, &mut |bytes| {
        sample.bytes_done = bytes;
        progress(sample);
    })?;
    let parts = writer.finish(cancel)?;
    let bytes_written = PublishedParts::bytes(&parts);

    sample.phase = CreatePhase::Verifying;
    sample.bytes_done = 0;
    progress(sample);
    let source = joined(&staging, &parts, &place.set, cancel)?;
    let mut reader = SourceFile::set(&source);
    verify_stream(
        options.format,
        &mut reader,
        &read,
        bytes_written,
        cancel,
        &mut |bytes| {
            sample.bytes_done = bytes;
            progress(sample);
        },
    )?;
    source.check_unchanged()?;
    drop(reader);
    drop(source);

    sample.phase = CreatePhase::Publishing;
    sample.entries_done = 1;
    progress(sample);
    let published = publish(place, staging, &parts, cancel)?;
    Ok(CreateReport {
        destination: published.paths[0].to_string_lossy().into_owned(),
        format: options.format.id().into(),
        files: 1,
        links: 0,
        folders: 0,
        skipped: inputs.preview().summary().skipped,
        left_out: Vec::new(),
        notes: Vec::new(),
        bytes_written,
        post_commit_warnings: published.warnings,
        volumes: published.paths,
        recovery_volumes: Vec::new(),
        self_extracting: None,
    })
}

/// Open the verified stage as the document the caller shows. This is the
/// end of a create the user started and waits for, so the open has no
/// limit of its own, as an open the user starts has none.
fn open_created(
    source: ProviderSource,
    cancel: &CancellationToken,
) -> Result<ArchiveSnapshot, ArchiveError> {
    let path = source.path.clone();
    let limits = ArchiveLimits::user_started();
    let policy = FilenamePolicy::default();
    let opened = StreamProvider::default().open(source, &policy, &limits, cancel, None)?;
    let descriptor = StreamProvider::default().descriptor();
    let format = descriptor
        .variants
        .iter()
        .find(|variant| variant.id == opened.format)
        .cloned()
        .ok_or_else(|| ArchiveError::Unsupported("no descriptor for the written stream".into()))?;
    Ok(ArchiveSnapshot::from_parts(
        snapshot_id()?,
        path,
        opened.metadata_revision,
        opened.contents,
        policy,
        super::super::ArchiveCapabilities::new(&descriptor, format).with_disabled(&opened.disabled),
        opened.session,
    ))
}
