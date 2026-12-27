//! The time zone that ArcForge writes and shows local times in.

use jiff::tz::TimeZone;

/// The time zone of this computer.
///
/// Windows can know the rule of its zone and not the name. A container and a
/// system whose zone a program set by its rule are like that. The rule counts
/// then, and also when the user has turned summer time off. Where the zone is
/// not known at all, this is UTC.
#[cfg(windows)]
pub fn local_zone() -> TimeZone {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    // The entry list asks for every row it draws. The zone can change while
    // ArcForge runs, so no answer is kept for long.
    static KNOWN: Mutex<Option<(Instant, TimeZone)>> = Mutex::new(None);
    let mut known = KNOWN.lock().unwrap_or_else(|error| error.into_inner());
    if let Some((at, zone)) = &*known
        && at.elapsed() < Duration::from_secs(60)
    {
        return zone.clone();
    }
    let zone = find();
    *known = Some((Instant::now(), zone.clone()));
    zone
}

/// The time zone of this computer, or UTC where it is not known.
#[cfg(not(windows))]
pub fn local_zone() -> TimeZone {
    TimeZone::system()
}

/// The moment of `seconds`, a local time counted as if it were UTC, where the
/// archive does not say whose local time it is: that of this computer, as other
/// programs take it.
pub(super) fn from_local(seconds: i64) -> Option<i64> {
    let clock = TimeZone::UTC.to_datetime(jiff::Timestamp::from_second(seconds).ok()?);
    Some(local_zone().to_timestamp(clock).ok()?.as_second())
}

#[cfg(windows)]
fn find() -> TimeZone {
    let by_name = TimeZone::try_system();
    // The variable TZ is a choice for this program alone.
    if by_name.is_ok() && std::env::var_os("TZ").is_some() {
        return TimeZone::system();
    }
    match (by_name, arcforge_platform_fs::system_time_zone()) {
        (Ok(zone), None) => zone,
        (Ok(zone), Some(system)) if !system.daylight_off => zone,
        (_, Some(system)) => TimeZone::posix(&system.rule).unwrap_or_else(|_| TimeZone::system()),
        (Err(_), None) => TimeZone::system(),
    }
}

#[cfg(all(test, windows))]
mod tests {
    use jiff::Timestamp;

    use super::*;

    /// Windows converts by its rule whether or not the zone has a name, so a
    /// file time that it shows is what ArcForge has to show.
    #[test]
    fn the_local_zone_agrees_with_the_rule_of_windows() {
        let system = arcforge_platform_fs::system_time_zone().unwrap();
        let rule = TimeZone::posix(&system.rule).unwrap();
        let now = Timestamp::now();
        assert_eq!(rule.to_offset(now), local_zone().to_offset(now));
    }
}
