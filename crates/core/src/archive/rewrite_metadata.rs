//! The stored record changes and outer file metadata for a ZIP rewrite.

use serde::Serialize;

use super::{ArchiveError, EntryId, Publication, ZipInputMetadata, ZipReplacementMetadata};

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

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RewriteMetadataPreview {
    pub metadata_revision: String,
    /// Display only. Publication continues to use a validated native path.
    pub destination: String,
    pub publication: Publication,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archive_comment: Option<RewriteCommentChange>,
    pub entries: Vec<RewriteEntryMetadata>,
    pub file_metadata: RewriteFileMetadata,
}

/// Receives the exact staged result before publication. Returning an error
/// cancels the transaction. The provider still verifies the source and target.
pub type ReviewRewrite<'a> = dyn Fn(&RewriteMetadataPreview) -> Result<(), ArchiveError> + 'a;
