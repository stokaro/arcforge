//! Loads one WCX module and serves it over the protocol. Started by the host
//! only, with `MODULE WORK-FOLDER ID VERSION`.

#[cfg(not(windows))]
fn main() {
    eprintln!("wcx-worker: WCX modules are Windows libraries and run only there");
    std::process::exit(2);
}

#[cfg(windows)]
fn main() {
    use arcforge_plugins_research::message::Identity;
    use arcforge_plugins_research::windows::module::WcxProvider;
    use arcforge_plugins_research::worker::serve;

    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    let [module, work, id, version] = arguments.as_slice() else {
        eprintln!("wcx-worker: it is started by ArcForge");
        std::process::exit(2);
    };
    let (input, output) = prepare();
    let identity = Identity {
        id: id.to_string_lossy().into(),
        version: version.to_string_lossy().into(),
    };
    let mut provider = WcxProvider::new(module.as_ref(), work.as_ref(), identity);
    let served = serve(&mut provider, input, output, || std::process::exit(0));
    if let Err(error) = served {
        eprintln!("wcx-worker: {error}");
        std::process::exit(1);
    }
}

/// Before the module loads: no error windows, no library from the current
/// folder or `PATH`, and the protocol's pipes out of reach of a module that
/// prints. What it prints goes to the diagnostics.
#[cfg(windows)]
fn prepare() -> (std::fs::File, std::fs::File) {
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::System::Console::{
        GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle,
    };
    use windows_sys::Win32::System::Diagnostics::Debug::{
        SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SEM_NOOPENFILEERRORBOX, SetErrorMode,
    };
    use windows_sys::Win32::System::LibraryLoader::{
        LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
    };
    // SAFETY: The calls take numbers and handles of this process. The two
    // pipes have one owner each from here on.
    unsafe {
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX);
        SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32);
        let input = std::fs::File::from_raw_handle(GetStdHandle(STD_INPUT_HANDLE));
        let output = std::fs::File::from_raw_handle(GetStdHandle(STD_OUTPUT_HANDLE));
        SetStdHandle(STD_INPUT_HANDLE, std::ptr::null_mut());
        SetStdHandle(STD_OUTPUT_HANDLE, GetStdHandle(STD_ERROR_HANDLE));
        (input, output)
    }
}
