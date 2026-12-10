//! The command catalog shared by the Windows dialog and the AppKit Settings sheet.

use std::fmt::Write as _;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use arcforge_core::{Availability, COMMANDS};

use super::{AlertParent, ArchiveWorkspace, NativeAlertAnswer, NativeAlertFuture, PickerRepaint};

/// A plain-text catalog for native controls that provide their own scrolling.
pub fn command_catalog_text() -> String {
    let mut entries = String::new();
    for command in COMMANDS {
        let availability = match command.availability {
            Availability::Implemented => "Available",
            Availability::Planned => "Planned",
        };
        let _ = writeln!(
            entries,
            "{} · {availability}\n{}\n",
            command.name, command.description
        );
    }
    entries
}

#[derive(Default)]
pub(super) struct CommandCatalog {
    presenter: Option<Box<dyn FnMut(AlertParent) -> NativeAlertFuture>>,
    pending: Option<NativeAlertFuture>,
}

impl CommandCatalog {
    pub(super) fn has_presenter(&self) -> bool {
        self.presenter.is_some()
    }

    pub(super) fn active(&self) -> bool {
        self.pending.is_some()
    }
}

impl ArchiveWorkspace {
    /// Install the shell's owned window for Command availability.
    pub fn set_command_catalog_presenter(
        &mut self,
        presenter: impl FnMut(AlertParent) -> NativeAlertFuture + 'static,
    ) {
        self.command_catalog.presenter = Some(Box::new(presenter));
    }

    pub(super) fn can_show_command_catalog(&self) -> bool {
        !self.command_catalog.has_presenter() || (self.workspace_idle() && !self.extraction.open)
    }

    pub(super) fn service_command_catalog(&mut self, parent: AlertParent, context: &egui::Context) {
        if self.command_catalog.has_presenter()
            && std::mem::take(&mut self.show_commands)
            && self.can_show_command_catalog()
            && let Some(presenter) = &mut self.command_catalog.presenter
        {
            self.command_catalog.pending = Some(presenter(parent));
        }
        let Some(pending) = &mut self.command_catalog.pending else {
            return;
        };
        let waker = Waker::from(Arc::new(PickerRepaint(context.clone())));
        if let Poll::Ready(answer) = pending.as_mut().poll(&mut Context::from_waker(&waker)) {
            self.command_catalog.pending = None;
            if let NativeAlertAnswer::Unavailable(reason) = answer {
                self.error = Some(arcforge_core::archive::escape_display(&format!(
                    "Could not open Command availability: {reason}"
                )));
            }
            context.request_repaint();
        }
    }
}
