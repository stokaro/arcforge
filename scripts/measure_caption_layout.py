"""Diagnostic-only build on the disposable desktop, never shipped."""
from pathlib import Path
src=Path('crates/platform-windows/src/windows/title_bar.rs')
s=src.read_text()
a="cyTopHeight: top,"
b="(*params).rgrc[0].top = top + frame;"
assert s.count(a)==s.count(b)==1
s=s.replace(a,'''cyTopHeight: if top > 0 {
            match std::env::var("ARC_PROBE_FRAME").as_deref() {
                Ok("glass") => -1,
                Ok("extra") => top + 30,
                Ok("normal") => 0,
                _ => top,
            }
        } else { top },''')
s=s.replace(b,'''let inset = match std::env::var("ARC_PROBE_FRAME").as_deref() {
                    Ok("inset15") => 15,
                    Ok("inset30") => 30,
                    _ => 0,
                };
                (*params).rgrc[0].top = top + frame + inset;''')
src.write_text(s)
probe=Path('scripts/caption_layout.ps1')
probe.write_text(probe.read_text().replace("'base','extra','inset15','inset30','glass','normal'","'full','fallback','base','full2','fallback2'"))
s=s.replace("top + frame + inset;", """top + if std::env::var("ARC_PROBE_FRAME").is_ok_and(|f| f.starts_with("full")) { 0 } else { frame + inset };""")
s=s.replace('                return native;\n            }\n        }\n        WM_NCDESTROY', '''                if unsafe { IsZoomed(window) } != 0 && std::env::var("ARC_PROBE_FRAME").is_ok_and(|f| f.starts_with("fallback")) {
                    let measured = metrics(window);
                    let x = client.right - 1 - screen.x;
                    if screen.y < measured.caption_height_px && (0..measured.caption_buttons_px).contains(&x) {
                        return match 3*x/measured.caption_buttons_px { 0 => 20, 1 => 9, _ => 8 };
                    }
                }
                return native;
            }
        }
        WM_NCDESTROY''')
assert '3*x/' in s
src.write_text(s)
