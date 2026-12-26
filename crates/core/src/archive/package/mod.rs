//! Package and Unix archive formats (#85): `ar`, CPIO and XAR archives, and
//! the Debian, RPM and macOS packages made of them, plus Windows installer data.
//!
//! Every format has a reader that gives its members and where their data is
//! ([`model`]); names, links, reads and checks are the same for all. The
//! parsers are ArcForge's own and nothing here runs a package's scripts or
//! a package manager. `docs/packages.md` records the variants, the sources
//! and why a package opens as the files it would install. See also
//! `docs/installer-files.md` for static program overlays.

use std::io::{Read, Seek};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime};

use flate2::read::ZlibDecoder;
use same_file::Handle;
use sha2::{Digest, Sha256};

use super::registry::{
    ArchiveContents, ArchivePlacement, ArchiveProvider, OpenedArchive, ProviderSource,
};
use super::source::SidecarAccess;
use super::stream::{DecodeBudget, read_facts};
use super::tar::{EXTENDED_ATTRIBUTES, LINKS_AND_SPECIAL_FILES, read_codecs};
use super::zip_metadata::policy::{EXTRACT_DEFAULT, EXTRACT_SELECTED};
use super::{
    ArchiveCapability, ArchiveError, ArchiveLimits, CancellationToken, FilenamePolicy,
    FormatCapabilities, MetadataAction, MetadataField, MetadataOperation, MetadataPolicy,
    MetadataRule, MetadataRuleGroup, MetadataScope, OpenPhase, OpenProgress, OpenProgressSink,
    ProviderDescriptor,
};

mod apple;
mod ar;
mod cpio;
mod deb;
mod digest;
mod external;
mod inno;
mod input;
mod installer;
mod model;
mod nsis;
mod opening;
mod pkg;
mod rpm;
mod session;
#[cfg(test)]
mod tests;
mod xar;
mod xml;
pub(super) use input::lzfse_block;
pub(super) use xar::decode_base64;
pub(super) use xml::{Step, read_preserving_text};

use input::{Layer, WindowReader};
use model::{Built, Contents};
use opening::Opening;
use session::{PackageSession, Stamp};

mod format;
pub use format::{CONTAINER_PROVIDER, PACKAGE_PROVIDER, PackageFormat};

impl PackageFormat {
    /// Whether a later member of a name replaces an earlier one. CPIO and
    /// the archives in packages are appended to like a TAR. Members of one
    /// name in an `ar` or XAR archive are files of their own, such as the
    /// objects of a library, and none is dropped.
    pub(super) fn later_replaces(self) -> bool {
        !matches!(self, Self::Ar | Self::Xar | Self::Nsis | Self::Inno)
    }

    const fn extension(self) -> &'static str {
        match self {
            Self::Ar => "a",
            Self::Nsis | Self::Inno => "",
            _ => self.id(),
        }
    }

    /// The codecs of the parts and members, by their support record IDs.
    fn codecs(self) -> Vec<String> {
        let named: &[&str] = match self {
            // Members of an `ar` archive are stored as they are.
            Self::Ar => &["stored"],
            Self::Nsis => &["stored", "deflate", "bzip2", "lzma"],
            Self::Inno => &["stored", "deflate", "bzip2", "lzma", "lzma2"],
            // A CPIO can be inside any stream.
            Self::Cpio => return read_codecs(),
            Self::Xar => &["stored", "deflate", "bzip2", "lzma", "lzma2"],
            Self::Aar => &["stored", "deflate", "lzma2", "lzfse", "lz4"],
            Self::Pkg => &[
                "stored", "deflate", "bzip2", "lzma", "lzma2", "lzfse", "lz4",
            ],
            Self::Deb | Self::Rpm => &["stored", "deflate", "bzip2", "lzma", "lzma2", "zstd"],
        };
        named.iter().map(|&codec| codec.to_owned()).collect()
    }

    /// The format a file that starts with `prefix` is, or could be: an `ar`
    /// or a XAR archive opens as a package only after its members say so.
    fn of(prefix: &[u8], packages: bool) -> Option<Self> {
        if ar::is_archive(prefix) {
            Some(if packages { Self::Deb } else { Self::Ar })
        } else if prefix.starts_with(xar::MAGIC) {
            Some(if packages { Self::Pkg } else { Self::Xar })
        } else if packages && deb::old_format(prefix).is_some() {
            Some(Self::Deb)
        } else if packages && prefix.starts_with(&rpm::LEAD_MAGIC) {
            Some(Self::Rpm)
        } else if !packages && (apple::raw(prefix) || input::Frame::of(prefix).is_some()) {
            Some(Self::Aar)
        } else if !packages && cpio::looks_like_header(prefix) {
            Some(Self::Cpio)
        } else {
            None
        }
    }
}

/// The most of a XAR's table of contents that detection decodes to see
/// whether the archive is a package. `PackageInfo` and `Distribution` are
/// among the first members that Apple's tools write.
const DETECTION_TABLE: u64 = 8 * 1024 * 1024;

const SHARED: MetadataRuleGroup = MetadataRuleGroup {
    scope: MetadataScope::ExtractionOutputs,
    rules: &[
        MetadataRule {
            field: MetadataField::OtherTimes,
            action: MetadataAction::Unsupported,
            description: "Access and change times stay in the archive.",
        },
        MetadataRule {
            field: MetadataField::OwnershipAndAcls,
            action: MetadataAction::Unsupported,
            description: "Owners, groups, ACLs and file capabilities are not applied: outputs belong to the user who extracts them. Owners and groups are shown.",
        },
        EXTENDED_ATTRIBUTES,
        LINKS_AND_SPECIAL_FILES,
    ],
};

const EXTRACT_POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Extract,
    "Extraction uses filesystem times and default output permissions. Owners, extended attributes and devices stay in the archive. Package scripts are written as text files and never run.",
    &[EXTRACT_DEFAULT, SHARED],
);

const EXTRACT_WITH_METADATA_POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::ExtractWithMetadata,
    "Modification times and safe POSIX modes can be restored. Setuid, setgid and sticky bits, owners, extended attributes and devices are never applied. Package scripts are written as text files and never run.",
    &[EXTRACT_SELECTED, SHARED],
);

fn variant(format: PackageFormat) -> FormatCapabilities {
    let codecs = format.codecs();
    FormatCapabilities {
        id: format.id().into(),
        label: format.label().into(),
        extension: format.extension().into(),
        operations: vec![
            ArchiveCapability::List,
            ArchiveCapability::Info,
            ArchiveCapability::Preview,
            ArchiveCapability::Extract,
            ArchiveCapability::Test,
            ArchiveCapability::Hash,
            ArchiveCapability::ReinterpretNames,
        ],
        preview_compression: codecs.clone(),
        extraction_compression: codecs,
        write_compression: Vec::new(),
        write_encryption: Vec::new(),
        encrypted_content: false,
        multi_disk: format == PackageFormat::Inno,
        encrypted_headers: false,
        solid_streams: format.solid(),
        metadata_policies: vec![EXTRACT_POLICY, EXTRACT_WITH_METADATA_POLICY],
        write: false,
    }
}

/// The provider of AR, CPIO, Apple Archive and XAR files, or of the packages.
pub(super) struct PackageProvider {
    packages: bool,
}

impl PackageProvider {
    pub(super) const CONTAINERS: Self = Self { packages: false };
    pub(super) const PACKAGES: Self = Self { packages: true };

    pub(super) fn describe(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: if self.packages {
                PACKAGE_PROVIDER
            } else {
                CONTAINER_PROVIDER
            }
            .into(),
            version: env!("CARGO_PKG_VERSION").into(),
            variants: PackageFormat::ALL
                .into_iter()
                .filter(|format| format.is_package() == self.packages)
                .map(variant)
                .collect(),
        }
    }
}

impl ArchiveProvider for PackageProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        self.describe()
    }

    fn recognizes(&self, prefix: &[u8]) -> bool {
        match PackageFormat::of(prefix, self.packages) {
            // `ar` and XAR are the other provider's until the members show
            // a package.
            Some(PackageFormat::Deb) => deb::old_format(prefix).is_some(),
            Some(PackageFormat::Pkg) | None => false,
            Some(_) => true,
        }
    }

    fn recognizes_after_program(&self, prefix: &[u8]) -> bool {
        self.packages && prefix.starts_with(b"MZ")
    }

    fn locate_after_program(
        &self,
        file: &std::fs::File,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        progress: &OpenProgressSink,
    ) -> Result<super::registry::ProgramSearch, ArchiveError> {
        Ok(installer::locate(file, limits, cancel, progress)?.search)
    }

    fn recognizes_contents(
        &self,
        prefix: &[u8],
        input: &mut dyn Read,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<Option<&'static str>, ArchiveError> {
        if !self.packages {
            return Ok(None);
        }
        if deb::is_package(prefix) {
            return Ok(Some("its first member, debian-binary"));
        }
        let Some(stored) = xar::table_window(prefix) else {
            return Ok(None);
        };
        let mut input = input.take(stored.end().min(limits.max_read_bytes));
        std::io::copy(&mut (&mut input).take(stored.start), &mut std::io::sink())
            .map_err(ArchiveError::from)?;
        let table = ZlibDecoder::new(input).take(DETECTION_TABLE.min(limits.max_metadata_bytes));
        let package = xar::names_package(Cancelable(table, cancel))?;
        Ok(package.then_some("the installer package files in its table of contents"))
    }

    fn recognizes_payload(&self, decoded: &[u8]) -> bool {
        !self.packages && cpio::looks_like_header(decoded)
    }

    fn recognized_format(&self, _name: &str, prefix: &[u8]) -> Option<String> {
        PackageFormat::of(prefix, self.packages).map(|format| format.id().to_owned())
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
        // Supported layouts do not use a password.
        password: Option<&super::ArchivePassword>,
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
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _password: Option<&super::ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        open(
            Layout::Whole {
                packages: self.packages,
            },
            source,
            None,
            policy,
            limits,
            cancel,
            progress,
        )
    }

    fn open_after_program(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&super::ArchivePassword>,
    ) -> Result<Option<OpenedArchive>, ArchiveError> {
        self.open_after_program_with_progress(
            source,
            policy,
            limits,
            cancel,
            password,
            &OpenProgressSink::default(),
        )
    }

    fn open_after_program_with_progress(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&super::ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<Option<OpenedArchive>, ArchiveError> {
        self.open_with_sidecars(
            source,
            ArchivePlacement::AfterProgram { start: None },
            None,
            policy,
            limits,
            cancel,
            password,
            progress,
        )
    }

    fn open_with_sidecars(
        &self,
        source: ProviderSource,
        placement: ArchivePlacement,
        sidecars: Option<&SidecarAccess>,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _password: Option<&super::ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<Option<OpenedArchive>, ArchiveError> {
        let layout = match placement {
            ArchivePlacement::Whole => Layout::Whole {
                packages: self.packages,
            },
            ArchivePlacement::AfterProgram { start: expected } if self.packages => {
                let found = installer::locate(&source.file, limits, cancel, progress)?;
                source.meter.add(found.search.bytes_read);
                let super::registry::ProgramArchive::Contents { format, start } =
                    found.search.archive
                else {
                    return if expected.is_some() {
                        Err(ArchiveError::SourceChanged)
                    } else {
                        Ok(None)
                    };
                };
                if expected.is_some_and(|offset| offset != start) {
                    return Err(ArchiveError::SourceChanged);
                }
                let format = PackageFormat::from_id(format)
                    .ok_or_else(|| ArchiveError::Unsupported("Unknown installer format".into()))?;
                Layout::Installer {
                    format,
                    start,
                    loader: found.loader,
                }
            }
            ArchivePlacement::AfterProgram { .. } => return Ok(None),
        };
        open(layout, source, sidecars, policy, limits, cancel, progress).map(Some)
    }
}

/// A reader that stops when the work is canceled.
struct Cancelable<'a, R>(R, &'a CancellationToken);

impl<R: Read> Read for Cancelable<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.1.check().map_err(std::io::Error::other)?;
        self.0.read(buffer)
    }
}

/// The bytes read to recognize the format and to fingerprint the source.
const HEAD_BYTES: u64 = 512;

enum Layout {
    Whole {
        packages: bool,
    },
    Installer {
        format: PackageFormat,
        start: u64,
        loader: Option<u64>,
    },
}

fn open(
    layout: Layout,
    source: ProviderSource,
    sidecars: Option<&SidecarAccess>,
    policy: &FilenamePolicy,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    progress: &OpenProgressSink,
) -> Result<OpenedArchive, ArchiveError> {
    let ProviderSource {
        path,
        mut file,
        meter,
    } = source;
    let identity = Handle::from_file(file.try_clone()?)?;
    let stamp = Stamp::of(&file)?;
    let before = if matches!(layout, Layout::Installer { .. }) {
        0
    } else {
        meter.total()
    };
    file.rewind()?;
    let mut head = Vec::new();
    (&mut file).take(HEAD_BYTES).read_to_end(&mut head)?;
    meter.add(head.len() as u64);
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    // A compressed CPIO starts as its stream does.
    let (format, start, loader) = match layout {
        Layout::Installer {
            format,
            start,
            loader,
        } => (format, start, loader),
        Layout::Whole { packages } => {
            let format = match PackageFormat::of(&head, packages) {
                Some(format) => format,
                None if packages => {
                    return Err(ArchiveError::InvalidArchive("not a package".into()));
                }
                None => PackageFormat::Cpio,
            };
            (format, 0, None)
        }
    };
    let shared = Arc::new(file.try_clone()?);
    let opening = Opening::new(
        Arc::clone(&shared),
        (stamp.length, name, head),
        limits,
        cancel,
        progress,
        meter.clone(),
    );
    let contents = match format {
        PackageFormat::Ar => ar::open(&opening, &path, sidecars),
        PackageFormat::Aar => apple::open(&opening),
        PackageFormat::Cpio => cpio::open(&opening),
        PackageFormat::Xar => xar::open(&opening),
        PackageFormat::Deb => deb::open(&opening),
        PackageFormat::Rpm => rpm::open(&opening),
        PackageFormat::Pkg => pkg::open(&opening),
        PackageFormat::Nsis => nsis::open(&opening, start),
        PackageFormat::Inno => inno::open(
            &opening,
            &path,
            sidecars,
            start,
            loader.ok_or(ArchiveError::SourceChanged)?,
        ),
    }?;
    opening.check()?;
    progress.finish(OpenProgress {
        entries: contents.len(),
        ..OpenProgress::bytes(OpenPhase::Reading, stamp.length, Some(stamp.length))
    });
    let first_memory = first_memory(&opening, &contents)?;
    let Built {
        entries,
        places,
        skips,
        apple_double,
        warnings: built_warnings,
    } = model::build(
        &contents,
        format.later_replaces(),
        policy,
        (cancel, progress),
    )?;
    let mut revision = Sha256::new();
    revision.update(format.id());
    revision.update(stamp.length.to_le_bytes());
    if let Some(modified) = stamp
        .modified
        .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
    {
        revision.update(modified.as_nanos().to_le_bytes());
    }
    revision.update(&opening.head);
    if let Some(index) = &contents.index_digest {
        revision.update(index);
    }
    if let Some(files) = &contents.external {
        files.check()?;
        files.include_in(&mut revision);
    }
    for entry in &entries {
        revision.update(entry.local_header_offset.to_le_bytes());
        revision.update(entry.size.to_le_bytes());
        revision.update(entry.raw_name_hex.as_bytes());
    }
    let revision: String = revision
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let mut warnings = contents.warnings.clone();
    warnings.extend(built_warnings);
    let uncompressed_size = entries
        .iter()
        .map(|entry| entry.size)
        .fold(0_u64, u64::saturating_add);
    let opened_read = meter.total() - before;
    drop(opening);
    cancel.check()?;
    stamp.reopen(&path, &identity)?;
    Ok(OpenedArchive {
        format: format.id().into(),
        metadata_revision: revision,
        contents: ArchiveContents {
            entries,
            compressed_size: stamp.length,
            uncompressed_size,
            comment_hex: String::new(),
            warnings,
        },
        disabled: Vec::new(),
        session: Arc::new(PackageSession {
            format,
            path,
            identity,
            stamp,
            contents,
            places,
            skips,
            apple_double,
            opened_read,
            first_memory,
            part_memory: Mutex::default(),
        }),
    })
}

/// What the first header of each part's outer stream says its decoder
/// takes, for what a preview may start.
fn first_memory(
    opening: &Opening<'_>,
    contents: &Contents,
) -> Result<Vec<Option<u64>>, ArchiveError> {
    contents
        .parts
        .iter()
        .enumerate()
        .map(|(index, part)| {
            opening.cancel.check()?;
            let budget = opening.budget();
            if budget
                .deadline
                .is_some_and(|deadline| Instant::now() >= deadline)
            {
                return Err(ArchiveError::LimitExceeded(budget.time_limit));
            }
            if let Some(memory) = part.block_memory() {
                return Ok(Some(memory));
            }
            if let Some(Layer::NsisBzip2) = part.layers.first() {
                return Ok(Some(input::nsis_bzip2::MEMORY));
            }
            if let Some(Layer::SetupLzma) = part.layers.first() {
                // A single LZMA dictionary, with no decoded size field.
                // Match setup_lzma's synthetic unknown size in the preflight.
                let header = input::Window::new(part.window.start, 5, part.window.end())
                    .ok_or_else(|| {
                        ArchiveError::InvalidArchive("Short installer LZMA header".into())
                    })?;
                let header = if let Some(files) = &contents.external {
                    inno::read_volume(opening, files.file(index)?, header)?
                } else {
                    opening.read(header)?
                };
                return Ok(Some(super::stream::lzma_memory(
                    u64::from(installer::u32_at(&header, 1)),
                    super::stream::lzma_lc_lp(header[0]),
                )));
            }
            let Some(Layer::Stream(format)) = part.layers.first() else {
                return Ok(None);
            };
            // These codecs declare no decoder memory in read_facts. Probing
            // every chunk would spend input bytes without changing the estimate.
            if matches!(
                format,
                super::stream::StreamFormat::Zlib
                    | super::stream::StreamFormat::Bzip2
                    | super::stream::StreamFormat::DeflateRaw
            ) {
                return Ok(None);
            }
            let mut reader = match &contents.external {
                Some(files) => WindowReader::sidecar(files.file(index)?, part.window),
                None => WindowReader::new(&opening.file, part.window, Some(&opening.meter)),
            };
            let facts = read_facts(
                *format,
                &mut reader,
                &DecodeBudget {
                    max_output: 0,
                    output_limit: "stream header output bytes",
                    max_input: budget.max_read,
                    input_limit: "stream header input bytes",
                    deadline: budget.deadline,
                    time_limit: "stream header time",
                    cancel: opening.cancel,
                    memory: opening.limits.decoder_memory,
                    recorded_size: None,
                },
                &mut |_| {},
            );
            match facts {
                Ok(facts) => Ok(facts.decoder_memory),
                // A part that does not decode has said so already.
                Err(
                    error @ (super::stream::StreamFailure::Cancelled
                    | super::stream::StreamFailure::SourceChanged
                    | super::stream::StreamFailure::Limit { .. }),
                ) => Err(error.into()),
                Err(_) => Ok(None),
            }
        })
        .collect()
}
