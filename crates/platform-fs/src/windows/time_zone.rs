//! The time zone as Windows keeps it: an offset and the two dates on which
//! summer time starts and ends.

use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::System::Time::{
    DYNAMIC_TIME_ZONE_INFORMATION, GetDynamicTimeZoneInformation, TIME_ZONE_ID_INVALID,
};

use crate::time_zone_rule::{Change, rule};

/// The time zone of the system by its rule.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SystemTimeZone {
    /// The value that a POSIX `TZ` variable would have.
    pub rule: String,
    /// The zone has summer time, and the user has turned the change of the
    /// clock off. The name of the zone does not say so.
    pub daylight_off: bool,
}

/// `None` when Windows does not answer.
pub fn system_time_zone() -> Option<SystemTimeZone> {
    let mut found = DYNAMIC_TIME_ZONE_INFORMATION::default();
    // SAFETY: the pointer is to a value of the right type that lives through
    // the call, and Windows writes no more than that.
    if unsafe { GetDynamicTimeZoneInformation(&mut found) } == TIME_ZONE_ID_INVALID {
        return None;
    }
    let off = found.DynamicDaylightTimeDisabled;
    let changes = (!off)
        .then(|| Some((change(found.DaylightDate)?, change(found.StandardDate)?)))
        .flatten();
    Some(SystemTimeZone {
        rule: rule(
            found.Bias + found.StandardBias,
            found.Bias + found.DaylightBias,
            changes,
        ),
        daylight_off: off,
    })
}

/// A date that comes every year. Month 0 means that there is none, and a date
/// with a year is for that year alone.
fn change(date: SYSTEMTIME) -> Option<Change> {
    (date.wMonth != 0 && date.wYear == 0).then_some(Change {
        month: date.wMonth,
        week: date.wDay,
        weekday: date.wDayOfWeek,
        hour: date.wHour,
        minute: date.wMinute,
        second: date.wSecond,
    })
}
