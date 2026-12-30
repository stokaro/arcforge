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
