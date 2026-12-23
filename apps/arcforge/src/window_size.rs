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

/// How soon to look again while the user moves or resizes the window, or
/// before the window has its place.
const MOVE_POLL: Duration = Duration::from_millis(100);

/// How long a new window waits to be shown on one of several monitors.
const PLACE_LIMIT: Duration = Duration::from_secs(2);

/// The height kept for the title bar of a window whose frame is not known
/// yet. An X11 window gets its frame when it is first shown.
const TITLE_BAR: f32 = 40.0;

/// The smallest window ArcForge opens, as in `platform::native_options`.
pub(crate) const MIN_INNER_SIZE: [f32; 2] = [900.0, 440.0];

/// A rectangle in logical points: left, top, width and height.
pub(crate) type Area = [f32; 4];

/// The room a window has, in logical points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Space {
    /// The part of the display that no taskbar or panel covers.
    pub work: Area,
    /// The window as the user sees it and the size of its contents, where
    /// the system knows better than [`Observation::outer`]. On Windows that
    /// rectangle has borders that nobody sees, and it is from before
    /// ArcForge put its toolbar into the title bar.
    pub visible: Option<(Area, [f32; 2])>,
    /// False while the window may still appear on another display.
    pub placed: bool,
}

/// A new size for the window's contents, and a new place for its frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Fit {
    pub inner: Option<[f32; 2]>,
    pub position: Option<[f32; 2]>,
}

/// What one frame says about the window, in logical points: egui's
/// points times its zoom factor, so Ctrl+= does not change the saved size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Observation {
    pub inner: Option<[f32; 2]>,
    /// The window with its frame. Wayland does not tell.
    pub outer: Option<Area>,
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
                outer: viewport
                    .outer_rect
                    .map(|rect| [rect.min.x, rect.min.y, rect.width(), rect.height()])
                    .map(|area| area.map(|side| side * zoom)),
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
    /// Since when a new window has waited for its place.
    unplaced: Option<Instant>,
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
            unplaced: None,
        }
    }

    /// Shrink an oversized window at startup or when the display changes.
    /// Apply at most one resize for a given display until the next change.
    /// Returns the change, and when to look again if the display is new.
    ///
    /// `space` is asked only for a new display. The status bar of a window
    /// that is taller than the space without panels would be hidden (#974).
    /// A new window is also moved into that space. Later its place is the
    /// user's, unless it has to be made smaller.
    ///
    /// A changed display counts once the user has let go of the window and
    /// it has stayed the same for [`DISPLAY_SETTLE`]. Shrinking a window
    /// that is being dragged across monitors, or for a monitor size that
    /// belongs to the other monitor, can move most of the window back to the
    /// monitor it came from, which changes the scale again.
    ///
    /// With several monitors on X11, a new window waits until its window
    /// manager has put it on one of them, at most [`PLACE_LIMIT`]. Before
    /// that it would be cut for the monitor in the corner of the desktop.
    pub(crate) fn fit(
        &mut self,
        observation: Observation,
        now: Instant,
        space: impl FnOnce() -> Option<Space>,
    ) -> (Option<Fit>, Option<Duration>) {
        if observation.transient {
            return (None, None);
        }
        let (Some(inner), Some(monitor)) = (observation.inner, observation.monitor) else {
            return (None, None);
        };
        let display = (monitor.map(f32::round), observation.native_scale);
        if self.fitted_display == Some(display) {
            self.new_display = None;
            return (None, None);
        }
        let new_window = self.fitted_display.is_none();
        if !new_window {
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
        let space = if observation.maximized { None } else { space() };
        if new_window && space.is_some_and(|space| !space.placed) {
            // A window that is shown on another desktop, or not at all, may
            // never get there.
            let since = *self.unplaced.get_or_insert(now);
            if now.saturating_duration_since(since) < PLACE_LIMIT {
                return (None, Some(MOVE_POLL));
            }
        }
        self.new_display = None;
        self.fitted_display = Some(display);
        if observation.maximized {
            return (None, None);
        }
        let fit = match space {
            Some(space) => fit_in(space, inner, observation.outer, new_window),
            None => Fit {
                inner: fit_monitor(monitor, inner),
                position: None,
            },
        };
        ((fit != Fit::default()).then_some(fit), None)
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

/// The largest size up to `inner` whose frame fits in the space, and the
/// place for that frame. A window that fits keeps its place, unless it is new.
fn fit_in(space: Space, inner: [f32; 2], outer: Option<Area>, new_window: bool) -> Fit {
    let [left, top, work_width, work_height] = space.work;
    let margins = |[_, _, width, height]: Area, contents: [f32; 2]| {
        [width - contents[0], height - contents[1]]
    };
    let seen = space
        .visible
        .map(|(visible, contents)| (visible, margins(visible, contents)))
        .or_else(|| {
            // An X11 window has no frame before its window manager adds one.
            outer
                .map(|outer| (outer, margins(outer, inner)))
                .filter(|(_, frame)| frame.iter().any(|side| *side > 0.5))
        });
    let [frame_width, frame_height] = seen.map_or([0.0, TITLE_BAR], |(_, frame)| frame);
    let room = [work_width - frame_width, work_height - frame_height];
    // Rounding at a fractional scale is not worth a resize.
    let oversized = inner[0] > room[0] + 1.0 || inner[1] > room[1] + 1.0;
    let size = if oversized {
        [
            inner[0].min(room[0]).max(MIN_INNER_SIZE[0]).floor(),
            inner[1].min(room[1]).max(MIN_INNER_SIZE[1]).floor(),
        ]
    } else {
        inner
    };
    // The window manager places an X11 window when it adds the frame.
    let position = match (outer, seen) {
        (Some([outer_x, outer_y, ..]), Some(([x, y, ..], _))) if oversized || new_window => {
            let shift = [
                x.min(left + work_width - size[0] - frame_width).max(left) - x,
                y.min(top + work_height - size[1] - frame_height).max(top) - y,
            ];
            let moved = shift.iter().any(|way| way.abs() > 1.0);
            moved.then_some([outer_x + shift[0], outer_y + shift[1]])
        }
        _ => None,
    };
    Fit {
        inner: (size != inner).then_some(size),
        position,
    }
}

/// The size for a window on a monitor whose panels are not known. eframe has
/// already cut a new window to the size of its monitor, which leaves no room
/// for the frame and the panels.
fn fit_monitor(monitor: [f32; 2], inner: [f32; 2]) -> Option<[f32; 2]> {
    let [width, height] = inner;
    if width <= monitor[0] && height < monitor[1] {
        return None;
    }
    let size = [
        width.min(monitor[0] * 0.9).max(MIN_INNER_SIZE[0]).round(),
        height.min(monitor[1] * 0.9).max(MIN_INNER_SIZE[1]).round(),
    ];
    (size != inner).then_some(size)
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
            outer: None,
            maximized,
            transient: false,
            monitor: None,
            native_scale: None,
            moving: false,
        }
    }

    /// Room on X11, where the window is what `Observation::outer` says.
    fn room(work: Area) -> Space {
        Space {
            work,
            visible: None,
            placed: true,
        }
    }

    fn shrunk(inner: [f32; 2]) -> Option<Fit> {
        Some(Fit {
            inner: Some(inner),
            position: None,
        })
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
            outer: None,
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
        assert_eq!(keeper.fit(on(None), start, || None), (None, None));
        // The first monitor is fitted at once, at startup.
        assert_eq!(
            keeper.fit(on(Some([1366.0, 768.0])), start, || None),
            (shrunk([1229.0, 691.0]), None)
        );
        assert_eq!(
            keeper.fit(on(Some([1366.0, 768.0])), start, || None),
            (None, None)
        );
        // A window that fits, or a maximized one, is left alone.
        let mut fits = WindowSizeKeeper::new(None);
        assert_eq!(
            fits.fit(
                Observation {
                    monitor: Some([3840.0, 2160.0]),
                    ..seen(1280.0, 800.0, false)
                },
                start,
                || None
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
                start,
                || None
            ),
            (None, None)
        );
    }

    /// A first window on a common laptop, 1920 x 1080 at 150%. eframe has cut
    /// it to the height of the monitor, and the taskbar takes 48 points.
    #[test]
    fn a_new_window_with_its_frame_fits_above_the_taskbar() {
        let start = Instant::now();
        let work = [0.0, 0.0, 1280.0, 672.0];
        let window = |inner: [f32; 2], outer: Area| Observation {
            outer: Some(outer),
            monitor: Some([1280.0, 720.0]),
            ..seen(inner[0], inner[1], false)
        };
        let mut keeper = WindowSizeKeeper::new(None);
        assert_eq!(
            keeper.fit(
                window([1280.0, 720.0], [26.0, 26.0, 1294.0, 759.0]),
                start,
                || Some(room(work))
            ),
            (
                Some(Fit {
                    inner: Some([1266.0, 633.0]),
                    position: Some([0.0, 0.0]),
                }),
                None
            )
        );
        // It is small enough, but the system put its status bar too low.
        let mut keeper = WindowSizeKeeper::new(None);
        assert_eq!(
            keeper.fit(
                window([1000.0, 600.0], [150.0, 100.0, 1014.0, 639.0]),
                start,
                || Some(room(work))
            ),
            (
                Some(Fit {
                    inner: None,
                    position: Some([150.0, 33.0]),
                }),
                None
            )
        );
        let mut keeper = WindowSizeKeeper::new(None);
        assert_eq!(
            keeper.fit(
                window([1000.0, 600.0], [100.0, 20.0, 1014.0, 639.0]),
                start,
                || Some(room(work))
            ),
            (None, None)
        );
    }

    /// X11 adds the frame when the window is first shown, after this check,
    /// and the window manager then chooses the place.
    #[test]
    fn a_window_without_a_frame_yet_leaves_room_for_its_title_bar() {
        let mut keeper = WindowSizeKeeper::new(None);
        let window = Observation {
            outer: Some([0.0, 0.0, 1280.0, 800.0]),
            monitor: Some([1280.0, 800.0]),
            ..seen(1280.0, 800.0, false)
        };
        assert_eq!(
            keeper.fit(window, Instant::now(), || {
                Some(room([0.0, 28.0, 1280.0, 772.0]))
            }),
            (shrunk([1280.0, 732.0]), None)
        );
    }

    #[test]
    fn a_window_moved_to_another_display_keeps_its_place_if_it_fits() {
        let start = Instant::now();
        let mut keeper = WindowSizeKeeper::new(None);
        let window = |outer: Area, monitor: [f32; 2]| Observation {
            outer: Some(outer),
            monitor: Some(monitor),
            ..seen(outer[2], outer[3] - 30.0, false)
        };
        let first = window([100.0, 100.0, 1200.0, 800.0], [1920.0, 1080.0]);
        assert_eq!(
            keeper.fit(first, start, || Some(room([0.0, 0.0, 1920.0, 1040.0]))),
            (None, None)
        );
        // Partly outside the second display, where the user put it.
        let second = [1920.0, 0.0, 1600.0, 860.0];
        let there = window([2800.0, 300.0, 1200.0, 800.0], [1600.0, 900.0]);
        assert_eq!(
            keeper.fit(there, start, || unreachable!(
                "the display has just changed"
            )),
            (None, Some(DISPLAY_SETTLE))
        );
        assert_eq!(
            keeper.fit(there, start + DISPLAY_SETTLE, || Some(room(second))),
            (None, None)
        );
        // A display that is too low for it.
        let third = [-1366.0, 0.0, 1366.0, 728.0];
        let small = window([-900.0, 200.0, 1200.0, 800.0], [1366.0, 768.0]);
        let later = start + Duration::from_secs(5);
        keeper.fit(small, later, || Some(room(third)));
        assert_eq!(
            keeper.fit(small, later + DISPLAY_SETTLE, || Some(room(third))),
            (
                Some(Fit {
                    inner: Some([1200.0, 698.0]),
                    position: Some([-1200.0, 0.0]),
                }),
                None
            )
        );
    }

    /// A small monitor at the corner of the desktop and a larger one, where
    /// the window manager shows the window.
    #[test]
    fn a_new_window_waits_for_its_monitor() {
        let start = Instant::now();
        let window = |place: [f32; 2], monitor: [f32; 2]| Observation {
            outer: Some([place[0], place[1], 1280.0, 800.0]),
            monitor: Some(monitor),
            ..seen(1280.0, 800.0, false)
        };
        let hidden = Space {
            placed: false,
            ..room([0.0, 0.0, 1366.0, 728.0])
        };
        let corner = window([0.0, 0.0], [1366.0, 768.0]);
        let mut keeper = WindowSizeKeeper::new(None);
        assert_eq!(
            keeper.fit(corner, start, || Some(hidden)),
            (None, Some(MOVE_POLL))
        );
        let shown = window([1500.0, 100.0], [1920.0, 1080.0]);
        assert_eq!(
            keeper.fit(shown, start + MOVE_POLL, || {
                Some(room([1366.0, 0.0, 1920.0, 1080.0]))
            }),
            (None, None)
        );
        // It is shown much later, for example on another desktop.
        let mut keeper = WindowSizeKeeper::new(None);
        keeper.fit(corner, start, || Some(hidden));
        assert_eq!(
            keeper.fit(corner, start + PLACE_LIMIT, || Some(hidden)),
            (shrunk([1280.0, 688.0]), None)
        );
    }

    /// Windows 11 at 1920 x 1080 and 100%. eframe has measured the standard
    /// frame. Since then ArcForge has put its toolbar into the title bar,
    /// and the window has a line of one pixel around its contents.
    #[test]
    fn a_window_with_its_toolbar_in_the_title_bar_uses_the_whole_space() {
        let work = [0.0, 0.0, 1920.0, 1032.0];
        let window = |height: f32, top: f32| {
            let observation = Observation {
                outer: Some([93.0, top, 1294.0, height + 39.0]),
                monitor: Some([1920.0, 1080.0]),
                ..seen(1280.0, height, false)
            };
            let space = Space {
                work,
                visible: Some(([100.0, top, 1282.0, height + 1.0], [1280.0, height])),
                placed: true,
            };
            WindowSizeKeeper::new(None)
                .fit(observation, Instant::now(), || Some(space))
                .0
        };
        assert_eq!(window(1024.0, 0.0), None);
        // The place is for the rectangle with the borders nobody sees.
        assert_eq!(
            window(1024.0, 20.0),
            Some(Fit {
                inner: None,
                position: Some([93.0, 7.0]),
            })
        );
        assert_eq!(
            window(1080.0, 20.0),
            Some(Fit {
                inner: Some([1280.0, 1031.0]),
                position: Some([93.0, 0.0]),
            })
        );
    }

    /// Windows keeps a snapped window on the edges of the display when its
    /// scale changes. The borders that nobody sees are outside then.
    #[test]
    fn a_snapped_window_stays_snapped_on_a_changed_display() {
        let start = Instant::now();
        let mut keeper = WindowSizeKeeper::new(None);
        let window = |width: f32, height: f32, monitor: [f32; 2]| {
            let observation = Observation {
                outer: Some([-7.0, 0.0, width + 16.0, height + 8.0]),
                monitor: Some(monitor),
                ..seen(width, height, false)
            };
            let space = Space {
                work: [0.0, 0.0, monitor[0], monitor[1] - 48.0],
                visible: Some(([0.0, 0.0, width + 2.0, height + 1.0], [width, height])),
                placed: true,
            };
            (observation, space)
        };
        let (wide, room) = window(958.0, 1031.0, [1920.0, 1080.0]);
        assert_eq!(keeper.fit(wide, start, || Some(room)), (None, None));
        let (changed, room) = window(1022.0, 1103.0, [2048.0, 1152.0]);
        keeper.fit(changed, start, || Some(room));
        assert_eq!(
            keeper.fit(changed, start + DISPLAY_SETTLE, || Some(room)),
            (None, None)
        );
    }

    /// Wayland tells neither the work area nor the frame.
    #[test]
    fn a_window_as_high_as_its_monitor_leaves_room_for_the_panels() {
        let mut keeper = WindowSizeKeeper::new(None);
        let window = Observation {
            monitor: Some([1280.0, 720.0]),
            ..seen(1280.0, 720.0, false)
        };
        assert_eq!(
            keeper.fit(window, Instant::now(), || None),
            (shrunk([1152.0, 648.0]), None)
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
            keeper.fit(window([1920.0, 1080.0], 1.0, false), start, || None),
            (None, None)
        );
        // During the drag: look again once it ends.
        assert_eq!(
            keeper.fit(window([1280.0, 720.0], 1.5, true), start, || None),
            (None, Some(MOVE_POLL))
        );
        assert_eq!(
            keeper.fit(
                window([2560.0, 1440.0], 1.5, true),
                start + MOVE_POLL,
                || None
            ),
            (None, Some(MOVE_POLL))
        );
        // Released on the 4K monitor: it fits there.
        let released = start + MOVE_POLL * 2;
        assert_eq!(
            keeper.fit(window([2560.0, 1440.0], 1.5, false), released, || None),
            (None, Some(DISPLAY_SETTLE))
        );
        assert_eq!(
            keeper.fit(
                window([2560.0, 1440.0], 1.5, false),
                released + DISPLAY_SETTLE,
                || None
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
            keeper.fit(window([1920.0, 1080.0], 1.0), start, || None),
            (None, None)
        );
        let moved = start + Duration::from_secs(5);
        assert_eq!(
            keeper.fit(window([1280.0, 720.0], 1.5), moved, || None),
            (None, Some(DISPLAY_SETTLE))
        );
        let next = moved + Duration::from_millis(16);
        assert_eq!(
            keeper.fit(window([2560.0, 1440.0], 1.5), next, || None),
            (None, Some(DISPLAY_SETTLE))
        );
        assert_eq!(
            keeper.fit(window([2560.0, 1440.0], 1.5), next + DISPLAY_SETTLE, || {
                None
            }),
            (None, None)
        );
        // A 1920 x 1080 monitor at 150% is too small, once it is really there.
        let small = next + Duration::from_secs(5);
        assert_eq!(
            keeper.fit(window([1280.0, 720.0], 1.5), small, || None),
            (None, Some(DISPLAY_SETTLE))
        );
        assert_eq!(
            keeper.fit(
                window([1280.0, 720.0], 1.5),
                small + Duration::from_millis(100),
                || None
            ),
            (None, Some(DISPLAY_SETTLE - Duration::from_millis(100)))
        );
        assert_eq!(
            keeper.fit(window([1280.0, 720.0], 1.5), small + DISPLAY_SETTLE, || {
                None
            }),
            (shrunk([1152.0, 648.0]), None)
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
                resize = keeper.fit(Observation::of(ui.ctx()), start + at, || None);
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
            (shrunk([1152.0, 648.0]), None)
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
            (shrunk([900.0, 486.0]), None)
        );
        // Two monitors can have the same size in points at different scales.
        assert_eq!(
            fit(1.0, [960.0, 540.0], [1152.0, 648.0], second * 9),
            (None, Some(DISPLAY_SETTLE))
        );
        assert_eq!(
            fit(1.0, [960.0, 540.0], [1152.0, 648.0], second * 10),
            (shrunk([900.0, 486.0]), None)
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
