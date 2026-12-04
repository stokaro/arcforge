"""Instrument an isolated copy of the native Glow backend for the Settings probe."""

from pathlib import Path
import sys


path = Path(sys.argv[1]) / "vendor/eframe/src/native/glow_integration.rs"
source = path.read_text()
begin = source.index("    fn resize(&mut self,")
needle = "            gl_surface.resize("
index = source.index(needle, begin)
source = source[:index] + '''            if std::env::var_os("ARCFORGE_PROBE_SETTINGS_BUFFER").is_some()
                && viewport.builder.title.as_deref() == Some("ArcForge Settings")
            {
                eprintln!(
                    "ARC_SETTINGS resize event {physical_size:?}, surface {:?}×{:?}",
                    gl_surface.width(),
                    gl_surface.height(),
                );
            }
''' + source[index:]
begin = source.index("fn render_immediate_viewport(")
index = source.index("    egui_glow::painter::clear(", begin)
source = source[:index] + '''    if viewport.builder.title.as_deref() == Some("ArcForge Settings") {
        eprintln!(
            "ARC_SETTINGS paint {screen_size_in_pixels:?}, surface {:?}×{:?}",
            gl_surface.width(),
            gl_surface.height(),
        );
    }

''' + source[index:]
begin = source.index("        let (raw_input, viewport_ui_cb, is_visible, show_ui)")
start = source.rindex("        {\n            let glutin = self.glutin.borrow();", 0, begin)
source = source[:start] + '''        let parent = {
            let glutin = self.glutin.borrow();
            let viewport = &glutin.viewports[&viewport_id];
            if viewport.viewport_ui_cb.is_none() && viewport_id != ViewportId::ROOT {
                let Some(window) = glutin.window_opt(viewport.ids.parent) else {
                    return Ok(EventResult::Wait);
                };
                Some(window.id())
            } else {
                None
            }
        };
        if let Some(parent) = parent {
            if std::env::var("ARCFORGE_PROBE_SETTINGS_BUFFER").as_deref() == Ok("paint-on-child-redraw")
                && mode == PassMode::Full
            {
                eprintln!("ARC_SETTINGS render parent on child redraw {window_id:?}");
                return self.run_ui_and_paint(event_loop, parent, mode);
            }
            return Ok(EventResult::RepaintNext(parent));
        }

''' + source[begin:]
path.write_text(source)
