//! What the App Store variant has in place of Open in ArcForge: no button.

use super::{NSStackView, PreviewController};

pub(super) struct Buttons;

impl Buttons {
    pub(super) fn add(_: &PreviewController, _: &NSStackView, _: &NSStackView) -> Self {
        Self
    }

    pub(super) fn show_under_message(&self, _: bool) {}

    pub(super) fn detach(&self) {}
}
