//! Writes a time zone rule of Windows as the value of a POSIX `TZ` variable.
//! It has no call to the system, so its tests run everywhere.

/// When the clock changes: the `week`th `weekday` of `month`, from Sunday as
/// 0, where week 5 is the last one. The time is the one on the clock before
/// the change.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Change {
    pub(crate) month: u16,
    pub(crate) week: u16,
    pub(crate) weekday: u16,
    pub(crate) hour: u16,
    pub(crate) minute: u16,
    pub(crate) second: u16,
}

/// `standard` and `daylight` are the minutes to add to local time to get UTC.
/// `changes` has the start of summer time and its end.
pub(crate) fn rule(standard: i32, daylight: i32, changes: Option<(Change, Change)>) -> String {
    let offset = |minutes: i32| {
        let sign = if minutes < 0 { "-" } else { "" };
        let minutes = minutes.unsigned_abs();
        format!("{sign}{:02}:{:02}", minutes / 60, minutes % 60)
    };
    let date = |change: Change| {
        format!(
            "M{}.{}.{}/{:02}:{:02}:{:02}",
            change.month, change.week, change.weekday, change.hour, change.minute, change.second
        )
    };
    // POSIX wants names. Nothing in ArcForge shows them.
    match changes {
        Some((start, end)) => format!(
            "STD{}DST{},{},{}",
            offset(standard),
            offset(daylight),
            date(start),
            date(end)
        ),
        None => format!("STD{}", offset(standard)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(month: u16, week: u16, hour: u16) -> Change {
        Change {
            month,
            week,
            weekday: 0,
            hour,
            minute: 0,
            second: 0,
        }
    }

    #[test]
    fn rules_of_windows_become_posix_rules() {
        // Central Europe, New York, India and Newfoundland as Windows has them.
        assert_eq!(
            rule(-60, -120, Some((at(3, 5, 2), at(10, 5, 3)))),
            "STD-01:00DST-02:00,M3.5.0/02:00:00,M10.5.0/03:00:00"
        );
        assert_eq!(
            rule(300, 240, Some((at(3, 2, 2), at(11, 1, 2)))),
            "STD05:00DST04:00,M3.2.0/02:00:00,M11.1.0/02:00:00"
        );
        assert_eq!(rule(-330, -390, None), "STD-05:30");
        assert_eq!(rule(210, 150, None), "STD03:30");
        assert_eq!(rule(0, -60, None), "STD00:00");
    }
}
