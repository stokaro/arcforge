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

/// How long a new monitor and scale have to stay the same before an
/// oversized window is shrunk to fit them. While a window crosses to a
/// monitor with another scale, a frame can see the new scale with the old
/// monitor's size.
const DISPLAY_SETTLE: Duration = Duration::from_millis(300);

/// How soon to look again while the user moves or resizes the window.
const MOVE_POLL: Duration = Duration::from_millis(100);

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
    pub native_scale: Option<f32>,
    /// The user is moving or resizing the window with the system's frame.
    pub moving: bool,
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
                native_scale: viewport.native_pixels_per_point,
                moving: false,
            }
        })
    }
}

/// A monitor's size in points and its native scale.
type Display = ([f32; 2], Option<f32>);

#[derive(Debug, Default)]
pub(crate) struct WindowSizeKeeper {
    /// The size last saved or restored.
    saved: Option<WindowSize>,
    /// The last size of the window while it was not maximized.
    normal: Option<[f32; 2]>,
    pending: Option<(WindowSize, Instant)>,
    /// The last monitor size and native scale checked for this window.
    fitted_display: Option<Display>,
    /// A new monitor size and scale, and when it was first seen.
    new_display: Option<(Display, Instant)>,
}

impl WindowSizeKeeper {
    /// Start from the size the window was opened with.
    pub(crate) fn new(restored: Option<WindowSize>) -> Self {
        Self {
            saved: restored,
            normal: restored.map(|size| [size.width, size.height]),
            pending: None,
            fitted_display: None,
            new_display: None,
        }
    }

    /// Shrink an oversized window at startup or when the display changes.
    /// Apply at most one resize for a given display until the next change.
    /// Returns the size, and when to look again if the display is new.
    ///
    /// A changed display counts once the user has let go of the window and
    /// it has stayed the same for [`DISPLAY_SETTLE`]. Shrinking a window
    /// that is being dragged across monitors, or for a monitor size that
    /// belongs to the other monitor, can move most of the window back to the
    /// monitor it came from, which changes the scale again.
    pub(crate) fn fit(
        &mut self,
        observation: Observation,
        now: Instant,
    ) -> (Option<[f32; 2]>, Option<Duration>) {
        if observation.transient {
            return (None, None);
        }
        let (Some([width, height]), Some(monitor)) = (observation.inner, observation.monitor)
        else {
            return (None, None);
        };
        let display = (monitor.map(f32::round), observation.native_scale);
        if self.fitted_display == Some(display) {
            self.new_display = None;
            return (None, None);
        }
        if self.fitted_display.is_some() {
            if observation.moving {
                self.new_display = None;
                return (None, Some(MOVE_POLL));
            }
            match self.new_display {
                Some((seen, since)) if seen == display => {
                    let waited = now.saturating_duration_since(since);
                    if waited < DISPLAY_SETTLE {
                        return (None, Some(DISPLAY_SETTLE - waited));
                    }
                }
                _ => {
                    self.new_display = Some((display, now));
                    return (None, Some(DISPLAY_SETTLE));
                }
            }
        }
        self.new_display = None;
        self.fitted_display = Some(display);
        let [monitor_width, monitor_height] = monitor;
        if observation.maximized || (width <= monitor_width && height <= monitor_height) {
            return (None, None);
        }
        // Leave room for the frame, a taskbar or a panel.
        let largest = [monitor_width * 0.9, monitor_height * 0.9];
        (
            Some([
                width.min(largest[0]).max(MIN_INNER_SIZE[0]).round(),
                height.min(largest[1]).max(MIN_INNER_SIZE[1]).round(),
            ]),
            None,
        )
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
            native_scale: None,
            moving: false,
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
            native_scale: None,
            moving: false,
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
    fn a_window_larger_than_its_monitor_is_shrunk_once() {
        let start = Instant::now();
        let mut keeper = WindowSizeKeeper::new(Some(size(3000.0, 1800.0, false)));
        let on = |monitor: Option<[f32; 2]>| Observation {
            monitor,
            ..seen(3000.0, 1800.0, false)
        };
        // Not known yet: try again on a later frame.
        assert_eq!(keeper.fit(on(None), start), (None, None));
        // The first monitor is fitted at once, at startup.
        assert_eq!(
            keeper.fit(on(Some([1366.0, 768.0])), start),
            (Some([1229.0, 691.0]), None)
        );
        assert_eq!(keeper.fit(on(Some([1366.0, 768.0])), start), (None, None));
        // A window that fits, or a maximized one, is left alone.
        let mut fits = WindowSizeKeeper::new(None);
        assert_eq!(
            fits.fit(
                Observation {
                    monitor: Some([3840.0, 2160.0]),
                    ..seen(1280.0, 800.0, false)
                },
                start
            ),
            (None, None)
        );
        let mut maximized = WindowSizeKeeper::new(None);
        assert_eq!(
            maximized.fit(
                Observation {
                    monitor: Some([1366.0, 768.0]),
                    ..seen(1366.0, 740.0, true)
                },
                start
            ),
            (None, None)
        );
    }

    /// A drag from a 100% monitor to a 4K one at 150%: one frame sees the
    /// new scale with the 100% monitor's size, 1280 x 720 points. The window
    /// fits the 4K monitor, so nothing may be shrunk.
    #[test]
    fn a_monitor_seen_while_the_window_moves_is_not_fitted() {
        let start = Instant::now();
        let mut keeper = WindowSizeKeeper::new(None);
        let window = |monitor: [f32; 2], scale: f32, moving: bool| Observation {
            monitor: Some(monitor),
            native_scale: Some(scale),
            moving,
            ..seen(1280.0, 800.0, false)
        };
        assert_eq!(
            keeper.fit(window([1920.0, 1080.0], 1.0, false), start),
            (None, None)
        );
        // During the drag: look again once it ends.
        assert_eq!(
            keeper.fit(window([1280.0, 720.0], 1.5, true), start),
            (None, Some(MOVE_POLL))
        );
        assert_eq!(
            keeper.fit(window([2560.0, 1440.0], 1.5, true), start + MOVE_POLL),
            (None, Some(MOVE_POLL))
        );
        // Released on the 4K monitor: it fits there.
        let released = start + MOVE_POLL * 2;
        assert_eq!(
            keeper.fit(window([2560.0, 1440.0], 1.5, false), released),
            (None, Some(DISPLAY_SETTLE))
        );
        assert_eq!(
            keeper.fit(
                window([2560.0, 1440.0], 1.5, false),
                released + DISPLAY_SETTLE
            ),
            (None, None)
        );
    }

    /// Win+Shift+Arrow moves a window without a drag. A frame that pairs the
    /// new scale with the old monitor's size is not acted on.
    #[test]
    fn a_new_monitor_has_to_hold_still_before_the_window_is_shrunk() {
        let start = Instant::now();
        let mut keeper = WindowSizeKeeper::new(None);
        let window = |monitor: [f32; 2], scale: f32| Observation {
            monitor: Some(monitor),
            native_scale: Some(scale),
            ..seen(1280.0, 800.0, false)
        };
        assert_eq!(
            keeper.fit(window([1920.0, 1080.0], 1.0), start),
            (None, None)
        );
        let moved = start + Duration::from_secs(5);
        assert_eq!(
            keeper.fit(window([1280.0, 720.0], 1.5), moved),
            (None, Some(DISPLAY_SETTLE))
        );
        let next = moved + Duration::from_millis(16);
        assert_eq!(
            keeper.fit(window([2560.0, 1440.0], 1.5), next),
            (None, Some(DISPLAY_SETTLE))
        );
        assert_eq!(
            keeper.fit(window([2560.0, 1440.0], 1.5), next + DISPLAY_SETTLE),
            (None, None)
        );
        // A 1920 x 1080 monitor at 150% is too small, once it is really there.
        let small = next + Duration::from_secs(5);
        assert_eq!(
            keeper.fit(window([1280.0, 720.0], 1.5), small),
            (None, Some(DISPLAY_SETTLE))
        );
        assert_eq!(
            keeper.fit(
                window([1280.0, 720.0], 1.5),
                small + Duration::from_millis(100)
            ),
            (None, Some(DISPLAY_SETTLE - Duration::from_millis(100)))
        );
        assert_eq!(
            keeper.fit(window([1280.0, 720.0], 1.5), small + DISPLAY_SETTLE),
            (Some([1152.0, 648.0]), None)
        );
    }

    #[test]
    fn an_open_window_fits_the_display_again_after_its_native_scale_changes() {
        use eframe::egui::{self, ViewportId, pos2, vec2};

        let context = egui::Context::default();
        let mut keeper = WindowSizeKeeper::new(None);
        let start = Instant::now();
        let mut fit = |native_scale, monitor: [f32; 2], inner: [f32; 2], at: Duration| {
            let mut input = egui::RawInput::default();
            let viewport = input.viewports.get_mut(&ViewportId::ROOT).unwrap();
            viewport.native_pixels_per_point = Some(native_scale);
            viewport.monitor_size = Some(vec2(monitor[0], monitor[1]));
            viewport.inner_rect = Some(egui::Rect::from_min_size(
                pos2(0.0, 0.0),
                vec2(inner[0], inner[1]),
            ));
            let mut resize = (None, None);
            let mut output = context.run_ui(input, |ui| {
                resize = keeper.fit(Observation::of(ui.ctx()), start + at);
            });
            output.textures_delta.clear();
            resize
        };
        let second = Duration::from_secs(1);

        assert_eq!(
            fit(1.0, [1920.0, 1080.0], [1550.0, 850.0], second),
            (None, None)
        );
        assert_eq!(
            fit(1.5, [1280.0, 720.0], [1550.0, 850.0], second * 2),
            (None, Some(DISPLAY_SETTLE))
        );
        assert_eq!(
            fit(1.5, [1280.0, 720.0], [1550.0, 850.0], second * 3),
            (Some([1152.0, 648.0]), None)
        );
        // Applying the size is asynchronous. Do not send it again for the same display.
        assert_eq!(
            fit(1.5, [1280.0, 720.0], [1550.0, 850.0], second * 4),
            (None, None)
        );
        assert_eq!(
            fit(1.0, [1920.0, 1080.0], [1152.0, 648.0], second * 5),
            (None, Some(DISPLAY_SETTLE))
        );
        assert_eq!(
            fit(1.0, [1920.0, 1080.0], [1152.0, 648.0], second * 6),
            (None, None)
        );
        assert_eq!(
            fit(2.0, [960.0, 540.0], [1152.0, 648.0], second * 7),
            (None, Some(DISPLAY_SETTLE))
        );
        assert_eq!(
            fit(2.0, [960.0, 540.0], [1152.0, 648.0], second * 8),
            (Some([900.0, 486.0]), None)
        );
        // Two monitors can have the same size in points at different scales.
        assert_eq!(
            fit(1.0, [960.0, 540.0], [1152.0, 648.0], second * 9),
            (None, Some(DISPLAY_SETTLE))
        );
        assert_eq!(
            fit(1.0, [960.0, 540.0], [1152.0, 648.0], second * 10),
            (Some([900.0, 486.0]), None)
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
