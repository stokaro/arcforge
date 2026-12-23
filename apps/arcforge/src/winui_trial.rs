//! WinUI controls in the ArcForge window (#965), a trial behind the `winui`
//! feature and `ARCFORGE_WINUI=1`. Whatever WinUI cannot show stays with the Win32 dialog or menu.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use arcforge_platform_windows::{MenuRequest, winui};
use arcforge_ui_egui::{ArchiveWorkspace, WorkspaceCommand};
use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// Let WinUI see the messages of the event loop first.
pub(crate) fn hook_messages(options: &mut eframe::NativeOptions) {
    use winit::platform::windows::EventLoopBuilderExtWindows;
    if !winui::enabled() {
        return;
    }
    options.event_loop_builder = Some(Box::new(|builder| {
        builder.with_msg_hook(winui::message_hook());
    }));
}

/// Open a context menu, in WinUI when it is there.
pub(crate) fn open_menu(request: MenuRequest) {
    if !winui::enabled() {
        return arcforge_platform_windows::open_menu(request);
    }
    if let Err(refused) = winui::open_menu(request) {
        let (request, reason) = *refused;
        eprintln!("arcforge: opening the Win32 menu: {reason}");
        arcforge_platform_windows::open_menu(request);
    }
}

/// Height of the strip in egui points, the compact height of a CommandBar.
const HEIGHT: f32 = 48.0;

/// The strip of commands under the archive.
#[derive(Default)]
pub(crate) struct Strip {
    strip: Option<winui::CommandStrip>,
    /// WinUI has failed; the strip stays away.
    failed: bool,
    pressed: Rc<RefCell<Vec<usize>>>,
    left: Rc<Cell<Option<bool>>>,
    dark: Option<bool>,
}

impl Strip {
    pub(crate) fn show(
        &mut self,
        workspace: &mut ArchiveWorkspace,
        ui: &mut egui::Ui,
        frame: &eframe::Frame,
    ) {
        if self.strip.is_none() && !self.failed && winui::enabled() {
            self.create(ui.ctx(), frame);
        }
        let Some(strip) = &self.strip else {
            return;
        };
        let context = ui.ctx().clone();
        let area = egui::Panel::bottom("winui-strip")
            .exact_size(HEIGHT)
            .frame(egui::Frame::new().fill(ui.visuals().panel_fill))
            .show(ui, |ui| ui.max_rect())
            .inner;
        let scale = context.pixels_per_point();
        let pixels = |points: f32| (points * scale).round() as i32;
        strip.place(
            pixels(area.left()),
            pixels(area.top()),
            pixels(area.right()),
            pixels(area.bottom()),
        );
        let dark = context.theme() == egui::Theme::Dark;
        if self.dark.replace(dark) != Some(dark) {
            let [red, green, blue, _] = ui.visuals().panel_fill.to_array();
            strip.refresh_theme([red, green, blue]);
        }
        let state = workspace.toolbar_state();
        for (index, enabled) in [state.can_extract_all, state.can_test, state.can_search]
            .into_iter()
            .enumerate()
        {
            strip.set_enabled(index, enabled);
        }

        // The strip has one place in the Tab order of the ArcForge window.
        // Tab in the strip ends there, and egui moves on from it.
        let stop = egui::Id::unique("winui-strip-stop");
        let left = self.left.take();
        if let Some(forward) = left {
            strip.return_focus();
            context.memory_mut(|memory| {
                memory.request_focus(stop);
                memory.move_focus(if forward {
                    egui::FocusDirection::Next
                } else {
                    egui::FocusDirection::Previous
                });
            });
        }
        let place = ui.interact(area, stop, egui::Sense::focusable_noninteractive());
        if left.is_none() && place.gained_focus() {
            let back = ui.input(|input| input.modifiers.shift);
            strip.focus(!back);
        }
        for index in self.pressed.take() {
            place.surrender_focus();
            strip.return_focus();
            let command = match index {
                0 => WorkspaceCommand::ExtractAll,
                1 => WorkspaceCommand::TestArchive,
                _ => WorkspaceCommand::FocusSearch,
            };
            workspace.dispatch_command(command, &context);
        }
    }

    fn create(&mut self, context: &egui::Context, frame: &eframe::Frame) {
        let Ok(RawWindowHandle::Win32(owner)) = frame.window_handle().map(|handle| handle.as_raw())
        else {
            return;
        };
        let item = |label: &str, glyph| winui::StripItem {
            label: label.into(),
            glyph,
        };
        let (pressed, left) = (Rc::clone(&self.pressed), Rc::clone(&self.left));
        let (press_repaint, left_repaint) = (context.clone(), context.clone());
        match winui::CommandStrip::new(
            owner.hwnd.get(),
            &[
                item("Extract All", '\u{e8b7}'),
                item("Test", '\u{e73e}'),
                item("Search", '\u{e721}'),
            ],
            move |index| {
                pressed.borrow_mut().push(index);
                press_repaint.request_repaint();
            },
            move |forward| {
                left.set(Some(forward));
                left_repaint.request_repaint();
            },
        ) {
            Ok(strip) => self.strip = Some(strip),
            Err(_) => self.failed = true,
        }
    }
}
