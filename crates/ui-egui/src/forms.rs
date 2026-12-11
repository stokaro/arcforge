//! The secondary windows: Settings (#142, #144), Activity (#147), Find a
//! Command (#146) and Select by Filter (#47).
//!
//! The workspace describes an open window as an [`arcforge_form::Form`]. The
//! macOS and Windows shells show it with their own controls; elsewhere the
//! workspace draws it ([`drawn`]). What the user does comes back as a
//! [`FormEvent`] and changes the workspace, and the next frame describes the
//! result. A window therefore never keeps a state of its own.

mod activity;
mod commands;
mod drawn;
mod filter;
mod formats;
mod saved_filters;
mod settings;

pub(super) use activity::ClearLog;
#[cfg(test)]
pub(super) use activity::clear_alert;
use arcforge_form::{Form, FormEvent};
#[cfg(test)]
pub(super) use commands::find_commands;

use super::row_menu::MenuCommand;
use super::{ArchiveWorkspace, WorkspaceCommand};

pub use filter::FilterStart;
pub use settings::SettingsPage;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum FormWindow {
    Settings,
    Activity,
    Commands,
    Filter,
}

impl FormWindow {
    pub const ALL: [Self; 4] = [Self::Settings, Self::Activity, Self::Commands, Self::Filter];
}

/// A row's key made from what the row stands for (FNV-1a), so an event for
/// it never reaches the row that took its position.
fn table_key(bytes: impl IntoIterator<Item = u8>) -> u32 {
    bytes.into_iter().fold(0x811c_9dc5, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    })
}

/// Who shows the windows.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FormHost {
    /// The workspace draws them in windows of their own.
    #[default]
    Drawn,
    /// The platform, beside the archive window: macOS.
    Modeless,
    /// The platform. Settings, Find a Command and Select by Filter hold the
    /// archive window until they close, as Windows dialogs do; Activity
    /// does not.
    Modal,
}

/// What the host does with one window now.
#[derive(Clone, Debug, PartialEq)]
pub enum FormUpdate {
    Show {
        form: Form,
        modal: bool,
    },
    Update(Form),
    /// Bring the open window to the front.
    Activate,
    Close,
}

#[derive(Default)]
pub(super) struct Forms {
    host: FormHost,
    settings: Option<settings::State>,
    activity: Option<activity::State>,
    commands: Option<commands::State>,
    filter: Option<filter::State>,
    /// The rules of Select by Filter when it closed.
    last_filter: Option<filter::Rules>,
    /// What each window of the platform shows, by [`FormWindow`].
    shown: [Option<Form>; FormWindow::ALL.len()],
    activate: [bool; FormWindow::ALL.len()],
    /// The window reported a change, and hears what became of it even when
    /// the form is the same: a control may show a value that was refused.
    answer: [bool; FormWindow::ALL.len()],
    /// Settings closed for a question over the archive window, and opens
    /// again where it was.
    return_to: Option<settings::State>,
    /// The last question came from Settings, not from the menus.
    asked_from_settings: bool,
    /// A command that waits until the window it came from is closed.
    after_close: Option<MenuCommand>,
    /// What the search field of each drawn window holds.
    queries: [String; FormWindow::ALL.len()],
}

impl Forms {
    fn is_open(&self, window: FormWindow) -> bool {
        match window {
            FormWindow::Settings => self.settings.is_some(),
            FormWindow::Activity => self.activity.is_some(),
            FormWindow::Commands => self.commands.is_some(),
            FormWindow::Filter => self.filter.is_some(),
        }
    }

    fn is_modal(&self, window: FormWindow) -> bool {
        self.host == FormHost::Modal && window != FormWindow::Activity
    }

    /// The next question belongs to the archive window.
    pub(super) fn forget_question(&mut self) {
        self.asked_from_settings = false;
    }

    fn close(&mut self, window: FormWindow) {
        match window {
            FormWindow::Settings => self.settings = None,
            FormWindow::Activity => self.activity = None,
            FormWindow::Commands => self.commands = None,
            FormWindow::Filter => {
                if let Some(state) = self.filter.take() {
                    self.last_filter = Some(state.into_rules());
                }
            }
        }
        self.queries[window as usize].clear();
    }

    /// A window holds the archive window.
    pub(super) fn modal_open(&self) -> bool {
        FormWindow::ALL
            .into_iter()
            .any(|window| self.is_modal(window) && self.is_open(window))
    }

    /// A window of the platform that holds the archive window is still on
    /// screen, also when the workspace closed it in this frame.
    pub(super) fn holds_archive_window(&self) -> bool {
        FormWindow::ALL
            .into_iter()
            .any(|window| self.is_modal(window) && self.shown[window as usize].is_some())
    }
}

impl ArchiveWorkspace {
    /// Let the platform show these windows.
    pub fn set_form_host(&mut self, host: FormHost) {
        self.forms.host = host;
    }

    pub fn form_window_open(&self, window: FormWindow) -> bool {
        self.forms.is_open(window)
    }

    /// Settings, Find a Command and Select by Filter change what the archive
    /// window does, so they wait for a running operation or an open question.
    /// Beside it, as on macOS, they change only what comes next.
    pub(super) fn can_open_settings(&self) -> bool {
        self.forms.host == FormHost::Modeless || self.workspace_idle() && !self.extraction.open
    }

    /// The window that asks the question on screen, where the platform
    /// shows it beside the archive window. Its alerts belong to it.
    pub fn question_window(&self) -> Option<FormWindow> {
        if self.forms.host == FormHost::Drawn {
            return None;
        }
        if self.clear_log.is_some() {
            return Some(FormWindow::Activity);
        }
        let asks = self.write_limits_dialog.is_some()
            || self.mac_metadata_dialog.is_some()
            || self.reset_settings_dialog.is_some()
            || self.forget_all_dialog.is_some()
            || self.native_picker_pending();
        (asks && self.forms.asked_from_settings && self.forms.settings.is_some())
            .then_some(FormWindow::Settings)
    }

    /// A window drawn inside the archive window takes its input.
    pub(super) fn forms_block_workspace(&self, context: &egui::Context) -> bool {
        self.forms.host == FormHost::Drawn
            && context.embed_viewports()
            && FormWindow::ALL
                .into_iter()
                .any(|window| self.forms.is_open(window))
    }

    /// Whether a window was open.
    #[cfg(feature = "native-capture")]
    pub(super) fn close_every_form(&mut self) -> bool {
        let mut open = false;
        for window in FormWindow::ALL {
            open |= self.forms.is_open(window);
            self.forms.close(window);
        }
        open
    }

    /// Close the last window drawn inside the archive window.
    pub(super) fn close_drawn_form(&mut self) -> bool {
        let open = FormWindow::ALL
            .into_iter()
            .rev()
            .find(|window| self.forms.is_open(*window));
        if self.forms.host != FormHost::Drawn || open.is_none() {
            return false;
        }
        open.inspect(|window| self.forms.close(*window));
        true
    }

    /// Open Settings, or bring it to the front, on `page` when one is named.
    pub(super) fn open_settings(&mut self, page: Option<SettingsPage>) {
        self.forms.return_to = None;
        if let Some(state) = &mut self.forms.settings {
            if let Some(page) = page {
                state.page = page;
            }
            self.forms.activate[FormWindow::Settings as usize] = true;
        } else {
            self.forms.settings = Some(settings::State::new(page.unwrap_or_default()));
            // The user may have changed a default application since.
            if let Some(open_with) = &mut self.open_with {
                open_with.forget_lists();
            }
        }
    }

    /// Open the activity log, at `entry` when one is named.
    pub(super) fn open_activity(&mut self, entry: Option<u32>) {
        if self.forms.activity.is_some() {
            self.forms.activate[FormWindow::Activity as usize] = true;
        }
        // The window opens with the latest operation and its report.
        let latest = self.activity.entries().last().map(|(key, _)| *key);
        let opens = self.forms.activity.is_none();
        let state = self.forms.activity.get_or_insert_default();
        if entry.is_some() || opens {
            state.show(entry.or(latest));
        }
    }

    pub(super) fn open_command_search(&mut self) {
        if self.forms.commands.is_some() {
            self.forms.activate[FormWindow::Commands as usize] = true;
        } else {
            self.forms.commands = Some(commands::State::default());
        }
    }

    /// The form of an open window, as the workspace is now.
    pub(super) fn form(&mut self, window: FormWindow, context: &egui::Context) -> Option<Form> {
        match window {
            FormWindow::Settings => self.settings_form(context),
            FormWindow::Activity => self.activity_form(),
            FormWindow::Commands => self.commands_form(context),
            FormWindow::Filter => self.filter_form(context),
        }
    }

    /// What the platform's windows must do to match the workspace. Call it
    /// once in each frame.
    pub fn take_form_updates(&mut self, context: &egui::Context) -> Vec<(FormWindow, FormUpdate)> {
        let mut updates = Vec::new();
        if self.forms.host == FormHost::Drawn {
            return updates;
        }
        // A window that holds the archive window closes first, and the host
        // hears of that at the end of this call.
        if self.forms.holds_archive_window() {
            if self.forms.after_close.is_some() {
                context.request_repaint();
            }
        } else if let Some(command) = self.forms.after_close.take() {
            self.run_menu_command(command, context);
        }
        self.reopen_settings();
        for window in FormWindow::ALL {
            let index = window as usize;
            let activate = std::mem::take(&mut self.forms.activate[index]);
            let answer = std::mem::take(&mut self.forms.answer[index]);
            let form = self.form(window, context);
            let modal = self.forms.is_modal(window);
            let shown = &mut self.forms.shown[index];
            match form {
                None => {
                    if shown.take().is_some() {
                        updates.push((window, FormUpdate::Close));
                    }
                }
                Some(form) if shown.is_none() => {
                    *shown = Some(form.clone());
                    updates.push((window, FormUpdate::Show { form, modal }));
                }
                Some(form) => {
                    if answer || shown.as_ref() != Some(&form) {
                        *shown = Some(form.clone());
                        updates.push((window, FormUpdate::Update(form)));
                    }
                    if activate {
                        updates.push((window, FormUpdate::Activate));
                    }
                }
            }
        }
        updates
    }

    /// The platform could not open `window`.
    pub fn form_window_failed(
        &mut self,
        window: FormWindow,
        reason: &str,
        context: &egui::Context,
    ) {
        self.forms.close(window);
        self.forms.shown[window as usize] = None;
        let name = match window {
            FormWindow::Settings => "Settings",
            FormWindow::Activity => "the activity log",
            FormWindow::Commands => "the list of commands",
            FormWindow::Filter => "Select by Filter",
        };
        self.error = Some(arcforge_core::archive::escape_display(&format!(
            "Could not open {name}: {reason}"
        )));
        context.request_repaint();
    }

    /// Apply what the user did in `window`.
    pub fn apply_form_event(
        &mut self,
        window: FormWindow,
        event: FormEvent,
        context: &egui::Context,
    ) {
        // A platform window can still send an event while it closes.
        if !self.forms.is_open(window) {
            return;
        }
        if event == FormEvent::Closed {
            self.forms.close(window);
            // The window is gone already.
            self.forms.shown[window as usize] = None;
        } else {
            match window {
                FormWindow::Settings => self.apply_settings_event(event, context),
                FormWindow::Activity => self.apply_activity_event(event, context),
                FormWindow::Commands => self.apply_commands_event(event, context),
                FormWindow::Filter => self.apply_filter_event(event, context),
            }
            self.forms.answer[window as usize] = true;
        }
        context.request_repaint();
    }

    /// Close `window` and run `command` in the archive window. The platform
    /// closes a window that holds the archive window in this frame, and the
    /// command runs in the next one: a question it asks must not open while
    /// the window that asked for it still closes.
    fn close_form_for(
        &mut self,
        window: FormWindow,
        command: MenuCommand,
        context: &egui::Context,
    ) {
        let modal = self.forms.is_modal(window);
        self.forms.close(window);
        if modal {
            self.forms.after_close = Some(command);
        } else {
            self.run_menu_command(command, context);
        }
    }

    /// Run `command`, which opens another window or asks something. On
    /// macOS Settings stays open beside it, as its windows do.
    fn ask_from_settings(&mut self, command: WorkspaceCommand, context: &egui::Context) {
        if self.forms.host == FormHost::Modeless {
            self.dispatch_command(command, context);
            self.forms.asked_from_settings = true;
        } else {
            let command = MenuCommand::Workspace(command);
            self.close_form_for(FormWindow::Settings, command, context);
        }
    }

    /// Settings closed to let the archive window ask something, and opens
    /// again once that is over.
    fn reopen_settings(&mut self) {
        if self.forms.return_to.is_some()
            && self.forms.settings.is_none()
            && !self.native_picker_pending()
            && !self.modal_archive_alert_pending()
        {
            self.forms.settings = self.forms.return_to.take();
        }
    }
}
