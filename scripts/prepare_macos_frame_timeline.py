"""Insert scoped timing probes into a disposable build tree."""
from pathlib import Path
import sys

MODULE = """
#[cfg(target_os = "macos")]
#[allow(dead_code)]
mod frame_timeline {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/macos_frame_timeline.rs"));
}
"""


def span(line, label, root="true"):
    indentation = line[:len(line) - len(line.lstrip())]
    return (indentation + '#[cfg(target_os = "macos")]\n' +
            indentation + f'let _timeline = frame_timeline::span({root}, "{label}");\n' + line)


def mark(line, label, root):
    indentation = line[:len(line) - len(line.lstrip())]
    return (indentation + '#[cfg(target_os = "macos")]\n' +
            indentation + f'if {root} {{ frame_timeline::mark("{label}", None); }}\n' + line)


def instrument(root, path, replacements):
    file = root / path
    text = file.read_text()
    for before, after in replacements:
        hits = text.count(before)
        if hits != 1:
            raise ValueError(f"{path}: expected one timing boundary, found {hits}: {before!r}")
        text = text.replace(before, after)
    file.write_text(text + MODULE)


def main(root):
    instrument(root, "apps/arcforge/src/main.rs", [
        (
            "    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {\n",
            '    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {\n'
            '        #[cfg(target_os = "macos")]\n'
            '        frame_timeline::flush("workspace");\n',
        ),
        (
            "        self.native_shell\n            .before_frame(&mut self.workspace, ui.ctx(), frame);\n"
            "        self.workspace.show(ui);\n",
            '        let root_viewport = ui.ctx().viewport_id() == eframe::egui::ViewportId::ROOT;\n'
            '        {\n'
            + span("            self.native_shell\n                .before_frame(&mut self.workspace, ui.ctx(), frame);\n",
                   "appkit_before_layout", "root_viewport")
            + '        }\n        {\n'
            + span("            self.workspace.show(ui);\n", "layout", "root_viewport")
            + '        }\n'
            '        #[cfg(target_os = "macos")]\n'
            '        if root_viewport {\n'
            '            frame_timeline::mark("laid_out_widths", Some(self.workspace.native_side_pane_widths()));\n'
            '        }\n',
        ),
        (
            "        self.native_shell\n            .after_frame(&mut self.workspace, ui.ctx(), frame);\n",
            "        {\n"
            + span("            self.native_shell\n                .after_frame(&mut self.workspace, ui.ctx(), frame);\n",
                   "appkit_after_layout", "root_viewport")
            + "        }\n",
        ),
    ])
    instrument(root, "crates/platform-macos/src/macos.rs", [
        (
            "    fn enqueue(&self, command: Command) {\n",
            '''    fn enqueue(&self, command: Command) {
        match &command {
            Command::ToggleFavorites => frame_timeline::mark("appkit_toggle_files", None),
            Command::ToggleInspector => frame_timeline::mark("appkit_toggle_inspector", None),
            _ => {}
        }
''',
        ),
        (
            "impl Drop for NativeShell {\n    fn drop(&mut self) {\n",
            'impl Drop for NativeShell {\n    fn drop(&mut self) {\n        frame_timeline::flush("appkit");\n',
        ),
    ])
    instrument(root, "vendor/eframe/src/native/wgpu_integration.rs", [
        (
            '                log::trace!("request_repaint_callback: {info:?}");\n',
            mark('                log::trace!("request_repaint_callback: {info:?}");\n',
                 "repaint_enqueued", "info.viewport_id == ViewportId::ROOT"),
        ),
        (
            "        let mut shared = self.shared.borrow_mut();\n        shared.painter.destroy();\n",
            '        #[cfg(target_os = "macos")]\n'
            '        frame_timeline::flush("eframe");\n'
            "        let mut shared = self.shared.borrow_mut();\n        shared.painter.destroy();\n",
        ),
        (
            "        let mut frame_timer = crate::stopwatch::Stopwatch::new();\n",
            span("        let mut frame_timer = crate::stopwatch::Stopwatch::new();\n",
                 "redraw", "viewport_id == ViewportId::ROOT"),
        ),
        (
            "            profiling::scope!(\"Prepare\");\n",
            span("            profiling::scope!(\"Prepare\");\n",
                 "redraw_prepare", "viewport_id == ViewportId::ROOT"),
        ),
        (
            "        let full_output = integration.update(app.as_mut(), viewport_ui_cb.as_deref(), raw_input);\n",
            "        let full_output = {\n"
            + span("            integration.update(app.as_mut(), viewport_ui_cb.as_deref(), raw_input)\n",
                   "app_update", "viewport_id == ViewportId::ROOT")
            + "        };\n",
        ),
        (
            "            let vsync_secs = painter.paint_and_update_textures(\n",
            "            let vsync_secs = {\n"
            + span("                painter.paint_and_update_textures(\n",
                   "paint", "viewport_id == ViewportId::ROOT"),
        ),
        (
            "                window,\n            );\n\n            for action in viewport.actions_requested.drain(..) {\n",
            "                window,\n                )\n            };\n\n            for action in viewport.actions_requested.drain(..) {\n",
        ),
    ])
    root_window = ("self.winit_app.window_id_from_viewport_id(egui::ViewportId::ROOT)"
                   " == Some(window_id)")
    instrument(root, "vendor/eframe/src/native/run.rs", [
        (
            "    fn exiting(&mut self, event_loop: &ActiveEventLoop) {\n"
            "        // On Mac, Cmd-Q we get here",
            "    fn exiting(&mut self, event_loop: &ActiveEventLoop) {\n"
            '        #[cfg(target_os = "macos")]\n'
            '        frame_timeline::flush("event-loop");\n'
            "        // On Mac, Cmd-Q we get here",
        ),
        (
            "                        window.request_redraw();\n",
            mark("                        window.request_redraw();\n", "redraw_requested",
                 "self.winit_app.window_id_from_viewport_id(egui::ViewportId::ROOT) == Some(*window_id)"),
        ),
        (
            "                    let current_pass_nr = self\n",
            mark("                    let current_pass_nr = self\n", "repaint_received",
                 "viewport_id == egui::ViewportId::ROOT"),
        ),
        (
            "                    self.windows_redraw_deadlines.remove(&window_id);\n",
            mark("                    self.windows_redraw_deadlines.remove(&window_id);\n",
                 "native_redraw_delivered", root_window),
        ),
    ])
    instrument(root, "vendor/egui-wgpu/src/winit.rs", [
        (
            '            profiling::scope!("get_current_texture");\n',
            span('            profiling::scope!("get_current_texture");\n',
                 "metal_acquire", "viewport_id == ViewportId::ROOT"),
        ),
        (
            '            profiling::scope!("Queue::submit");\n',
            span('            profiling::scope!("Queue::submit");\n',
                 "metal_submit", "viewport_id == ViewportId::ROOT"),
        ),
        (
            '            window.pre_present_notify();\n',
            '            {\n'
            + span('                window.pre_present_notify();\n',
                   "native_pre_present", "viewport_id == ViewportId::ROOT")
            + '            }\n',
        ),
        (
            '            profiling::scope!("present");\n',
            span('            profiling::scope!("present");\n',
                 "metal_present", "viewport_id == ViewportId::ROOT"),
        ),
        (
            "    pub fn destroy(&mut self) {\n",
            '    pub fn destroy(&mut self) {\n'
            '        #[cfg(target_os = "macos")]\n'
            '        frame_timeline::flush("metal");\n',
        ),
    ])


if __name__ == "__main__":
    main(Path(sys.argv[1]))
