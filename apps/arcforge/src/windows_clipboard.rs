//! The Windows clipboard behind ArcForge's copy and paste.

use arboard::{Clipboard, Error};
use arcforge_ui_egui::{ClipboardError, SystemClipboard};

pub(crate) struct WindowsClipboard;

impl SystemClipboard for WindowsClipboard {
    fn read_text(&mut self) -> Result<Option<String>, ClipboardError> {
        match Clipboard::new().and_then(|mut clipboard| clipboard.get_text()) {
            Ok(text) => Ok(Some(text)),
            Err(Error::ContentNotAvailable) => Ok(None),
            Err(error) => Err(reason(&error)),
        }
    }

    fn write_text(&mut self, text: &str) -> Result<(), ClipboardError> {
        Clipboard::new()
            .and_then(|mut clipboard| clipboard.set_text(text))
            .map_err(|error| reason(&error))
    }
}

fn reason(error: &Error) -> ClipboardError {
    match error {
        Error::ClipboardOccupied => ClipboardError::Busy,
        // The text completes a sentence in the status line.
        Error::ConversionFailure => {
            ClipboardError::Failed("the text on the clipboard could not be read".into())
        }
        _ => ClipboardError::Failed("Windows refused access to the clipboard".into()),
    }
}
