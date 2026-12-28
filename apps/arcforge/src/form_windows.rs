//! Show the secondary windows, such as Settings and Activity, with the
//! platform's toolkit: AppKit windows beside the archive window, and Win32
//! dialogs. The workspace says what the windows hold and gets what the user
//! did.

use std::sync::mpsc::{self, Receiver, Sender};

use arcforge_form::FormEvent;
#[cfg(target_os = "macos")]
use arcforge_platform_macos::FormWindow as Native;
#[cfg(windows)]
use arcforge_platform_windows::FormWindow as Native;
use arcforge_ui_egui::{ArchiveWorkspace, FormHost, FormUpdate, FormWindow};
use eframe::egui;
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};

/// Settings is a window of its own in macOS, and a dialog over the archive
/// window in the Win32 shell. The WinUI Settings page occupies the workspace.
const HOST: FormHost = if cfg!(target_os = "macos") {
    FormHost::Modeless
} else {
    FormHost::Modal
};

struct Open {
    window: FormWindow,
    /// Tells the events of this window from those of one before it.
    serial: u64,
    native: Native,
}

pub(crate) struct FormWindows {
    open: Vec<Open>,
    serial: u64,
    sender: Sender<(u64, FormEvent)>,
    events: Receiver<(u64, FormEvent)>,
}

impl Default for FormWindows {
    fn default() -> Self {
        let (sender, events) = mpsc::channel();
        Self {
            open: Vec::new(),
            serial: 0,
            sender,
            events,
        }
    }
}

impl FormWindows {
    #[cfg(target_os = "macos")]
    pub(crate) fn is_empty(&self) -> bool {
        self.open.is_empty()
    }

    /// Pass on what the user did, then make the windows match the workspace.
    pub(crate) fn service<W: HasWindowHandle + ?Sized>(
        &mut self,
        workspace: &mut ArchiveWorkspace,
        owner: &W,
        context: &egui::Context,
    ) {
        self.service_with(workspace, owner, context, |_, update| Some(update));
    }

    /// The WinUI shell hosts some forms in its content area. A consumed
    /// update must never also create a secondary window.
    pub(crate) fn service_with<W: HasWindowHandle + ?Sized>(
        &mut self,
        workspace: &mut ArchiveWorkspace,
        owner: &W,
        context: &egui::Context,
        mut route: impl FnMut(FormWindow, FormUpdate) -> Option<FormUpdate>,
    ) {
        workspace.set_form_host(HOST);
        while let Ok((serial, event)) = self.events.try_recv() {
            let Some(index) = self.open.iter().position(|open| open.serial == serial) else {
                continue;
            };
            let window = self.open[index].window;
            if event == FormEvent::Closed {
                let closed = self.open.remove(index);
                if let Some(reason) = failure(&closed.native) {
                    workspace.form_window_failed(window, &reason, context);
                    continue;
                }
            }
            workspace.apply_form_event(window, event, context);
        }
        for (window, update) in workspace.take_form_updates(context) {
            let Some(update) = route(window, update) else {
                continue;
            };
            let open = self.open.iter().position(|open| open.window == window);
            match (update, open) {
                (FormUpdate::Show { form, modal }, _) => {
                    self.open.retain(|open| open.window != window);
                    self.serial += 1;
                    let serial = self.serial;
                    let sender = self.sender.clone();
                    let repaint = context.clone();
                    let notify = move |event| {
                        let _ = sender.send((serial, event));
                        repaint.request_repaint();
                    };
                    match show(owner, window, form, modal, notify) {
                        Ok(native) => self.open.push(Open {
                            window,
                            serial,
                            native,
                        }),
                        Err(reason) => workspace.form_window_failed(window, &reason, context),
                    }
                }
                (FormUpdate::Update(form), Some(index)) => self.open[index].native.update(form),
                (FormUpdate::Activate, Some(index)) => self.open[index].native.activate(),
                (FormUpdate::Close, Some(index)) => self.open.remove(index).native.close(),
                // The user closed it meanwhile, and the workspace will hear.
                (_, None) => {}
            }
        }
    }

    /// Show the last lines of the report in Activity, for the capture
    /// harness. The window shows the first ones.
    #[cfg(feature = "native-capture")]
    pub(crate) fn show_report_end(&self) {
        for open in &self.open {
            if open.window == FormWindow::Activity {
                open.native.show_detail_end();
            }
        }
    }

    /// The system's number of an open window, for the capture harness.
    #[cfg(feature = "native-capture")]
    pub(crate) fn window_id(&self, window: FormWindow) -> Option<u64> {
        let open = self.open.iter().find(|open| open.window == window)?;
        #[cfg(target_os = "macos")]
        return open.native.window_number().map(u64::from);
        #[cfg(windows)]
        match open.native.window_handle().ok()?.as_raw() {
            raw_window_handle::RawWindowHandle::Win32(handle) => {
                u64::try_from(handle.hwnd.get()).ok()
            }
            _ => None,
        }
    }

    /// Present the question of the workspace over the window it was asked
    /// in. False when that is the archive window.
    pub(crate) fn present_question(
        &self,
        workspace: &mut ArchiveWorkspace,
        context: &egui::Context,
    ) -> bool {
        let Some(asking) = workspace
            .question_window()
            .and_then(|window| self.open.iter().find(|open| open.window == window))
        else {
            return false;
        };
        workspace.service_native_picker(&Parent(&asking.native), context);
        true
    }
}

#[cfg(target_os = "macos")]
fn show<W: HasWindowHandle + ?Sized>(
    owner: &W,
    window: FormWindow,
    form: arcforge_form::Form,
    modal: bool,
    notify: impl Fn(FormEvent) + 'static,
) -> Result<Native, String> {
    let owner = owner.window_handle().ok().map(|handle| handle.as_raw());
    // AppKit saves the window's frame under this name.
    let identifier = match window {
        FormWindow::Settings => "ArcForgeSettings",
        FormWindow::Activity => "ArcForgeActivity",
        FormWindow::Commands => "ArcForgeCommands",
        FormWindow::Filter => "ArcForgeFilter",
        FormWindow::Preset => "ArcForgePreset",
        FormWindow::NewArchive => "ArcForgeNewArchive",
    };
    Native::open(owner, identifier, form, modal, notify)
}

#[cfg(windows)]
fn show<W: HasWindowHandle + ?Sized>(
    owner: &W,
    _window: FormWindow,
    form: arcforge_form::Form,
    modal: bool,
    notify: impl Fn(FormEvent) + Send + 'static,
) -> Result<Native, String> {
    match owner.window_handle().map(|handle| handle.as_raw()) {
        Ok(raw_window_handle::RawWindowHandle::Win32(handle)) => {
            Native::open(handle.hwnd.get(), form, modal, notify)
        }
        _ => Err("the archive window is unavailable".into()),
    }
}

/// Why a window that reported its end never opened.
#[cfg(target_os = "macos")]
fn failure(_window: &Native) -> Option<String> {
    None
}

#[cfg(windows)]
fn failure(window: &Native) -> Option<String> {
    window.error()
}

/// One of these windows as the parent of an alert or a file panel.
struct Parent<'a>(&'a Native);

impl HasWindowHandle for Parent<'_> {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        self.0.window_handle()
    }
}

impl HasDisplayHandle for Parent<'_> {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(if cfg!(target_os = "macos") {
            DisplayHandle::appkit()
        } else {
            DisplayHandle::windows()
        })
    }
}
