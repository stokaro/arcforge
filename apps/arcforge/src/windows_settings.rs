//! Wire the Win32 Settings dialog to the shared workspace.

use std::sync::mpsc::{self, Receiver, TryRecvError};

use arcforge_core::archive::FilenameEncoding;
use arcforge_core::settings::{DesktopToolbar, ToolbarItem, ToolbarLabels};
use arcforge_platform_windows as windows;
use arcforge_ui_egui::{
    ArchiveWorkspace, DesktopSettingsExit, DesktopSettingsView, SettingsPage, ToolbarSetting,
};
use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

enum Event {
    Toolbar(windows::SettingsToolbarChange),
    Finished(Result<DesktopSettingsExit, String>),
}

#[derive(Default)]
pub(crate) struct SettingsWindow {
    events: Option<Receiver<Event>>,
}

impl SettingsWindow {
    pub(crate) fn service(
        &mut self,
        workspace: &mut ArchiveWorkspace,
        context: &egui::Context,
        frame: &eframe::Frame,
    ) {
        if let Some(events) = &self.events {
            loop {
                match events.try_recv() {
                    Ok(Event::Toolbar(change)) => {
                        if let Some(action) = toolbar_action(change) {
                            workspace.apply_native_toolbar_setting(action, context);
                        }
                    }
                    Ok(Event::Finished(answer)) => {
                        self.events = None;
                        workspace.finish_native_desktop_settings(answer, context);
                        return;
                    }
                    Err(TryRecvError::Empty) => return,
                    Err(TryRecvError::Disconnected) => {
                        self.events = None;
                        workspace.finish_native_desktop_settings(
                            Err("the dialog thread stopped".into()),
                            context,
                        );
                        return;
                    }
                }
            }
        }
        let Some(view) = workspace.take_native_desktop_settings() else {
            return;
        };
        let Some(RawWindowHandle::Win32(owner)) =
            frame.window_handle().ok().map(|handle| handle.as_raw())
        else {
            workspace.finish_native_desktop_settings(
                Err("the archive window is unavailable".into()),
                context,
            );
            return;
        };
        let owner = owner.hwnd.get();
        let repaint = context.clone();
        let (sender, events) = mpsc::channel();
        match std::thread::Builder::new()
            .name("arcforge-settings".into())
            .spawn(move || {
                let answer = show(owner, &view, |change| {
                    let _ = sender.send(Event::Toolbar(change));
                    repaint.request_repaint();
                });
                let _ = sender.send(Event::Finished(answer));
                repaint.request_repaint();
            }) {
            Ok(_) => self.events = Some(events),
            Err(error) => workspace.finish_native_desktop_settings(Err(error.to_string()), context),
        }
    }
}

fn toolbar_key(item: ToolbarItem) -> usize {
    ToolbarItem::DEFAULT_ORDER
        .iter()
        .position(|&candidate| candidate == item)
        .expect("all toolbar commands have stable settings IDs")
}

fn label_mode(labels: ToolbarLabels) -> windows::SettingsLabelMode {
    match labels {
        ToolbarLabels::Automatic => windows::SettingsLabelMode::Automatic,
        ToolbarLabels::Icons => windows::SettingsLabelMode::Icons,
        ToolbarLabels::IconsAndText => windows::SettingsLabelMode::IconsAndText,
        ToolbarLabels::Text => windows::SettingsLabelMode::Text,
    }
}

fn toolbar_action(change: windows::SettingsToolbarChange) -> Option<ToolbarSetting> {
    use windows::SettingsToolbarChange as Change;
    let item = |key| ToolbarItem::DEFAULT_ORDER.get(key).copied();
    Some(match change {
        Change::Labels(labels) => ToolbarSetting::Labels(match labels {
            windows::SettingsLabelMode::Automatic => ToolbarLabels::Automatic,
            windows::SettingsLabelMode::Icons => ToolbarLabels::Icons,
            windows::SettingsLabelMode::IconsAndText => ToolbarLabels::IconsAndText,
            windows::SettingsLabelMode::Text => ToolbarLabels::Text,
        }),
        Change::Show(key, visible) => ToolbarSetting::Show(item(key)?, visible),
        Change::Select(key) => ToolbarSetting::Select(item(key)?),
        Change::Move { key, earlier } => ToolbarSetting::Move {
            item: item(key)?,
            earlier,
        },
        Change::RestoreDefaults => ToolbarSetting::RestoreDefaults,
    })
}

fn show(
    owner: windows::OwnerWindow,
    view: &DesktopSettingsView,
    notify: impl Fn(windows::SettingsToolbarChange),
) -> Result<DesktopSettingsExit, String> {
    let labels: Vec<_> = std::iter::once("Automatic (use filename evidence)")
        .chain(
            FilenameEncoding::ALL
                .iter()
                .copied()
                .map(FilenameEncoding::label),
        )
        .collect();
    let encoding = FilenameEncoding::ALL
        .iter()
        .position(|&encoding| Some(encoding) == view.filename.encoding)
        .map_or(0, |index| index + 1);
    let list_items = |toolbar: DesktopToolbar| {
        toolbar
            .items()
            .iter()
            .map(|&(item, visible)| {
                let key = toolbar_key(item);
                windows::SettingsToolbarItem {
                    key,
                    name: view.toolbar_names[key],
                    visible,
                }
            })
            .collect::<Vec<_>>()
    };
    let spec = windows::SettingsDialog {
        toolbar_page: view.page == SettingsPage::Toolbar,
        encoding_options: &labels,
        encoding,
        recovery: view.filename.recovery,
        can_choose_encoding: view.can_choose_filename,
        labels: label_mode(view.toolbar.labels),
        toolbar: &list_items(view.toolbar),
        defaults: &list_items(DesktopToolbar::default()),
        selected_toolbar_key: toolbar_key(view.toolbar_selection),
    };
    Ok(match windows::show_settings(owner, &spec, notify)? {
        windows::SettingsExit::Close => DesktopSettingsExit::Close,
        windows::SettingsExit::ReviewFilename { option, recovery } => {
            DesktopSettingsExit::ReviewFilename {
                generation: view.generation,
                encoding: option
                    .checked_sub(1)
                    .and_then(|index| FilenameEncoding::ALL.get(index))
                    .copied(),
                recovery,
            }
        }
        windows::SettingsExit::CommandAvailability => DesktopSettingsExit::CommandAvailability,
        windows::SettingsExit::ResetWorkspace => DesktopSettingsExit::ResetWorkspace,
    })
}
