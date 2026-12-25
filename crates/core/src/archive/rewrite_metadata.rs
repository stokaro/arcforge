//! The stored record changes, the compressed stream and the outer file
//! metadata of an archive rewrite.

use std::path::{Path, PathBuf};

use serde::Serialize;

use super::stream::StreamFormat;
use super::{
    ArchiveError, ChangeWarning, EntryId, Publication, ZipInputMetadata, ZipReplacementMetadata,
};

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RewriteHeaderMetadata {
    /// Extra fields of the original record that will not be carried forward.
    pub removed_extra_fields: Vec<u16>,
    /// The UTF-8 filename and comment bit, excluding structural flag changes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub utf8: Option<bool>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RewriteCommentChange {
    pub original_bytes: usize,
    pub output_bytes: usize,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RewriteEntryMetadata {
    pub entry_id: EntryId,
    pub output_path: String,
    pub copy: bool,
    pub local: RewriteHeaderMetadata,
    pub central: RewriteHeaderMetadata,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<RewriteCommentChange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replacement: Option<RewriteReplacementMetadata>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RewriteReplacementMetadata {
    pub input: ZipInputMetadata,
    pub output: ZipReplacementMetadata,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RewriteAttributeAction {
    LeaveOnSource,
    PreserveIfSupported,
    SystemManaged,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RewriteAttribute {
    pub name: String,
    /// Original bytes when the name cannot be displayed as UTF-8.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw_name_hex: Option<String>,
    pub action: RewriteAttributeAction,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RewriteDownloadMark {
    NotPresent,
    CarryFromSource,
    CarryFromReplacedFile,
    Unverified,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RewriteFileMode {
    pub original: u32,
    pub output: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RewriteFileMetadata {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<RewriteFileMode>,
    /// The inventory is absent if the platform or filesystem could not verify it.
    pub attributes: Option<Vec<RewriteAttribute>>,
    pub download_mark: RewriteDownloadMark,
    /// The private output passed ZIP verification and metadata writes were attempted.
    /// Inventory items with conditional preservation remain conditional.
    pub stage_verified: bool,
    /// Observed metadata losses while preparing that output.
    pub stage_warnings: Vec<String>,
}

/// The compressed stream around a rewritten TAR: written again in the same
/// format, with what the source's stream records kept where the writer can
/// and every other change listed.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RewriteStream {
    /// The stream format's support record ID, such as `gzip`.
    pub format: StreamFormat,
    /// The level the writer uses: the one the source records where it
    /// records one, otherwise the format's default.
    pub level: u32,
    /// Recorded header fields written again as they are.
    pub kept: Vec<String>,
    /// Recorded stream properties the save changes or drops. Any change
    /// asks for confirmation before the save.
    pub changes: Vec<RewriteStreamChange>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RewriteStreamChange {
    /// A stable identifier, such as `gzip_header_crc`.
    pub property: String,
    pub detail: String,
}

/// What a save does to the encryption of an archive. Files that only
/// keep theirs are not counted.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct RewriteEncryption {
    pub password: RewritePassword,
    /// Files encrypted with AES-256.
    pub files_encrypted: u64,
    pub files_decrypted: u64,
    /// Whether the written header hides file names, when the format supports it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub names_encrypted: Option<bool>,
}

impl RewriteEncryption {
    /// One line for a review or a report, such as "New password; 3 files
    /// encrypted with AES-256".
    pub fn summary(&self) -> String {
        let files = |count: u64| match count {
            1 => "1 file".to_owned(),
            count => format!("{count} files"),
        };
        let encrypted = format!("{} encrypted with AES-256", files(self.files_encrypted));
        let mut summary = match self.password {
            RewritePassword::Kept => format!("The archive's password; {encrypted}"),
            RewritePassword::Set => format!("A password; {encrypted}"),
            RewritePassword::Changed => format!("New password; {encrypted}"),
            RewritePassword::Removed => {
                format!("No password; {} decrypted", files(self.files_decrypted))
            }
        };
        match self.names_encrypted {
            Some(true) => summary.push_str(". File names are encrypted"),
            Some(false) => summary.push_str(". File names are readable"),
            None => {}
        }
        summary
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RewritePassword {
    /// The archive's password also encrypts the files the save writes.
    Kept,
    /// The archive had no encrypted files.
    Set,
    Changed,
    Removed,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RewriteMetadataPreview {
    pub metadata_revision: String,
    /// Binds a CLI confirmation to the same publication, identities and edits.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review_id: Option<String>,
    /// Display only. Publication continues to use a validated native path.
    pub destination: String,
    #[serde(skip)]
    pub(super) native_destination: PathBuf,
    pub publication: Publication,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archive_comment: Option<RewriteCommentChange>,
    pub entries: Vec<RewriteEntryMetadata>,
    /// The compressed stream a compressed TAR is written in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stream: Option<RewriteStream>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encryption: Option<RewriteEncryption>,
    /// What a program that relies on the archive can do after the change. An
    /// interface that says it once decides when to show it, so it does not ask
    /// for a confirmation by itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change_warning: Option<ChangeWarning>,
    /// What someone should know about the files that the save adds or
    /// replaces.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub input_warnings: Vec<String>,
    pub file_metadata: RewriteFileMetadata,
}

impl RewriteMetadataPreview {
    pub fn destination_path(&self) -> &Path {
        &self.native_destination
    }

    /// Accept the exact plan only after the writer verifies its private stage.
    pub fn approve(&self, review_id: &str) -> Result<RewriteReviewDecision, ArchiveError> {
        if self.file_metadata.stage_verified
            && self.review_id.as_deref() == Some(review_id)
            && self.file_metadata.stage_warnings.is_empty()
        {
            Ok(RewriteReviewDecision::Approved)
        } else {
            Err(ArchiveError::RewriteReviewChanged {
                stage_warnings: self.file_metadata.stage_warnings.clone(),
            })
        }
    }

    /// Ask before omitting original metadata or publishing over another file.
    /// An explicit archive-comment edit or a name flag change can save directly.
    pub fn needs_confirmation(&self) -> bool {
        self.publication == Publication::ReplaceExisting
            || !self.input_warnings.is_empty()
            || self.entries.iter().any(|entry| {
                !entry.local.removed_extra_fields.is_empty()
                    || !entry.central.removed_extra_fields.is_empty()
                    || entry.comment.is_some()
            })
            || self
                .file_metadata
                .mode
                .as_ref()
                .is_some_and(|mode| mode.original != mode.output)
            || !self.file_metadata.stage_warnings.is_empty()
            || self
                .stream
                .as_ref()
                .is_some_and(|stream| !stream.changes.is_empty())
            || self
                .file_metadata
                .attributes
                .as_ref()
                .is_some_and(|attributes| {
                    attributes
                        .iter()
                        .any(|attribute| attribute.action == RewriteAttributeAction::LeaveOnSource)
                })
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RewriteReviewDecision {
    /// The caller allowed publication without a user decision. A safe source
    /// refresh can stage again and ask the caller to evaluate the new result.
    Proceed,
    /// The user approved this particular verified stage.
    Approved,
}

/// Receives the exact staged result before publication. Returning an error
/// cancels the transaction. The provider still verifies the source and target.
pub type ReviewRewrite<'a> =
    dyn Fn(&RewriteMetadataPreview) -> Result<RewriteReviewDecision, ArchiveError> + 'a;
