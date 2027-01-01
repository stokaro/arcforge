//! What a check, a rebuild and a repair of a RAR archive report. They name
//! no type of rars, so a build without RAR has them too.

use std::path::PathBuf;

use serde::Serialize;

/// What a check found one data volume to be.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VolumeCondition {
    /// As the set's recovery volumes record it.
    Intact,
    /// Not in the folder.
    Missing,
    /// In the folder, but not as the recovery volumes record it.
    Damaged,
}

impl VolumeCondition {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Intact => "Intact",
            Self::Missing => "Missing",
            Self::Damaged => "Damaged",
        }
    }
}

/// One data volume of a checked set.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct CheckedVolume {
    /// Where the volume is, or would be when it is missing. JSON gives it
    /// as a display path and its native bytes.
    #[serde(serialize_with = "super::super::inventory::native_path")]
    pub path: PathBuf,
    pub condition: VolumeCondition,
}

/// One recovery volume beside a checked set.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct CheckedRecoveryVolume {
    #[serde(serialize_with = "super::super::inventory::native_path")]
    pub path: PathBuf,
    /// Whether its own checksum matched, so a rebuild can use it.
    pub usable: bool,
    /// Why it cannot be used, when it cannot.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// A pending Mac review keeps the identities of the volumes in the report.
/// These handles belong only to the current operation and are never serialized.
#[cfg(target_os = "macos")]
pub struct VolumeReview {
    pub(super) check: VolumeSetCheck,
    pub(super) source: PathBuf,
    #[cfg(not(arcforge_variant = "unpacker-free"))]
    pub(super) parts: std::sync::Arc<super::super::source::Parts>,
}

#[cfg(target_os = "macos")]
impl VolumeReview {
    pub fn source(&self) -> &std::path::Path {
        &self.source
    }

    pub fn check(&self) -> &VolumeSetCheck {
        &self.check
    }
}

/// A different set needs its own decision before a staging file exists.
#[cfg(target_os = "macos")]
pub enum ReviewedRebuild {
    Revised(VolumeReview),
    Rebuilt(RebuildReport),
}

/// A RAR volume set checked against its recovery volumes.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct VolumeSetCheck {
    /// `rar5` for RAR 5 recovery volumes, `rar3` for those of a RAR 2.9 to
    /// 4 set.
    pub format: &'static str,
    /// Every data volume of the set, in order.
    pub volumes: Vec<CheckedVolume>,
    /// The recovery volumes of the set beside it, usable or not.
    pub recovery_volumes: Vec<CheckedRecoveryVolume>,
    /// Whether the usable recovery volumes can rebuild every missing and
    /// damaged volume: each one rebuilds one volume.
    pub can_rebuild: bool,
}

impl VolumeSetCheck {
    /// The volumes a rebuild writes: the missing and the damaged ones.
    pub fn to_rebuild(&self) -> impl Iterator<Item = &CheckedVolume> {
        self.volumes
            .iter()
            .filter(|volume| volume.condition != VolumeCondition::Intact)
    }

    pub fn usable_recovery_volumes(&self) -> usize {
        self.recovery_volumes
            .iter()
            .filter(|volume| volume.usable)
            .count()
    }

    fn count(&self, condition: VolumeCondition) -> usize {
        self.volumes
            .iter()
            .filter(|volume| volume.condition == condition)
            .count()
    }

    /// One sentence on what the check found, for the CLI and the desktop.
    pub fn summary(&self) -> String {
        let missing = self.count(VolumeCondition::Missing);
        let damaged = self.count(VolumeCondition::Damaged);
        let usable = self.usable_recovery_volumes();
        let volumes = counted(self.volumes.len(), "volume", "volumes");
        let recovery = format!(
            "{usable} of {} usable",
            counted(
                self.recovery_volumes.len(),
                "recovery volume",
                "recovery volumes"
            )
        );
        match (missing, damaged) {
            (0, 0) => format!("All {volumes} are intact; {recovery}."),
            _ => {
                let mut problems = Vec::new();
                if missing > 0 {
                    problems.push(format!("{missing} missing"));
                }
                if damaged > 0 {
                    problems.push(format!("{damaged} damaged"));
                }
                let verdict = if self.can_rebuild {
                    "ArcForge can rebuild them"
                } else {
                    "too few to rebuild them, as each rebuilds one volume"
                };
                format!(
                    "Of {volumes}, {}; {recovery}, {verdict}.",
                    problems.join(" and ")
                )
            }
        }
    }
}

pub(super) fn counted(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// What a rebuild found and wrote.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RebuildReport {
    pub check: VolumeSetCheck,
    /// The volumes written, in order; none when every volume was intact.
    #[serde(serialize_with = "super::super::inventory::native_paths")]
    pub written: Vec<PathBuf>,
    pub bytes: u64,
    pub post_commit_warnings: Vec<String>,
}

/// What a repair from a recovery record wrote.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RepairReport {
    #[serde(serialize_with = "super::super::inventory::native_path")]
    pub source: PathBuf,
    #[serde(serialize_with = "super::super::inventory::native_path")]
    pub destination: PathBuf,
    pub bytes: u64,
    /// Whether the recovery record found damage and repaired it.
    pub data_repaired: bool,
    /// Whether a damaged recovery record was written again.
    pub recovery_record_rebuilt: bool,
    /// Whether the end of the archive was written again.
    pub end_record_rebuilt: bool,
    pub post_commit_warnings: Vec<String>,
}

impl RepairReport {
    /// One sentence on what the repair did.
    pub fn summary(&self) -> String {
        let mut done = Vec::new();
        if self.data_repaired {
            done.push("repaired damaged data");
        }
        if self.recovery_record_rebuilt {
            done.push("rebuilt the recovery record");
        }
        if self.end_record_rebuilt {
            done.push("rebuilt the end of the archive");
        }
        if done.is_empty() {
            "The recovery record found no damage; the copy is the same as the archive.".into()
        } else {
            let mut sentence = done.join(" and ");
            if let Some(first) = sentence.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            format!("{sentence}; the repaired copy checks out against its recovery record.")
        }
    }
}
