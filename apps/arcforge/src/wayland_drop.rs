//! Files dropped on the window from other applications under Wayland (#55).
//!
//! winit 0.30 binds no data device under Wayland, and Mutter sends the drags
//! of a seat only to the data device a client created last, which is the
//! clipboard's. The local copy of the clipboard crate under
//! `vendor/smithay-clipboard` reports the drags of files; this hands those
//! over their archive window to egui as winit hands over drops on X11, so a drop
//! goes through the same review as Add.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use smithay_clipboard::drag::FileDrag;

/// The drag over an archive window and the files dropped on it, shared with
/// the clipboard's thread.
#[derive(Clone, Default)]
pub(crate) struct WaylandDrops(Arc<Mutex<Drops>>);

#[derive(Debug, Default, PartialEq)]
struct Drops {
    hovered: Vec<PathBuf>,
    dropped: Vec<PathBuf>,
    /// Latest surface coordinates. Keep them until a frame can deliver
    /// them together with the file manager's asynchronous URI list.
    position: Option<(f64, f64)>,
    /// The drag left after it moved over the window: egui's pointer is gone.
    gone: bool,
}

impl WaylandDrops {
    /// Record the event if it concerns this archive window.
    fn apply(&self, window: usize, event: FileDrag) -> bool {
        let mut drops = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match event {
            FileDrag::Entered { surface } if surface == window => {
                // A refused offer can end before any paths arrive, without
                // a Left event. Never use its position for the next offer.
                drops.position = None;
                true
            }
            FileDrag::Hovered { surface, paths } if surface == window => {
                drops.hovered = paths;
                true
            }
            FileDrag::Moved { surface, x, y } if surface == window => {
                drops.position = Some((x, y));
                drops.gone = false;
                true
            }
            FileDrag::Left { surface } if surface == window => {
                drops.hovered.clear();
                drops.position = None;
                drops.gone = true;
                true
            }
            FileDrag::Dropped { surface, paths } if surface == window => {
                drops.hovered.clear();
                drops.dropped.extend(paths);
                true
            }
            FileDrag::Entered { .. }
            | FileDrag::Hovered { .. }
            | FileDrag::Moved { .. }
            | FileDrag::Left { .. }
            | FileDrag::Dropped { .. } => false,
        }
    }

    /// Give egui the files over the window and those dropped since the last
    /// frame, and where the drag is, as winit reports it on the other
    /// systems. `zoom` is the window's zoom factor: surface coordinates are
    /// logical pixels, and egui's points are those divided by the zoom.
    pub(crate) fn feed_input(&self, input: &mut egui::RawInput, zoom: f32) {
        let mut drops = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        // The workspace ignores drag coordinates without files. A stationary
        // pointer may never send another motion after the list arrives.
        if (!drops.hovered.is_empty() || !drops.dropped.is_empty())
            && let Some((x, y)) = drops.position.take()
        {
            let zoom = if zoom > 0.0 { zoom } else { 1.0 };
            input.events.push(egui::Event::PointerMoved(egui::pos2(
                x as f32 / zoom,
                y as f32 / zoom,
            )));
        }
        if std::mem::take(&mut drops.gone) {
            input.events.push(egui::Event::PointerGone);
        }
        if !drops.hovered.is_empty() {
            input.hovered_files = drops
                .hovered
                .iter()
                .map(|path| egui::HoveredFile {
                    path: Some(path.clone()),
                    ..Default::default()
                })
                .collect();
        }
        input.dropped_files.extend(
            drops
                .dropped
                .drain(..)
                .map(|path| Arc::new(DroppedPath(path)) as egui::DroppedFileHandle),
        );
    }
}

/// A file dropped on the window, as egui-winit gives one on X11.
#[derive(Debug)]
struct DroppedPath(PathBuf);

impl egui::DroppedFile for DroppedPath {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|error| error.to_string())
    }
}

/// The address of the window's `wl_surface` proxy, as the clipboard's
/// thread sees it.
fn wayland_surface(owner: &impl HasWindowHandle) -> Option<usize> {
    match owner.window_handle().ok()?.as_raw() {
        RawWindowHandle::Wayland(handle) => Some(handle.surface.as_ptr() as usize),
        _ => None,
    }
}

struct DropTarget {
    viewport: egui::ViewportId,
    drops: WaylandDrops,
}

/// The clipboard has one data device. Route by wl_surface, exactly as
/// winit routes a drop to the native window that owns it on X11.
#[derive(Default)]
pub(crate) struct WaylandDropTargets {
    targets: Arc<Mutex<HashMap<usize, DropTarget>>>,
    listening: bool,
}

impl WaylandDropTargets {
    pub(crate) fn associate(
        &mut self,
        frame: &eframe::Frame,
        context: &egui::Context,
        drops: &WaylandDrops,
    ) {
        let Some(surface) = wayland_surface(frame) else {
            return;
        };
        let viewport = context.viewport_id();
        {
            let mut targets = self
                .targets
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            targets.retain(|&id, target| id == surface || target.viewport != viewport);
            targets.entry(surface).or_insert_with(|| DropTarget {
                viewport,
                drops: drops.clone(),
            });
        }
        if !self.listening {
            self.listening = true;
            let targets = self.targets.clone();
            let context = context.clone();
            smithay_clipboard::drag::set_file_drop_handler(move |event| {
                let Some(viewport) = Self::dispatch(&targets, event) else {
                    return false;
                };
                context.request_repaint_of(viewport);
                true
            });
        }
    }

    pub(crate) fn forget(&mut self, viewport: egui::ViewportId) {
        self.targets
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .retain(|_, target| target.viewport != viewport);
    }

    fn dispatch(
        targets: &Mutex<HashMap<usize, DropTarget>>,
        event: FileDrag,
    ) -> Option<egui::ViewportId> {
        let surface = match &event {
            FileDrag::Entered { surface }
            | FileDrag::Hovered { surface, .. }
            | FileDrag::Moved { surface, .. }
            | FileDrag::Left { surface }
            | FileDrag::Dropped { surface, .. } => *surface,
        };
        let (viewport, drops) = {
            let targets = targets
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let target = targets.get(&surface)?;
            (target.viewport, target.drops.clone())
        };
        drops.apply(surface, event).then_some(viewport)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn a_drop_goes_to_the_document_that_owns_its_surface() {
        let root = WaylandDrops::default();
        let child = WaylandDrops::default();
        let child_id = egui::ViewportId::from_hash_of("child");
        let targets = Mutex::new(HashMap::from([
            (
                7,
                DropTarget {
                    viewport: egui::ViewportId::ROOT,
                    drops: root.clone(),
                },
            ),
            (
                8,
                DropTarget {
                    viewport: child_id,
                    drops: child.clone(),
                },
            ),
        ]));
        let event = FileDrag::Dropped {
            surface: 8,
            paths: paths(&["/child.zip"]),
        };
        assert_eq!(
            WaylandDropTargets::dispatch(&targets, event),
            Some(child_id)
        );
        let mut input = egui::RawInput::default();
        root.feed_input(&mut input, 1.0);
        assert!(input.dropped_files.is_empty());
        child.feed_input(&mut input, 1.0);
        assert_eq!(input.dropped_files.len(), 1);
        assert_eq!(input.dropped_files[0].path(), Path::new("/child.zip"));
    }

    #[test]
    fn a_drop_on_the_window_reaches_egui_once() {
        let drops = WaylandDrops::default();
        assert!(drops.apply(7, FileDrag::Entered { surface: 7 }));
        assert!(drops.apply(
            7,
            FileDrag::Hovered {
                surface: 7,
                paths: paths(&["/a.txt", "/b"])
            }
        ));
        let mut input = egui::RawInput::default();
        drops.feed_input(&mut input, 1.0);
        let hovered: Vec<_> = input
            .hovered_files
            .iter()
            .map(|file| file.path.clone())
            .collect();
        assert_eq!(hovered, [Some("/a.txt".into()), Some("/b".into())]);
        assert!(input.dropped_files.is_empty());

        assert!(drops.apply(
            7,
            FileDrag::Dropped {
                surface: 7,
                paths: paths(&["/a.txt", "/b"])
            }
        ));
        let mut input = egui::RawInput::default();
        drops.feed_input(&mut input, 1.0);
        assert!(input.hovered_files.is_empty());
        let dropped: Vec<_> = input.dropped_files.iter().map(|file| file.path()).collect();
        assert_eq!(dropped, [Path::new("/a.txt"), Path::new("/b")]);
        let mut again = egui::RawInput::default();
        drops.feed_input(&mut again, 1.0);
        assert!(again.dropped_files.is_empty());
    }

    #[test]
    fn other_windows_and_canceled_drags_take_nothing() {
        let drops = WaylandDrops::default();
        assert!(!drops.apply(7, FileDrag::Entered { surface: 9 }));
        assert!(!drops.apply(
            7,
            FileDrag::Dropped {
                surface: 9,
                paths: paths(&["/a"])
            }
        ));
        drops.apply(
            7,
            FileDrag::Hovered {
                surface: 7,
                paths: paths(&["/a"]),
            },
        );
        drops.apply(7, FileDrag::Left { surface: 7 });
        let mut input = egui::RawInput::default();
        drops.feed_input(&mut input, 1.0);
        assert!(input.hovered_files.is_empty() && input.dropped_files.is_empty());
        assert_eq!(*drops.0.lock().unwrap(), Drops::default());
    }

    #[test]
    fn a_late_file_list_keeps_the_last_position_without_another_motion() {
        for already_released in [false, true] {
            let drops = WaylandDrops::default();
            let surface = 7;
            drops.apply(surface, FileDrag::Entered { surface });
            // The file manager writes the URI list asynchronously. A frame
            // can run after the pointer stops, before the list is available.
            for x in [30.0, 60.0] {
                drops.apply(
                    surface,
                    FileDrag::Moved {
                        surface,
                        x,
                        y: 80.0,
                    },
                );
                let mut waiting = egui::RawInput::default();
                drops.feed_input(&mut waiting, 1.0);
                assert!(waiting.events.is_empty());
            }
            let paths = paths(&["/Review.zip"]);
            let ready = if already_released {
                FileDrag::Dropped { surface, paths }
            } else {
                FileDrag::Hovered { surface, paths }
            };
            drops.apply(surface, ready);
            let mut input = egui::RawInput::default();
            drops.feed_input(&mut input, 2.0);
            assert_eq!(input.dropped_files.len(), usize::from(already_released));
            assert_eq!(input.hovered_files.len(), usize::from(!already_released));
            assert_eq!(
                input.events,
                [egui::Event::PointerMoved(egui::pos2(30.0, 40.0))],
                "released before the list arrived: {already_released}"
            );
            let mut again = egui::RawInput::default();
            drops.feed_input(&mut again, 2.0);
            assert!(again.events.is_empty());
        }
    }

    #[test]
    fn a_new_offer_does_not_inherit_the_position_of_an_unreadable_offer() {
        let drops = WaylandDrops::default();
        let surface = 7;
        drops.apply(surface, FileDrag::Entered { surface });
        drops.apply(
            surface,
            FileDrag::Moved {
                surface,
                x: 30.0,
                y: 80.0,
            },
        );
        drops.apply(surface, FileDrag::Entered { surface });
        drops.apply(
            surface,
            FileDrag::Hovered {
                surface,
                paths: paths(&["/Review.zip"]),
            },
        );
        let mut input = egui::RawInput::default();
        drops.feed_input(&mut input, 1.0);
        assert!(input.events.is_empty());
    }

    #[test]
    fn the_drag_position_moves_the_pointer_until_the_drag_leaves() {
        let drops = WaylandDrops::default();
        drops.apply(
            7,
            FileDrag::Hovered {
                surface: 7,
                paths: paths(&["/a.txt"]),
            },
        );
        assert!(!drops.apply(
            7,
            FileDrag::Moved {
                surface: 9,
                x: 1.0,
                y: 2.0
            }
        ));
        assert!(drops.apply(
            7,
            FileDrag::Moved {
                surface: 7,
                x: 30.0,
                y: 50.0
            }
        ));
        let mut input = egui::RawInput::default();
        drops.feed_input(&mut input, 2.0);
        assert_eq!(
            input.events,
            [egui::Event::PointerMoved(egui::pos2(15.0, 25.0))]
        );
        // Each position is given once.
        let mut again = egui::RawInput::default();
        drops.feed_input(&mut again, 2.0);
        assert!(again.events.is_empty());

        drops.apply(7, FileDrag::Left { surface: 7 });
        let mut left = egui::RawInput::default();
        drops.feed_input(&mut left, 2.0);
        assert_eq!(left.events, [egui::Event::PointerGone]);
        assert_eq!(*drops.0.lock().unwrap(), Drops::default());
    }

    #[test]
    fn a_uri_list_gives_the_local_files() {
        let list = b"# from a file manager\r\nfile:///home/user/A%20b.txt\r\nfile://localhost/tmp/\
                     %C3%A9t%C3%A9\r\nhttps://example.com/x\r\nfile://other/share/x\r\nfile:/plain\n";
        assert_eq!(
            smithay_clipboard::drag::decode_uri_list(list),
            [
                PathBuf::from("/home/user/A b.txt"),
                PathBuf::from("/tmp/été"),
                PathBuf::from("/plain"),
            ]
        );
    }

    #[test]
    fn a_malformed_escape_is_left_out() {
        assert_eq!(
            smithay_clipboard::drag::decode_uri_list(b"file:///a%2\r\nfile:///b%zz\r\nfile:///c"),
            [PathBuf::from("/c")]
        );
    }
}
