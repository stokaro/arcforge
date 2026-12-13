//! Files dropped on the window from other applications under Wayland (#55).
//!
//! winit 0.30 binds no data device under Wayland, and Mutter sends the drags
//! of a seat only to the data device a client created last, which is the
//! clipboard's. The local copy of the clipboard crate under
//! `vendor/smithay-clipboard` reports the drags of files; this hands those
//! over the main window to egui as winit hands over drops on X11, so a drop
//! goes through the same review as Add.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use smithay_clipboard::drag::FileDrag;

/// The drag over the main window and the files dropped on it, shared with
/// the clipboard's thread.
#[derive(Clone, Default)]
pub(crate) struct WaylandDrops(Arc<Mutex<Drops>>);

#[derive(Debug, Default, PartialEq)]
struct Drops {
    hovered: Vec<PathBuf>,
    dropped: Vec<PathBuf>,
}

impl WaylandDrops {
    /// Take the files dragged onto the main window from now on. A window of
    /// X11 gets them from winit instead.
    pub(crate) fn install(creation: &eframe::CreationContext<'_>) -> Self {
        let drops = Self::default();
        let Some(window) = wayland_surface(creation) else {
            return drops;
        };
        let shared = drops.clone();
        let context = creation.egui_ctx.clone();
        smithay_clipboard::drag::set_file_drop_handler(move |event| {
            let taken = shared.apply(window, event);
            context.request_repaint();
            taken
        });
        drops
    }

    /// Record the event; `true` when it concerns the main window. Other
    /// windows, such as a detached preview, take no files.
    fn apply(&self, window: usize, event: FileDrag) -> bool {
        let mut drops = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match event {
            FileDrag::Entered { surface } => surface == window,
            FileDrag::Hovered { surface, paths } if surface == window => {
                drops.hovered = paths;
                true
            }
            FileDrag::Left { surface } if surface == window => {
                drops.hovered.clear();
                true
            }
            FileDrag::Dropped { surface, paths } if surface == window => {
                drops.hovered.clear();
                drops.dropped.extend(paths);
                true
            }
            FileDrag::Hovered { .. } | FileDrag::Left { .. } | FileDrag::Dropped { .. } => false,
        }
    }

    /// Give egui the files over the window and those dropped since the last
    /// frame.
    pub(crate) fn feed_input(&self, input: &mut egui::RawInput) {
        let mut drops = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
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

/// The address of the main window's `wl_surface` proxy, as the clipboard's
/// thread sees it.
fn wayland_surface(creation: &eframe::CreationContext<'_>) -> Option<usize> {
    match creation.window_handle().ok()?.as_raw() {
        RawWindowHandle::Wayland(handle) => Some(handle.surface.as_ptr() as usize),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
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
        drops.feed_input(&mut input);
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
        drops.feed_input(&mut input);
        assert!(input.hovered_files.is_empty());
        let dropped: Vec<_> = input.dropped_files.iter().map(|file| file.path()).collect();
        assert_eq!(dropped, [Path::new("/a.txt"), Path::new("/b")]);
        let mut again = egui::RawInput::default();
        drops.feed_input(&mut again);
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
        drops.feed_input(&mut input);
        assert!(input.hovered_files.is_empty() && input.dropped_files.is_empty());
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
