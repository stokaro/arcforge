use std::sync::Arc;

use serde::Serialize;

use super::{ArchiveError, MetadataOperation, MetadataPolicy};
use crate::{BuildVariant, EditionFeature};

/// The error of an operation or a format this build was compiled without.
pub(super) fn not_in_this_build(what: &str) -> ArchiveError {
    ArchiveError::Unsupported(format!("this edition of ArcForge has no {what}"))
}

/// Stop at the entry of an operation that writes an archive, where this
/// build was compiled without them. The compiler knows the answer, so it
/// leaves out what follows the call.
#[inline(always)]
pub(super) fn require_creating() -> Result<(), ArchiveError> {
    if BuildVariant::CURRENT.has(EditionFeature::Creating) {
        Ok(())
    } else {
        Err(not_in_this_build("way to write an archive"))
    }
}

/// As [`require_creating`], for an operation that changes an open archive.
#[inline(always)]
pub(super) fn require_editing() -> Result<(), ArchiveError> {
    if BuildVariant::CURRENT.has(EditionFeature::Editing) {
        Ok(())
    } else {
        Err(not_in_this_build("way to change an archive"))
    }
}

/// Operations a provider can expose for a particular archive variant.
/// These IDs are shared by discovery, open snapshots and command guards.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ArchiveCapability {
    List,
    Info,
    Preview,
    Extract,
    /// The listing includes generated entries with traceable source records.
    /// The usual extract command selects these by ID alongside raw entries.
    TransformedExport,
    /// Create a new archive from selected disk inputs.
    Create,
    Test,
    Hash,
    Delete,
    Rename,
    /// Stage a replacement archive comment for the next save.
    EditComment,
    /// Stage an empty folder, written as an explicit directory record.
    NewFolder,
    /// Stage files and folders from disk to add or to replace file entries.
    AddFiles,
    /// Stage copies of entries under new paths in the same archive.
    CopyEntries,
    /// Stage a new password for every file, or none, for the next save. A
    /// format with it also writes the files added beside encrypted ones
    /// encrypted.
    ChangePassword,
    ReinterpretNames,
    ConvertFilenames,
    SaveCopy,
    /// Publish verified edits over the opened source or a confirmed existing file.
    ReplaceArchive,
    /// Write a repaired copy of a damaged archive, or rebuild missing
    /// volumes, from its recovery data into new files; the source is not
    /// changed.
    Repair,
}

impl ArchiveCapability {
    /// Whether the operation changes the opened archive, as staged edits
    /// and saving do.
    pub const fn changes_archive(self) -> bool {
        matches!(
            self,
            Self::Delete
                | Self::Rename
                | Self::EditComment
                | Self::NewFolder
                | Self::AddFiles
                | Self::CopyEntries
                | Self::ChangePassword
                | Self::ConvertFilenames
                | Self::SaveCopy
                | Self::ReplaceArchive
        )
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Info => "info",
            Self::Preview => "preview",
            Self::Extract => "extract",
            Self::TransformedExport => "transformed_export",
            Self::Create => "create",
            Self::Test => "test",
            Self::Hash => "hash",
            Self::Delete => "delete",
            Self::Rename => "rename",
            Self::EditComment => "edit_comment",
            Self::NewFolder => "new_folder",
            Self::AddFiles => "add_files",
            Self::CopyEntries => "copy_entries",
            Self::ChangePassword => "change_password",
            Self::ReinterpretNames => "reinterpret_names",
            Self::ConvertFilenames => "convert_filenames",
            Self::SaveCopy => "save_copy",
            Self::ReplaceArchive => "replace_archive",
            Self::Repair => "repair",
        }
    }
}

/// A provider's compiled support for one format variant. An opened archive
/// can narrow the operation list based on its actual layout.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct FormatCapabilities {
    pub id: String,
    pub label: String,
    pub extension: String,
    pub operations: Vec<ArchiveCapability>,
    pub preview_compression: Vec<String>,
    pub extraction_compression: Vec<String>,
    /// Codecs the writer can produce, for creation and rewritten entries.
    pub write_compression: Vec<String>,
    /// Reads encrypted entries once the user gives the password.
    pub encrypted_content: bool,
    /// The ciphers the writer encrypts with, for creation and rewritten
    /// entries. Empty for a format written only without a password.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub write_encryption: Vec<String>,
    /// Opens archives whose headers, and so the names of their entries, are
    /// encrypted, once the user gives the password.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub encrypted_headers: bool,
    pub multi_disk: bool,
    /// Reads archives whose entries share one compressed stream, where an
    /// entry's data depends on the entries before it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub solid_streams: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub metadata_policies: Vec<MetadataPolicy>,
    /// Creating new archives from disk inputs. Save Copy and verified
    /// replacement of an edited archive are separate operations.
    pub write: bool,
}

impl FormatCapabilities {
    pub fn supports(&self, capability: ArchiveCapability) -> bool {
        self.operations.contains(&capability)
    }

    /// Take out what this build was compiled without.
    pub(super) fn keep_compiled(&mut self) {
        let creates = BuildVariant::CURRENT.has(EditionFeature::Creating);
        let edits = BuildVariant::CURRENT.has(EditionFeature::Editing);
        if creates && edits {
            return;
        }
        self.operations.retain(|operation| match operation {
            ArchiveCapability::Create | ArchiveCapability::Repair => creates,
            operation => edits || !operation.changes_archive(),
        });
        self.write &= creates;
        self.write_compression.clear();
        self.write_encryption.clear();
        let operations = &self.operations;
        self.metadata_policies
            .retain(|policy| operations.contains(&policy.operation.capability()));
    }

    pub fn metadata_policy(&self, operation: MetadataOperation) -> Option<MetadataPolicy> {
        self.metadata_policies
            .iter()
            .copied()
            .find(|policy| policy.operation == operation)
    }
}

/// Stable provider identity and its supported variants. Identifiers are strings
/// so registering another adapter does not require a shared format enum change.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ProviderDescriptor {
    pub id: String,
    pub version: String,
    pub variants: Vec<FormatCapabilities>,
}

/// The provider and effective capabilities bound to one opened document.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ArchiveCapabilities {
    pub provider: String,
    pub provider_version: String,
    #[serde(flatten)]
    pub format: FormatCapabilities,
    /// Why this archive cannot be saved although its format can be: it is
    /// inside another archive, or part of a larger file (#53).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_only: Option<String>,
    /// Why this archive can be saved only as a new file: it was joined
    /// from the parts of a split, which one saved file cannot replace (#84).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub save_as_only: Option<String>,
    #[serde(skip)]
    declared_operations: Arc<[ArchiveCapability]>,
    #[serde(skip)]
    declared_metadata_policies: Arc<[MetadataPolicy]>,
    /// The edition of the desktop app these are limited to.
    #[serde(skip)]
    edition: BuildVariant,
    /// The archive is in several files, which an edition can leave out of
    /// what it changes.
    #[serde(skip)]
    several_files: bool,
}

impl ArchiveCapabilities {
    pub(super) fn new(provider: &ProviderDescriptor, format: FormatCapabilities) -> Self {
        Self {
            provider: provider.id.clone(),
            provider_version: provider.version.clone(),
            read_only: None,
            save_as_only: None,
            declared_operations: Arc::from(format.operations.as_slice()),
            declared_metadata_policies: Arc::from(format.metadata_policies.as_slice()),
            edition: BuildVariant::Full,
            several_files: false,
            format,
        }
    }

    pub(super) fn with_disabled(mut self, disabled: &[ArchiveCapability]) -> Self {
        let can_save_copy = self
            .declared_operations
            .contains(&ArchiveCapability::SaveCopy)
            && !disabled.contains(&ArchiveCapability::SaveCopy);
        self.format.operations.clear();
        self.format
            .operations
            .extend(
                self.declared_operations
                    .iter()
                    .copied()
                    .filter(|capability| {
                        !disabled.contains(capability)
                            && (can_save_copy
                                || !matches!(
                                    capability,
                                    ArchiveCapability::Delete
                                        | ArchiveCapability::Rename
                                        | ArchiveCapability::EditComment
                                        | ArchiveCapability::NewFolder
                                        | ArchiveCapability::AddFiles
                                        | ArchiveCapability::CopyEntries
                                        | ArchiveCapability::ChangePassword
                                        | ArchiveCapability::ConvertFilenames
                                        | ArchiveCapability::ReplaceArchive
                                ))
                    }),
            );
        self.format.metadata_policies.clear();
        self.format.metadata_policies.extend(
            self.declared_metadata_policies
                .iter()
                .copied()
                .filter(|policy| {
                    self.format
                        .operations
                        .contains(&policy.operation.capability())
                }),
        );
        self
    }

    pub fn supports(&self, capability: ArchiveCapability) -> bool {
        self.format.supports(capability)
    }

    /// Turn off every operation that changes the archive, for `reason`.
    pub(super) fn read_only(mut self, reason: String) -> Self {
        self.format
            .operations
            .retain(|capability| !capability.changes_archive());
        let operations = self.format.operations.clone();
        self.format
            .metadata_policies
            .retain(|policy| operations.contains(&policy.operation.capability()));
        self.read_only = Some(reason);
        self
    }

    pub(super) fn in_several_files(mut self) -> Self {
        self.several_files = true;
        self
    }

    /// What `edition` of the desktop app leaves of these. An archive that the
    /// edition does not write, for its format or as it is in several files, is
    /// read-only, for that reason unless it has another one.
    pub(super) fn for_edition(mut self, edition: BuildVariant) -> Self {
        self.edition = edition;
        if self.left_out() {
            let label = &self.format.label;
            let reason = self.read_only.take().unwrap_or_else(|| {
                format!(
                    "This edition of ArcForge reads {label} archives but does not change them; extract the files to work with them."
                )
            });
            return self.read_only(reason);
        }
        if self.several_files && !edition.has(EditionFeature::ProtectedArchives) {
            let reason = self.read_only.take().unwrap_or_else(|| {
                "This edition of ArcForge reads an archive in several files but does not change it; extract the files to work with them.".into()
            });
            return self.read_only(reason);
        }
        let available = |capability: &ArchiveCapability| match capability {
            ArchiveCapability::Rename => edition.has(EditionFeature::Renaming),
            ArchiveCapability::ChangePassword => edition.has(EditionFeature::ProtectedArchives),
            _ => true,
        };
        let declared = &self.declared_operations;
        if declared.iter().any(|operation| !available(operation)) {
            self.declared_operations = declared.iter().copied().filter(available).collect();
            self.format.operations.retain(available);
        }
        if !edition.has(EditionFeature::ProtectedArchives) {
            self.format.write_encryption.clear();
        }
        self
    }

    pub(super) fn edition(&self) -> BuildVariant {
        self.edition
    }

    /// Whether the full edition writes this format and this one does not.
    fn left_out(&self) -> bool {
        !self.edition.writes(&self.format.id)
            && self.declared_operations.iter().any(|capability| {
                capability.changes_archive() || *capability == ArchiveCapability::Create
            })
    }

    /// Keep only listing and Info: the bytes stay readable no longer than
    /// the request that lent them (#94), so no payload operation is offered.
    pub(super) fn metadata_only(mut self) -> Self {
        self.format.operations.retain(|capability| {
            matches!(
                capability,
                ArchiveCapability::List | ArchiveCapability::Info
            )
        });
        let operations = self.format.operations.clone();
        self.format
            .metadata_policies
            .retain(|policy| operations.contains(&policy.operation.capability()));
        self
    }

    /// Turn off saving over the archive's own file, for `reason`; Save As
    /// and the edits it writes stay.
    pub(super) fn save_as_only(mut self, reason: String) -> Self {
        self.format
            .operations
            .retain(|capability| *capability != ArchiveCapability::ReplaceArchive);
        self.save_as_only = Some(reason);
        self
    }

    /// Why `capability` is off because the archive is read-only, or can be
    /// saved only as a new file, when it is and the format declares it, or
    /// when this edition of the app does not write the format.
    pub fn read_only_reason(&self, capability: ArchiveCapability) -> Option<&str> {
        if !self.declares(capability) && !self.left_out() {
            return None;
        }
        if capability.changes_archive()
            && let Some(reason) = self.read_only.as_deref()
        {
            return Some(reason);
        }
        (capability == ArchiveCapability::ReplaceArchive)
            .then_some(self.save_as_only.as_deref())
            .flatten()
    }

    /// The same capabilities as if the provider never declared `capability`.
    #[cfg(test)]
    pub(super) fn without_declared(mut self, capability: ArchiveCapability) -> Self {
        self.declared_operations = self
            .declared_operations
            .iter()
            .copied()
            .filter(|item| *item != capability)
            .collect();
        self.format.operations.retain(|item| *item != capability);
        self
    }

    /// The provider declares `capability` for this variant, whether or not
    /// this archive's layout turned it off.
    pub fn declares(&self, capability: ArchiveCapability) -> bool {
        self.declared_operations.contains(&capability)
    }

    /// Why `capability` is not offered for this archive, from the support
    /// records; `None` when it is offered.
    pub fn unavailable_reason(&self, capability: ArchiveCapability) -> Option<String> {
        if let Some(reason) = self.read_only_reason(capability) {
            return Some(reason.to_owned());
        }
        super::support::unavailable_reason(self, capability)
    }
}
