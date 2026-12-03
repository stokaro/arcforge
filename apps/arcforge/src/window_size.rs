//! The main window's size on Windows and Linux. macOS keeps the window
//! frame with AppKit's frame autosave instead.
//!
//! The size of the normal (not maximized) window is saved together with
//! whether the window is maximized, so restoring a maximized window still
//! knows the size to return to. The place is left to the window manager.
//! A size is saved once it has not changed for a second, so a drag does not
//! write the file on every frame, and once more at exit.
#![cfg_attr(target_os = "macos", allow(dead_code))]

use std::time::{Duration, Instant};

use arcforge_ui_egui::WindowSize;

/// How long a size has to stay the same before it is saved.
const SETTLE: Duration = Duration::from_secs(1);

/// The smallest window ArcForge opens, as in `platform::native_options`.
pub(crate) const MIN_INNER_SIZE: [f32; 2] = [900.0, 440.0];

/// What one frame says about the window, in logical points: egui's
/// points times its zoom factor, so Ctrl+= does not change the saved size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Observation {
    pub inner: Option<[f32; 2]>,
    pub maximized: bool,
    /// Minimized or full screen: neither size is one to restore.
    pub transient: bool,
    /// The size of the monitor the window is on.
    pub monitor: Option<[f32; 2]>,
}

impl Observation {
    pub(crate) fn of(context: &eframe::egui::Context) -> Self {
        let zoom = context.zoom_factor();
        context.input(|input| {
            let viewport = input.viewport();
            Self {
                inner: viewport
                    .inner_rect
                    .map(|rect| [rect.width() * zoom, rect.height() * zoom]),
                maximized: viewport.maximized.unwrap_or(false),
                transient: viewport.minimized == Some(true) || viewport.fullscreen == Some(true),
                monitor: viewport
                    .monitor_size
                    .map(|size| [size.x * zoom, size.y * zoom]),
            }
        })
    }

    #[cfg(any(windows, test))]
    pub(crate) fn with_startup_client_size(
        mut self,
        size_px: Option<[i32; 2]>,
        display_scale: f32,
    ) -> Self {
        if !self.maximized
            && !self.transient
            && let Some(size) = size_px
        {
            self.inner = Some(size.map(|pixels| pixels as f32 / display_scale));
        }
        self
    }
}

#[derive(Debug, Default)]
pub(crate) struct WindowSizeKeeper {
    /// The size last saved or restored.
    saved: Option<WindowSize>,
    /// The last size of the window while it was not maximized.
    normal: Option<[f32; 2]>,
    pending: Option<(WindowSize, Instant)>,
    /// Whether the window was checked against its monitor.
    fitted: bool,
}

impl WindowSizeKeeper {
    /// Start from the size the window was opened with.
    pub(crate) fn new(restored: Option<WindowSize>) -> Self {
        Self {
            saved: restored,
            normal: restored.map(|size| [size.width, size.height]),
            pending: None,
            fitted: false,
        }
    }

    /// Once, when the monitor is known: a size to shrink the window to when
    /// a saved size is larger than the monitor it opened on, such as one
    /// saved on a larger display. eframe only limits it to the largest
    /// monitor.
    pub(crate) fn fit(&mut self, observation: Observation) -> Option<[f32; 2]> {
        if self.fitted || observation.transient {
            return None;
        }
        let (Some([width, height]), Some([monitor_width, monitor_height])) =
            (observation.inner, observation.monitor)
        else {
            return None;
        };
        self.fitted = true;
        if observation.maximized || (width <= monitor_width && height <= monitor_height) {
            return None;
        }
        // Leave room for the frame, a taskbar or a panel.
        let largest = [monitor_width * 0.9, monitor_height * 0.9];
        Some([
            width.min(largest[0]).max(MIN_INNER_SIZE[0]).round(),
            height.min(largest[1]).max(MIN_INNER_SIZE[1]).round(),
        ])
    }

    /// Take one frame's observation. Returns a size to save now, and when
    /// to look again if a size is waiting to settle.
    pub(crate) fn observe(
        &mut self,
        observation: Observation,
        now: Instant,
    ) -> (Option<WindowSize>, Option<Duration>) {
        if observation.transient {
            return (None, None);
        }
        let Some(inner) = observation.inner else {
            return (None, None);
        };
        if !observation.maximized {
            // Whole points, as saved, so fractional scaling does not make a
            // size that never matches the saved one.
            self.normal = Some(inner.map(f32::round));
        }
        let Some([width, height]) = self.normal else {
            return (None, None);
        };
        let size = WindowSize {
            width,
            height,
            maximized: observation.maximized,
        };
        if Some(size) == self.saved {
            self.pending = None;
            return (None, None);
        }
        match self.pending {
            Some((waiting, since)) if waiting == size => {
                let settled = now.saturating_duration_since(since);
                if settled >= SETTLE {
                    self.pending = None;
                    self.saved = Some(size);
                    (Some(size), None)
                } else {
                    (None, Some(SETTLE - settled))
                }
            }
            _ => {
                self.pending = Some((size, now));
                (None, Some(SETTLE))
            }
        }
    }

    /// The size still waiting to settle, saved at exit.
    pub(crate) fn flush(&mut self) -> Option<WindowSize> {
        let (size, _) = self.pending.take()?;
        self.saved = Some(size);
        Some(size)
    }
}

/// The saved size to open the window with, no smaller than ArcForge's
/// smallest window.
pub(crate) fn restored(size: WindowSize) -> WindowSize {
    WindowSize {
        width: size.width.max(MIN_INNER_SIZE[0]),
        height: size.height.max(MIN_INNER_SIZE[1]),
        maximized: size.maximized,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(width: f32, height: f32, maximized: bool) -> Observation {
        Observation {
            inner: Some([width, height]),
            maximized,
            transient: false,
            monitor: None,
        }
    }

    fn size(width: f32, height: f32, maximized: bool) -> WindowSize {
        WindowSize {
            width,
            height,
            maximized,
        }
    }

    #[test]
    fn a_size_is_saved_once_it_settles() {
        let start = Instant::now();
        let mut keeper = WindowSizeKeeper::new(Some(size(1280.0, 800.0, false)));
        assert_eq!(
            keeper.observe(seen(1280.0, 800.0, false), start),
            (None, None)
        );
        // A drag: every frame a new size, nothing saved yet.
        assert_eq!(
            keeper.observe(seen(1300.0, 800.0, false), start),
            (None, Some(SETTLE))
        );
        let later = start + Duration::from_millis(400);
        assert_eq!(
            keeper.observe(seen(1320.0, 810.0, false), later),
            (None, Some(SETTLE))
        );
        let (saved, _) = keeper.observe(seen(1320.0, 810.0, false), later + SETTLE);
        assert_eq!(saved, Some(size(1320.0, 810.0, false)));
        assert_eq!(
            keeper.observe(seen(1320.0, 810.0, false), later + SETTLE * 2),
            (None, None)
        );
    }

    #[test]
    fn maximizing_keeps_the_normal_size_and_transient_states_are_ignored() {
        let start = Instant::now();
        let mut keeper = WindowSizeKeeper::new(None);
        keeper.observe(seen(1000.0, 700.0, false), start);
        keeper.observe(seen(1000.0, 700.0, false), start + SETTLE);
        keeper.observe(seen(2560.0, 1400.0, true), start + SETTLE);
        let (saved, _) = keeper.observe(seen(2560.0, 1400.0, true), start + SETTLE * 2);
        assert_eq!(saved, Some(size(1000.0, 700.0, true)));
        let full_screen = Observation {
            inner: Some([3840.0, 2160.0]),
            maximized: false,
            transient: true,
            monitor: None,
        };
        assert_eq!(
            keeper.observe(full_screen, start + SETTLE * 3),
            (None, None)
        );
        assert_eq!(keeper.flush(), None);
    }

    #[test]
    fn a_window_opened_maximized_returns_to_its_saved_size() {
        let start = Instant::now();
        let mut keeper = WindowSizeKeeper::new(Some(size(1100.0, 720.0, true)));
        assert_eq!(
            keeper.observe(seen(2560.0, 1400.0, true), start),
            (None, None)
        );
        keeper.observe(seen(1100.0, 720.0, false), start);
        assert_eq!(keeper.flush(), Some(size(1100.0, 720.0, false)));
    }

    #[test]
    fn a_fractional_size_matches_the_saved_whole_one() {
        let start = Instant::now();
        let mut keeper = WindowSizeKeeper::new(Some(size(1280.0, 800.0, false)));
        assert_eq!(
            keeper.observe(seen(1280.4, 799.6, false), start),
            (None, None)
        );
    }

    #[test]
    fn a_windows_caption_does_not_accumulate_when_restoring_the_saved_size() {
        let start = Instant::now();
        let mut keeper = WindowSizeKeeper::new(Some(size(920.0, 610.0, false)));
        let extended = seen(920.0, 641.0, false);
        assert_eq!(
            keeper.observe(
                extended.with_startup_client_size(Some([1380, 915]), 1.5),
                start
            ),
            (None, None)
        );
        let resized = seen(1000.0, 731.0, false).with_startup_client_size(Some([1500, 1050]), 1.5);
        keeper.observe(resized, start);
        assert_eq!(keeper.flush(), Some(size(1000.0, 700.0, false)));
        assert_eq!(extended.with_startup_client_size(None, 1.5), extended);
    }

    #[test]
    fn a_window_larger_than_its_monitor_is_shrunk_once() {
        let mut keeper = WindowSizeKeeper::new(Some(size(3000.0, 1800.0, false)));
        let on = |monitor: Option<[f32; 2]>| Observation {
            monitor,
            ..seen(3000.0, 1800.0, false)
        };
        // Not known yet: try again on a later frame.
        assert_eq!(keeper.fit(on(None)), None);
        assert_eq!(keeper.fit(on(Some([1366.0, 768.0]))), Some([1229.0, 691.0]));
        assert_eq!(keeper.fit(on(Some([1366.0, 768.0]))), None);
        // A window that fits, or a maximized one, is left alone.
        let mut fits = WindowSizeKeeper::new(None);
        assert_eq!(
            fits.fit(Observation {
                monitor: Some([3840.0, 2160.0]),
                ..seen(1280.0, 800.0, false)
            }),
            None
        );
        let mut maximized = WindowSizeKeeper::new(None);
        assert_eq!(
            maximized.fit(Observation {
                monitor: Some([1366.0, 768.0]),
                ..seen(1366.0, 740.0, true)
            }),
            None
        );
    }

    #[test]
    fn a_restored_size_is_at_least_the_smallest_window() {
        assert_eq!(
            restored(size(300.0, 2000.0, false)),
            size(MIN_INNER_SIZE[0], 2000.0, false)
        );
    }
}
