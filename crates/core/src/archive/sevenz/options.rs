//! The choices of a new 7z archive. They name no type of sevenz-rust2, so a
//! build without 7z has them too.

use std::ops::RangeInclusive;

use crate::archive::preset::PresetSetting;
use serde::Serialize;

use super::super::metadata_policy::{
    MetadataAction, MetadataField, MetadataOperation, MetadataPolicy, MetadataRule,
    MetadataRuleGroup, MetadataScope,
};

pub const SEVENZ_LEVELS: RangeInclusive<u8> = 0..=9;
pub const SEVENZ_DEFAULT_LEVEL: u8 = 5;
/// Only powers of two in this range have a selectable dictionary limit.
pub const SEVENZ_DICTIONARIES: RangeInclusive<u64> = 4096..=16 * 1024 * 1024;
/// The smallest dictionary for more data than fits in it. A smaller choice is
/// taken as this one.
const LEAST_DICTIONARY: u64 = 64 * 1024;
/// Maximum compression workers for one stream.
pub const SEVENZ_THREADS: RangeInclusive<u8> = 1..=4;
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
    /// Maximum LZMA2 dictionary in bytes. The level sets the default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dictionary_size: Option<u64>,
    /// Maximum worker count for one LZMA2 stream. The default is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub threads: Option<u8>,
    /// Group whole files up to this many bytes, or 256 MiB by default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub solid_block_size: Option<u64>,
    /// Write a self-extracting archive for Windows: the program the Windows
    /// package carries, then the 7z (#120). The new file is a `.exe`.
    pub self_extracting: bool,
    /// Use the x64 program even when creating the archive on Arm64.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub sfx_x64: bool,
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
            dictionary_size: None,
            threads: None,
            solid_block_size: None,
            self_extracting: false,
            sfx_x64: false,
        }
    }

    /// One validation path for typed calls, the CLI and saved profiles.
    pub fn tuning_problems(self) -> impl Iterator<Item = (PresetSetting, &'static str)> {
        use PresetSetting as S;
        let stored = self.level == 0;
        [
            (self.sfx_x64 && !self.self_extracting).then_some((S::Format, "An x64 extraction program requires a self-extracting archive")),
            (!SEVENZ_LEVELS.contains(&self.level)).then_some((S::Level, "7z level must be 0 through 9")),
            self.dictionary_size.and_then(|size| {
                if stored {
                    Some((S::DictionarySize, "Stored files have no dictionary. Choose a 7z level from 1 through 9"))
                } else if !size.is_power_of_two() || !SEVENZ_DICTIONARIES.contains(&size) {
                    Some((S::DictionarySize, "Use a power of two from 4 KiB through 16 MiB for the 7z dictionary"))
                } else {
                    None
                }
            }),
            self.threads.and_then(|count| {
                if stored {
                    Some((S::Threads, "Stored files have no compression threads. Choose a 7z level from 1 through 9"))
                } else if !SEVENZ_THREADS.contains(&count) {
                    Some((S::Threads, "Choose 1 through 4 compression threads for 7z"))
                } else {
                    None
                }
            }),
            self.solid_block_size.and_then(|size| {
                if !self.solid {
                    Some((S::SolidBlockSize, "Turn on solid mode before choosing a 7z block size"))
                } else if !(1..=SOLID_BLOCK_BYTES).contains(&size) {
                    Some((S::SolidBlockSize, "Choose a 7z block size from 1 byte through 256 MiB"))
                } else {
                    None
                }
            }),
        ].into_iter().flatten()
    }

    pub(in crate::archive) fn worker_count(self) -> u8 {
        self.threads.unwrap_or(1)
    }

    pub(in crate::archive) fn block_bytes(self) -> u64 {
        self.solid_block_size.unwrap_or(SOLID_BLOCK_BYTES)
    }

    /// The level-dependent ceiling preserves the original automatic policy.
    /// Each power of two has an exact LZMA2 property in the archive header.
    pub(in crate::archive) fn dictionary_bytes(self, bytes: u64) -> u32 {
        let maximum = self
            .dictionary_size
            .unwrap_or_else(|| 1_u64 << (u32::from(self.level) + 15));
        if bytes > maximum {
            // LZMA2 stores data that does not compress in chunks of 64 KiB,
            // and the encoder needs a window of that size for them.
            return maximum.max(LEAST_DICTIONARY) as u32;
        }
        // All the data is in the window. An encoder clears its tables for
        // each block, so a small file gets a small dictionary.
        bytes.max(*SEVENZ_DICTIONARIES.start()).next_power_of_two() as u32
    }

    /// The parallel writer sets its minimum chunk size from the level
    /// before the per-block dictionary adjustment. Account for both here.
    #[cfg(not(arcforge_variant = "unpacker-free"))]
    pub(in crate::archive) fn chunk_bytes(self) -> Option<u64> {
        (self.worker_count() > 1).then(|| {
            let preset = lzma_rust2::LzmaOptions::with_preset(self.level.into());
            u64::from(
                preset
                    .dict_size
                    .max(self.dictionary_bytes(u64::MAX))
                    .max(1 << 20),
            )
        })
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
        if self.sfx_x64 {
            format!("{method}, self-extracting for Windows x64")
        } else if self.self_extracting {
            let cpu = if cfg!(target_arch = "aarch64") {
                "Arm64"
            } else {
                "x64"
            };
            format!("{method}, self-extracting for Windows {cpu}")
        } else {
            method
        }
    }
}

pub(super) const SEVENZ_PERMISSIONS: MetadataRule = MetadataRule {
    field: MetadataField::Permissions,
    action: MetadataAction::Transform,
    description: if cfg!(unix) {
        "Store Unix permission bits, at most 0777, above the attributes of Windows, as 7-Zip does."
    } else {
        "Store the attributes of Windows and, above them, a portable mode based on the read-only flag, as in a ZIP."
    },
};

pub const SEVENZ_CREATE_POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Create,
    "7z stores files and folders with their modification times and basic permissions. Links, ownership, ACLs, extended attributes and other times are not stored.",
    &[MetadataRuleGroup {
        scope: MetadataScope::DiskInputs,
        rules: &[
            MetadataRule {
                field: MetadataField::ModificationTime,
                action: MetadataAction::Preserve,
                description: "Store the recorded modification time where 7z can represent it.",
            },
            SEVENZ_PERMISSIONS,
            MetadataRule {
                field: MetadataField::LinksAndSpecialFiles,
                action: MetadataAction::Unsupported,
                description: "Only regular files and directories can be written.",
            },
        ],
    }],
);
