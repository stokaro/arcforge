//! How sizes and times are written, as chosen in Settings (#142).
//!
//! Lists, reports and progress lines write a size in some thirty places, so
//! the choice is not passed to each of them. It belongs to the thread that
//! draws the window. The archive worker writes no text of its own.

use std::cell::Cell;

use arcforge_core::settings::SizeUnits;
use jiff::civil::Date;
use jiff::tz::TimeZone;

thread_local! {
    static UNITS: Cell<SizeUnits> = const { Cell::new(SizeUnits::Binary) };
    static RELATIVE_DATES: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn choose(units: SizeUnits, relative_dates: bool) {
    UNITS.set(units);
    RELATIVE_DATES.set(relative_dates);
}

pub(super) fn format_bytes(bytes: u64) -> String {
    let (step, names) = match UNITS.get() {
        SizeUnits::Binary => (1024, ["KiB", "MiB", "GiB"]),
        SizeUnits::Decimal => (1000, ["KB", "MB", "GB"]),
    };
    if bytes < step {
        format!("{bytes} B")
    } else if bytes < step * step {
        format!("{:.1} {}", bytes as f64 / step as f64, names[0])
    } else if bytes < step * step * step {
        format!("{:.1} {}", bytes as f64 / (step * step) as f64, names[1])
    } else {
        let divisor = (step * step * step) as f64;
        format!("{:.2} {}", bytes as f64 / divisor, names[2])
    }
}

/// `utc_seconds` on the user's clock, with the word for its day when it is
/// today or yesterday and Settings asks for that.
pub(super) fn relative_time(utc_seconds: i64, zone: &TimeZone) -> Option<String> {
    let moment = jiff::Timestamp::from_second(utc_seconds).ok()?;
    let day = RELATIVE_DATES
        .get()
        .then(|| day_name(zone.to_datetime(moment).date(), today(zone)))
        .flatten()?;
    Some(format!(
        "{day} {}",
        zone.to_datetime(moment).strftime("%H:%M:%S")
    ))
}

fn today(zone: &TimeZone) -> Date {
    zone.to_datetime(jiff::Timestamp::now()).date()
}

fn day_name(date: Date, today: Date) -> Option<&'static str> {
    if date == today {
        Some("Today")
    } else if today.yesterday().is_ok_and(|yesterday| date == yesterday) {
        Some("Yesterday")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_follow_the_chosen_units() {
        assert_eq!(format_bytes(1023), "1023 B");
        assert_eq!(format_bytes(1024), "1.0 KiB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.0 MiB");
        assert_eq!(format_bytes(3 << 30), "3.00 GiB");
        choose(SizeUnits::Decimal, false);
        assert_eq!(format_bytes(999), "999 B");
        assert_eq!(format_bytes(1000), "1.0 KB");
        assert_eq!(format_bytes(5_000_000), "5.0 MB");
        assert_eq!(format_bytes(3_000_000_000), "3.00 GB");
        choose(SizeUnits::default(), false);
    }

    #[test]
    fn only_today_and_yesterday_have_a_word() {
        let today = jiff::civil::date(2026, 3, 1);
        assert_eq!(day_name(today, today), Some("Today"));
        assert_eq!(
            day_name(jiff::civil::date(2026, 2, 28), today),
            Some("Yesterday")
        );
        assert_eq!(day_name(jiff::civil::date(2026, 2, 27), today), None);
        assert_eq!(day_name(jiff::civil::date(2026, 3, 2), today), None);
    }

    #[test]
    fn relative_times_are_off_until_chosen() {
        let zone = TimeZone::UTC;
        let now = jiff::Timestamp::now().as_second();
        assert_eq!(relative_time(now, &zone), None);
        choose(SizeUnits::default(), true);
        // The day can end between the two calls, so either word is right.
        let shown = relative_time(now, &zone).unwrap();
        assert!(
            shown.starts_with("Today ") || shown.starts_with("Yesterday "),
            "{shown}"
        );
        assert_eq!(relative_time(now - 3 * 86_400, &zone), None);
        choose(SizeUnits::default(), false);
    }
}
