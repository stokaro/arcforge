//! Writing one file as a single-file stream, through the same input checks,
//! private stage, verification and exclusive publication as a new ZIP.
//!
//! The writer reads the selected file once with the ZIP writer's
//! [`copy_verified`], so a file that changes while it is read is refused.
//! The stage is then decoded with ArcForge's own decoder and must give back
//! exactly the bytes that were read, by size and SHA-256, before it is
//! linked to the chosen name. Output is deterministic: no header gets a name
//! or a time, so the same file and settings always give the same bytes.

use std::io::{self, BufWriter, Write};
use std::ops::RangeInclusive;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::{Duration, Instant};

use same_file::Handle;
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::super::destination::DestinationParent;
use super::super::metadata_policy::{
    MetadataAction, MetadataField, MetadataOperation, MetadataPolicy, MetadataRule,
    MetadataRuleGroup, MetadataScope,
};
use super::super::provider::{StagingZip, check_zip_destination, copy_verified};
use super::super::registry::{ArchiveProvider, ProviderSource, snapshot_id};
use super::super::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, CreatePhase, CreateProgress,
    CreateReport, CreatedArchive, FilenamePolicy, InputAction, NewArchiveInputs, StagedInput,
    StreamLimits,
};
use super::{DecodeBudget, StreamFormat, StreamProvider, decode};

/// The format and level a new stream is written with.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct StreamWriteOptions {
    pub format: StreamFormat,
    pub level: u32,
}

impl StreamFormat {
    /// The levels the writer accepts, where it writes the format. XZ and
    /// lzip stop at 6: presets 7 to 9 need 186 to 674 MiB to encode.
    /// Zstandard has only the fastest level, the one the Rust encoder
    /// implements.
    pub const fn levels(self) -> Option<RangeInclusive<u32>> {
        match self {
            Self::Gzip | Self::Zlib | Self::Bzip2 => Some(1..=9),
            Self::Xz | Self::Lzip => Some(0..=6),
            Self::Zstd => Some(1..=1),
            Self::Brotli => Some(0..=11),
            Self::LzmaAlone | Self::Compress => None,
        }
    }

    /// The level used when none is chosen: the command-line tool's default,
    /// except Brotli, whose 11 is too slow for large files.
    pub const fn default_level(self) -> Option<u32> {
        match self {
            Self::Gzip | Self::Zlib | Self::Xz | Self::Lzip => Some(6),
            Self::Bzip2 => Some(9),
            Self::Zstd => Some(1),
            Self::Brotli => Some(9),
            Self::LzmaAlone | Self::Compress => None,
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
        description: "The file gets the time it is written. A time in a gzip header is shown, not applied.",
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
    "The decompressed file gets the current time and default permissions. A name or time stored in a gzip header is shown, never applied.",
    &[MetadataRuleGroup {
        scope: MetadataScope::ExtractionOutputs,
        rules: EXTRACT_RULES,
    }],
);

/// The one file a stream can hold, after the same plan checks as a ZIP.
fn single_input<'a>(
    inputs: &'a NewArchiveInputs,
    options: &StreamWriteOptions,
    skip_problems: bool,
    limits: &StreamLimits,
    cancel: &CancellationToken,
) -> Result<&'a StagedInput, ArchiveError> {
    cancel.check()?;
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
    if only.size > limits.max_entry_bytes || only.size > limits.max_total_bytes {
        return Err(ArchiveError::LimitExceeded("new stream input size".into()));
    }
    Ok(only)
}

/// Check a confirmed plan and the stream options before choosing an output.
pub fn check_stream_creation(
    inputs: &NewArchiveInputs,
    options: &StreamWriteOptions,
    skip_problems: bool,
    limits: &StreamLimits,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    single_input(inputs, options, skip_problems, limits, cancel).map(|_| ())
}

pub(in crate::archive) fn new_stream_destination(
    destination: &Path,
) -> Result<DestinationParent, ArchiveError> {
    let target =
        DestinationParent::open_file(destination, "choose a filename under an existing parent")?;
    check_zip_destination(&target)?;
    Ok(target)
}

fn remaining(started: Instant, limits: &StreamLimits) -> Result<Duration, ArchiveError> {
    limits
        .operation_timeout
        .checked_sub(started.elapsed())
        .filter(|remaining| !remaining.is_zero())
        .ok_or_else(|| ArchiveError::LimitExceeded("stream creation deadline".into()))
}

/// A writer that keeps the first error, for encoders that hide them.
struct Recorded<W: Write> {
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

enum Encoder<W: Write> {
    Gzip(flate2::write::GzEncoder<W>),
    Zlib(flate2::write::ZlibEncoder<W>),
    Bzip2(bzip2::write::BzEncoder<W>),
    // The LZMA and Brotli encoders keep kilobytes of state inline; box
    // them so the enum stays small.
    Xz(Box<lzma_rust2::XzWriter<W>>),
    Lzip(Box<lzma_rust2::LzipWriter<W>>),
    Brotli(Box<brotli::CompressorWriter<W>>),
}

impl<W: Write> Encoder<W> {
    fn new(format: StreamFormat, level: u32, inner: W) -> Result<Self, ArchiveError> {
        Ok(match format {
            // No name, no time and an "unknown" operating system, as
            // `gzip -n` writes, so the bytes depend only on the data.
            StreamFormat::Gzip => Self::Gzip(
                flate2::GzBuilder::new()
                    .operating_system(255)
                    .write(inner, flate2::Compression::new(level)),
            ),
            StreamFormat::Zlib => Self::Zlib(flate2::write::ZlibEncoder::new(
                inner,
                flate2::Compression::new(level),
            )),
            StreamFormat::Bzip2 => Self::Bzip2(bzip2::write::BzEncoder::new(
                inner,
                bzip2::Compression::new(level),
            )),
            StreamFormat::Xz => Self::Xz(Box::new(
                lzma_rust2::XzWriter::new(inner, lzma_rust2::XzOptions::with_preset(level))
                    .map_err(ArchiveError::from)?,
            )),
            StreamFormat::Lzip => Self::Lzip(Box::new(lzma_rust2::LzipWriter::new(
                inner,
                lzma_rust2::LzipOptions::with_preset(level),
            ))),
            StreamFormat::Brotli => Self::Brotli(Box::new(brotli::CompressorWriter::new(
                inner,
                64 * 1024,
                level,
                22,
            ))),
            StreamFormat::Zstd | StreamFormat::LzmaAlone | StreamFormat::Compress => {
                return Err(ArchiveError::Unsupported(format!(
                    "no push encoder for {}",
                    format.label()
                )));
            }
        })
    }

    fn writer(&mut self) -> &mut dyn Write {
        match self {
            Self::Gzip(encoder) => encoder,
            Self::Zlib(encoder) => encoder,
            Self::Bzip2(encoder) => encoder,
            Self::Xz(encoder) => encoder.as_mut(),
            Self::Lzip(encoder) => encoder.as_mut(),
            Self::Brotli(encoder) => encoder.as_mut(),
        }
    }

    fn finish(self) -> io::Result<W> {
        match self {
            Self::Gzip(encoder) => encoder.finish(),
            Self::Zlib(encoder) => encoder.finish(),
            Self::Bzip2(encoder) => encoder.finish(),
            Self::Xz(encoder) => (*encoder).finish(),
            Self::Lzip(encoder) => (*encoder).finish(),
            Self::Brotli(encoder) => Ok((*encoder).into_inner()),
        }
    }
}

/// What reading the input produced: its size and SHA-256.
struct InputDigest {
    size: u64,
    sha256: [u8; 32],
}

/// Encode `input` into `sink`. Zstandard's encoder pulls its input, so it
/// runs against a channel fed by the verified reader on another thread.
fn encode_input<W: Write + Send>(
    input: &StagedInput,
    options: &StreamWriteOptions,
    sink: W,
    started: Instant,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(u64),
) -> Result<(W, InputDigest), ArchiveError> {
    let mut sha = Sha256::new();
    let mut size = 0_u64;
    let sink = if options.format == StreamFormat::Zstd {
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
                ruzstd::encoding::compress(
                    &mut source,
                    &mut target,
                    ruzstd::encoding::CompressionLevel::Fastest,
                );
                target.into_result()
            });
            let read = feed(input, &sender, started, limits, cancel, &mut |chunk| {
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
        )?;
        copy_verified(input, cancel, |chunk| {
            remaining(started, limits).map_err(io::Error::other)?;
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
    input: &StagedInput,
    sender: &SyncSender<Vec<u8>>,
    started: Instant,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    observe: &mut dyn FnMut(&[u8]),
) -> Result<(), ArchiveError> {
    copy_verified(input, cancel, |chunk| {
        remaining(started, limits).map_err(io::Error::other)?;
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
pub fn create_stream(
    inputs: &NewArchiveInputs,
    destination: &Path,
    options: &StreamWriteOptions,
    skip_problems: bool,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreatedArchive, ArchiveError> {
    let started = Instant::now();
    let input = single_input(inputs, options, skip_problems, limits, cancel)?;
    let target = new_stream_destination(destination)?;
    let staging = StagingZip::new(&target)?;
    let (file, written_identity) = staging.create_file()?;
    let mut sample = CreateProgress {
        phase: CreatePhase::Writing,
        entries_done: 0,
        entries_total: 1,
        bytes_done: 0,
        bytes_total: input.size,
    };
    progress(sample);
    let (writer, read) = encode_input(
        input,
        options,
        BufWriter::new(file),
        started,
        limits,
        cancel,
        &mut |bytes| {
            sample.bytes_done = bytes;
            progress(sample);
        },
    )?;
    let file = writer
        .into_inner()
        .map_err(|error| ArchiveError::from(error.into_error()))?;
    file.sync_all()?;
    let bytes_written = file.metadata()?.len();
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
    let mut digest = Digest256 {
        sha: Sha256::new(),
        size: 0,
    };
    let deadline = started + limits.operation_timeout;
    let decoded = decode(
        options.format,
        &mut staged,
        &mut digest,
        &DecodeBudget {
            // One byte more than the input shows a longer result.
            max_output: read.size.saturating_add(1),
            output_limit: "stream verification output bytes",
            max_input: limits.max_read_bytes,
            input_limit: "stream verification input bytes",
            deadline,
            time_limit: "stream creation deadline",
            cancel,
        },
        &mut |bytes| {
            sample.bytes_done = bytes;
            progress(sample);
        },
    )
    .map_err(ArchiveError::from)?;
    if digest.size != read.size || <[u8; 32]>::from(digest.sha.finalize()) != read.sha256 {
        return Err(ArchiveError::InvalidArchive(
            "the written stream does not decode to the selected file".into(),
        ));
    }
    drop(staged);

    sample.phase = CreatePhase::Publishing;
    sample.entries_done = 1;
    progress(sample);
    cancel.check()?;
    remaining(started, limits)?;
    staging.publish(&identity)?;
    let warning = target.sync_parent().err().map(|error| {
        format!("the new stream is published, but flushing its folder entry failed: {error}")
    });
    drop(staging);
    let snapshot = open_created(&target.path, decoded.input_bytes, cancel)?;
    Ok(CreatedArchive {
        report: CreateReport {
            destination: target.path.to_string_lossy().into_owned(),
            format: options.format.id().into(),
            files: 1,
            folders: 0,
            skipped: inputs.preview().summary().skipped,
            bytes_written,
            post_commit_warnings: warning.into_iter().collect(),
        },
        metadata_policy: STREAM_CREATE_POLICY,
        snapshot,
    })
}

/// Open the published stream as the document the caller shows.
fn open_created(
    path: &Path,
    _verified_bytes: u64,
    cancel: &CancellationToken,
) -> Result<ArchiveSnapshot, ArchiveError> {
    let source = ProviderSource::open(path)?;
    let limits = ArchiveLimits::default();
    let policy = FilenamePolicy::default();
    let opened = StreamProvider.open(source, &policy, &limits, cancel)?;
    let descriptor = StreamProvider.descriptor();
    let format = descriptor
        .variants
        .iter()
        .find(|variant| variant.id == opened.format)
        .cloned()
        .ok_or_else(|| ArchiveError::Unsupported("no descriptor for the written stream".into()))?;
    Ok(ArchiveSnapshot::from_parts(
        snapshot_id()?,
        path.to_owned(),
        opened.metadata_revision,
        opened.contents,
        policy,
        super::super::ArchiveCapabilities::new(&descriptor, format).with_disabled(&opened.disabled),
        Arc::clone(&opened.session),
    ))
}
