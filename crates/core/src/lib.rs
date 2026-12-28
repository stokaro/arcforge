//! Shared application commands and truthful capabilities, independent of the UI.

// ArcForge Unpacker leaves out readers and writers that were the only
// users of some shared helpers (#643).
#![cfg_attr(arcforge_variant = "unpacker-free", expect(dead_code))]

pub mod access;
pub mod activity;
pub mod archive;
mod build_variant;
mod durable;
pub mod formatted;
pub mod jobs;
pub mod level;
pub mod quicklook;
pub mod settings;

use std::fmt;

use archive::{ArchiveCapability, FormatCapabilities, ProviderDescriptor, builtin_registry};
pub use build_variant::{BuildVariant, Edition, EditionFeature};
pub use level::Level;
use serde::Serialize;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const PROJECT_URL: &str = "https://github.com/stokaro/arcforge";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Availability {
    Implemented,
    Planned,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct CommandDescriptor {
    pub name: &'static str,
    pub description: &'static str,
    pub availability: Availability,
}

pub const COMMANDS: &[CommandDescriptor] = &[
    CommandDescriptor {
        name: "version",
        description: "Show application version and development stage",
        availability: Availability::Implemented,
    },
    CommandDescriptor {
        name: "commands",
        description: "List commands and their implementation status",
        availability: Availability::Implemented,
    },
    CommandDescriptor {
        name: "doctor",
        description: "Report compiled application capabilities (no system probes)",
        availability: Availability::Implemented,
    },
    CommandDescriptor {
        name: "formats",
        description: "Report every tracked format's operation support and provider availability",
        availability: Availability::Implemented,
    },
    CommandDescriptor {
        name: "list",
        description: "List an archive's entries",
        availability: Availability::Implemented,
    },
    CommandDescriptor {
        name: "inventory",
        description: "Write a versioned archive inventory for external adapters",
        availability: Availability::Implemented,
    },
    CommandDescriptor {
        name: "info",
        description: "Inspect archive metadata and filename diagnostics",
        availability: Availability::Implemented,
    },
    CommandDescriptor {
        name: "export-listing",
        description: "Export a bounded CSV or escaped-text archive listing to a new file",
        availability: Availability::Implemented,
    },
    CommandDescriptor {
        name: "preview",
        description: "Preview a complete small entry",
        availability: Availability::Implemented,
    },
    CommandDescriptor {
        name: "filename-preview",
        description: "Preview scoped filename decisions and portable path collisions",
        availability: Availability::Implemented,
    },
    CommandDescriptor {
        name: "filename-profile",
        description: "Write explicit filename decisions bound to verified archive metadata",
        availability: Availability::Implemented,
    },
    CommandDescriptor {
        name: "convert-filenames",
        description: "Save a verified copy with explicitly converted UTF-8 names",
        availability: Availability::Implemented,
    },
    CommandDescriptor {
        name: "create",
        description: "Create a verified archive or compressed file from disk inputs",
        availability: Availability::Implemented,
    },
    CommandDescriptor {
        name: "extract",
        description: "Extract all or selected entries into a new or an existing directory",
        availability: Availability::Implemented,
    },
    CommandDescriptor {
        name: "export-entry",
        description: "Export one verified file by inventory revision and entry ID",
        availability: Availability::Implemented,
    },
    CommandDescriptor {
        name: "export-message",
        description: "Write messages of an Outlook file as EML files",
        availability: Availability::Implemented,
    },
    CommandDescriptor {
        name: "portable-cleanup",
        description: "Review and remove verified macOS metadata artifacts by saving a verified copy",
        availability: Availability::Implemented,
    },
    CommandDescriptor {
        name: "delete",
        description: "Delete selected entries by saving a verified copy",
        availability: Availability::Implemented,
    },
    CommandDescriptor {
        name: "rename",
        description: "Rename a file or folder by saving a verified copy",
        availability: Availability::Implemented,
    },
    CommandDescriptor {
        name: "move",
        description: "Move files and folders into another folder by saving a verified copy",
        availability: Availability::Implemented,
    },
    CommandDescriptor {
        name: "copy",
        description: "Copy files and folders inside the archive by saving a verified copy",
        availability: Availability::Implemented,
    },
    CommandDescriptor {
        name: "new-folder",
        description: "Add an empty folder by saving a verified copy",
        availability: Availability::Implemented,
    },
    CommandDescriptor {
        name: "comment",
        description: "Set or remove the archive comment by saving a verified copy",
        availability: Availability::Implemented,
    },
    CommandDescriptor {
        name: "password",
        description: "Set, change or remove the password by saving a verified copy encrypted with AES-256",
        availability: Availability::Implemented,
    },
    CommandDescriptor {
        name: "test",
        description: "Read all or selected entries to their end and check each one",
        availability: Availability::Implemented,
    },
    CommandDescriptor {
        name: "update",
        description: "Add or replace files from disk, or synchronize a folder, by saving a verified copy",
        availability: Availability::Implemented,
    },
    CommandDescriptor {
        name: "convert",
        description: "Review or convert an archive to a verified new archive",
        availability: Availability::Implemented,
    },
    CommandDescriptor {
        name: "hash",
        description: "Compute or check the SHA-256 of entry contents",
        availability: Availability::Implemented,
    },
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArchiveOperation {
    List,
    Inventory,
    ExportEntry,
    ExportMessage,
    Info,
    ExportListing,
    Preview,
    FilenamePreview,
    FilenameProfile,
    ConvertFilenames,
    Create,
    Extract,
    PortableCleanup,
    Delete,
    Rename,
    Move,
    Copy,
    NewFolder,
    Comment,
    Password,
    Test,
    Update,
    Convert,
    Hash,
}

impl ArchiveOperation {
    pub const fn capability(self) -> Option<ArchiveCapability> {
        match self {
            Self::List | Self::Inventory => Some(ArchiveCapability::List),
            Self::Info | Self::ExportListing => Some(ArchiveCapability::Info),
            Self::Preview => Some(ArchiveCapability::Preview),
            Self::FilenamePreview | Self::FilenameProfile => {
                Some(ArchiveCapability::ReinterpretNames)
            }
            Self::ConvertFilenames => Some(ArchiveCapability::ConvertFilenames),
            Self::Extract | Self::ExportEntry | Self::ExportMessage | Self::Convert => {
                Some(ArchiveCapability::Extract)
            }
            Self::Delete | Self::PortableCleanup => Some(ArchiveCapability::Delete),
            // A move changes entry paths through the rename writer.
            Self::Rename | Self::Move => Some(ArchiveCapability::Rename),
            Self::Copy => Some(ArchiveCapability::CopyEntries),
            Self::NewFolder => Some(ArchiveCapability::NewFolder),
            Self::Comment => Some(ArchiveCapability::EditComment),
            Self::Password => Some(ArchiveCapability::ChangePassword),
            Self::Test => Some(ArchiveCapability::Test),
            Self::Hash => Some(ArchiveCapability::Hash),
            Self::Update => Some(ArchiveCapability::AddFiles),
            Self::Create => Some(ArchiveCapability::Create),
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Inventory => "inventory",
            Self::ExportEntry => "export-entry",
            Self::ExportMessage => "export-message",
            Self::Info => "info",
            Self::ExportListing => "export-listing",
            Self::Preview => "preview",
            Self::FilenamePreview => "filename-preview",
            Self::FilenameProfile => "filename-profile",
            Self::ConvertFilenames => "convert-filenames",
            Self::Create => "create",
            Self::Extract => "extract",
            Self::PortableCleanup => "portable-cleanup",
            Self::Delete => "delete",
            Self::Rename => "rename",
            Self::Move => "move",
            Self::Copy => "copy",
            Self::NewFolder => "new-folder",
            Self::Comment => "comment",
            Self::Password => "password",
            Self::Test => "test",
            Self::Update => "update",
            Self::Convert => "convert",
            Self::Hash => "hash",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Command {
    Version,
    Commands,
    Doctor,
    Formats,
    Archive(ArchiveOperation),
}

impl Command {
    pub fn parse(name: &str) -> Result<Self, CommandError> {
        match name {
            "version" => Ok(Self::Version),
            "commands" => Ok(Self::Commands),
            "doctor" => Ok(Self::Doctor),
            "formats" => Ok(Self::Formats),
            "list" => Ok(Self::Archive(ArchiveOperation::List)),
            "inventory" => Ok(Self::Archive(ArchiveOperation::Inventory)),
            "export-entry" => Ok(Self::Archive(ArchiveOperation::ExportEntry)),
            "export-message" => Ok(Self::Archive(ArchiveOperation::ExportMessage)),
            "info" => Ok(Self::Archive(ArchiveOperation::Info)),
            "export-listing" => Ok(Self::Archive(ArchiveOperation::ExportListing)),
            "preview" => Ok(Self::Archive(ArchiveOperation::Preview)),
            "filename-preview" => Ok(Self::Archive(ArchiveOperation::FilenamePreview)),
            "filename-profile" => Ok(Self::Archive(ArchiveOperation::FilenameProfile)),
            "convert-filenames" => Ok(Self::Archive(ArchiveOperation::ConvertFilenames)),
            "create" => Ok(Self::Archive(ArchiveOperation::Create)),
            "extract" => Ok(Self::Archive(ArchiveOperation::Extract)),
            "portable-cleanup" => Ok(Self::Archive(ArchiveOperation::PortableCleanup)),
            "delete" => Ok(Self::Archive(ArchiveOperation::Delete)),
            "rename" => Ok(Self::Archive(ArchiveOperation::Rename)),
            "move" => Ok(Self::Archive(ArchiveOperation::Move)),
            "copy" => Ok(Self::Archive(ArchiveOperation::Copy)),
            "new-folder" => Ok(Self::Archive(ArchiveOperation::NewFolder)),
            "comment" => Ok(Self::Archive(ArchiveOperation::Comment)),
            "password" => Ok(Self::Archive(ArchiveOperation::Password)),
            "test" => Ok(Self::Archive(ArchiveOperation::Test)),
            "update" => Ok(Self::Archive(ArchiveOperation::Update)),
            "convert" => Ok(Self::Archive(ArchiveOperation::Convert)),
            "hash" => Ok(Self::Archive(ArchiveOperation::Hash)),
            other => Err(CommandError::UnknownCommand(other.to_owned())),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct ApplicationInfo {
    pub name: &'static str,
    pub version: &'static str,
    pub stage: &'static str,
    pub license: &'static str,
}

pub const fn application_info() -> ApplicationInfo {
    ApplicationInfo {
        name: BuildVariant::CURRENT.application_name(),
        version: VERSION,
        stage: "zip-staged-editing",
        license: "MIT",
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ProviderCapabilities {
    pub name: String,
    pub version: String,
    pub formats: Vec<String>,
    /// Compatibility summary across all variants. Consult `variants` when
    /// checking support for an individual format.
    pub operations: Vec<&'static str>,
    pub preview_compression: Vec<String>,
    pub extraction_compression: Vec<String>,
    pub encrypted_content: bool,
    /// Some variant opens archives whose headers are encrypted.
    pub encrypted_headers: bool,
    pub multi_disk: bool,
    /// Whether the source archive can be created or modified.
    pub write: bool,
    pub variants: Vec<FormatCapabilities>,
}

impl From<&ProviderDescriptor> for ProviderCapabilities {
    fn from(provider: &ProviderDescriptor) -> Self {
        let variants = &provider.variants;
        let mut seen_operations = std::collections::BTreeSet::new();
        let operations = COMMANDS
            .iter()
            .filter_map(|command| match Command::parse(command.name) {
                Ok(Command::Archive(operation)) => operation.capability(),
                _ => None,
            })
            .filter(|&capability| variants.iter().any(|variant| variant.supports(capability)))
            .map(ArchiveCapability::name)
            .filter(|name| seen_operations.insert(*name))
            .collect();
        Self {
            name: provider.id.clone(),
            version: provider.version.clone(),
            formats: variants.iter().map(|variant| variant.id.clone()).collect(),
            operations,
            preview_compression: unique(variants.iter().flat_map(|v| &v.preview_compression)),
            extraction_compression: unique(variants.iter().flat_map(|v| &v.extraction_compression)),
            encrypted_content: variants.iter().any(|v| v.encrypted_content),
            encrypted_headers: variants.iter().any(|v| v.encrypted_headers),
            multi_disk: variants.iter().any(|v| v.multi_disk),
            write: variants.iter().any(|v| v.write),
            variants: variants.clone(),
        }
    }
}

fn unique<'a>(items: impl Iterator<Item = &'a String>) -> Vec<String> {
    let mut seen = std::collections::BTreeSet::new();
    items.filter(|&item| seen.insert(item)).cloned().collect()
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct DiagnosticReport {
    pub application: ApplicationInfo,
    pub ready_for_archive_operations: bool,
    pub archive_provider_count: usize,
    pub supported_archive_formats: Vec<String>,
    pub providers: Vec<ProviderCapabilities>,
    /// The support records in brief; `formats --json` has them in full.
    pub format_support: FormatSupportSummary,
    /// The codec libraries' self-checks; one that failed makes the build
    /// not ready (`archive::backends`).
    pub backends: Vec<archive::backends::BackendStatus>,
    pub os: &'static str,
    pub architecture: &'static str,
    pub scope: &'static str,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct FormatSupportSummary {
    pub schema: &'static str,
    pub version: u32,
    /// Format records, one per variant or epic #6 matrix row; aliases are
    /// not counted.
    pub records: usize,
    /// Records with at least one operation offered in this build.
    pub offered: Vec<&'static str>,
    /// Records with no shipped operation, each owned by linked issues.
    pub pending: usize,
    /// Offered operations whose provider is not available on this machine.
    pub unavailable_here: usize,
    pub providers: Vec<ProviderAvailabilitySummary>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ProviderAvailabilitySummary {
    pub id: &'static str,
    pub route: archive::support::ProviderRoute,
    pub distribution: archive::support::Distribution,
    pub availability: archive::support::ProviderAvailability,
}

fn format_support_summary(backends: &[archive::backends::BackendStatus]) -> FormatSupportSummary {
    let report = archive::support::support_report_with(backends);
    FormatSupportSummary {
        schema: report.schema,
        version: report.version,
        records: report.formats.len(),
        offered: report
            .formats
            .iter()
            .filter(|format| format.summary.offered())
            .map(|format| format.record.id)
            .collect(),
        pending: report
            .formats
            .iter()
            .filter(|format| format.record.operations.is_empty())
            .count(),
        unavailable_here: report
            .formats
            .iter()
            .map(|format| format.unavailable_here.len())
            .sum(),
        providers: report
            .providers
            .iter()
            .map(|provider| ProviderAvailabilitySummary {
                id: provider.record.id,
                route: provider.record.route,
                distribution: provider.record.distribution,
                availability: provider.availability.clone(),
            })
            .collect(),
    }
}

pub fn diagnostics() -> DiagnosticReport {
    diagnostics_with(archive::backends::backend_status())
}

/// [`diagnostics`] with the given backend statuses.
pub fn diagnostics_with(backends: &[archive::backends::BackendStatus]) -> DiagnosticReport {
    let providers: Vec<_> = builtin_registry()
        .descriptors()
        .map(ProviderCapabilities::from)
        .collect();
    DiagnosticReport {
        application: application_info(),
        ready_for_archive_operations: !providers.is_empty()
            && backends
                .iter()
                .all(|backend| backend.state == archive::backends::BackendState::Ok),
        archive_provider_count: providers.len(),
        supported_archive_formats: unique(providers.iter().flat_map(|provider| &provider.formats)),
        providers,
        format_support: format_support_summary(backends),
        backends: backends.to_vec(),
        os: std::env::consts::OS,
        architecture: std::env::consts::ARCH,
        scope: "Compiled archive capabilities, including 7z listing, bounded previews and streamed extraction. See format records for supported codecs, encryption and write operations. Extraction requires resolved safe paths and explicit conflict choices.",
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", content = "data", rename_all = "snake_case")]
pub enum CommandResult {
    Version(ApplicationInfo),
    Commands(&'static [CommandDescriptor]),
    Doctor(Box<DiagnosticReport>),
    Formats(Box<archive::support::SupportReport>),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CommandError {
    UnknownCommand(String),
    ArgumentsRequired(&'static str),
    NotImplemented(&'static str),
}

impl fmt::Display for CommandError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownCommand(name) => write!(formatter, "unknown command '{name}'"),
            Self::ArgumentsRequired(name) => {
                write!(formatter, "'{name}' requires archive arguments")
            }
            Self::NotImplemented(name) => write!(
                formatter,
                "'{name}' is planned but not implemented; no archive operation was performed"
            ),
        }
    }
}

impl std::error::Error for CommandError {}

/// Dispatch a command through the same contract for every frontend.
pub fn execute(command: Command) -> Result<CommandResult, CommandError> {
    match command {
        Command::Version => Ok(CommandResult::Version(application_info())),
        Command::Commands => Ok(CommandResult::Commands(COMMANDS)),
        Command::Doctor => Ok(CommandResult::Doctor(Box::new(diagnostics()))),
        Command::Formats => Ok(CommandResult::Formats(Box::new(
            archive::support::support_report(),
        ))),
        Command::Archive(operation) if operation.capability().is_some() => {
            Err(CommandError::ArgumentsRequired(operation.name()))
        }
        Command::Archive(operation) => Err(CommandError::NotImplemented(operation.name())),
    }
}

#[cfg(test)]
mod tests {
    use super::{Availability, COMMANDS, Command, CommandError, diagnostics, execute};

    #[test]
    fn discovery_matches_real_dispatch() {
        let mut names = std::collections::BTreeSet::new();
        for descriptor in COMMANDS {
            assert!(names.insert(descriptor.name), "duplicate command");
            let result = execute(Command::parse(descriptor.name).expect("known command"));
            match descriptor.availability {
                Availability::Implemented => assert!(
                    result.is_ok()
                        || result == Err(CommandError::ArgumentsRequired(descriptor.name))
                ),
                Availability::Planned => {
                    assert_eq!(result, Err(CommandError::NotImplemented(descriptor.name)))
                }
            }
        }
    }

    #[test]
    fn unknown_commands_are_not_treated_as_success() {
        assert_eq!(
            Command::parse("invented-operation"),
            Err(CommandError::UnknownCommand(
                "invented-operation".to_owned()
            ))
        );
    }

    #[test]
    fn discovery_advertises_what_each_provider_does() {
        let report = diagnostics();
        assert!(report.ready_for_archive_operations);
        assert_eq!(report.archive_provider_count, 26);
        assert_eq!(
            report.supported_archive_formats,
            [
                "zip",
                "zip64",
                "gzip",
                "zlib",
                "bzip2",
                "xz",
                "lzma-alone",
                "zstd",
                "brotli",
                "lzip",
                "lz4",
                "lzop",
                "compress",
                "szdd",
                "deflate-raw",
                "lzma2-raw",
                "rar",
                "7z",
                "tar-ustar",
                "tar-pax",
                "tar-gnu",
                "ar",
                "cpio",
                "aar",
                "xar",
                "deb",
                "rpm",
                "pkg",
                "nsis",
                "inno",
                "cab",
                "wim",
                "ole-cfb",
                "msi",
                "pe",
                "object-files",
                "ihex",
                "uefi",
                "quake-pak",
                "pdf",
                "eml",
                "mht",
                "mbox",
                "tnef",
                "tbb",
                "binhex",
                "macbinary",
                "applesingle",
                "appledouble",
                "stuffit",
                "mbr",
                "gpt",
                "apm",
                "raw-disk",
                "fat",
                "exfat",
                "ntfs",
                "ext2",
                "ext3",
                "ext4",
                "xfs",
                "btrfs",
                "btrfs-subvolumes",
                "hfs",
                "hfsplus",
                "hfsx",
                "apfs",
                "apfs-snapshots",
                "lvm",
                "dmg",
                "cramfs",
                "squashfs",
                "iso9660",
                "udf",
                "el-torito",
                "disc-sessions",
                "cue",
                "nrg",
                "mds",
                "isz",
                "cd-sectors",
                "vdi",
                "vhd",
                "vhdx",
                "vmdk",
                "qcow",
                "qcow2",
                "lha",
                "arj",
                "chm",
                "installshield-cab",
                "installshield-z",
                "installshield-setup",
                "install4j",
                "wise",
                "createinstall",
                "vpk",
                "bsp",
                "freespace-vp",
                "homeworld-big",
                "relic-sga",
                "zanzarah",
                "egosoft-cat",
                "egosoft-pck",
                "godot-pck",
                "renpy",
                "rpg-maker",
                "mpq",
                "unity",
                "asar",
                "pst",
                "pst-ansi",
                "ost",
                "ost-2013",
                "arc",
                "ace"
            ]
        );
        assert_eq!(
            report.providers[0].operations,
            [
                "list",
                "info",
                "preview",
                "reinterpret_names",
                "convert_filenames",
                "create",
                "extract",
                "delete",
                "rename",
                "copy_entries",
                "new_folder",
                "edit_comment",
                "change_password",
                "test",
                "add_files",
                "hash"
            ]
        );
        assert_eq!(
            report.providers[0].extraction_compression,
            [
                "stored",
                "deflate",
                "deflate64",
                "bzip2",
                "lzma",
                "zstd",
                "xz",
                "ppmd"
            ]
        );
        assert!(report.providers[0].write);
        assert!(report.providers[0].encrypted_content);
        let streams = &report.providers[1];
        assert_eq!(streams.name, "stream-rs");
        assert_eq!(
            streams.operations,
            [
                "list", "info", "preview", "create", "extract", "test", "hash"
            ]
        );
        assert!(streams.write);
        assert!(!streams.encrypted_content);
    }

    #[test]
    fn doctor_formats_and_the_registry_use_the_same_records() {
        let report = diagnostics();
        let support = report.format_support;
        assert_eq!(support.schema, "arcforge.format-support");
        assert_eq!(support.records, crate::archive::support::RECORDS.len());
        assert_eq!(
            support.offered,
            [
                "zip",
                "zip64",
                "zip-recovered",
                "7z",
                "tar-ustar",
                "tar-pax",
                "tar-gnu",
                "gzip",
                "zlib",
                "bzip2",
                "xz",
                "lzma-alone",
                "zstd",
                "brotli",
                "lzip",
                "lz4",
                "lzop",
                "compress",
                "szdd",
                "deflate-raw",
                "lzma2-raw",
                "rar",
                "ar",
                "cpio",
                "aar",
                "xar",
                "deb",
                "rpm",
                "pkg",
                "cab",
                "wim",
                "lha",
                "arj",
                "chm",
                "pe",
                "object-files",
                "msi",
                "nsis",
                "inno",
                "installshield-cab",
                "installshield-z",
                "installshield-setup",
                "wise",
                "createinstall",
                "install4j",
                "iso9660",
                "udf",
                "cue",
                "nrg",
                "mds",
                "isz",
                "cd-sectors",
                "mbr",
                "gpt",
                "apm",
                "el-torito",
                "disc-sessions",
                "raw-disk",
                "vdi",
                "vhd",
                "vhdx",
                "vmdk",
                "qcow",
                "qcow2",
                "dmg",
                "fat",
                "ntfs",
                "ext2",
                "ext3",
                "ext4",
                "xfs",
                "btrfs",
                "btrfs-subvolumes",
                "hfs",
                "hfsplus",
                "hfsx",
                "apfs",
                "apfs-snapshots",
                "lvm",
                "cramfs",
                "squashfs",
                "exfat",
                "ihex",
                "uefi",
                "ole-cfb",
                "eml",
                "mht",
                "mbox",
                "pst",
                "pst-ansi",
                "ost",
                "ost-2013",
                "tbb",
                "tnef",
                "pdf",
                "egosoft-cat",
                "egosoft-pck",
                "freespace-vp",
                "homeworld-big",
                "relic-sga",
                "vpk",
                "quake-pak",
                "bsp",
                "mpq",
                "renpy",
                "rpg-maker",
                "godot-pck",
                "unity",
                "zanzarah",
                "asar",
                "binhex",
                "macbinary",
                "applesingle",
                "appledouble",
                "stuffit",
                "ace",
                "arc",
            ]
        );
        assert_eq!(support.unavailable_here, 0);
        // Every format the registry opens is offered in the records.
        for format in &report.supported_archive_formats {
            assert!(support.offered.contains(&format.as_str()), "{format}");
        }
        let Ok(super::CommandResult::Formats(formats)) = execute(Command::Formats) else {
            panic!("formats is implemented");
        };
        assert_eq!(formats.formats.len(), support.records);
    }
}
