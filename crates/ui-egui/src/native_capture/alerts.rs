//! Showing any alert of the inventory through the workspace's presenter.

use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::super::{ArchiveWorkspace, NativeAlert, NativeAlertFuture, lifecycle};

impl ArchiveWorkspace {
    /// Show `alert` as the workspace shows its own, attached to `parent`.
    /// The answer comes back and changes nothing.
    pub fn show_native_capture_alert<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        alert: NativeAlert,
        parent: &W,
    ) -> Option<NativeAlertFuture> {
        let shown = lifecycle::present_alert(&mut self.native_alerts, alert, parent);
        self.native_capture_alert = shown.is_some();
        shown
    }

    /// The alert of [`Self::show_native_capture_alert`] has its answer.
    pub fn end_native_capture_alert(&mut self) {
        self.native_capture_alert = false;
    }

    /// Whether an archive is open with a selection and no job runs.
    pub fn ready_for_native_capture_alerts(&self) -> bool {
        self.document.is_some() && self.selected.is_some() && self.current.is_none()
    }
}
