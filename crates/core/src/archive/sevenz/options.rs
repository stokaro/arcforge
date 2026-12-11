//! The choices of a new 7z archive. They name no type of sevenz-rust2, so a
//! build without 7z has them too.

use std::ops::RangeInclusive;

use serde::Serialize;

use super::super::metadata_policy::{
    MetadataAction, MetadataField, MetadataOperation, MetadataPolicy, MetadataRule,
    MetadataRuleGroup, MetadataScope,
};

pub const SEVENZ_LEVELS: RangeInclusive<u8> = 0..=9;
pub const SEVENZ_DEFAULT_LEVEL: u8 = 5;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct SevenZipWriteOptions {
    /// Level 0 stores files. Levels 1 through 9 use LZMA2.
    pub level: u8,
}

impl Default for SevenZipWriteOptions {
    fn default() -> Self {
        Self {
            level: SEVENZ_DEFAULT_LEVEL,
        }
    }
}

impl SevenZipWriteOptions {
    pub fn summary(self) -> String {
        if self.level == 0 {
            "Store".into()
        } else {
            format!("LZMA2 level {}", self.level)
        }
    }
}

pub const SEVENZ_CREATE_POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Create,
    "Store regular files, folders, and representable modification times.",
    &[MetadataRuleGroup {
        scope: MetadataScope::DiskInputs,
        rules: &[
            MetadataRule {
                field: MetadataField::ModificationTime,
                action: MetadataAction::Preserve,
                description: "Store the recorded modification time where 7z can represent it.",
            },
            MetadataRule {
                field: MetadataField::Permissions,
                action: MetadataAction::Drop,
                description: "Use destination defaults when extracting.",
            },
            MetadataRule {
                field: MetadataField::LinksAndSpecialFiles,
                action: MetadataAction::Unsupported,
                description: "Only regular files and directories can be written.",
            },
        ],
    }],
);
