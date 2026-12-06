"""Insert scoped timing probes into a disposable build tree."""
from pathlib import Path
import shutil
import sys

MODULE = """
#[cfg(target_os = "macos")]
#[allow(dead_code)]
mod frame_timeline {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/macos_frame_timeline.rs"));
}
"""

APP_MARKER = """
#[cfg(target_os = "macos")]
fn paint_diagnostic_frame_id(ctx: &eframe::egui::Context, frame_id: u16) {
    use eframe::egui::{Color32, Id, LayerId, Order, Rect, pos2, vec2};

    let id = u32::from(frame_id);
    let check = ((id & 0xff) ^ ((id >> 8) * 17) ^ 0x5d) & 0xff;
    let code = (0xb69 << 20) | (id << 8) | check;
    let viewport = ctx.viewport_rect();
    let origin = pos2(viewport.center().x - 48.0, viewport.bottom() - 52.0);
    let painter = ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("diagnostic frame id")));
    painter.rect_filled(Rect::from_min_size(origin, vec2(96.0, 6.0)), 0, Color32::BLACK);
    for cell in 0..32 {
        if code & (1 << (31 - cell)) != 0 {
            let left = origin + vec2(cell as f32 * 3.0, 0.0);
            painter.rect_filled(Rect::from_min_size(left, vec2(3.0, 6.0)), 0, Color32::WHITE);
        }
    }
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


def instrument(root, path, replacements, module=MODULE):
    file = root / path
    text = file.read_text()
    for before, after in replacements:
        hits = text.count(before)
        if hits != 1:
            raise ValueError(f"{path}: expected one timing boundary, found {hits}: {before!r}")
        text = text.replace(before, after)
    file.write_text(text + module)


def add_clock_dependency(root):
    # Reuse the already pinned bindings. The product's unsafe-code lint
    # stays in effect in all four instrumented workspace crates.
    manifests = (
        "apps/arcforge", "crates/platform-macos", "vendor/eframe", "vendor/egui-wgpu",
    )
    for crate in manifests:
        manifest = root / crate / "Cargo.toml"
        with manifest.open("a") as out:
            out.write("""
[target.'cfg(target_os = "macos")'.dependencies.objc2-quartz-core]
version = "=0.3.2"
default-features = false
features = ["std", "CABase", "objc2-core-foundation"]
""")


def main(root, hal_source):
    add_clock_dependency(root)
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
            '            if let Some(id) = frame_timeline::laid_out_frame(self.workspace.native_side_pane_widths()) {\n'
            '                paint_diagnostic_frame_id(ui.ctx(), id);\n'
            '            }\n'
            '        }\n',
        ),
        (
            "        self.native_shell\n            .after_frame(&mut self.workspace, ui.ctx(), frame);\n",
            "        {\n"
            + span("            self.native_shell\n                .after_frame(&mut self.workspace, ui.ctx(), frame);\n",
                   "appkit_after_layout", "root_viewport")
            + "        }\n",
        ),
    ], module=MODULE + APP_MARKER)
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
            "        integration.report_frame_time(frame_timer.total_time_sec() - vsync_secs);",
            '''        #[cfg(target_os = "macos")]
        if is_visible
            && viewport_id == ViewportId::ROOT
            && frame_timeline::direct_redraw_enabled()
            && viewport_output.get(&ViewportId::ROOT).is_some_and(|root| root.repaint_delay.is_zero())
            && let Some(window) = window
        {
            frame_timeline::mark("direct_redraw_requested", None);
            window.request_redraw();
        }

        integration.report_frame_time(frame_timer.total_time_sec() - vsync_secs);''',
        ),
        (
            '                log::trace!("request_repaint_callback: {info:?}");\n',
            mark('                log::trace!("request_repaint_callback: {info:?}");\n',
                 "repaint_callback", "info.viewport_id == ViewportId::ROOT"),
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
            '            #[cfg(target_os = "macos")]\n'
            '            let _drawable_trace = (viewport_id == ViewportId::ROOT)\n'
            '                .then(wgpu::hal::metal::arcforge_root_present);\n'
            + span('            profiling::scope!("present");\n',
                 "metal_present", "viewport_id == ViewportId::ROOT"),
        ),
        (
            "    pub fn destroy(&mut self) {\n",
            '    pub fn destroy(&mut self) {\n'
            '        #[cfg(target_os = "macos")]\n'
            '        {\n'
            '            frame_timeline::flush("metal");\n'
            '            wgpu::hal::metal::flush_arcforge_frame_timeline();\n'
            '        }\n',
        ),
    ])
    instrument_hal(root, hal_source)


def instrument_hal(root, source):
    # Keep the downloaded, checksummed dependency intact. The patch is to the
    # copy beside the exported app tree, outside the shipped workspace.
    hal = root.parent / "traced-wgpu-hal"
    shutil.copytree(source, hal)
    clock_features = '    "CALayer",\n    "CAMetalLayer",\n'
    instrument(hal, "Cargo.toml", [(clock_features, '    "CABase",\n' + clock_features)], module="")
    shutil.copyfile(root / "scripts/macos_frame_timeline.rs", hal / "arcforge_frame_timeline.rs")
    shutil.copyfile(root / "scripts/macos_drawable_presentations.rs", hal / "arcforge_drawable_presentations.rs")
    manifest = root / "Cargo.toml"
    text = manifest.read_text()
    patch_table = "[patch.crates-io]\n"
    if text.count(patch_table) != 1 or "wgpu-hal = {" in text:
        raise ValueError("The exported workspace already has a wgpu-hal override")
    manifest.write_text(text.replace(patch_table, patch_table + 'wgpu-hal = { path = "../traced-wgpu-hal" }\n'))
    instrument(hal, "src/metal/mod.rs", [
        (
            '        texture: SurfaceTexture,\n    ) -> Result<(), crate::SurfaceError> {\n'
            '        autoreleasepool(|_| {\n',
            '        texture: SurfaceTexture,\n    ) -> Result<(), crate::SurfaceError> {\n'
            '        #[cfg(target_os = "macos")]\n'
            '        let _timeline = frame_timeline::span(true, "hal_present");\n'
            '        #[cfg(target_os = "macos")]\n'
            '        {\n'
            '            if std::env::var_os("ARCFORGE_PROBE_DRAWABLE_CALLBACKS").is_some() {\n'
            '                let _callback = frame_timeline::span(true, "hal_register_drawable_callback");\n'
            '                drawable_presentations::record_drawable(&texture.drawable);\n'
            '            }\n'
            '        }\n'
            '        autoreleasepool(|_| {\n',
        ),
        (
            '            let command_buffer = self.shared.raw.commandBuffer().unwrap();\n'
            '            command_buffer.setLabel(Some(ns_string!("(wgpu internal) Present")));\n',
            '            let command_buffer = {\n'
            + span('                self.shared.raw.commandBuffer().unwrap()\n', "hal_present_make_command_buffer")
            + '            };\n'
            '            command_buffer.setLabel(Some(ns_string!("(wgpu internal) Present")));\n',
        ),
        (
            '            command_buffer.commit();\n\n            if texture.present_with_transaction {\n'
            '                command_buffer.waitUntilScheduled();\n                texture.drawable.present();\n',
            '            {\n'
            + span('                command_buffer.commit();\n', "hal_present_commit")
            + '            }\n'
            '            if texture.present_with_transaction {\n'
            '                {\n'
            + span('                    command_buffer.waitUntilScheduled();\n', "hal_present_wait_scheduled")
            + '                }\n'
            '                {\n'
            + span('                    texture.drawable.present();\n', "hal_drawable_present")
            + '                }\n',
        ),
    ], module="""
#[cfg(target_os = "macos")]
#[allow(dead_code)]
mod frame_timeline {
    use std::{eprintln, format, thread_local, vec::Vec};
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/arcforge_frame_timeline.rs"));
}

#[cfg(target_os = "macos")]
mod drawable_presentations {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/arcforge_drawable_presentations.rs"));
}

#[cfg(target_os = "macos")]
#[doc(hidden)]
pub use drawable_presentations::root_present as arcforge_root_present;

#[cfg(target_os = "macos")]
#[doc(hidden)]
pub fn flush_arcforge_frame_timeline() {
    frame_timeline::flush("metal-hal");
    if let Err(error) = drawable_presentations::flush() {
        std::eprintln!("ArcForge drawable presentations: {error}");
    }
}
""")
    instrument(hal, "src/metal/surface.rs", [
        (
            '            render_layer\n                .nextDrawable()\n',
            '            let drawable = {\n'
            '                #[cfg(target_os = "macos")]\n'
            '                let _timeline = super::frame_timeline::span(true, "hal_next_drawable");\n'
            '                render_layer.nextDrawable()\n'
            '            };\n'
            '            drawable\n',
        ),
    ], module="")


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]))
