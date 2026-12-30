"""Non-shipping comparison only. Run within the existing Windows App SDK research build."""
from pathlib import Path
src=Path('crates/platform-windows/src/windows')
# Only the disposable research checkout uses the WinRT nullable color type.
manifest=Path("crates/platform-windows/Cargo.toml")
spec=manifest.read_text()
i=spec.index("xaml-future = {")
manifest.write_text(spec[:i]+'windows-reference = "=0.101.0"\n'+spec[i:])
proj=Path('research/winui/bindings/filter.txt')
with proj.open('a') as f:
    f.write("""
Microsoft::UI::Windowing::AppWindow::GetFromWindowId
Microsoft::UI::Windowing::IAppWindow::get_TitleBar
Microsoft::UI::Windowing::IAppWindowTitleBar::{get_Height, put_ExtendsContentIntoTitleBar, put_ButtonBackgroundColor}
Microsoft::UI::Windowing::IAppWindowTitleBar2::{get_PreferredHeightOption, put_PreferredHeightOption}
Microsoft::UI::Windowing::TitleBarHeightOption
""")
with (src/'winui.rs').open('a') as f:
    f.write("""
thread_local! {
    static WINDOW_QUEUE: std::cell::RefCell<Option<DispatcherQueueController>> = const { std::cell::RefCell::new(None) };
    static TRIAL_WINDOW: std::cell::RefCell<Option<AppWindow>> = const { std::cell::RefCell::new(None) };
}

pub(super) fn measure_title(hwnd: HWND) -> Result<()> {
    runtime::find()?;
    if DispatcherQueue::GetForCurrentThread().is_err() {
        let q = DispatcherQueueController::CreateOnCurrentThread().map_err(text)?;
        WINDOW_QUEUE.with(|slot| slot.replace(Some(q)));
    }
    let app = AppWindow::GetFromWindowId(WindowId { value: hwnd as usize as u64 }).map_err(text)?;
    let bar = app.TitleBar().map_err(text)?;
    bar.SetExtendsContentIntoTitleBar(true).map_err(text)?;
    bar.SetButtonBackgroundColor(Some(Color { a: 255, r: 237, g: 235, b: 247 })).map_err(text)?;
    let extended = bar.cast::<IAppWindowTitleBar2>().map_err(text)?;
    extended.SetPreferredHeightOption(TitleBarHeightOption::Tall).map_err(text)?;
    eprintln!("ArcForge caption SDK trial, preferred height {:?}, actual {:?}", extended.PreferredHeightOption().map(|x|x.0), bar.Height());
    TRIAL_WINDOW.with(|slot| slot.replace(Some(app)));
    Ok(())
}
""")
win=src/'title_bar.rs'
s=win.read_text()
a="        let size = metrics(window);"
b="        Some(band)"
assert s.count(a)==s.count(b)==1
s=s.replace(a,'''        if std::env::var("ARC_PROBE_FRAME").as_deref()==Ok("tall-first") {
            eprintln!("Trial before {:?}", super::winui::measure_title(window));
        }
'''+a)
s=s.replace(b,'''        if std::env::var("ARC_PROBE_FRAME").as_deref()==Ok("tall") {
            eprintln!("Trial after {:?}", super::winui::measure_title(window));
        }
'''+b)
win.write_text(s)
d=Path("scripts/caption_layout.ps1")
d.write_text(d.read_text().replace("'base','extra','inset15','inset30','glass','normal'","'tall','tall-first','base'"))
