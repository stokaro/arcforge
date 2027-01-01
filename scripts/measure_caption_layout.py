"""Measure the Windows SDK FRAME_MARGIN contract in the disposable build."""
from pathlib import Path
w=Path('crates/platform-windows/src/windows/title_bar.rs')
s=w.read_text()
a=s.index('        if !band.refresh_frame()')
s=s[:a]+"""        if let Ok(variant) = std::env::var("ARC_PROBE_FRAME") {
            if let Ok(top) = variant.parse::<i16>() {
                // DWMWA_BORDER_MARGINS (dwmapi.h), FRAME_MARGIN (WinUser.h)
                // holds the positive distances left, right, top and bottom.
                let margins = [1_i16, 1, top, 1];
                // SAFETY: DWM reads the 4 shorts synchronously for this window.
                let hr = unsafe {
                    DwmSetWindowAttribute(
                        window,
                        40,
                        margins.as_ptr().cast(),
                        std::mem::size_of_val(&margins) as u32,
                    )
                };
                if let Ok(path) = std::env::var("ARC_FRAME_REPORT") {
                    let _ = std::fs::write(path, format!("{hr:#x}"));
                }
            }
        }
"""+s[a:]
w.write_text(s)
probe = Path("scripts/caption_layout.ps1")
src=probe.read_text().replace("'base','extra','inset15','inset30','glass','normal'", "'base','15','1','7','22','30'")
src=src.replace("$start.Environment['ARC_PROBE_FRAME']=$variant","$start.Environment['ARC_PROBE_FRAME']=$variant\n    $start.Environment['ARC_FRAME_REPORT']=(Join-Path $Output ($variant+'-result.txt'))")
# Measure the caption as soon as the document opens. No focus changes
# or selection commands are needed for testing the native buttons.
a=src.index('    [void][ArcForgeDesktop]::SetForegroundWindow($window)\n',src.index('Snap-Window "$variant-root"'))
b=src.index('    $b=[ArcForgeDesktop]::FrameBounds($window)',a)
src=src[:a]+"""    if ($variant -ne 'base') {
        $session.marginResult=Get-Content -Raw (Join-Path $Output ($variant+'-result.txt'))
        if ($session.marginResult -ne '0x0' -or $variant -ne '15') {
            $session.status='measured'
            continue
        }
    }
"""+src[b:]
probe.write_text(src)
