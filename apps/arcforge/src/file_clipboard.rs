//! The files of the system clipboard, for Copy and Paste between archive
//! windows and file managers (#55).

use std::path::PathBuf;

use arboard::{Clipboard, Error};
use arcforge_ui_egui::{ClipboardError, FileClipboard, FileClipboardSupport};

/// The platform's file clipboard, or why there is none.
pub(crate) fn support() -> FileClipboardSupport {
    // Without an X server the clipboard of a Wayland session is out of
    // reach: the compositors ArcForge supports offer no clipboard protocol
    // to a window that does not have focus.
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    if std::env::var_os("DISPLAY").is_none() {
        return FileClipboardSupport::Missing(
            "this session has no X server (Xwayland), through which ArcForge exchanges files with \
             other apps",
        );
    }
    match Clipboard::new() {
        Ok(clipboard) => FileClipboardSupport::Available(Box::new(SystemFiles::new(clipboard))),
        Err(_) => FileClipboardSupport::Missing("the system refused access to the clipboard"),
    }
}

struct SystemFiles {
    /// On X11 the clipboard is served by the process that put files on it,
    /// for as long as its clipboard object lives. Elsewhere each request
    /// opens the clipboard anew, as the text clipboard does.
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    held: Clipboard,
}

impl SystemFiles {
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    fn new(clipboard: Clipboard) -> Self {
        Self { held: clipboard }
    }

    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    fn new(_: Clipboard) -> Self {
        Self {}
    }

    fn with<T>(
        &mut self,
        request: impl FnOnce(&mut Clipboard) -> Result<T, Error>,
    ) -> Result<T, Error> {
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        return request(&mut self.held);
        #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
        request(&mut Clipboard::new()?)
    }
}

impl FileClipboard for SystemFiles {
    fn read_files(&mut self) -> Result<Option<Vec<PathBuf>>, ClipboardError> {
        match self.with(|clipboard| clipboard.get().file_list()) {
            Ok(files) if files.is_empty() => Ok(None),
            Ok(files) => Ok(Some(files)),
            Err(Error::ContentNotAvailable) => Ok(None),
            Err(error) => Err(reason(&error)),
        }
    }

    fn write_files(&mut self, files: &[PathBuf], private: bool) -> Result<(), ClipboardError> {
        self.with(|clipboard| {
            let set = clipboard.set();
            if !private {
                return set.file_list(files);
            }
            #[cfg(target_os = "macos")]
            let set = arboard::SetExtApple::exclude_from_history(set);
            #[cfg(windows)]
            let set = {
                use arboard::SetExtWindows as _;
                set.exclude_from_history().exclude_from_cloud()
            };
            #[cfg(any(target_os = "linux", target_os = "freebsd"))]
            let set = arboard::SetExtLinux::exclude_from_history(set);
            set.file_list(files)
        })
        .map_err(|error| reason(&error))
    }

    fn read_text(&mut self) -> Result<Option<String>, ClipboardError> {
        match self.with(|clipboard| clipboard.get_text()) {
            Ok(text) => Ok(Some(text)),
            Err(Error::ContentNotAvailable) => Ok(None),
            Err(error) => Err(reason(&error)),
        }
    }

    fn clear(&mut self) -> Result<(), ClipboardError> {
        self.with(Clipboard::clear).map_err(|error| reason(&error))
    }
}

fn reason(error: &Error) -> ClipboardError {
    match error {
        Error::ClipboardOccupied => ClipboardError::Busy,
        Error::ConversionFailure => {
            ClipboardError::Failed("what the clipboard holds could not be read")
        }
        _ => ClipboardError::Failed("the system refused access to the clipboard"),
    }
}
