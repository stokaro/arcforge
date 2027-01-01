//! The secondary windows: Settings (#142, #144), Activity (#147), Find a
//! Command (#146), Select by Filter (#47) and New Archive (#1124).
//!
//! The workspace describes an open window as an [`arcforge_form::Form`]. The
//! macOS and Windows shells show it with their own controls; elsewhere the
//! workspace draws it ([`drawn`]). What the user does comes back as a
//! [`FormEvent`] and changes the workspace, and the next frame describes the
//! result. A window therefore never keeps a state of its own.

mod activity;
mod commands;
mod drawn;
pub use drawn::{ParentWindow, ViewportWindows};

/// The viewport of `window` over the first archive window.
#[cfg(test)]
pub(super) fn drawn_viewport(window: FormWindow) -> egui::ViewportId {
    drawn::viewport(egui::ViewportId::ROOT, window)
}
mod filter;
mod formats;
mod preset;
mod presets;
mod saved_filters;
mod settings;

pub(super) use activity::ClearLog;
#[cfg(test)]
pub(super) use activity::clear_alert;
use arcforge_form::{Form, FormEvent};
#[cfg(test)]
pub(super) use commands::find_commands;
#[cfg(feature = "native-capture")]
pub(super) use drawn::show_detail_end;

use super::row_menu::MenuCommand;
use super::{ArchiveWorkspace, WorkspaceCommand};

/// What a form of another module is made of.
pub(crate) mod rows {
    pub(crate) use super::preset::binary_size;
    pub(crate) use super::settings::{column, press, row, table_button};
}

pub use filter::FilterStart;
pub(super) use presets::{PresetPath, PresetWork};
pub use settings::SettingsPage;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum FormWindow {
    Settings,
    Activity,
    Commands,
    Filter,
    /// One saved preset (#48), opened from Settings.
    Preset,
    /// What a new archive is made of (#1124). It holds the archive window
    /// that the archive will open in.
    NewArchive,
}

impl FormWindow {
    pub const ALL: [Self; 6] = [
        Self::Settings,
        Self::Activity,
        Self::Commands,
        Self::Filter,
        Self::Preset,
        Self::NewArchive,
    ];
}

/// A row's key made from what the row stands for (FNV-1a), so an event for
/// it never reaches the row that took its position.
pub(super) fn table_key(bytes: impl IntoIterator<Item = u8>) -> u32 {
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
    /// The platform, beside the archive window: macOS. New Archive is a
    /// sheet on it.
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
    icons: settings::icons::State,
    activity: Option<activity::State>,
    commands: Option<commands::State>,
    filter: Option<filter::State>,
    preset: Option<preset::State>,
    /// New Archive has its own state and says when its window is open.
    new_archive: bool,
    /// The archive window shows New Archive itself.
    stands_alone: bool,
    /// The archive window has the keyboard while New Archive waits behind
    /// it: when to ask for its place in front again, and how many times.
    raising: Option<(f64, u8)>,
    /// The system's windows of the drawn ones.
    windows: Option<std::sync::Arc<dyn drawn::ViewportWindows>>,
    own_window: super::AlertParent,
    /// The window of New Archive that is tied to its archive window.
    tied: Option<raw_window_handle::RawWindowHandle>,
    /// The viewport of the archive window.
    owner: egui::ViewportId,
    /// The rules of Select by Filter when it closed.
    last_filter: Option<filter::Rules>,
    /// Rules that are not saved, of the filters the window does not show.
    unsaved_filters: Vec<filter::Rules>,
    /// What each window of the platform shows, by [`FormWindow`].
    shown: [Option<Form>; FormWindow::ALL.len()],
    activate: [bool; FormWindow::ALL.len()],
    /// The texts that each window has reported: [`Form::edits`].
    edits: [u64; FormWindow::ALL.len()],
    /// The window reported a change, and hears what became of it even when
    /// the form is the same: a control may show a value that was refused.
    answer: [bool; FormWindow::ALL.len()],
    /// Settings closed for a question over the archive window, and opens
    /// again where it was.
    return_to: Option<settings::State>,
    /// The same for a preset, also before it opens in place of Settings.
    waiting_preset: Option<preset::State>,
    /// The window the last question came from, unless that was the archive
    /// window or a window that closed for it.
    asked_from: Option<FormWindow>,
    /// A command that waits until the window it came from is closed.
    after_close: Option<MenuCommand>,
    /// What the search field of each drawn window holds.
    queries: [String; FormWindow::ALL.len()],
    settings_return: Option<egui::Id>,
}

impl Forms {
    fn is_open(&self, window: FormWindow) -> bool {
        match window {
            FormWindow::Settings => self.settings.is_some(),
            FormWindow::Activity => self.activity.is_some(),
            FormWindow::Commands => self.commands.is_some(),
            FormWindow::Filter => self.filter.is_some(),
            FormWindow::Preset => self.preset.is_some(),
            FormWindow::NewArchive => self.new_archive,
        }
    }

    fn is_modal(&self, window: FormWindow) -> bool {
        match window {
            FormWindow::Activity => false,
            FormWindow::NewArchive => self.host != FormHost::Drawn,
            _ => self.host == FormHost::Modal,
        }
    }

    /// The next question belongs to the archive window.
    pub(super) fn forget_question(&mut self) {
        self.asked_from = None;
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
            FormWindow::Preset => self.preset = None,
            FormWindow::NewArchive => self.new_archive = false,
        }
        self.queries[window as usize].clear();
    }

    /// The preset of the open window, or of the one that comes back.
    fn preset_state(&mut self) -> Option<&mut preset::State> {
        self.preset.as_mut().or(self.waiting_preset.as_mut())
    }

    /// A window holds the archive window. New Archive does so itself, as it
    /// did before it had a window.
    pub(super) fn modal_open(&self) -> bool {
        FormWindow::ALL
            .into_iter()
            .filter(|window| *window != FormWindow::NewArchive)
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

    #[cfg(target_os = "macos")]
    pub(super) fn appkit_forms(&self) -> bool {
        self.forms.host == FormHost::Modeless
    }

    pub fn form_window_open(&self, window: FormWindow) -> bool {
        self.forms.is_open(window)
    }

    /// Settings, Find a Command and Select by Filter change what the archive
    /// window does, so they wait for a running operation or an open question.
    /// Beside it, as on macOS, they change only what comes next.
    pub(super) fn can_open_settings(&self) -> bool {
        self.forms.host == FormHost::Modeless
            || self.workspace_idle() && (!self.extraction.open || self.inline_extraction())
    }

    /// A question, a panel or the prompt of the system is over New Archive.
    pub(super) fn new_archive_asks(&self) -> bool {
        self.new_archive
            .as_ref()
            .filter(|it| it.window_open())
            .is_some_and(|it| it.asking() || self.native_picker_pending())
    }

    /// The window that asks the question on screen, where the platform
    /// shows it beside the archive window. Its alerts belong to it.
    pub fn question_window(&self) -> Option<FormWindow> {
        if self.forms.host == FormHost::Drawn {
            let own = self.forms.windows.is_some() && !self.new_archive_is_alone();
            return (own && self.new_archive_asks()).then_some(FormWindow::NewArchive);
        }
        if self.clear_log.is_some() {
            return Some(FormWindow::Activity);
        }
        if self.new_archive_window_open() {
            return self.new_archive_asks().then_some(FormWindow::NewArchive);
        }
        let asks = self.write_limits_dialog.is_some()
            || self.mac_metadata_dialog.is_some()
            || self.reset_settings_dialog.is_some()
            || self.forget_all_dialog.is_some()
            || self.preset_work.asking()
            || self.native_picker_pending();
        #[cfg(target_os = "macos")]
        let asks = asks || self.preset_work.reviewing_import();
        self.forms
            .asked_from
            .filter(|window| asks && self.forms.is_open(*window))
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

    pub(super) fn poll_closed_icon_change(&mut self, context: &egui::Context) {
        if self.forms.settings.is_none()
            && let Some(message) = self.forms.icons.after_close(context)
        {
            self.error.get_or_insert(message);
        }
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
            self.forms.icons.reopen();
            self.forms.settings = Some(settings::State::new(page.unwrap_or_default()));
            // The user may have changed a default application since.
            if let Some(open_with) = &mut self.open_with {
                open_with.forget_lists();
            }
        }
    }

    /// Open the activity log, at `entry` when one is named.
    pub(super) fn open_activity(&mut self, entry: Option<u32>) {
        #[cfg(target_os = "macos")]
        self.activity.refresh_rows();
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
        let form = match window {
            FormWindow::Settings => self.settings_form(context),
            FormWindow::Activity => self.activity_form(),
            FormWindow::Commands => self.commands_form(context),
            FormWindow::Filter => self.filter_form(context),
            FormWindow::Preset => self.preset_form(),
            FormWindow::NewArchive => self.new_archive_form(),
        }?;
        Some(Form {
            edits: self.forms.edits[window as usize],
            ..form
        })
    }

    /// What the platform's windows must do to match the workspace. Call it
    /// once in each frame.
    pub fn take_form_updates(&mut self, context: &egui::Context) -> Vec<(FormWindow, FormUpdate)> {
        let mut updates = Vec::new();
        if self.forms.host == FormHost::Drawn {
            return updates;
        }
        self.sync_new_archive_window();
        // A window that holds the archive window closes first, and the host
        // hears of that at the end of this call.
        if self.forms.holds_archive_window() {
            if self.forms.after_close.is_some() {
                context.request_repaint();
            }
        } else if let Some(command) = self.forms.after_close.take() {
            self.run_menu_command(command, context);
        }
        self.reopen_forms(context);
        for window in FormWindow::ALL {
            if window == FormWindow::Settings && self.windows_workspace {
                // The workspace hosts this page, including its search and
                // keyboard focus. Other windows keep their native owners.
                continue;
            }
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

    /// New Archive opens and closes its window with its own steps.
    fn sync_new_archive_window(&mut self) {
        self.forms.new_archive = self
            .new_archive
            .as_ref()
            .is_some_and(super::new_archive::NewArchive::window_open);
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
        if window == FormWindow::NewArchive {
            self.cancel_new_archive();
        }
        let name = match window {
            FormWindow::Settings => "Settings",
            FormWindow::Activity => "the activity log",
            FormWindow::Commands => "the list of commands",
            FormWindow::Filter => "Select by Filter",
            FormWindow::Preset => "the preset",
            FormWindow::NewArchive => "New Archive",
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
        self.sync_new_archive_window();
        // A platform window can still send an event while it closes.
        if !self.forms.is_open(window) {
            return;
        }
        if event == FormEvent::Closed {
            self.forms.close(window);
            // The window is gone already.
            self.forms.shown[window as usize] = None;
            if window == FormWindow::NewArchive {
                self.cancel_new_archive();
            }
        } else {
            if event.is_text() {
                self.forms.edits[window as usize] += 1;
            }
            match window {
                FormWindow::Settings => self.apply_settings_event(event, context),
                FormWindow::Activity => self.apply_activity_event(event, context),
                FormWindow::Commands => self.apply_commands_event(event, context),
                FormWindow::Filter => self.apply_filter_event(event, context),
                FormWindow::Preset => self.apply_preset_event(event, context),
                FormWindow::NewArchive => self.apply_new_archive_event(event, context),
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
            self.forms.asked_from = Some(FormWindow::Settings);
        } else {
            // The Windows page shares its owner with the confirmation.
            // Keep the page so cancelling a confirmation returns to it.
            if self.windows_workspace
                && matches!(
                    command,
                    WorkspaceCommand::ResetWorkspaceSettings
                        | WorkspaceCommand::ForgetAllRememberedPasswords
                )
            {
                self.forms.return_to = self.forms.settings.take();
            }
            let command = MenuCommand::Workspace(command);
            self.close_form_for(FormWindow::Settings, command, context);
        }
    }

    pub(super) fn return_to_general_after_reset(&mut self) {
        if self.windows_workspace && self.forms.return_to.is_some() {
            self.forms.return_to = Some(settings::State::new(SettingsPage::General));
        }
    }

    /// A window that closed to let the archive window ask something, or to
    /// make room for another window, opens again once that is over.
    fn reopen_forms(&mut self, context: &egui::Context) {
        if self.forms.waiting_preset.is_none() && self.forms.return_to.is_none() {
            return;
        }
        if self.forms.holds_archive_window() {
            // The window before it closes in this frame.
            context.request_repaint();
            return;
        }
        if self.native_picker_pending() || self.modal_archive_alert_pending() {
            return;
        }
        if self.forms.waiting_preset.is_some() {
            self.forms.preset = self.forms.waiting_preset.take();
        } else if self.forms.settings.is_none() && self.forms.preset.is_none() {
            self.forms.settings = self.forms.return_to.take();
        }
    }
}
