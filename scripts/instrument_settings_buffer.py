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
source = source[:index] + '''    let probe_settings = viewport.builder.title.as_deref() == Some("ArcForge Settings")
        && std::env::var_os("ARCFORGE_PROBE_SETTINGS_BUFFER").is_some();
    if probe_settings {
        eprintln!(
            "ARC_SETTINGS paint {screen_size_in_pixels:?}, surface {:?}×{:?}",
            gl_surface.width(),
            gl_surface.height(),
        );
        if std::env::var("ARCFORGE_PROBE_SETTINGS_BUFFER").as_deref() == Ok("resize-before-paint")
            && let [Some(width), Some(height)] = screen_size_in_pixels.map(NonZeroU32::new)
        {
            gl_surface.resize(current_gl_context, width, height);
            eprintln!(
                "ARC_SETTINGS resize before paint {width}×{height}, surface {:?}×{:?}",
                gl_surface.width(),
                gl_surface.height(),
            );
        }
    }

''' + source[index:]
path.write_text(source)
