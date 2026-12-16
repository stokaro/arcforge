//! The GUI and its external observer build separately. Budget the session
//! from their ordered scene lists so a new scene extends both deadlines.

use std::time::Duration;

/// An Intel replay took 414 seconds for its first 108 scenes. Five seconds
/// per scene is a session average, independent of the per-scene stall check.
pub(crate) const fn session(scenes: usize) -> Duration {
    Duration::from_secs(5 * scenes as u64)
}
