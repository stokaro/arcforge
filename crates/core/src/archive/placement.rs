//! Decisions for extraction outputs whose path already exists in the
//! destination, and the names that Keep Both chooses.
//!
//! The functions here only look at a directory through a handle and never
//! follow a link: a link is an existing item of its own, never the folder or
//! file it points to.

use std::io;
use std::time::{SystemTime, UNIX_EPOCH};

use cap_std::fs::Dir;
use serde::Serialize;

use super::{ArchiveError, ModifiedTime};

/// What to do with an output whose path already exists.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictChoice {
    /// Refuse to start while the path exists.
    #[default]
    Stop,
    /// Leave the existing item and do not write this output.
    Skip,
    /// Replace an existing file, link or special file. A folder is never
    /// replaced.
    Replace,
    /// Write under a new name: "name 2.txt" on macOS, "name (2).txt" on
    /// Windows and Linux.
    KeepBoth,
    /// Replace an existing file only when the archive's copy is newer.
    KeepNewer,
    /// Write into the existing folder.
    Merge,
}

impl ConflictChoice {
    /// The choices that make sense for a file output.
    pub fn applies_to_files(self) -> bool {
        self != Self::Merge
    }

    /// The choices that make sense for a folder output.
    pub fn applies_to_folders(self) -> bool {
        !matches!(self, Self::Replace | Self::KeepNewer)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Stop => "stop",
            Self::Skip => "skip",
            Self::Replace => "replace",
            Self::KeepBoth => "keep-both",
            Self::KeepNewer => "keep-newer",
            Self::Merge => "merge",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "stop" => Self::Stop,
            "skip" => Self::Skip,
            "replace" => Self::Replace,
            "keep-both" => Self::KeepBoth,
            "keep-newer" => Self::KeepNewer,
            "merge" => Self::Merge,
            _ => return None,
        })
    }
}

/// The kind of item that already exists at an output path.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExistingKind {
    File,
    Directory,
    /// A symbolic link, or on Windows a junction or other name-surrogate
    /// reparse point. It is never followed.
    Link,
    /// A FIFO, socket or device node.
    Other,
}

/// The object shown in a Mac conflict review. A pathname and a timestamp
/// alone cannot identify the file the user approved.
#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ObservedTarget {
    device: u64,
    inode: u64,
    changed: (i64, i64),
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub kind: ExistingKind,
}

#[cfg(target_os = "macos")]
impl ObservedTarget {
    pub(super) fn matches(self, other: Self) -> bool {
        // Merging a folder can change its own times and length as children
        // arrive. Those children have independent decisions.
        self == other
            || (self.kind == ExistingKind::Directory
                && self.kind == other.kind
                && self.device == other.device
                && self.inode == other.inode)
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Existing {
    pub kind: ExistingKind,
    pub modified: Option<SystemTime>,
    #[cfg(target_os = "macos")]
    pub observed: ObservedTarget,
}

/// The item named `name` in `directory`, without following a link.
pub(super) fn probe(directory: &Dir, name: &str) -> io::Result<Option<Existing>> {
    match directory.symlink_metadata(super::native_names::native(name)) {
        Ok(metadata) => {
            let file_type = metadata.file_type();
            let kind = if file_type.is_symlink() {
                ExistingKind::Link
            } else if file_type.is_dir() {
                ExistingKind::Directory
            } else if file_type.is_file() {
                ExistingKind::File
            } else {
                ExistingKind::Other
            };
            let modified = metadata.modified().ok().map(|time| time.into_std());
            Ok(Some(Existing {
                kind,
                modified,
                #[cfg(target_os = "macos")]
                observed: {
                    use cap_std::fs::MetadataExt;
                    ObservedTarget {
                        device: metadata.dev(),
                        inode: metadata.ino(),
                        changed: (metadata.ctime(), metadata.ctime_nsec()),
                        size: metadata.len(),
                        modified,
                        kind,
                    }
                },
            }))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Why an output was not written.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SkipReason {
    /// The policy or the choice for this path is Skip.
    Chosen,
    /// Keep Newer kept an existing file that is as new as the archive's copy
    /// or newer.
    NotNewer,
    /// Keep Newer could not compare the times, so the existing item stays.
    TimeUnknown,
    /// A folder above this output was skipped or could not be used.
    InSkippedFolder,
    /// A flat extraction, or Skip Empty Folders, leaves out this folder.
    Layout,
    /// A flat extraction gives an earlier entry the same name, or this is
    /// another record of a folder that is written once.
    Duplicate,
    /// A link's target is absolute or leads out of the destination. The
    /// link is not created and nothing is written in its place.
    LinkTargetOutside,
    /// A link's target cannot be written safely: not a portable path, a
    /// `..` after a folder name, or not text. A warning gives the reason.
    LinkTargetUnsupported,
    /// The system refused to create the link, for example a symbolic link
    /// on Windows without Developer Mode. A warning gives the reason.
    LinkNotCreated,
    /// The path leads out of the destination with `..`, or is longer or deeper
    /// than an extraction writes. A warning gives the reason.
    UnsafePath,
    /// A device, FIFO or socket, which extraction never creates.
    SpecialFile,
    /// An entry of a type that has no file to create, such as a Solaris
    /// ACL or a GNU volume header in a TAR.
    UnknownType,
    /// The archive lists the member but its data cannot be read. The
    /// entry warning describes the unsupported format or representation.
    NotRead,
    /// The data of the member is damaged. A file or link is not written, and
    /// a folder is created without its record. A warning gives the reason.
    Damaged,
    /// A hard link whose file is not in the archive, or names a folder or
    /// a device.
    LinkUnresolved,
    /// A later entry of an archive that replaces earlier copies, such as a
    /// TAR appended to with `tar -r`, has the same path. The later entry
    /// is extracted, as `tar` does.
    Superseded,
    /// A folder under `__MACOSX` that held only AppleDouble members, which
    /// are applied as macOS metadata or left out rather than written.
    MacMetadataFolder,
}

impl SkipReason {
    /// Whether an entry with this reason was asked for and is not in the
    /// result. The others are what the user chose to leave out, or an entry
    /// whose place another record of the same item has.
    pub const fn is_missing(self) -> bool {
        match self {
            Self::LinkTargetOutside
            | Self::LinkTargetUnsupported
            | Self::LinkNotCreated
            | Self::LinkUnresolved
            | Self::UnsafePath
            | Self::SpecialFile
            | Self::UnknownType
            | Self::NotRead
            | Self::Damaged => true,
            Self::Chosen
            | Self::NotNewer
            | Self::TimeUnknown
            | Self::InSkippedFolder
            | Self::Layout
            | Self::Duplicate
            | Self::Superseded
            | Self::MacMetadataFolder => false,
        }
    }
}

/// Why an output stops the extraction until it gets another choice.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockReason {
    /// The choice is Stop and an item that the output could merge with or
    /// replace exists at the path.
    Exists,
    /// A folder exists where a file goes. Folders are never replaced.
    FolderInTheWay,
    /// A file, link or special file exists where a folder goes.
    NotAFolder,
    /// The archive being extracted, or another name for the same file, is at
    /// the path. It is never replaced.
    SourceArchive,
    /// The choice replaces the existing item, which needs a private stage on
    /// the destination's mount, and no folder there can hold one safely.
    /// Skip or Keep Both resolve it. A warning names the folder and says
    /// why each candidate was refused.
    StageUnavailable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Decision {
    Merge,
    Replace,
    KeepBoth,
    Skip(SkipReason),
    Blocked(BlockReason),
}

/// Apply `choice` to an output whose path holds `existing`.
pub(super) fn decide(
    choice: ConflictChoice,
    directory: bool,
    existing: &Existing,
    archive_time: ModifiedTime,
) -> Decision {
    use ConflictChoice as C;
    // Stop reports what is in the way, so a list can offer only the choices
    // that resolve it.
    match choice {
        C::Skip => return Decision::Skip(SkipReason::Chosen),
        C::KeepBoth => return Decision::KeepBoth,
        _ => {}
    }
    if directory {
        return match (existing.kind, choice) {
            (ExistingKind::Directory, C::Merge) => Decision::Merge,
            (ExistingKind::Directory, _) => Decision::Blocked(BlockReason::Exists),
            _ => Decision::Blocked(BlockReason::NotAFolder),
        };
    }
    match (existing.kind, choice) {
        (ExistingKind::Directory, _) => Decision::Blocked(BlockReason::FolderInTheWay),
        (_, C::Stop) => Decision::Blocked(BlockReason::Exists),
        (_, C::Replace) => Decision::Replace,
        (ExistingKind::File, C::KeepNewer) => {
            match archive_is_newer(archive_time, existing.modified) {
                Some(true) => Decision::Replace,
                Some(false) => Decision::Skip(SkipReason::NotNewer),
                None => Decision::Skip(SkipReason::TimeUnknown),
            }
        }
        // A link's own time says nothing about the item it names.
        (_, C::KeepNewer) => Decision::Skip(SkipReason::TimeUnknown),
        _ => Decision::Blocked(BlockReason::Exists),
    }
}

/// File system and archive times closer than this are treated as equal: FAT
/// and MS-DOS times count in steps of two seconds.
pub(super) const TIME_PRECISION: i64 = 2;
/// The range of real time-zone offsets, which an MS-DOS time does not record.
const EAST_OF_UTC: i64 = 14 * 3_600;
const WEST_OF_UTC: i64 = 12 * 3_600;

/// Whether the archive's copy is newer than an existing file modified at
/// `existing`. `None` means the times cannot be compared: one is missing, or
/// the archive has only an MS-DOS time, which has no time zone, and the two
/// times are within a day of each other.
pub(super) fn archive_is_newer(time: ModifiedTime, existing: Option<SystemTime>) -> Option<bool> {
    let existing = unix_seconds(existing?)?;
    if let Some(archive) = time.utc_seconds {
        return Some(archive - existing > TIME_PRECISION);
    }
    let local = time.dos_seconds?;
    if local - EAST_OF_UTC - existing > TIME_PRECISION {
        Some(true)
    } else if local + WEST_OF_UTC - existing <= TIME_PRECISION {
        Some(false)
    } else {
        None
    }
}

/// Whether a disk file modified at `disk` is newer than the archive's copy.
/// `None` means the times cannot be compared, by the rule of
/// [`archive_is_newer`]: an MS-DOS time within a day of the disk time could
/// be either side of it.
pub(super) fn disk_is_newer(time: ModifiedTime, disk: Option<SystemTime>) -> Option<bool> {
    let disk = unix_seconds(disk?)?;
    if let Some(archive) = time.utc_seconds {
        return Some(disk - archive > TIME_PRECISION);
    }
    let local = time.dos_seconds?;
    if disk - (local + WEST_OF_UTC) > TIME_PRECISION {
        Some(true)
    } else if disk - (local - EAST_OF_UTC) <= TIME_PRECISION {
        Some(false)
    } else {
        None
    }
}

pub(super) fn unix_seconds(time: SystemTime) -> Option<i64> {
    match time.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_secs()).ok(),
        Err(before) => i64::try_from(before.duration().as_secs())
            .ok()
            .map(|seconds| -seconds),
    }
}

/// The highest number Keep Both tries before it gives up.
pub(super) const MAX_KEEP_BOTH: u32 = 9_999;

/// The name Keep Both gives the `number`th copy of `name`, in the style of
/// the platform file manager: "report 2.txt" in Finder, "report (2).txt" in
/// Explorer and the Linux file managers. A folder name keeps its dots.
pub(super) fn keep_both_name(name: &str, number: u32, directory: bool) -> String {
    if cfg!(target_os = "macos") {
        let (stem, extension) = stem_and_extension(name, directory);
        format!("{stem} {number}{extension}")
    } else {
        numbered_name(name, number, directory)
    }
}

/// The name that ArcForge gives when `name` is taken, the same on every
/// system: "report (1).txt". The numbers start at one.
pub(super) fn numbered_name(name: &str, number: u32, directory: bool) -> String {
    let (stem, extension) = stem_and_extension(name, directory);
    format!("{stem} ({number}){extension}")
}

fn stem_and_extension(name: &str, directory: bool) -> (&str, &str) {
    match name.rfind('.') {
        Some(dot) if !directory && dot > 0 => name.split_at(dot),
        _ => (name, ""),
    }
}

/// The first Keep Both name for `name` in `directory` that `free` accepts
/// and that does not exist. `free` rejects names that other outputs use.
/// `base` is what is left of `name` where the number has no room.
pub(super) fn keep_both_candidate(
    directory: &Dir,
    (name, base): (&str, &str),
    is_directory: bool,
    mut free: impl FnMut(&str) -> bool,
) -> Result<String, ArchiveError> {
    for number in 2..=MAX_KEEP_BOTH {
        let candidate = keep_both_name(base, number, is_directory);
        if free(&candidate) && probe(directory, &candidate)?.is_none() {
            return Ok(candidate);
        }
    }
    Err(ArchiveError::Unsupported(format!(
        "no free name to keep both copies of {name}"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn at(seconds: i64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds as u64)
    }

    #[test]
    fn keep_both_names_follow_the_platform_file_manager() {
        let expected = if cfg!(target_os = "macos") {
            ["report 2.txt", "archive.tar 3.gz", ".profile 2", "v1.2 2"]
        } else {
            [
                "report (2).txt",
                "archive.tar (3).gz",
                ".profile (2)",
                "v1.2 (2)",
            ]
        };
        assert_eq!(keep_both_name("report.txt", 2, false), expected[0]);
        assert_eq!(keep_both_name("archive.tar.gz", 3, false), expected[1]);
        assert_eq!(keep_both_name(".profile", 2, false), expected[2]);
        assert_eq!(keep_both_name("v1.2", 2, true), expected[3]);
    }

    #[test]
    fn a_name_that_arcforge_changes_has_one_style_on_every_system() {
        for (name, directory, expected) in [
            ("report.txt", false, "report (1).txt"),
            ("archive.tar.gz", false, "archive.tar (1).gz"),
            (".profile", false, ".profile (1)"),
            ("v1.2", true, "v1.2 (1)"),
        ] {
            assert_eq!(numbered_name(name, 1, directory), expected);
        }
    }

    #[test]
    fn keep_newer_compares_utc_times_and_refuses_to_guess_a_time_zone() {
        let day = 86_400;
        let existing = Some(at(1_000 * day));
        let utc = |seconds| ModifiedTime {
            utc_seconds: Some(seconds),
            dos_seconds: None,
        };
        let dos = |seconds| ModifiedTime {
            utc_seconds: None,
            dos_seconds: Some(seconds),
        };
        let now = 1_000 * day;
        assert_eq!(archive_is_newer(utc(now + 3), existing), Some(true));
        // Within the two-second precision the copies count as equally new.
        assert_eq!(archive_is_newer(utc(now + 2), existing), Some(false));
        assert_eq!(archive_is_newer(utc(now - 60), existing), Some(false));
        // An MS-DOS time may be in any zone from UTC-12 to UTC+14.
        assert_eq!(archive_is_newer(dos(now + day), existing), Some(true));
        assert_eq!(archive_is_newer(dos(now - day), existing), Some(false));
        assert_eq!(archive_is_newer(dos(now + 3_600), existing), None);
        assert_eq!(archive_is_newer(dos(now - 3_600), existing), None);
        assert_eq!(archive_is_newer(ModifiedTime::default(), existing), None);
        assert_eq!(archive_is_newer(utc(now + day), None), None);
    }

    #[test]
    fn decisions_never_replace_a_folder_or_follow_a_link() {
        let item = |kind| Existing {
            kind,
            modified: Some(at(0)),
            #[cfg(target_os = "macos")]
            observed: ObservedTarget {
                device: 1,
                inode: 1,
                changed: (0, 0),
                size: 0,
                modified: Some(at(0)),
                kind,
            },
        };
        let newer = ModifiedTime {
            utc_seconds: Some(1_000_000),
            dos_seconds: None,
        };
        use ConflictChoice as C;
        use ExistingKind as K;
        let cases = [
            (
                C::Replace,
                false,
                K::Directory,
                Decision::Blocked(BlockReason::FolderInTheWay),
            ),
            (
                C::KeepNewer,
                false,
                K::Directory,
                Decision::Blocked(BlockReason::FolderInTheWay),
            ),
            (C::Replace, false, K::Link, Decision::Replace),
            (
                C::KeepNewer,
                false,
                K::Link,
                Decision::Skip(SkipReason::TimeUnknown),
            ),
            (C::KeepNewer, false, K::File, Decision::Replace),
            (C::Merge, true, K::Directory, Decision::Merge),
            (
                C::Merge,
                true,
                K::Link,
                Decision::Blocked(BlockReason::NotAFolder),
            ),
            (
                C::Merge,
                true,
                K::File,
                Decision::Blocked(BlockReason::NotAFolder),
            ),
            (
                C::Stop,
                true,
                K::Directory,
                Decision::Blocked(BlockReason::Exists),
            ),
            (
                C::Stop,
                false,
                K::File,
                Decision::Blocked(BlockReason::Exists),
            ),
            (
                C::Stop,
                false,
                K::Directory,
                Decision::Blocked(BlockReason::FolderInTheWay),
            ),
            (
                C::Stop,
                true,
                K::File,
                Decision::Blocked(BlockReason::NotAFolder),
            ),
            (
                C::Stop,
                true,
                K::Link,
                Decision::Blocked(BlockReason::NotAFolder),
            ),
            (C::Skip, true, K::File, Decision::Skip(SkipReason::Chosen)),
            (C::KeepBoth, false, K::Directory, Decision::KeepBoth),
        ];
        for (choice, directory, kind, expected) in cases {
            assert_eq!(
                decide(choice, directory, &item(kind), newer),
                expected,
                "{choice:?} {directory} {kind:?}"
            );
        }
    }
}
