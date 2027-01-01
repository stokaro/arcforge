"""Non-shipping caption geometry trial on a disposable interactive desktop."""
from pathlib import Path
w=Path('crates/platform-windows/src/windows/title_bar.rs')
s=w.read_text()
a=s.index('    if matches!(',s.index('unsafe extern "system" fn window_message'))
s=s[:a]+'''    if message==WM_NCHITTEST {
        let mut pt = POINT { x:i32::from(lparam as i16), y:i32::from((lparam>>16) as i16) };
        let mut client=RECT::default();
        // SAFETY: Coordinates and bounds are local writable storage.
        unsafe {
            if ScreenToClient(window,&raw mut pt)!=0 && GetClientRect(window,&raw mut client)!=0 &&
                (0..state.height.get()).contains(&pt.y) && (0..client.right).contains(&pt.x) {
                let w=state.buttons.get();
                if w>0 && pt.x>=client.right-w {
                    if pt.y<4 && IsZoomed(window)==0 {return HTTOP as _;}
                    return [HTMINBUTTON,HTMAXBUTTON,HTCLOSE][((pt.x-client.right+w)*3/w) as usize] as _;
                }
            }
        }
    }
    if matches!(message, WM_NCLBUTTONDOWN|WM_NCLBUTTONUP) && [HTMINBUTTON,HTMAXBUTTON,HTCLOSE].contains(&(wparam as u32)) {
        // SAFETY: Forward original system messages to the native caption handler.
        return unsafe {windows_sys::Win32::UI::WindowsAndMessaging::DefWindowProcW(window,message,wparam,lparam)};
    }
'''+s[a:]
w.write_text(s)
w=Path('crates/ui-egui/src/windows_workspace.rs')
s=w.read_text()
a=s.index('    let below = Rect::from_min_max',s.index('fn caption_surface'))
s=s[:a]+'''    let p=ui.painter();
    let area=Rect::from_min_max(pos2(button_left,band.top()),band.max);
    if area.is_positive(){
        p.rect_filled(area,0,tint);
        let pen=Stroke::new(1.0,Color32::from_rgb(25,28,34));
        let y=area.center().y+0.5;
        let x=area.center().x;
        let w=area.width()/3.;
        let c=pos2(x+w,y);
        let d=vec2(4.,4.);
        let e=vec2(4.,-4.);
        p.line_segment([c-d,c+d],pen);
        p.line_segment([c-e,c+e],pen);
        p.line_segment([pos2(x-w-4.,y),pos2(x-w+4.,y)],pen);
        p.rect_stroke(Rect::from_center_size(pos2(x,y),vec2(9.,9.)),1,pen,egui::StrokeKind::Middle);
    }
'''+s[a:]
w.write_text(s)
probe=Path('scripts/caption_layout.ps1')
s=probe.read_text().replace("'base','extra','inset15','inset30','glass','normal'","'base'")
a=s.index('    [void][ArcForgeDesktop]::SetForegroundWindow($window)\n',s.index('Snap-Window "$variant-root"'))
b=s.index('    $b=[ArcForgeDesktop]::FrameBounds($window)',a)
s=s[:a]+s[b:]
a=s.index('    $x=',s.index('function Original-Button'))
b=s.index('    [ArcForgeDesktop]::MovePointer($x,$y)',a)
s=s[:a]+'''    $x=$bounds[2]-108
    $y=$bounds[1]+57
'''+s[b:]
a=s.index('    $x=',s.index('Snap-Window "$variant-root"'))
b=s.index('    if ([ArcForgeDesktop]::HitTest',a)
s=s[:a]+'''    $x=$b[2]-108
    $y=$b[1]+37
'''+s[b:]
probe.write_text(s)
