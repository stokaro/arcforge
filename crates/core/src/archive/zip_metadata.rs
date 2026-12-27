//! Metadata a disk input can contribute to a ZIP record.

use cap_std::fs::Metadata;
use std::fmt;
use std::time::SystemTime;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::Serialize;

pub(super) mod policy;

pub(super) const UTC_DATE_FORMAT: &str = "%Y-%m-%d %H:%M:%S UTC";

/// The modification time a ZIP writer can encode for a disk input.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ZipInputTime {
    /// The time in UTC, in an extended timestamp, or in an NTFS field when
    /// it is before 1970 or after January 2038.
    Utc {
        utc_seconds: i64,
        /// Whether the DOS fields hold this time too. They get the nearest one
        /// that they can hold otherwise.
        has_dos_date: bool,
    },
    /// The source supplied a time beyond the writer's supported fields, such
    /// as one before 1601. The nearest one that the DOS fields can hold is
    /// written.
    UnsupportedRange,
    Unknown,
}

impl fmt::Display for ZipInputTime {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Utc {
                utc_seconds,
                has_dos_date,
            } => {
                let date = Timestamp::from_second(utc_seconds).map_err(|_| fmt::Error)?;
                write!(
                    output,
                    "Modification time {}",
                    date.strftime(UTC_DATE_FORMAT)
                )?;
                if !has_dos_date {
                    output.write_str(" only")?;
                }
                Ok(())
            }
            Self::UnsupportedRange => output.write_str(
                "Modification time outside the supported ZIP range, the nearest one is written",
            ),
            Self::Unknown => output.write_str("Modification time unavailable on disk"),
        }
    }
}

/// The permission evidence available on the input filesystem.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, serde::Deserialize)]
#[serde(tag = "source", rename_all = "snake_case")]
pub enum ZipInputPermissions {
    PosixMode { mode: u32 },
    ReadOnlyAttribute { read_only: bool },
}

impl ZipInputPermissions {
    pub(super) fn capture(metadata: &Metadata) -> Self {
        #[cfg(unix)]
        {
            use cap_std::fs::PermissionsExt;
            Self::PosixMode {
                mode: metadata.permissions().mode() & 0o7777,
            }
        }
        #[cfg(not(unix))]
        {
            Self::ReadOnlyAttribute {
                read_only: metadata.permissions().readonly(),
            }
        }
    }

    pub(super) fn stored_mode(self, directory: bool) -> u32 {
        match self {
            Self::PosixMode { mode } => mode & 0o777,
            Self::ReadOnlyAttribute { read_only } => {
                let base = if directory { 0o755 } else { 0o644 };
                if read_only { base & !0o222 } else { base }
            }
        }
    }
}

/// The disk metadata reviewed by the caller before writing an entry.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct ZipInputMetadata {
    pub modification_time: ZipInputTime,
    /// The portable mode projected from the disk input. A rewrite that
    /// retains a non-Unix legacy creator applies only its read-only bit.
    pub disk_mode: u32,
    pub permissions: ZipInputPermissions,
}

impl fmt::Display for ZipInputMetadata {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(output, "{}", self.modification_time)?;
        match self.permissions {
            ZipInputPermissions::PosixMode { mode } if mode == self.disk_mode => {
                write!(output, " · Keep disk mode {mode:04o}")
            }
            _ => write!(
                output,
                " · {} · ZIP mode {:04o}",
                self.permission_evidence(),
                self.disk_mode,
            ),
        }
    }
}

impl ZipInputMetadata {
    pub(super) fn permission_evidence(self) -> std::borrow::Cow<'static, str> {
        match self.permissions {
            ZipInputPermissions::PosixMode { mode } => format!("Disk mode {mode:04o}").into(),
            ZipInputPermissions::ReadOnlyAttribute { read_only: true } => {
                "Disk read-only flag is set".into()
            }
            ZipInputPermissions::ReadOnlyAttribute { read_only: false } => {
                "Disk read-only flag is clear".into()
            }
        }
    }
}

/// How the output ZIP records permissions for a replaced entry.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ZipReplacementPermissions {
    UnixMode { mode: u32 },
    ReadOnlyFlag { read_only: bool },
}

/// Changes to the old ZIP metadata caused by replacing a payload from disk.
/// Filename and comment edits are planned separately.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ZipReplacementMetadata {
    pub permissions: ZipReplacementPermissions,
    pub discarded_local_extra_fields: Vec<u16>,
    pub discarded_central_extra_fields: Vec<u16>,
}

impl fmt::Display for ZipReplacementMetadata {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.permissions {
            ZipReplacementPermissions::UnixMode { mode } => {
                write!(output, "Stored mode {mode:04o}")?
            }
            ZipReplacementPermissions::ReadOnlyFlag { read_only } => {
                output.write_str(if read_only {
                    "Sets the read-only flag"
                } else {
                    "Clears the read-only flag"
                })?
            }
        }
        for (fields, header) in [
            (&self.discarded_local_extra_fields, "local"),
            (&self.discarded_central_extra_fields, "central"),
        ] {
            if let Some((first, remaining)) = fields.split_first() {
                write!(output, " · Drops old {header} ZIP fields ")?;
                write_extra_label(output, *first)?;
                for &id in remaining {
                    output.write_str(", ")?;
                    write_extra_label(output, id)?;
                }
            }
        }
        Ok(())
    }
}

fn write_extra_label(output: &mut fmt::Formatter<'_>, id: u16) -> fmt::Result {
    let label = match id {
        0x000a => "NTFS times",
        0x5455 => "extended times",
        0x5855 => "Unix times and ownership",
        0x7855 | 0x7875 => "Unix ownership",
        _ => return write!(output, "{id:#06x}"),
    };
    write!(output, "{label} ({id:#06x})")
}

/// The moment that an extra field records in UTC.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum UtcTime {
    /// Seconds since 1970 in the nonnegative signed range that readers accept
    /// for 0x5455.
    Extended(u32),
    /// Steps of 100 nanoseconds since 1601, for a time outside that range
    /// (#1153). ArcForge and 7-Zip read the NTFS field.
    Ntfs(u64),
}

/// 100-nanosecond steps in a second, and from 1601 to 1970.
const TICKS: i128 = 10_000_000;
const UNIX_EPOCH_TICKS: i128 = 11_644_473_600 * TICKS;

impl UtcTime {
    fn of(timestamp: Timestamp) -> Option<Self> {
        let nanos = timestamp.as_nanosecond();
        if nanos >= 0
            && let Ok(seconds) = i32::try_from(timestamp.as_second())
        {
            return u32::try_from(seconds).ok().map(Self::Extended);
        }
        // Zero is no time in this field.
        u64::try_from(nanos.div_euclid(100) + UNIX_EPOCH_TICKS)
            .ok()
            .filter(|&ticks| ticks != 0)
            .map(Self::Ntfs)
    }
}

/// The fields written by creation and rewrite. The DOS fields are 0 for a
/// time that nobody knows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct EntryTime {
    pub(super) dos_time: u16,
    pub(super) dos_date: u16,
    /// The DOS fields hold the nearest time that they can, not this one.
    nearest: bool,
    utc: Option<UtcTime>,
}

impl EntryTime {
    /// The start of 1980, the first time that the DOS fields hold, for an
    /// entry whose time nobody knows.
    pub(super) const EARLIEST: Self = Self {
        dos_time: 0,
        dos_date: 1 << 5 | 1,
        nearest: false,
        utc: None,
    };

    /// 23:59:58 on the last day of 2107, the last one.
    const LATEST: Self = Self {
        dos_time: 23 << 11 | 59 << 5 | 29,
        dos_date: 127 << 9 | 12 << 5 | 31,
        nearest: false,
        utc: None,
    };

    pub(super) fn from_modified(modified: Option<SystemTime>, zone: &TimeZone) -> Self {
        let Some(modified) = modified else {
            return Self {
                dos_time: 0,
                dos_date: 0,
                nearest: false,
                utc: None,
            };
        };
        // A date of 0 is no date: some programs refuse the archive for it.
        let Ok(timestamp) = Timestamp::try_from(modified) else {
            return Self {
                nearest: true,
                ..if modified < SystemTime::UNIX_EPOCH {
                    Self::EARLIEST
                } else {
                    Self::LATEST
                }
            };
        };
        let local = zone.to_datetime(timestamp);
        let fields = dos_fields(
            i64::from(local.year()),
            i64::from(local.month()),
            i64::from(local.day()),
            i64::from(local.hour()),
            i64::from(local.minute()),
            i64::from(local.second()),
        );
        let (dos_time, dos_date) = fields.unwrap_or(if local.year() < 1980 {
            (Self::EARLIEST.dos_time, Self::EARLIEST.dos_date)
        } else {
            (Self::LATEST.dos_time, Self::LATEST.dos_date)
        });
        Self {
            dos_time,
            dos_date,
            nearest: fields.is_none(),
            utc: UtcTime::of(timestamp),
        }
    }

    pub(super) fn dos_datetime(self) -> (u16, u16) {
        (self.dos_date, self.dos_time)
    }

    pub(super) fn utc_seconds(self) -> Option<i64> {
        self.utc.map(|time| match time {
            UtcTime::Extended(seconds) => i64::from(seconds),
            UtcTime::Ntfs(ticks) => (i128::from(ticks) - UNIX_EPOCH_TICKS).div_euclid(TICKS) as i64,
        })
    }

    /// Whether the DOS fields hold this time and not the nearest one.
    pub(super) fn has_dos_date(self) -> bool {
        self.dos_date != 0 && !self.nearest
    }

    pub(super) fn preview(self, disk_time_exists: bool) -> ZipInputTime {
        if let Some(utc_seconds) = self.utc_seconds() {
            ZipInputTime::Utc {
                utc_seconds,
                has_dos_date: self.has_dos_date(),
            }
        } else if disk_time_exists {
            ZipInputTime::UnsupportedRange
        } else {
            ZipInputTime::Unknown
        }
    }

    /// The extra field with the exact time, if any: 0x5455 with only the
    /// modification time, or NTFS (0x000a). That one has a place for the times
    /// of the last access and of the creation, which get the same value.
    pub(super) fn extra(&self) -> Vec<u8> {
        match self.utc {
            None => Vec::new(),
            Some(UtcTime::Extended(seconds)) => {
                let mut extra = Vec::with_capacity(9);
                extra.extend_from_slice(&0x5455_u16.to_le_bytes());
                extra.extend_from_slice(&5_u16.to_le_bytes());
                extra.push(1);
                extra.extend_from_slice(&seconds.to_le_bytes());
                extra
            }
            Some(UtcTime::Ntfs(ticks)) => {
                let mut extra = Vec::with_capacity(36);
                extra.extend_from_slice(&0x000a_u16.to_le_bytes());
                extra.extend_from_slice(&32_u16.to_le_bytes());
                extra.extend_from_slice(&[0; 4]);
                // Attribute 1 has the three times.
                extra.extend_from_slice(&1_u16.to_le_bytes());
                extra.extend_from_slice(&24_u16.to_le_bytes());
                for _ in 0..3 {
                    extra.extend_from_slice(&ticks.to_le_bytes());
                }
                extra
            }
        }
    }
}

/// Whether the DOS fields cannot hold the time `utc_seconds` in any time zone.
/// What they have beside it is only the nearest one then.
pub(super) fn is_outside_dos(utc_seconds: i64) -> bool {
    const DAY: i64 = 86_400;
    // From 1 January 1980 to the end of 2107.
    !(315_532_800 - DAY..4_354_819_200 + DAY).contains(&utc_seconds)
}

/// MS-DOS time and date for a civil timestamp, `None` when its local year is
/// outside the representable 1980–2107 range.
fn dos_fields(
    year: i64,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    second: i64,
) -> Option<(u16, u16)> {
    if !(1980..=2107).contains(&year) {
        return None;
    }
    let time = (hour << 11) | (minute << 5) | (second / 2);
    let date = ((year - 1980) << 9) | (month << 5) | day;
    Some((time as u16, date as u16))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_projections_label_the_evidence_and_the_stored_mode() {
        for (permissions, directory, stored, source) in [
            (
                ZipInputPermissions::PosixMode { mode: 0o4755 },
                false,
                0o755,
                "Disk mode 4755",
            ),
            (
                ZipInputPermissions::ReadOnlyAttribute { read_only: true },
                false,
                0o444,
                "Disk read-only flag is set",
            ),
            (
                ZipInputPermissions::ReadOnlyAttribute { read_only: false },
                true,
                0o755,
                "Disk read-only flag is clear",
            ),
        ] {
            let disk_mode = permissions.stored_mode(directory);
            assert_eq!(disk_mode, stored);
            let metadata = ZipInputMetadata {
                modification_time: ZipInputTime::Unknown,
                disk_mode,
                permissions,
            };
            let description = metadata.to_string();
            assert!(description.contains(source), "{description}");
            assert!(
                description.contains(&format!("ZIP mode {stored:04o}")),
                "{description}"
            );
        }
    }

    /// The NTFS field as a reader finds it: the time in whole seconds and the
    /// ticks of 100 nanoseconds of each of the three times.
    #[test]
    fn a_time_that_the_extended_timestamp_cannot_hold_goes_into_the_ntfs_field() {
        use std::time::{Duration, UNIX_EPOCH};
        let before = |seconds, nanos| UNIX_EPOCH - Duration::new(seconds, nanos);
        let after = |seconds, nanos| UNIX_EPOCH + Duration::new(seconds, nanos);
        let zone = TimeZone::UTC;
        for (time, seconds, dos_date) in [
            // 1960, the last half second of 1969, 2040 and 2110.
            (before(315_619_200, 0), -315_619_200, 1 << 5 | 1),
            (before(0, 500_000_000), -1, 1 << 5 | 1),
            (
                after(2_208_988_800, 250_000_000),
                2_208_988_800,
                60 << 9 | 1 << 5 | 1,
            ),
            (
                after(4_418_064_000, 0),
                4_418_064_000,
                127 << 9 | 12 << 5 | 31,
            ),
        ] {
            let entry = EntryTime::from_modified(Some(time), &zone);
            assert_eq!(entry.dos_date, dos_date, "{seconds}");
            assert_eq!(entry.utc_seconds(), Some(seconds));
            let extra = entry.extra();
            assert_eq!(extra.len(), 36);
            assert_eq!(
                super::super::provider::extra_utc_seconds(&extra),
                Some(seconds)
            );
            assert_eq!(extra[12..20], extra[20..28]);
            assert_eq!(extra[12..20], extra[28..36]);
        }
        let known = EntryTime::from_modified(Some(after(1_000, 5)), &zone);
        assert_eq!(known.extra().len(), 9);
        assert_eq!(known.utc_seconds(), Some(1_000));
        // Windows SystemTime starts in 1601. Use a timestamp directly for
        // earlier dates, and check the reserved zero tick on every platform.
        let earlier = Timestamp::from_second(-20_000_000_000).unwrap();
        assert_eq!(UtcTime::of(earlier), None);
        let old = EntryTime::from_modified(Some(before(11_644_473_600, 0)), &zone);
        assert_eq!(old.preview(true), ZipInputTime::UnsupportedRange);
        assert!(old.extra().is_empty());
    }
}
