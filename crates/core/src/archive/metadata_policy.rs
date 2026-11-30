//! Metadata rules shared by provider discovery, plans, and reports.

use serde::Serialize;

use super::ArchiveCapability;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MetadataOperation {
    Create,
    Update,
    Rewrite,
    Extract,
    ExtractWithMetadata,
    ConvertFilenames,
}

impl MetadataOperation {
    pub(super) const fn capability(self) -> ArchiveCapability {
        match self {
            Self::Create => ArchiveCapability::Create,
            Self::Update => ArchiveCapability::AddFiles,
            Self::Rewrite => ArchiveCapability::SaveCopy,
            Self::Extract | Self::ExtractWithMetadata => ArchiveCapability::Extract,
            Self::ConvertFilenames => ArchiveCapability::ConvertFilenames,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MetadataScope {
    DiskInputs,
    RetainedEntries,
    ReplacedEntries,
    ConvertedEntries,
    ExtractionOutputs,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MetadataField {
    ModificationTime,
    Permissions,
    OtherTimes,
    OwnershipAndAcls,
    ExtendedAttributesAndResourceForks,
    LinksAndSpecialFiles,
    Comments,
    ExtraFields,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MetadataAction {
    Preserve,
    Transform,
    Drop,
    Unsupported,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct MetadataRule {
    pub field: MetadataField,
    pub action: MetadataAction,
    pub description: &'static str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct MetadataRuleGroup {
    pub scope: MetadataScope,
    pub rules: &'static [MetadataRule],
}

/// A contract for eligible data on the running platform. Per-entry plans
/// supply observed values and exact changes. Unknown values stay unknown.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct MetadataPolicy {
    pub operation: MetadataOperation,
    pub platform: &'static str,
    pub summary: &'static str,
    pub groups: &'static [MetadataRuleGroup],
}

impl MetadataPolicy {
    pub(super) const fn new(
        operation: MetadataOperation,
        summary: &'static str,
        groups: &'static [MetadataRuleGroup],
    ) -> Self {
        Self {
            operation,
            platform: std::env::consts::OS,
            summary,
            groups,
        }
    }
}
