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
/// The most file data a solid block of a new archive holds. Reading a file
/// decodes the files before it in its block, so a bound keeps one file's
/// extraction from decoding the whole archive.
pub const SOLID_BLOCK_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct SevenZipWriteOptions {
    /// Level 0 stores files. Levels 1 through 9 use LZMA2.
    pub level: u8,
    /// Code the files together in solid blocks of up to
    /// [`SOLID_BLOCK_BYTES`], rather than one block for each file.
    pub solid: bool,
    /// Write a self-extracting archive for Windows: the program the Windows
    /// package carries, then the 7z (#120). The new file is a `.exe`.
    pub self_extracting: bool,
}

impl Default for SevenZipWriteOptions {
    fn default() -> Self {
        Self::level(SEVENZ_DEFAULT_LEVEL)
    }
}

impl SevenZipWriteOptions {
    /// Non-solid at `level`.
    pub const fn level(level: u8) -> Self {
        Self {
            level,
            solid: false,
            self_extracting: false,
        }
    }

    pub fn summary(self) -> String {
        let method = if self.level == 0 {
            "Store".into()
        } else {
            format!("LZMA2 level {}", self.level)
        };
        let method = if self.solid {
            format!("{method}, solid")
        } else {
            method
        };
        if self.self_extracting {
            format!("{method}, self-extracting for Windows")
        } else {
            method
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
