//! The format support inventory: every format family ArcForge tracks, each
//! operation's status, the provider that implements it and the evidence for
//! it. The command catalog, `doctor`, the desktop and the generated
//! [format support page](../../../../docs/formats.md) read these records, so
//! they cannot disagree.
//!
//! A record states what is shipped, not what a backend could do. A status
//! other than planned, unsupported or unavailable needs a registered
//! provider; a verified status also needs evidence: fixtures, tests or
//! conformance cases, and the CI record in `support/evidence.json` of the
//! revision and targets they passed on. A partial or experimental status
//! may carry evidence for what it does cover. [`validate`] rejects a record
//! that breaks these rules or contradicts a compiled provider descriptor;
//! the tests also reject evidence whose inputs changed after CI recorded it
//! (docs/conformance.md).

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fmt::Write as _;
use std::path::Path;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use super::{ArchiveCapability, FormatCapabilities, ProviderDescriptor};
use crate::level::Level;
use crate::{BuildVariant, EditionFeature};

#[cfg(test)]
pub(crate) mod inputs;
#[cfg_attr(
    arcforge_variant = "unpacker-free",
    path = "support/unpacker_records.rs"
)]
mod records;

use records::SHARED_EXTENSIONS;

/// Packages of apps and books of pictures that are ZIP files. Their own
/// programs open them, so ArcForge does not register them with the system.
const ZIP_PACKAGES: &[&str] = &["aab", "aar", "jar", "war", "ear", "ipa", "cbz"];

/// See [`PackageRecord`].
pub const PACKAGES: &[PackageRecord] = &[PackageRecord {
    id: "android-packages",
    label: "Android package",
    format: "zip",
    extensions: &["apk", "xapk", "apks", "apkm"],
}];

/// The formats whose files are archives and nothing else. A double-click on a
/// file with an extension of such a format opens it in the window without a
/// question (#1057). The names of [`PACKAGES`] are no extensions of a format,
/// and disk images, packages and mail belong to other programs.
const PLAIN_FORMATS: &[&str] = &[
    "zip",
    "7z",
    "rar",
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
    "compress",
    "lha",
    "arj",
    "stuffit",
    "binhex",
    "cab",
    "wim",
    "ar",
    "cpio",
    "aar",
    "xar",
];

/// The letter that starts the extension of a volume, before two digits, in
/// the formats that show the files of one volume of a set.
const VOLUME_LETTERS: &[(&str, char)] = &[("arj", 'a'), ("ace", 'c')];

/// Extensions of a format that the system is not told of.
struct SharedExtensions {
    format: &'static str,
    extensions: &'static [&'static str],
    /// Whether another program opens such files. If not, they are archives
    /// and nothing else.
    owned: bool,
}

/// Names that another program opens as well.
const fn owned(format: &'static str, extensions: &'static [&'static str]) -> SharedExtensions {
    SharedExtensions {
        format,
        extensions,
        owned: true,
    }
}

pub use records::{MATRIX_ROWS, MATRIX_SOURCE, PREVIEW_HOSTS, PROVIDERS, RECORDS};

/// Schema identifier of the serialized inventory.
pub const SUPPORT_SCHEMA: &str = "arcforge.format-support";
/// Raised on any incompatible change to the serialized inventory.
pub const SUPPORT_SCHEMA_VERSION: u32 = 1;

/// How far an operation, feature or codec is supported. The meanings are
/// part of the schema; see [`SupportStatus::meaning`].
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SupportStatus {
    Verified,
    Partial,
    Experimental,
    Planned,
    Unsupported,
    Unavailable,
}

impl SupportStatus {
    pub const ALL: [Self; 6] = [
        Self::Verified,
        Self::Partial,
        Self::Experimental,
        Self::Planned,
        Self::Unsupported,
        Self::Unavailable,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Verified => "verified",
            Self::Partial => "partial",
            Self::Experimental => "experimental",
            Self::Planned => "planned",
            Self::Unsupported => "unsupported",
            Self::Unavailable => "unavailable",
        }
    }

    pub const fn meaning(self) -> &'static str {
        match self {
            Self::Verified => {
                "Shipped. Independent fixtures and named tests pass on every listed target at the recorded source revision."
            }
            Self::Partial => {
                "Shipped for the subset the note names. Inputs outside it are refused with a typed error, never guessed."
            }
            Self::Experimental => {
                "Shipped behind a provider that lacks complete conformance evidence. Results are checked, but coverage is incomplete."
            }
            Self::Planned => "Not shipped. A linked issue owns the work.",
            Self::Unsupported => {
                "Not offered, by decision or because the format has no such operation. The note says which, and a linked issue owns any future work."
            }
            Self::Unavailable => {
                "Supported by a provider that does not work here: this build does not include it, or its codec failed its self-check. Only computed at run time."
            }
        }
    }

    /// The operation runs in this build.
    pub const fn offered(self) -> bool {
        matches!(self, Self::Verified | Self::Partial | Self::Experimental)
    }
}

/// The operations a format record tracks. They are finer than
/// [`ArchiveCapability`]: a capability maps to exactly one of them.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SupportOperation {
    /// Recognize the format from the source's first bytes.
    Detect,
    /// List entries.
    List,
    /// Archive and entry metadata, including filename reinterpretation.
    Metadata,
    /// Read an entry's payload for preview or hashing.
    ReadStream,
    /// Write an entry's stored payload to disk as it is.
    RawExtract,
    /// Export a decoded or converted representation instead of the stored bytes.
    TransformedExport,
    /// Verify every payload against its recorded checks.
    Test,
    /// Create a new archive from disk inputs.
    Create,
    /// Save an edited archive as a verified new file or replacement.
    Rewrite,
    /// Write a repaired archive from damaged input.
    Repair,
}

impl SupportOperation {
    pub const ALL: [Self; 10] = [
        Self::Detect,
        Self::List,
        Self::Metadata,
        Self::ReadStream,
        Self::RawExtract,
        Self::TransformedExport,
        Self::Test,
        Self::Create,
        Self::Rewrite,
        Self::Repair,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Detect => "detect",
            Self::List => "list",
            Self::Metadata => "metadata",
            Self::ReadStream => "read_stream",
            Self::RawExtract => "raw_extract",
            Self::TransformedExport => "transformed_export",
            Self::Test => "test",
            Self::Create => "create",
            Self::Rewrite => "rewrite",
            Self::Repair => "repair",
        }
    }

    /// The support operation an archive capability belongs to. Every
    /// capability has one, so a provider descriptor can be checked against
    /// its record.
    pub const fn of(capability: ArchiveCapability) -> Self {
        match capability {
            ArchiveCapability::List => Self::List,
            ArchiveCapability::Info | ArchiveCapability::ReinterpretNames => Self::Metadata,
            ArchiveCapability::Preview | ArchiveCapability::Hash => Self::ReadStream,
            ArchiveCapability::Extract => Self::RawExtract,
            ArchiveCapability::TransformedExport => Self::TransformedExport,
            ArchiveCapability::Test => Self::Test,
            ArchiveCapability::Repair => Self::Repair,
            ArchiveCapability::Create => Self::Create,
            ArchiveCapability::Delete
            | ArchiveCapability::Rename
            | ArchiveCapability::EditComment
            | ArchiveCapability::NewFolder
            | ArchiveCapability::AddFiles
            | ArchiveCapability::CopyEntries
            | ArchiveCapability::ChangePassword
            | ArchiveCapability::ConvertFilenames
            | ArchiveCapability::SaveCopy
            | ArchiveCapability::ReplaceArchive => Self::Rewrite,
        }
    }
}

/// Format features whose support is tracked apart from the operations.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SupportFeature {
    ContentEncryption,
    HeaderEncryption,
    SolidStreams,
    Volumes,
    Comments,
    MetadataPreservation,
}

impl SupportFeature {
    pub const ALL: [Self; 6] = [
        Self::ContentEncryption,
        Self::HeaderEncryption,
        Self::SolidStreams,
        Self::Volumes,
        Self::Comments,
        Self::MetadataPreservation,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::ContentEncryption => "content_encryption",
            Self::HeaderEncryption => "header_encryption",
            Self::SolidStreams => "solid_streams",
            Self::Volumes => "volumes",
            Self::Comments => "comments",
            Self::MetadataPreservation => "metadata_preservation",
        }
    }
}

/// How a provider's code runs.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderRoute {
    /// Rust code compiled into ArcForge.
    NativeRust,
    /// A C or C++ library behind a narrow adapter.
    Ffi,
}

impl ProviderRoute {
    pub const fn label(self) -> &'static str {
        match self {
            Self::NativeRust => "native Rust",
            Self::Ffi => "native library (FFI)",
        }
    }
}

/// How a provider reaches the user. Every provider is part of ArcForge: no
/// format depends on a program that the user installs. Reports keep the
/// field, so their schema stays the same.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Distribution {
    /// Compiled into or packaged with every build for its targets.
    Bundled,
}

/// A crate a provider uses, with the exact version and enabled features
/// from `Cargo.lock` and the manifest, not the wrapper crate's name alone.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct Dependency {
    pub name: &'static str,
    pub version: &'static str,
    pub features: &'static [&'static str],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct ProviderRecord {
    /// Matches [`ProviderDescriptor::id`] for a registered provider.
    pub id: &'static str,
    pub version: &'static str,
    pub route: ProviderRoute,
    pub distribution: Distribution,
    pub dependencies: &'static [Dependency],
    /// Rust target triples the provider is built and tested for.
    pub targets: &'static [&'static str],
    /// How a document reaches the provider.
    pub entry_point: &'static str,
}

/// What shows that a status holds: the inputs that prove it here, and,
/// in `support/evidence.json`, the CI runs that passed with them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Evidence {
    /// The set's name in `support/evidence.json`.
    pub id: &'static str,
    /// Independent inputs, relative to the repository root.
    pub fixtures: &'static [&'static str],
    /// Tests as `path::function`, relative to the repository root.
    pub tests: &'static [&'static str],
    /// Conformance cases (docs/conformance.md), by ID or by a prefix that
    /// ends in `/`.
    pub cases: &'static [&'static str],
}

impl Evidence {
    /// What CI recorded for this set.
    pub fn recorded(&self) -> Option<&'static RecordedEvidence> {
        recorded_evidence().iter().find(|set| set.id == self.id)
    }

    /// Whether the set's inputs changed after CI recorded it, as the last
    /// regeneration of `docs/formats.md` found (`support/stale-evidence.json`).
    pub fn is_stale(&self) -> bool {
        stale_evidence().iter().any(|id| id == self.id)
    }
}

/// The revision and targets come from the CI record, so a report never
/// shows a revision typed by hand.
impl Serialize for Evidence {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct as _;
        let recorded = self.recorded();
        let mut state = serializer.serialize_struct("Evidence", 8)?;
        state.serialize_field("id", self.id)?;
        state.serialize_field("fixtures", self.fixtures)?;
        state.serialize_field("tests", self.tests)?;
        state.serialize_field("cases", self.cases)?;
        state.serialize_field(
            "targets",
            recorded.map_or(&[][..], |set| set.targets.as_slice()),
        )?;
        state.serialize_field(
            "translated",
            &recorded
                .map(|set| &set.translated)
                .unwrap_or(&BTreeMap::new()),
        )?;
        state.serialize_field("revision", &recorded.map(|set| set.revision.as_str()))?;
        state.serialize_field("stale", &self.is_stale())?;
        state.end()
    }
}

/// Schema identifier of `support/evidence.json`.
pub const EVIDENCE_SCHEMA: &str = "arcforge.support-evidence";
pub const EVIDENCE_SCHEMA_VERSION: u32 = 1;

/// One evidence set as CI recorded it: written by
/// `scripts/update_support_evidence.py` from the conformance reports of
/// passing runs, never by hand.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RecordedEvidence {
    pub id: String,
    /// The source commit every report came from.
    pub revision: String,
    /// The digest of the set's inputs, as the reports computed it at
    /// `revision`.
    pub inputs_sha256: String,
    /// The release targets whose reports passed.
    pub targets: Vec<String>,
    /// The targets among them whose build ran translated and not on its own
    /// hardware, with the translator: `rosetta-2` for x86_64 macOS, which
    /// CI runs on Apple silicon.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub translated: BTreeMap<String, String>,
    /// Where the reports came from, such as CI run addresses.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<String>,
}

impl RecordedEvidence {
    /// The targets as the page names them: one that ran translated says so.
    fn target_names(&self) -> Vec<String> {
        self.targets
            .iter()
            .map(
                |target| match self.translated.get(target).map(String::as_str) {
                    Some("rosetta-2") => format!("{target} (under Rosetta 2)"),
                    Some(other) => format!("{target} (under {other})"),
                    None => target.clone(),
                },
            )
            .collect()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RecordedEvidenceFile {
    pub schema: String,
    pub version: u32,
    pub sets: Vec<RecordedEvidence>,
}

pub(crate) const RECORDED_EVIDENCE: &str = include_str!("support/evidence.json");

/// The sets whose inputs changed after their CI record, written with
/// `docs/formats.md` by `ARCFORGE_UPDATE_FORMAT_DOCS=1 cargo test -p
/// arcforge-core format_support_page`, which fails while it is out of date.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StaleEvidenceFile {
    pub note: String,
    pub stale: Vec<String>,
}

pub(crate) const STALE_EVIDENCE: &str = include_str!("support/stale-evidence.json");

pub(crate) fn stale_evidence() -> &'static [String] {
    static STALE: OnceLock<Vec<String>> = OnceLock::new();
    STALE.get_or_init(|| {
        serde_json::from_str::<StaleEvidenceFile>(STALE_EVIDENCE)
            .map(|file| file.stale)
            .unwrap_or_default()
    })
}

/// The CI records, or none when the file does not parse, which leaves
/// every verified claim without a record and so fails [`validate`].
pub fn recorded_evidence() -> &'static [RecordedEvidence] {
    static SETS: OnceLock<Vec<RecordedEvidence>> = OnceLock::new();
    SETS.get_or_init(|| {
        serde_json::from_str::<RecordedEvidenceFile>(RECORDED_EVIDENCE)
            .ok()
            .filter(|file| {
                file.schema == EVIDENCE_SCHEMA && file.version == EVIDENCE_SCHEMA_VERSION
            })
            .map(|file| file.sets)
            .unwrap_or_default()
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct OperationRecord {
    pub operation: SupportOperation,
    pub status: SupportStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evidence: Option<&'static Evidence>,
    /// Issues that own the remaining work.
    #[serde(skip_serializing_if = "<[u32]>::is_empty")]
    pub pending: &'static [u32],
    #[serde(skip_serializing_if = "str::is_empty")]
    pub note: &'static str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct FeatureRecord {
    pub feature: SupportFeature,
    pub status: SupportStatus,
    /// Required for a verified feature.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evidence: Option<&'static Evidence>,
    #[serde(skip_serializing_if = "<[u32]>::is_empty")]
    pub pending: &'static [u32],
    #[serde(skip_serializing_if = "str::is_empty")]
    pub note: &'static str,
}

/// A codec inside a format, by direction.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct CodecRecord {
    /// Stable codec identity, the same string as the provider's codec list.
    pub id: &'static str,
    pub decode: SupportStatus,
    pub encode: SupportStatus,
    /// Required when either direction is verified.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evidence: Option<&'static Evidence>,
    #[serde(skip_serializing_if = "<[u32]>::is_empty")]
    pub pending: &'static [u32],
    #[serde(skip_serializing_if = "str::is_empty")]
    pub note: &'static str,
}

/// One format or variant. A record covers a row of the format matrix in
/// epic #6, or one distinct variant of it; several records can share a row,
/// and a record can answer further rows that are not formats of their own.
/// Aliases and extensions name the same record and are never counted as
/// formats of their own.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct FormatRecord {
    /// Stable identity; for a registered variant, its [`FormatCapabilities::id`].
    pub id: &'static str,
    pub label: &'static str,
    /// The lowest level of the app for the Mac that opens it (#1161). A disk in a DMG or
    /// an ISO needs less than one by itself: see [`crate::level::needed`]. `afc`, which
    /// prints these records, has no levels.
    #[serde(skip)]
    pub level: Level,
    /// The epic #6 matrix row this record belongs to, verbatim.
    pub matrix_row: &'static str,
    /// Further rows this record answers, such as the one of the packages
    /// that are ZIP files.
    #[serde(skip_serializing_if = "<[&str]>::is_empty")]
    pub further_matrix_rows: &'static [&'static str],
    /// Other names of this format or of formats it covers.
    #[serde(skip_serializing_if = "<[&str]>::is_empty")]
    pub aliases: &'static [&'static str],
    #[serde(skip_serializing_if = "<[&str]>::is_empty")]
    pub extensions: &'static [&'static str],
    /// The registered provider whose descriptor declares this variant.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<&'static str>,
    /// One record per operation. Empty only for a pending record.
    #[serde(skip_serializing_if = "<[OperationRecord]>::is_empty")]
    pub operations: &'static [OperationRecord],
    #[serde(skip_serializing_if = "<[FeatureRecord]>::is_empty")]
    pub features: &'static [FeatureRecord],
    #[serde(skip_serializing_if = "<[CodecRecord]>::is_empty")]
    pub codecs: &'static [CodecRecord],
    /// For a pending record: the issues that own every operation.
    #[serde(skip_serializing_if = "<[u32]>::is_empty")]
    pub pending: &'static [u32],
    /// What this record does not imply.
    #[serde(skip_serializing_if = "str::is_empty")]
    pub boundary: &'static str,
}

impl FormatRecord {
    /// A partition table or file system can be part of a DMG or ISO. Virtual
    /// machine disks use the same provider but are archives of their own.
    pub(crate) fn is_image_component(&self) -> bool {
        #[cfg(not(arcforge_variant = "unpacker-free"))]
        return self.provider == Some(super::views::disk::PROVIDER)
            && self.matrix_row != MATRIX_ROWS[25];
        #[cfg(arcforge_variant = "unpacker-free")]
        false
    }

    /// Every epic #6 matrix row this record answers.
    pub fn matrix_rows(&self) -> impl Iterator<Item = &'static str> {
        std::iter::once(self.matrix_row).chain(self.further_matrix_rows.iter().copied())
    }

    /// The record's status for `operation`. A pending record is planned for
    /// every operation.
    pub fn status(&self, operation: SupportOperation) -> SupportStatus {
        self.operation(operation)
            .map_or(SupportStatus::Planned, |record| record.status)
    }

    pub fn operation(&self, operation: SupportOperation) -> Option<&'static OperationRecord> {
        self.operations
            .iter()
            .find(|record| record.operation == operation)
    }

    pub fn feature(&self, feature: SupportFeature) -> Option<&'static FeatureRecord> {
        self.features
            .iter()
            .find(|record| record.feature == feature)
    }

    /// The summary status: the best status of any operation, or planned.
    pub fn summary(&self) -> SupportStatus {
        self.operations
            .iter()
            .map(|record| record.status)
            .min()
            .unwrap_or(SupportStatus::Planned)
    }

    /// The summary on this machine: unavailable when every offered
    /// operation's provider is missing here.
    pub fn summary_with(
        &self,
        availability: impl Fn(&str) -> ProviderAvailability,
    ) -> SupportStatus {
        self.operations
            .iter()
            .map(|record| effective_status(record, &availability).0)
            .min()
            .unwrap_or(SupportStatus::Planned)
    }
}

/// What a native preview host hands the preview of an archive (#94).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PreviewHostSource {
    /// A file path, as Quick Look's file URL.
    Path,
    /// A stream the host lends, as Explorer's `IStream`: ZIP is read in
    /// place, other formats through a bounded private copy.
    Stream,
}

impl PreviewHostSource {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Path => "path",
            Self::Stream => "stream",
        }
    }
}

/// A native preview host adapter (#13): an extension of the operating
/// system's file browser that shows an archive's hierarchy in its preview
/// surface. It lists; payload previews and navigating into an archive as a
/// folder are separate capabilities.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct PreviewHostRecord {
    /// Stable identity.
    pub id: &'static str,
    pub label: &'static str,
    /// The operating system's name for the host, such as Quick Look.
    pub host: &'static str,
    /// The release targets the adapter is built for.
    pub targets: &'static [&'static str],
    pub source: PreviewHostSource,
    /// Planned until the adapter ships; verified needs native evidence on
    /// every target.
    pub status: SupportStatus,
    /// The format records whose listing the host declares to the system.
    /// Empty while planned.
    #[serde(skip_serializing_if = "<[&str]>::is_empty")]
    pub formats: &'static [&'static str],
    /// Required for a verified host.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evidence: Option<&'static Evidence>,
    #[serde(skip_serializing_if = "<[u32]>::is_empty")]
    pub pending: &'static [u32],
    /// What this record does not imply.
    pub boundary: &'static str,
}

/// Files that hold an archive of `format` under another name, and that the
/// system offers ArcForge for without making it their default. They are no
/// format of their own: what they hold decides how they open. They are not
/// among the extensions of the format. File Explorer's preview pane and Quick
/// Look show them like the format.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct PackageRecord {
    /// Stable identity.
    pub id: &'static str,
    /// What the system calls such a file.
    pub label: &'static str,
    /// The format record that opens them.
    pub format: &'static str,
    /// Without the dot.
    pub extensions: &'static [&'static str],
}

/// The record of a format identity.
pub fn format_record(id: &str) -> Option<&'static FormatRecord> {
    RECORDS.iter().find(|record| record.id == id)
}

pub fn provider_record(id: &str) -> Option<&'static ProviderRecord> {
    PROVIDERS.iter().find(|record| record.id == id)
}

/// Whether a file with this extension opens in this build: a format record
/// claims the extension, case ignored, shares it with other programs
/// ([`SHARED_EXTENSIONS`]) or has packages with it ([`PACKAGES`]), and a
/// provider present here lists it. The Files sidebar shows such files.
/// Opening still goes by content.
pub fn opens_extension(extension: &str) -> bool {
    let availability = |id: &str| {
        provider_record(id).map_or_else(
            || ProviderAvailability::Missing(format!("{id} has no provider record")),
            ProviderRecord::availability,
        )
    };
    RECORDS.iter().any(|record| {
        let shared = SHARED_EXTENSIONS
            .iter()
            .map(|shared| (shared.format, shared.extensions))
            .chain(
                PACKAGES
                    .iter()
                    .map(|package| (package.format, package.extensions)),
            )
            .filter(|(id, _)| *id == record.id)
            .flat_map(|(_, extensions)| extensions);
        record
            .extensions
            .iter()
            .chain(shared)
            .any(|known| known.eq_ignore_ascii_case(extension))
            && record
                .operation(SupportOperation::List)
                .is_some_and(|operation| effective_status(operation, availability).0.offered())
    })
}

/// Whether a file with this extension is an archive and nothing else, and
/// opens in this build: a double-click opens it in the window without a
/// question (#1057). A file with another name may belong to another program,
/// also when this build lists the name as an archive: an Android app, a
/// comic, a disk image, a package or a mail message.
pub fn plain_archive_extension(extension: &str) -> bool {
    let plain = PLAIN_FORMATS
        .iter()
        .filter_map(|id| format_record(id))
        .map(|record| record.extensions)
        .chain(
            SHARED_EXTENSIONS
                .iter()
                .filter(|shared| !shared.owned)
                .map(|shared| shared.extensions),
        )
        .flatten()
        .any(|known| known.eq_ignore_ascii_case(extension));
    (plain && opens_extension(extension)) || volume_extension(extension)
}

/// Whether a file with this extension is a later volume of an ARJ or ACE set,
/// which this build opens on its own. After `.a99` ARJ goes on with `.100`,
/// and a file with only digits can be anything.
pub fn volume_extension(extension: &str) -> bool {
    let mut letters = extension.chars();
    let (Some(first), digits) = (letters.next(), letters.as_str()) else {
        return false;
    };
    digits.len() == 2
        && digits.bytes().all(|digit| digit.is_ascii_digit())
        && VOLUME_LETTERS.iter().any(|(format, letter)| {
            first.eq_ignore_ascii_case(letter)
                && opens_extension(format)
                // The first volume of an ARJ set has no number.
                && !(*format == "arj" && digits == "00")
        })
}

/// Whether a preview host, such as Quick Look or File Explorer's preview
/// pane, reads this format: it has a provider.
pub fn read_by_preview_hosts(record: &FormatRecord) -> bool {
    record.provider.and_then(provider_record).is_some()
}

/// [`opens_extension`] for a whole file name. A build that opens a gzip
/// stream only around a TAR offers `notes.tar.gz` and not `notes.gz`.
pub fn opens_name(name: &OsStr) -> bool {
    let path = Path::new(name);
    let Some(extension) = path.extension().and_then(OsStr::to_str) else {
        return false;
    };
    opens_extension(extension)
        || (!BuildVariant::CURRENT.has(EditionFeature::EveryFormat)
            && extension.eq_ignore_ascii_case("gz")
            && path
                .file_stem()
                .and_then(|stem| Path::new(stem).extension())
                .is_some_and(|inner| inner.eq_ignore_ascii_case(OsStr::new("tar"))))
}

/// Whether a provider works on this machine.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "state", content = "reason", rename_all = "snake_case")]
pub enum ProviderAvailability {
    Available,
    /// It cannot run, with the reason, such as a codec that failed its
    /// self-check.
    Missing(String),
    /// This build's target does not include it.
    NotBuilt,
}

fn current_target() -> Option<&'static str> {
    // The six release targets. A build for any other target was made from
    // source for it, so its bundled providers count as built (`None`).
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some("x86_64-unknown-linux-gnu"),
        ("linux", "aarch64") => Some("aarch64-unknown-linux-gnu"),
        ("windows", "x86_64") => Some("x86_64-pc-windows-msvc"),
        ("windows", "aarch64") => Some("aarch64-pc-windows-msvc"),
        ("macos", "x86_64") => Some("x86_64-apple-darwin"),
        ("macos", "aarch64") => Some("aarch64-apple-darwin"),
        _ => None,
    }
}

impl FormatRecord {
    /// How many codecs the record offers in either direction.
    fn codecs_offered(&self) -> usize {
        self.codecs
            .iter()
            .filter(|codec| codec.decode.offered() || codec.encode.offered())
            .count()
    }
}

impl ProviderRecord {
    pub fn availability(&self) -> ProviderAvailability {
        self.availability_on(current_target())
    }

    fn availability_on(&self, target: Option<&str>) -> ProviderAvailability {
        if target.is_none_or(|target| self.targets.contains(&target)) {
            ProviderAvailability::Available
        } else {
            ProviderAvailability::NotBuilt
        }
    }
}

/// An operation's status on this machine: an offered status becomes
/// unavailable when its provider is missing here.
pub fn effective_status(
    operation: &OperationRecord,
    availability: impl Fn(&str) -> ProviderAvailability,
) -> (SupportStatus, Option<String>) {
    let Some(provider) = operation.provider.filter(|_| operation.status.offered()) else {
        return (operation.status, None);
    };
    match availability(provider) {
        ProviderAvailability::Available => (operation.status, None),
        ProviderAvailability::Missing(reason) => (SupportStatus::Unavailable, Some(reason)),
        ProviderAvailability::NotBuilt => (
            SupportStatus::Unavailable,
            Some(format!("{provider} is not built for this target")),
        ),
    }
}

/// The inventory with this machine's provider availability.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SupportReport {
    pub schema: &'static str,
    pub version: u32,
    pub matrix_source: &'static str,
    pub statuses: Vec<StatusMeaning>,
    pub providers: Vec<ProviderReport>,
    pub formats: Vec<FormatReport>,
    /// Files of other names that hold one of the formats.
    pub packages: &'static [PackageRecord],
    /// Native preview host adapters (#13), by status.
    pub preview_hosts: &'static [PreviewHostRecord],
    /// The codec libraries and their self-checks here (`archive::backends`).
    pub backends: Vec<crate::archive::backends::BackendStatus>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct StatusMeaning {
    pub status: SupportStatus,
    pub meaning: &'static str,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ProviderReport {
    #[serde(flatten)]
    pub record: &'static ProviderRecord,
    pub availability: ProviderAvailability,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct FormatReport {
    #[serde(flatten)]
    pub record: &'static FormatRecord,
    pub summary: SupportStatus,
    /// Offered operations that cannot run on this machine, and why.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unavailable_here: Vec<UnavailableOperation>,
    /// Offered codecs whose library failed its self-check here, and why.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unavailable_codecs: Vec<UnavailableCodec>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct UnavailableCodec {
    pub codec: &'static str,
    pub reason: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct UnavailableOperation {
    pub operation: SupportOperation,
    pub reason: String,
}

pub fn support_report() -> SupportReport {
    support_report_with(crate::archive::backends::backend_status())
}

/// [`support_report`] with the given backend statuses. A record whose
/// every offered codec failed cannot run here, like one whose provider is
/// missing; a record with another codec left reports the failed ones.
pub fn support_report_with(backends: &[crate::archive::backends::BackendStatus]) -> SupportReport {
    use crate::archive::backends::codec_failure;
    let providers: Vec<_> = PROVIDERS
        .iter()
        .map(|record| ProviderReport {
            record,
            availability: record.availability(),
        })
        .collect();
    let provider_availability = |id: &str| {
        providers
            .iter()
            .find(|provider| provider.record.id == id)
            .map_or_else(
                || ProviderAvailability::Missing(format!("{id} has no provider record")),
                |provider| provider.availability.clone(),
            )
    };
    let formats = RECORDS
        .iter()
        .map(|record| {
            let unavailable_codecs: Vec<UnavailableCodec> = record
                .codecs
                .iter()
                .filter(|codec| codec.decode.offered() || codec.encode.offered())
                .filter_map(|codec| {
                    codec_failure(backends, codec.id).map(|reason| UnavailableCodec {
                        codec: codec.id,
                        reason,
                    })
                })
                .collect();
            // A stream has one codec; ZIP and TAR still store without one.
            let total = record.codecs_offered();
            let blocked = (total > 0 && unavailable_codecs.len() == total)
                .then(|| unavailable_codecs[0].reason.clone());
            let availability = |id: &str| match &blocked {
                Some(reason) => ProviderAvailability::Missing(reason.clone()),
                None => provider_availability(id),
            };
            FormatReport {
                record,
                summary: record.summary_with(availability),
                unavailable_here: record
                    .operations
                    .iter()
                    .filter_map(
                        |operation| match effective_status(operation, availability) {
                            (SupportStatus::Unavailable, Some(reason))
                                if operation.status.offered() =>
                            {
                                Some(UnavailableOperation {
                                    operation: operation.operation,
                                    reason,
                                })
                            }
                            _ => None,
                        },
                    )
                    .collect(),
                unavailable_codecs,
            }
        })
        .collect();
    SupportReport {
        schema: SUPPORT_SCHEMA,
        version: SUPPORT_SCHEMA_VERSION,
        matrix_source: MATRIX_SOURCE,
        statuses: SupportStatus::ALL
            .iter()
            .map(|&status| StatusMeaning {
                status,
                meaning: status.meaning(),
            })
            .collect(),
        providers,
        formats,
        packages: PACKAGES,
        preview_hosts: PREVIEW_HOSTS,
        backends: backends.to_vec(),
    }
}

/// Check the native preview host records against the format records: an
/// offered host names verified listing formats and, when verified, its
/// evidence; a planned one names its issues and no formats.
pub fn validate_preview_hosts(
    hosts: &[PreviewHostRecord],
    records: &[FormatRecord],
) -> Vec<SupportViolation> {
    let mut problems = Vec::new();
    let mut fail = |record: &str, problem: String| {
        problems.push(SupportViolation {
            record: record.to_owned(),
            problem,
        });
    };
    let mut ids = BTreeSet::new();
    for host in hosts {
        if !ids.insert(host.id) {
            fail(host.id, "duplicate preview host record".into());
        }
        if host.targets.is_empty() {
            fail(host.id, "a preview host lists no targets".into());
        }
        if host.status.offered() {
            if host.formats.is_empty() {
                fail(host.id, "an offered preview host lists no formats".into());
            }
            for format in host.formats {
                let listed = records
                    .iter()
                    .find(|record| record.id == *format)
                    .is_some_and(|record| record.status(SupportOperation::List).offered());
                if !listed {
                    fail(
                        host.id,
                        format!("{format} is not a format whose listing ArcForge offers"),
                    );
                }
            }
        } else {
            if !host.formats.is_empty() {
                fail(
                    host.id,
                    "a preview host that is not offered lists formats".into(),
                );
            }
            if host.pending.is_empty() && host.status == SupportStatus::Planned {
                fail(host.id, "a planned preview host names no issue".into());
            }
        }
        if host.status == SupportStatus::Verified && host.evidence.is_none() {
            fail(host.id, "a verified preview host has no evidence".into());
        }
    }
    problems
}

/// What a capability is called in a sentence shown to people.
pub const fn capability_label(capability: ArchiveCapability) -> &'static str {
    match capability {
        ArchiveCapability::List => "Listing",
        ArchiveCapability::Info => "Archive information",
        ArchiveCapability::Preview => "Preview",
        ArchiveCapability::Extract => "Extraction",
        ArchiveCapability::TransformedExport => "Exporting converted data",
        ArchiveCapability::Create => "Creating archives",
        ArchiveCapability::Test => "Testing",
        ArchiveCapability::Hash => "Checksums",
        ArchiveCapability::Delete => "Deleting items",
        ArchiveCapability::Rename => "Renaming",
        ArchiveCapability::EditComment => "Editing the comment",
        ArchiveCapability::NewFolder => "Adding folders",
        ArchiveCapability::AddFiles => "Adding files",
        ArchiveCapability::CopyEntries => "Copying items",
        ArchiveCapability::ChangePassword => "Changing the password",
        ArchiveCapability::ReinterpretNames => "Changing the filename encoding",
        ArchiveCapability::ConvertFilenames => "Converting filenames",
        ArchiveCapability::SaveCopy => "Saving",
        ArchiveCapability::ReplaceArchive => "Saving over the archive",
        ArchiveCapability::Repair => "Repairing",
    }
}

fn machine_availability(provider: &str) -> ProviderAvailability {
    provider_record(provider).map_or_else(
        || ProviderAvailability::Missing(format!("{provider} has no provider record")),
        ProviderRecord::availability,
    )
}

/// Why an operation is not offered for an opened variant, for a disabled
/// command's explanation. `None` when the capability is offered.
pub fn unavailable_reason(
    capabilities: &super::ArchiveCapabilities,
    capability: ArchiveCapability,
) -> Option<String> {
    unavailable_reason_with(capabilities, capability, machine_availability)
}

pub fn unavailable_reason_with(
    capabilities: &super::ArchiveCapabilities,
    capability: ArchiveCapability,
    availability: impl Fn(&str) -> ProviderAvailability,
) -> Option<String> {
    if capabilities.supports(capability) {
        return None;
    }
    let label = &capabilities.format.label;
    let what = capability_label(capability);
    let operation = SupportOperation::of(capability);
    if capabilities.declares(capability) {
        return Some(match operation {
            SupportOperation::Rewrite => format!(
                "ArcForge cannot save this {label} archive, so editing is turned off for it."
            ),
            _ => format!("{what} is turned off for this {label} archive."),
        });
    }
    let Some(record) = format_record(&capabilities.format.id) else {
        return Some(format!("{what} is not available for {label}."));
    };
    let entry = record.operation(operation);
    let mut reason = match entry {
        Some(item) if item.status.offered() => match effective_status(item, &availability) {
            (SupportStatus::Unavailable, Some(missing)) => format!(
                "{what} for {label} is not available on this computer. {}",
                super::diagnosis::sentence(&missing)
            ),
            // The record's operation is broader than this capability.
            _ => format!("{what} is not offered for {label}."),
        },
        Some(item) if item.status == SupportStatus::Unsupported => {
            // Some labels are plural, so the label is not the subject.
            format!(
                "ArcForge does not support {} for {label}.",
                what.to_lowercase()
            )
        }
        _ => format!("{what} for {label} is planned."),
    };
    let note = entry
        .filter(|item| !item.status.offered())
        .map_or("", |item| item.note);
    if !note.is_empty() {
        reason.push(' ');
        reason.push_str(note);
    }
    let pending = entry.map_or(record.pending, |item| item.pending);
    if !pending.is_empty() {
        let _ = write!(reason, " Tracked in {}.", issues(pending));
    }
    Some(reason)
}

/// One way a record breaks the inventory rules.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SupportViolation {
    pub record: String,
    pub problem: String,
}

impl std::fmt::Display for SupportViolation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.record, self.problem)
    }
}

/// Check the inventory against its own rules and against the compiled
/// provider descriptors. An empty result means the records are complete and
/// do not contradict the code.
pub fn validate(
    records: &[FormatRecord],
    providers: &[ProviderRecord],
    descriptors: &[ProviderDescriptor],
    matrix_rows: &[&str],
) -> Vec<SupportViolation> {
    let mut problems = Vec::new();
    let mut fail = |record: &str, problem: String| {
        problems.push(SupportViolation {
            record: record.to_owned(),
            problem,
        });
    };

    let mut provider_ids = BTreeSet::new();
    for provider in providers {
        if !provider_ids.insert(provider.id) {
            fail(provider.id, "duplicate provider record".into());
        }
        if provider.targets.is_empty() {
            fail(provider.id, "a provider lists no targets".into());
        }
        if provider.dependencies.is_empty() && provider.route != ProviderRoute::NativeRust {
            fail(
                provider.id,
                "a library or helper names no dependency".into(),
            );
        }
    }
    for descriptor in descriptors {
        match providers.iter().find(|record| record.id == descriptor.id) {
            None => fail(&descriptor.id, "a compiled provider has no record".into()),
            Some(record) if record.version != descriptor.version => fail(
                &descriptor.id,
                format!(
                    "record version {} differs from the compiled {}",
                    record.version, descriptor.version
                ),
            ),
            Some(_) => {}
        }
    }

    let mut ids = BTreeSet::new();
    let mut names = BTreeSet::new();
    for record in records {
        if !ids.insert(record.id) {
            fail(record.id, "duplicate format identity".into());
        }
        for row in record.matrix_rows() {
            if !matrix_rows.contains(&row) {
                fail(record.id, format!("matrix row {row:?} is not in epic #6"));
            }
        }
        for alias in record.aliases.iter().chain(record.extensions) {
            if !names.insert(alias.to_ascii_lowercase()) {
                fail(
                    record.id,
                    format!("alias or extension {alias:?} is claimed twice"),
                );
            }
        }
        validate_record(record, providers, &mut fail);
    }
    let lowercase_ids: BTreeSet<_> = ids.iter().map(|id| id.to_ascii_lowercase()).collect();
    for record in records {
        for alias in record.aliases.iter().chain(record.extensions) {
            if alias.to_ascii_lowercase() != record.id
                && lowercase_ids.contains(&alias.to_ascii_lowercase())
            {
                fail(
                    record.id,
                    format!("alias {alias:?} is also a format identity"),
                );
            }
        }
    }
    for row in matrix_rows {
        if !records
            .iter()
            .any(|record| record.matrix_rows().any(|known| known == *row))
        {
            fail(row, "an epic #6 matrix row has no record".into());
        }
    }

    for descriptor in descriptors {
        for variant in &descriptor.variants {
            match records.iter().find(|record| record.id == variant.id) {
                None => fail(&variant.id, "a compiled variant has no record".into()),
                Some(record) => compare_descriptor(record, descriptor, variant, &mut fail),
            }
        }
    }
    for provider in providers {
        if records
            .iter()
            .any(|record| record.provider == Some(provider.id))
            && !descriptors
                .iter()
                .any(|descriptor| descriptor.id == provider.id)
        {
            fail(
                provider.id,
                "a bundled provider claims formats but is not compiled".into(),
            );
        }
    }
    for record in records {
        let known = record
            .provider
            .filter(|id| providers.iter().any(|provider| provider.id == *id));
        if let Some(provider) = known
            && !descriptors.iter().any(|descriptor| {
                descriptor.id == provider
                    && descriptor
                        .variants
                        .iter()
                        .any(|variant| variant.id == record.id)
            })
        {
            fail(
                record.id,
                format!("provider {provider} does not declare this variant"),
            );
        }
    }
    problems
}

fn validate_record(
    record: &FormatRecord,
    providers: &[ProviderRecord],
    fail: &mut impl FnMut(&str, String),
) {
    if record.operations.is_empty() {
        if record.pending.is_empty() {
            fail(
                record.id,
                "a record without operations links no issue".into(),
            );
        }
        if record.provider.is_some() {
            fail(record.id, "a pending record names a provider".into());
        }
        if !record.features.is_empty() || !record.codecs.is_empty() {
            fail(
                record.id,
                "a pending record lists features or codecs".into(),
            );
        }
        return;
    }
    if record.operations.iter().any(|item| item.status.offered()) && record.provider.is_none() {
        fail(
            record.id,
            "operations are offered but the record names no provider".into(),
        );
    }
    for operation in SupportOperation::ALL {
        let count = record
            .operations
            .iter()
            .filter(|item| item.operation == operation)
            .count();
        if count != 1 {
            fail(
                record.id,
                format!("{} has {count} records; expected one", operation.name()),
            );
        }
    }
    for feature in SupportFeature::ALL {
        let count = record
            .features
            .iter()
            .filter(|item| item.feature == feature)
            .count();
        if count != 1 {
            fail(
                record.id,
                format!(
                    "feature {} has {count} records; expected one",
                    feature.name()
                ),
            );
        }
    }
    let mut codecs = BTreeSet::new();
    for codec in record.codecs {
        if !codecs.insert(codec.id) {
            fail(record.id, format!("codec {} is listed twice", codec.id));
        }
    }
    let provider = record
        .provider
        .and_then(|id| providers.iter().find(|item| item.id == id));
    for item in record.operations {
        let name = item.operation.name();
        check_status(record.id, name, item.status, item.pending, item.note, fail);
        match (item.status.offered(), item.provider) {
            (true, None) => fail(record.id, format!("{name} is offered without a provider")),
            (true, Some(provider)) => {
                if !providers.iter().any(|record| record.id == provider) {
                    fail(
                        record.id,
                        format!("{name} names unknown provider {provider}"),
                    );
                }
                if record.provider.is_some_and(|own| own != provider) {
                    fail(record.id, format!("{name} names another provider"));
                }
            }
            (false, Some(_)) => fail(
                record.id,
                format!("{name} names a provider but is not offered"),
            ),
            (false, None) => {}
        }
        check_evidence(record.id, name, item.status, item.evidence, provider, fail);
    }
    for item in record.features {
        let name = format!("feature {}", item.feature.name());
        check_status(record.id, &name, item.status, item.pending, item.note, fail);
        check_evidence(record.id, &name, item.status, item.evidence, provider, fail);
    }
    for codec in record.codecs {
        let name = format!("codec {}", codec.id);
        for (direction, status) in [("decode", codec.decode), ("encode", codec.encode)] {
            check_status(
                record.id,
                &format!("{name} {direction}"),
                status,
                codec.pending,
                codec.note,
                fail,
            );
        }
        // The stronger direction decides what the evidence may back.
        let status = [codec.decode, codec.encode]
            .into_iter()
            .min_by_key(|status| SupportStatus::ALL.iter().position(|item| item == status))
            .unwrap_or(codec.decode);
        check_evidence(record.id, &name, status, codec.evidence, provider, fail);
    }
}

/// A verified claim needs evidence with a current CI record. A partial or
/// experimental claim may name evidence; without a record, or with a stale
/// one, the page says so and nothing fails. Evidence on anything else is a
/// contradiction.
fn check_evidence(
    record: &str,
    name: &str,
    status: SupportStatus,
    evidence: Option<&Evidence>,
    provider: Option<&ProviderRecord>,
    fail: &mut impl FnMut(&str, String),
) {
    let Some(evidence) = evidence else {
        if status == SupportStatus::Verified {
            fail(record, format!("{name} is verified without evidence"));
        }
        return;
    };
    if !matches!(
        status,
        SupportStatus::Verified | SupportStatus::Partial | SupportStatus::Experimental
    ) {
        fail(
            record,
            format!("{name} has evidence but is {}", status.name()),
        );
    }
    if evidence.id.is_empty()
        || (evidence.fixtures.is_empty() && evidence.cases.is_empty())
        || (evidence.tests.is_empty() && evidence.cases.is_empty())
    {
        fail(
            record,
            format!("{name} evidence needs an ID, and fixtures and tests or conformance cases"),
        );
    }
    let Some(recorded) = evidence.recorded() else {
        if status == SupportStatus::Verified {
            fail(
                record,
                format!(
                    "{name} evidence {} has no CI record in support/evidence.json",
                    evidence.id
                ),
            );
        }
        return;
    };
    check_recorded(record, name, status, (evidence, recorded), provider, fail);
}

/// What CI recorded for a set must be well formed, current behind a
/// verified claim, and about the targets the claim is about.
fn check_recorded(
    record: &str,
    name: &str,
    status: SupportStatus,
    (evidence, recorded): (&Evidence, &RecordedEvidence),
    provider: Option<&ProviderRecord>,
    fail: &mut impl FnMut(&str, String),
) {
    if status == SupportStatus::Verified && evidence.is_stale() {
        fail(
            record,
            format!(
                "{name} evidence {} is stale since {}; record it again (docs/conformance.md)",
                evidence.id, recorded.revision
            ),
        );
    }
    let hex = |text: &str, length: usize| {
        text.len() == length
            && text
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    };
    if recorded.targets.is_empty()
        || !hex(&recorded.revision, 40)
        || !hex(&recorded.inputs_sha256, 64)
    {
        fail(
            record,
            format!(
                "{name} evidence {} needs targets, a full lowercase hexadecimal revision and an inputs digest",
                evidence.id
            ),
        );
    }
    if let Some(target) = recorded
        .translated
        .keys()
        .find(|target| !recorded.targets.contains(target))
    {
        fail(
            record,
            format!(
                "{name} evidence {} ran translated on {target}, which it does not name",
                evidence.id
            ),
        );
    }
    let missing: Vec<&str> = provider
        .map_or(&[][..], |provider| provider.targets)
        .iter()
        .filter(|target| !recorded.targets.iter().any(|known| known == *target))
        .copied()
        .collect();
    if status == SupportStatus::Verified && !missing.is_empty() {
        fail(
            record,
            format!(
                "{name} is verified, but evidence {} was recorded without {}; record it again (docs/conformance.md)",
                evidence.id,
                missing.join(", ")
            ),
        );
    }
    if let Some(target) = provider.and_then(|provider| {
        recorded
            .targets
            .iter()
            .find(|target| !provider.targets.contains(&target.as_str()))
    }) {
        fail(
            record,
            format!("{name} evidence names {target}, which the provider does not build"),
        );
    }
}

fn check_status(
    record: &str,
    name: &str,
    status: SupportStatus,
    pending: &[u32],
    note: &str,
    fail: &mut impl FnMut(&str, String),
) {
    match status {
        SupportStatus::Planned if pending.is_empty() => {
            fail(record, format!("{name} is planned without a linked issue"));
        }
        SupportStatus::Unsupported if pending.is_empty() && note.is_empty() => {
            fail(
                record,
                format!("{name} is unsupported without a reason or issue"),
            );
        }
        SupportStatus::Partial if note.is_empty() => {
            fail(
                record,
                format!("{name} is partial without naming the subset"),
            );
        }
        // Unavailable depends on the machine, so a static record never says it.
        SupportStatus::Unavailable => {
            fail(record, format!("{name} records a run-time status"));
        }
        _ => {}
    }
}

/// The compiled descriptor and the record must offer the same operations,
/// features and codecs.
fn compare_descriptor(
    record: &FormatRecord,
    descriptor: &ProviderDescriptor,
    variant: &FormatCapabilities,
    fail: &mut impl FnMut(&str, String),
) {
    if record.provider != Some(descriptor.id.as_str()) {
        fail(
            record.id,
            format!("the record does not name its provider {}", descriptor.id),
        );
    }
    let declared: BTreeSet<_> = variant
        .operations
        .iter()
        .map(|&capability| SupportOperation::of(capability))
        .collect();
    for operation in SupportOperation::ALL {
        if operation == SupportOperation::Detect {
            continue;
        }
        let offered = record.status(operation).offered();
        if offered != declared.contains(&operation) {
            fail(
                record.id,
                format!(
                    "{} is {} in the record but {} by {}",
                    operation.name(),
                    record.status(operation).name(),
                    if declared.contains(&operation) {
                        "declared"
                    } else {
                        "not declared"
                    },
                    descriptor.id
                ),
            );
        }
    }
    let features = [
        (SupportFeature::ContentEncryption, variant.encrypted_content),
        (SupportFeature::Volumes, variant.multi_disk),
        (
            SupportFeature::Comments,
            variant.operations.contains(&ArchiveCapability::EditComment),
        ),
        (
            SupportFeature::MetadataPreservation,
            !variant.metadata_policies.is_empty(),
        ),
        (SupportFeature::SolidStreams, variant.solid_streams),
        (SupportFeature::HeaderEncryption, variant.encrypted_headers),
    ];
    for (feature, declared) in features {
        let offered = record
            .feature(feature)
            .is_some_and(|item| item.status.offered());
        if offered != declared {
            fail(
                record.id,
                format!(
                    "feature {} disagrees with the compiled descriptor",
                    feature.name()
                ),
            );
        }
    }
    let decode: BTreeSet<_> = record
        .codecs
        .iter()
        .filter(|codec| codec.decode.offered())
        .map(|codec| codec.id)
        .collect();
    let declared: BTreeSet<_> = variant
        .extraction_compression
        .iter()
        .chain(&variant.preview_compression)
        .map(String::as_str)
        .collect();
    if decode != declared {
        fail(
            record.id,
            format!("decoded codecs {decode:?} differ from the compiled {declared:?}"),
        );
    }
    let encode: BTreeSet<_> = record
        .codecs
        .iter()
        .filter(|codec| codec.encode.offered())
        .map(|codec| codec.id)
        .collect();
    let declared: BTreeSet<_> = variant
        .write_compression
        .iter()
        .map(String::as_str)
        .collect();
    if encode != declared {
        fail(
            record.id,
            format!("encoded codecs {encode:?} differ from the compiled {declared:?}"),
        );
    }
    if variant.write != !declared.is_empty() {
        fail(
            record.id,
            "the compiled write flag disagrees with its codec list".into(),
        );
    }
}

/// The generated format support page. A test keeps `docs/formats.md`
/// equal to this text.
pub fn render_markdown() -> String {
    render_markdown_with(&Evidence::is_stale)
}

/// [`render_markdown`] with the stale sets `stale` names; the page test
/// passes the sets whose inputs it found changed.
pub(crate) fn render_markdown_with(stale: &dyn Fn(&Evidence) -> bool) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "# Format support\n\n<!-- Generated from crates/core/src/archive/support/records.rs. Do not edit; run `ARCFORGE_UPDATE_FORMAT_DOCS=1 cargo test -p arcforge-core format_support_page` to regenerate. -->\n"
    );
    let _ = writeln!(
        out,
        "Schema `{SUPPORT_SCHEMA}` version {SUPPORT_SCHEMA_VERSION}. The records cover every row of the format matrix in {MATRIX_SOURCE}. `afc formats --json` prints the same records with this machine's provider availability, and `doctor --json` summarizes them.\n"
    );
    let _ = writeln!(out, "## Statuses\n\n| Status | Meaning |\n| --- | --- |");
    for status in SupportStatus::ALL {
        let _ = writeln!(out, "| {} | {} |", status.name(), status.meaning());
    }
    let _ = writeln!(
        out,
        "\nOperations: {}. Features: {}.\n",
        SupportOperation::ALL.map(SupportOperation::name).join(", "),
        SupportFeature::ALL.map(SupportFeature::name).join(", ")
    );
    let _ = writeln!(
        out,
        "## Levels of the app for the Mac\n\nThe [levels](levels.md) of ArcForge for the Mac open these formats, each also those of the levels before it. `afc`, the libraries, and ArcForge for Windows and Linux open all of them. A TAR is free as it is, in gzip and in XZ, and in another compressed stream it needs ArcForge Pro. So do partition tables and file systems inside a DMG or an ISO, which need ArcForge Ultimate anywhere else.\n\n| Level | Formats |\n| --- | --- |"
    );
    for level in crate::Level::ALL {
        let labels: Vec<_> = RECORDS
            .iter()
            .filter(|record| record.level == level && !record.operations.is_empty())
            .map(|record| record.label)
            .collect();
        let _ = writeln!(out, "| {} | {} |", level.product(), labels.join(", "));
    }
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "## Providers\n\n| Provider | Version | Route | Distribution | Dependencies | Targets | Entry point |\n| --- | --- | --- | --- | --- | --- | --- |"
    );
    for provider in PROVIDERS {
        let dependencies: Vec<_> = provider
            .dependencies
            .iter()
            .map(|dependency| {
                if dependency.features.is_empty() {
                    format!("`{} {}`", dependency.name, dependency.version)
                } else {
                    format!(
                        "`{} {}` ({})",
                        dependency.name,
                        dependency.version,
                        dependency.features.join(", ")
                    )
                }
            })
            .collect();
        let _ = writeln!(
            out,
            "| `{}` | {} | {} | {} | {} | {} | {} |",
            provider.id,
            provider.version,
            provider.route.label(),
            match provider.distribution {
                Distribution::Bundled => "bundled",
            },
            if dependencies.is_empty() {
                "none".to_owned()
            } else {
                dependencies.join(", ")
            },
            if provider.targets == records::SIX_TARGETS {
                "all six release targets".to_owned()
            } else {
                provider.targets.join(", ")
            },
            provider.entry_point
        );
    }
    let _ = writeln!(out, "\n## Shipped formats\n");
    for record in RECORDS
        .iter()
        .filter(|record| !record.operations.is_empty())
    {
        render_record(&mut out, record, stale);
    }
    let _ = writeln!(
        out,
        "## Pending formats\n\nEach row is planned for every operation; the linked issues own the work and the boundary says what a future provider must not assume.\n\n| Format | Epic #6 row | Aliases | Issues | Boundary |\n| --- | --- | --- | --- | --- |"
    );
    for record in RECORDS.iter().filter(|record| record.operations.is_empty()) {
        let _ = writeln!(
            out,
            "| {} (`{}`) | {} | {} | {} | {} |",
            record.label,
            record.id,
            record.matrix_row,
            record.aliases.join(", "),
            issues(record.pending),
            record.boundary
        );
    }
    let _ = writeln!(
        out,
        "\n{} records cover {} matrix rows; aliases and extensions are not counted as formats.",
        RECORDS.len(),
        MATRIX_ROWS.len()
    );
    let _ = writeln!(
        out,
        "\n## Other extensions\n\nFiles with these extensions often hold one of the formats above. ArcForge's own Files list shows them, and what a file holds decides whether it opens. The system offers ArcForge for some of them, and never makes it their default. File Explorer's preview pane and Quick Look show those too. On Linux, XAPK, APKS and APKM files have no type of their own, so ArcForge is offered as for the ZIP files that they are.\n\n| Format | Extensions | Offered by the system |\n| --- | --- | --- |"
    );
    for (format, extensions, offered) in PACKAGES
        .iter()
        .map(|package| (package.format, package.extensions, "yes"))
        .chain(
            SHARED_EXTENSIONS
                .iter()
                .map(|shared| (shared.format, shared.extensions, "no")),
        )
    {
        let _ = writeln!(
            out,
            "| `{format}` | {} | {offered} |",
            extensions.join(", ")
        );
    }
    let _ = writeln!(
        out,
        "\n## Native preview hosts\n\nExtensions of the system file browser that show an archive's hierarchy in its preview surface (#13). The [native preview hosts decision](decisions/native-preview-hosts.md) records their sources, budgets and isolation. [What has been checked](verification/native-previews.md) names the systems and formats that ran. A host lists only the formats named here; payload previews and navigating into an archive as a folder (#644) are separate capabilities.\n\n| Host | Status | Source | Targets | Formats | Issues | Boundary |\n| --- | --- | --- | --- | --- | --- | --- |"
    );
    for host in PREVIEW_HOSTS {
        let _ = writeln!(
            out,
            "| {} (`{}`) | {} | {} | {} | {} | {} | {} |",
            host.label,
            host.id,
            host.status.name(),
            host.source.name(),
            host.targets.join(", "),
            if host.formats.is_empty() {
                "none yet".to_owned()
            } else {
                host.formats.join(", ")
            },
            issues(host.pending),
            host.boundary
        );
    }
    out
}

fn short(revision: &str) -> &str {
    revision.get(..12).unwrap_or(revision)
}

fn issues(pending: &[u32]) -> String {
    pending
        .iter()
        .map(|issue| format!("#{issue}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn render_record(out: &mut String, record: &FormatRecord, stale: &dyn Fn(&Evidence) -> bool) {
    let _ = writeln!(
        out,
        "### {} (`{}`)\n\nEpic #6 row: {}. Provider: `{}`.{}{}\n",
        record.label,
        record.id,
        record.matrix_rows().collect::<Vec<_>>().join("; "),
        record.provider.unwrap_or("none"),
        if record.aliases.is_empty() {
            String::new()
        } else {
            format!(" Also: {}.", record.aliases.join(", "))
        },
        if record.boundary.is_empty() {
            String::new()
        } else {
            format!(" {}", record.boundary)
        }
    );
    let _ = writeln!(
        out,
        "| Operation | Status | Evidence or issue | Note |\n| --- | --- | --- | --- |"
    );
    for item in record.operations {
        let evidence = item.evidence.map_or_else(
            || issues(item.pending),
            |evidence| match evidence.recorded() {
                Some(recorded) if stale(evidence) => format!(
                    "`{}`, stale since `{}`",
                    evidence.id,
                    short(&recorded.revision)
                ),
                Some(recorded) => format!(
                    "{} fixture(s), {} test(s), {} case(s), {} target(s) at `{}`",
                    evidence.fixtures.len(),
                    evidence.tests.len(),
                    evidence.cases.len(),
                    recorded.targets.len(),
                    short(&recorded.revision)
                ),
                None => format!("`{}`, not recorded by CI", evidence.id),
            },
        );
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} |",
            item.operation.name(),
            item.status.name(),
            evidence,
            item.note
        );
    }
    let _ = writeln!(
        out,
        "\n| Feature | Status | Issue | Note |\n| --- | --- | --- | --- |"
    );
    for item in record.features {
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} |",
            item.feature.name(),
            item.status.name(),
            issues(item.pending),
            item.note
        );
    }
    if !record.codecs.is_empty() {
        let _ = writeln!(
            out,
            "\n| Codec | Decode | Encode | Issue | Note |\n| --- | --- | --- | --- | --- |"
        );
        for codec in record.codecs {
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {} |",
                codec.id,
                codec.decode.name(),
                codec.encode.name(),
                issues(codec.pending),
                codec.note
            );
        }
    }
    let mut evidence: Vec<&Evidence> = Vec::new();
    let all = record
        .operations
        .iter()
        .filter_map(|item| item.evidence)
        .chain(record.features.iter().filter_map(|item| item.evidence))
        .chain(record.codecs.iter().filter_map(|item| item.evidence));
    for item in all {
        if !evidence.contains(&item) {
            evidence.push(item);
        }
    }
    let quoted = |items: &[&str]| {
        items
            .iter()
            .map(|item| format!("`{item}`"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    for item in evidence {
        let none = |text: String| if text.is_empty() { "none".into() } else { text };
        let (targets, revision) = item.recorded().map_or_else(
            || ("none".to_owned(), "not recorded".to_owned()),
            |recorded| {
                (
                    recorded.target_names().join(", "),
                    if stale(item) {
                        format!("`{}`, stale: its inputs changed since", recorded.revision)
                    } else {
                        format!("`{}`", recorded.revision)
                    },
                )
            },
        );
        let _ = writeln!(
            out,
            "\nEvidence `{}`: fixtures {}; tests {}; conformance cases {}; targets {}; source {}.",
            item.id,
            none(quoted(item.fixtures)),
            none(quoted(item.tests)),
            none(quoted(item.cases)),
            targets,
            revision
        );
    }
    out.push('\n');
}

#[cfg(test)]
mod tests;
