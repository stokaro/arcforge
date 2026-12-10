//! Shared state and commands for a native desktop Settings window.

use arcforge_core::archive::{FilenameChoice, FilenameEncoding};
use arcforge_core::settings::{DesktopToolbar, ToolbarItem, ToolbarLabels};

use super::{ArchiveWorkspace, WorkspaceCommand};

/// The pages shared by the Windows and Linux Settings windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsPage {
    #[default]
    General,
    Toolbar,
}

/// Initial values for one native window. Filename review is bound to the
/// generation that supplied its draft, independent of toolbar preferences.
pub struct DesktopSettingsView {
    pub page: SettingsPage,
    pub generation: u64,
    pub filename: FilenameChoice,
    pub can_choose_filename: bool,
    pub toolbar: DesktopToolbar,
    pub toolbar_selection: ToolbarItem,
    pub toolbar_names: [&'static str; ToolbarItem::DEFAULT_ORDER.len()],
}

/// Edits from the native toolbar page take effect as the user makes them.
pub enum ToolbarSetting {
    Labels(ToolbarLabels),
    Show(ToolbarItem, bool),
    Select(ToolbarItem),
    Move { item: ToolbarItem, earlier: bool },
    RestoreDefaults,
}

/// Settings requests that take over the archive window after Settings closes.
pub enum DesktopSettingsExit {
    Close,
    ReviewFilename {
        generation: u64,
        encoding: Option<FilenameEncoding>,
        recovery: bool,
    },
    CommandAvailability,
    ResetWorkspace,
}

#[derive(Default)]
pub(super) struct DesktopSettings {
    pub(super) attached: bool,
    pub(super) active: bool,
}

impl ArchiveWorkspace {
    /// Enable system Settings for this workspace. The host owns the window.
    pub fn set_native_desktop_settings_attached(&mut self, attached: bool) {
        self.desktop_settings.attached = attached;
    }

    pub(super) fn can_open_desktop_settings(&self) -> bool {
        self.workspace_idle() && (!self.desktop_settings.attached || !self.extraction.open)
    }

    /// Take the settings request once, after other pending dialogs have had
    /// the chance to open. Only this window's events are accepted until it closes.
    pub fn take_native_desktop_settings(&mut self) -> Option<DesktopSettingsView> {
        if !self.desktop_settings.attached
            || !std::mem::take(&mut self.show_settings)
            || !self.can_open_desktop_settings()
        {
            return None;
        }
        let view = DesktopSettingsView {
            page: if self.settings_toolbar_page {
                SettingsPage::Toolbar
            } else {
                SettingsPage::General
            },
            generation: self.generation,
            filename: self.policy.archive,
            can_choose_filename: self.can_change_settings_filename_fallback(),
            toolbar: self.desktop_toolbar_layout,
            toolbar_selection: self.settings_toolbar_selection,
            toolbar_names: self.desktop_toolbar_names(),
        };
        self.desktop_settings.active = true;
        Some(view)
    }

    pub fn apply_native_toolbar_setting(
        &mut self,
        action: ToolbarSetting,
        context: &egui::Context,
    ) {
        if !self.desktop_settings.active {
            return;
        }
        let mut layout = self.desktop_toolbar_layout;
        match action {
            ToolbarSetting::Labels(labels) => layout.labels = labels,
            ToolbarSetting::Show(item, visible) => layout.set_visible(item, visible),
            ToolbarSetting::Select(item) => self.settings_toolbar_selection = item,
            ToolbarSetting::Move { item, earlier } => {
                if let Some(index) = layout
                    .items()
                    .iter()
                    .position(|&(candidate, _)| candidate == item)
                    && let Some(target) = index.checked_add_signed(if earlier { -1 } else { 1 })
                {
                    layout.swap(index, target);
                }
            }
            ToolbarSetting::RestoreDefaults => layout = DesktopToolbar::default(),
        }
        self.update_desktop_toolbar(layout, context);
    }

    pub fn finish_native_desktop_settings(
        &mut self,
        answer: Result<DesktopSettingsExit, String>,
        context: &egui::Context,
    ) {
        if !std::mem::take(&mut self.desktop_settings.active) {
            return;
        }
        let command = match answer {
            Ok(DesktopSettingsExit::Close) => None,
            Ok(DesktopSettingsExit::ReviewFilename {
                generation,
                encoding,
                recovery,
            }) => Some(WorkspaceCommand::ReviewSettingsFilenameFallback {
                generation,
                choice: FilenameChoice {
                    encoding,
                    recovery: recovery && encoding.is_some(),
                    representation: None,
                },
            }),
            Ok(DesktopSettingsExit::CommandAvailability) => {
                Some(WorkspaceCommand::ShowCommandAvailability)
            }
            Ok(DesktopSettingsExit::ResetWorkspace) => {
                Some(WorkspaceCommand::ResetWorkspaceSettings)
            }
            Err(reason) => {
                self.error = Some(arcforge_core::archive::escape_display(&format!(
                    "Could not open Settings: {reason}"
                )));
                None
            }
        };
        if let Some(command) = command {
            self.dispatch_command(command, context);
        }
        context.request_repaint();
    }
}
