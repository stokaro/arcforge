//! Count the native live-region notifications for one disposable Field notes window.
#![windows_subsystem = "windows"]
#![allow(unsafe_code)]
use std::{
    fs::File,
    io::Write,
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant},
};
use windows_api::{
    Win32::{Foundation::HWND, System::Com::*, UI::Accessibility::*},
    core::{Ref, Result, implement},
};

#[implement(IUIAutomationEventHandler)]
struct Events {
    app: i32,
    start: Instant,
    out: Mutex<File>,
}
impl IUIAutomationEventHandler_Impl for Events_Impl {
    fn HandleAutomationEvent(
        &self,
        sender: Ref<IUIAutomationElement>,
        _event: UIA_EVENT_ID,
    ) -> Result<()> {
        let sender = sender.ok()?;
        // Use the event's snapshot even if a new status has already replaced it.
        unsafe {
            if sender.CachedProcessId()? == self.app {
                let name = sender.CachedName()?;
                let _ = writeln!(
                    self.out.lock().unwrap(),
                    "{}\t{}",
                    self.start.elapsed().as_millis(),
                    name
                );
            }
        }
        Ok(())
    }
}
fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().collect();
    let hwnd = HWND(args[1].parse::<usize>().unwrap() as _);
    let app = args[2].parse::<i32>().unwrap();
    let log = PathBuf::from(&args[3]);
    let mut out = File::create(&log).unwrap();
    // Single MTA thread. Keep the registration and receiver alive for the replay.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        {
            let client: IUIAutomation =
                CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
            let window = client.ElementFromHandle(hwnd)?;
            assert_eq!(window.CurrentProcessId()?, app);
            let cache = client.CreateCacheRequest()?;
            cache.AddProperty(UIA_NamePropertyId)?;
            cache.AddProperty(UIA_ProcessIdPropertyId)?;
            let handler: IUIAutomationEventHandler = Events {
                app,
                start: Instant::now(),
                out: Mutex::new(out.try_clone().unwrap()),
            }
            .into();
            client.AddAutomationEventHandler(
                UIA_LiveRegionChangedEventId,
                &window,
                TreeScope_Subtree,
                &cache,
                &handler,
            )?;
            writeln!(out, "ms\tLiveRegionChanged").unwrap();
            for _ in 0..3000 {
                if log.with_extension("stop").exists() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            client.RemoveAllEventHandlers()?;
        }
        CoUninitialize();
    }
    Ok(())
}
