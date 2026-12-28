//! When to connect to the session bus again after it closed a connection.

use std::time::Duration;

const FIRST: Duration = Duration::from_secs(1);
const LONGEST: Duration = Duration::from_secs(60);

/// The time before the next connection: one second, and twice as long each
/// time, up to a minute. A connection that lasted a minute starts over.
#[derive(Debug, Default)]
pub(crate) struct Pause(Option<Duration>);

impl Pause {
    /// Waits, after a connection or a try that took `lasted`.
    pub async fn wait(&mut self, lasted: Duration) {
        async_io::Timer::after(self.next(lasted)).await;
    }

    fn next(&mut self, lasted: Duration) -> Duration {
        let pause = match self.0 {
            Some(last) if lasted < LONGEST => (last * 2).min(LONGEST),
            _ => FIRST,
        };
        self.0 = Some(pause);
        pause
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bus_that_stays_away_is_asked_less_often() {
        let mut pause = Pause::default();
        let mut seconds = |lasted| pause.next(Duration::from_secs(lasted)).as_secs();
        assert_eq!([0; 8].map(&mut seconds), [1, 2, 4, 8, 16, 32, 60, 60]);
        assert_eq!([3_600, 0, 0].map(&mut seconds), [1, 2, 4]);
    }
}
