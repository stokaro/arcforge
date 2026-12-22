//! Hand Explorer's command-line paths to the desktop that owns this profile.

use std::cell::RefCell;
use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use windows_sys::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, SetLastError, WPARAM,
};
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::StationsAndDesktops::{
    GetProcessWindowStation, GetThreadDesktop, GetUserObjectInformationW, UOI_NAME,
};
use windows_sys::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcessId, GetCurrentThreadId, OpenProcess,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    FindWindowExW, GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, HWND_MESSAGE,
    IsIconic, MSG, PostThreadMessageW, RegisterClassExW, SMTO_ABORTIFHUNG, SMTO_BLOCK,
    SMTO_ERRORONEXIT, SW_RESTORE, SendMessageTimeoutW, SetForegroundWindow, ShowWindow, WM_CLOSE,
    WM_COPYDATA, WM_QUIT, WNDCLASSEXW,
};

const CLASS: &str = "ArcForgeDesktopOpen1";
const OPEN: usize = 0x4146_4f31;
const OPEN_ACTIVATED: usize = 0x4146_4f32;
const COMPRESS: usize = 0x4146_4f40;
const EXTRACT: usize = 0x4146_4f42;
const TEST: usize = 0x4146_4f44;
const OPEN_AS_FOLDER: usize = 0x4146_4f46;
const TIMEOUT_MS: u32 = 3_000;
const MAX_BYTES: usize = 1024 * 1024;
const PENDING: usize = 16;

type Wake = Arc<Mutex<Option<Arc<dyn Fn() + Send + Sync>>>>;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Intent {
    #[default]
    OpenArchives,
    Compress,
    Extract,
    Test,
    OpenAsFolder,
}

impl Intent {
    pub fn validate_count(self, count: usize) -> Result<(), &'static str> {
        match self {
            Self::Compress if count == 0 => Err("Select files or folders to compress"),
            Self::Extract | Self::Test | Self::OpenAsFolder if count != 1 => {
                Err("Select exactly one archive")
            }
            _ => Ok(()),
        }
    }

    fn message(self, activated: bool) -> usize {
        let flag = usize::from(activated);
        match self {
            Self::OpenArchives => {
                if activated {
                    OPEN_ACTIVATED
                } else {
                    OPEN
                }
            }
            Self::Compress => COMPRESS | flag,
            Self::Extract => EXTRACT | flag,
            Self::Test => TEST | flag,
            Self::OpenAsFolder => OPEN_AS_FOLDER | flag,
        }
    }

    fn from_message(message: usize) -> Option<(Self, bool)> {
        match message {
            OPEN => Some((Self::OpenArchives, false)),
            OPEN_ACTIVATED => Some((Self::OpenArchives, true)),
            _ => {
                let intent = match message & !1 {
                    COMPRESS => Self::Compress,
                    EXTRACT => Self::Extract,
                    TEST => Self::Test,
                    OPEN_AS_FOLDER => Self::OpenAsFolder,
                    _ => return None,
                };
                Some((intent, message & 1 != 0))
            }
        }
    }
}

pub struct Request {
    pub paths: Vec<PathBuf>,
    pub activated: bool,
    pub intent: Intent,
}

pub enum Launch {
    Primary(OpenRequests),
    Forwarded,
}

pub struct OpenRequests {
    incoming: Receiver<Request>,
    wake: Wake,
    worker: Option<JoinHandle<()>>,
    thread_id: u32,
    // Keep ownership until the receiver window has stopped accepting requests.
    _leader: OwnedHandle,
}

impl OpenRequests {
    pub fn set_waker(&self, wake: impl Fn() + Send + Sync + 'static) {
        *self.wake.lock().unwrap_or_else(|error| error.into_inner()) = Some(Arc::new(wake));
    }

    pub fn take(&self) -> impl Iterator<Item = Request> + '_ {
        self.incoming.try_iter().take(PENDING)
    }
}

impl Drop for OpenRequests {
    fn drop(&mut self) {
        // SAFETY: the worker created its message queue before reporting this
        // thread ID. A thread that already exited has no queue to notify.
        unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0) };
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// A session-local mutex serializes startup. An unsuccessful handoff does
/// not start another writer, including when a delivery times out.
pub fn listen_or_forward(profile: &Path, paths: &[PathBuf], intent: Intent) -> io::Result<Launch> {
    intent
        .validate_count(paths.len())
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let name = desktop_name(profile)?;
    let title = super::wide(&name);
    let mutex = super::wide(&format!("Local\\{name}"));
    let class = super::wide(CLASS);
    let deadline = Instant::now() + Duration::from_millis(u64::from(TIMEOUT_MS));
    loop {
        if let Some(leader) = claim(&mutex)? {
            return listen(leader, title).map(Launch::Primary);
        }
        // SAFETY: FindWindowEx reads our two terminated strings for the
        // duration of the call and searches the caller's desktop.
        let window =
            unsafe { FindWindowExW(HWND_MESSAGE, null_mut(), class.as_ptr(), title.as_ptr()) };
        if !window.is_null() && forward(window, paths, intent)? {
            return Ok(Launch::Forwarded);
        }
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "The running ArcForge did not make its open-request window available",
            ));
        }
        // The incumbent can be starting (or closing). Only another successful
        // claim permits a new desktop while no receiver has been found.
        thread::sleep(Duration::from_millis(20));
    }
}

fn desktop_name(profile: &Path) -> io::Result<String> {
    // SAFETY: these handles are borrowed from the current process/thread.
    let (station, desktop) = unsafe {
        (
            GetProcessWindowStation(),
            GetThreadDesktop(GetCurrentThreadId()),
        )
    };
    let mut digest = Sha256::new();
    for name in [
        object_name(station)?,
        object_name(desktop)?,
        canonical_profile(profile).into_os_string(),
    ] {
        for unit in name.encode_wide() {
            digest.update(unit.to_le_bytes());
        }
        digest.update([0, 0]);
    }
    Ok(format!("{CLASS}-{:x}", digest.finalize()))
}

fn canonical_profile(profile: &Path) -> PathBuf {
    // The Settings directory can be created after startup. Resolve aliases
    // in the part of its path that already exists before naming the desktop.
    profile
        .ancestors()
        .find_map(|ancestor| {
            let mut canonical = ancestor.canonicalize().ok()?;
            let suffix = profile.strip_prefix(ancestor).ok()?;
            if !suffix.as_os_str().is_empty() {
                canonical.push(suffix);
            }
            Some(canonical)
        })
        .unwrap_or_else(|| profile.to_owned())
}

fn object_name(handle: HANDLE) -> io::Result<OsString> {
    let mut units = [0u16; 512];
    let mut bytes = 0;
    // SAFETY: the caller passes a borrowed station or desktop handle. The
    // API receives the entire writable buffer size in bytes.
    let ok = unsafe {
        GetUserObjectInformationW(
            handle,
            UOI_NAME,
            units.as_mut_ptr().cast(),
            size_of_val(&units) as u32,
            &mut bytes,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    let end = units
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(units.len());
    Ok(OsString::from_wide(&units[..end]))
}

fn claim(name: &[u16]) -> io::Result<Option<OwnedHandle>> {
    // SAFETY: the mutex name is terminated. Use the user's default security
    // descriptor and keep a non-inheritable handle without taking the lock.
    let (handle, existed) = unsafe {
        SetLastError(0);
        let handle = CreateMutexW(null(), 0, name.as_ptr());
        (handle, GetLastError() == ERROR_ALREADY_EXISTS)
    };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the successful call transfers one handle to this function.
    let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
    Ok((!existed).then_some(handle))
}

fn window_process(window: HWND) -> Option<u32> {
    let mut pid = 0;
    // SAFETY: a disappeared window fails the query. The out parameter is a
    // live DWORD, and nothing dereferences the window handle.
    (unsafe { GetWindowThreadProcessId(window, &mut pid) } != 0).then_some(pid)
}

fn forward(window: HWND, paths: &[PathBuf], intent: Intent) -> io::Result<bool> {
    let Some(pid) = window_process(window) else {
        return Ok(false);
    };
    // SAFETY: the query requires no input. This entry point sends only to
    // another process, so Windows marshals the data for the receiving thread.
    if pid == unsafe { GetCurrentProcessId() } {
        return Err(io::Error::other(
            "This process already owns the ArcForge desktop",
        ));
    }
    let _peer = match same_executable(pid) {
        Ok(peer) => peer,
        Err(_) if window_process(window) != Some(pid) => return Ok(false),
        Err(error) => return Err(error),
    };
    let payload = encode(paths)?;
    if window_process(window) != Some(pid) {
        return Ok(false);
    }
    // SAFETY: transfer foreground permission only to the verified process.
    // The files can still open in the background if Windows denies it.
    let activated = unsafe {
        AllowSetForegroundWindow(pid) != 0 || window_process(GetForegroundWindow()) == Some(pid)
    };
    let data = COPYDATASTRUCT {
        dwData: intent.message(activated),
        cbData: payload.len() as u32,
        lpData: payload.as_ptr().cast_mut().cast(),
    };
    let mut reply = 0;
    // SAFETY: the call synchronously marshals the COPYDATASTRUCT and its
    // read-only byte buffer. Neither allocation moves or changes in the call.
    let delivered = unsafe {
        SetLastError(0);
        SendMessageTimeoutW(
            window,
            WM_COPYDATA,
            0,
            (&raw const data) as LPARAM,
            SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT,
            TIMEOUT_MS,
            &mut reply,
        )
    };
    if delivered == 0 {
        let error = io::Error::last_os_error();
        return Err(if error.raw_os_error() == Some(0) {
            io::Error::other("The running ArcForge did not acknowledge the open request")
        } else {
            error
        });
    }
    if reply != 1 {
        return Err(io::Error::other(if intent == Intent::OpenArchives {
            "The running ArcForge could not queue the open request"
        } else {
            "The running ArcForge could not accept this action. Close it and choose the File Explorer action again."
        }));
    }
    Ok(true)
}

/// Restore a document and let Windows apply its foreground policy to the
/// borrowed window, without sending synthesized keyboard events.
pub fn focus_document(window: impl raw_window_handle::HasWindowHandle) {
    let Ok(handle) = window.window_handle() else {
        return;
    };
    let raw_window_handle::RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    let window = handle.hwnd.get() as HWND;
    // SAFETY: `handle` names the caller's live window for both calls.
    unsafe {
        if IsIconic(window) != 0 {
            ShowWindow(window, SW_RESTORE);
        }
        SetForegroundWindow(window);
    }
}

fn same_executable(pid: u32) -> io::Result<OwnedHandle> {
    // SAFETY: obtain a non-inheritable query handle to the window's process.
    let peer = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if peer.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: OpenProcess returned an owned handle that this call transfers.
    let peer = unsafe { OwnedHandle::from_raw_handle(peer) };
    let mut path = vec![0u16; 32_768];
    let mut units = path.len() as u32;
    // SAFETY: this is a live process handle and a writable UTF-16 buffer
    // with an in-out character count of exactly its capacity.
    if unsafe { QueryFullProcessImageNameW(peer.as_raw_handle(), 0, path.as_mut_ptr(), &mut units) }
        == 0
    {
        return Err(io::Error::last_os_error());
    }
    let other = PathBuf::from(OsString::from_wide(&path[..units as usize]));
    if other.canonicalize()? != std::env::current_exe()?.canonicalize()? {
        return Err(io::Error::other(
            "A different installation owns this ArcForge profile. Close it or use a separate portable profile",
        ));
    }
    Ok(peer)
}

fn listen(leader: OwnedHandle, title: Vec<u16>) -> io::Result<OpenRequests> {
    let (send, incoming) = mpsc::sync_channel(PENDING);
    let wake = Wake::default();
    let inbox = Inbox {
        send,
        wake: wake.clone(),
    };
    let (ready, wait) = mpsc::sync_channel(1);
    let worker = thread::Builder::new()
        .name("desktop open requests".into())
        .spawn(move || {
            INBOX.with(|slot| *slot.borrow_mut() = Some(inbox));
            let window = match create_receiver(&title) {
                Ok(window) => window,
                Err(error) => {
                    let _ = ready.send(Err(error));
                    return;
                }
            };
            // SAFETY: the receiver is on this thread, and creation set up its queue.
            let thread_id = unsafe { GetCurrentThreadId() };
            if ready.send(Ok(thread_id)).is_ok() {
                let mut message = MSG::default();
                // SAFETY: retrieve messages for this thread until WM_QUIT or an
                // error, and dispatch only messages returned by GetMessageW.
                unsafe {
                    while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
                        DispatchMessageW(&message);
                    }
                }
            }
            // SAFETY: this worker owns the window and is done dispatching to it.
            unsafe { DestroyWindow(window) };
        })?;
    let thread_id = wait.recv().map_err(|_| {
        io::Error::other("The ArcForge open-request worker stopped during startup")
    })??;
    Ok(OpenRequests {
        incoming,
        wake,
        worker: Some(worker),
        thread_id,
        _leader: leader,
    })
}

fn create_receiver(title: &[u16]) -> io::Result<HWND> {
    let class = super::wide(CLASS);
    // SAFETY: null asks for the handle of this process's executable.
    let instance = unsafe { GetModuleHandleW(null()) };
    if instance.is_null() {
        return Err(io::Error::last_os_error());
    }
    let description = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(receive),
        hInstance: instance,
        lpszClassName: class.as_ptr(),
        ..WNDCLASSEXW::default()
    };
    // SAFETY: the descriptor and terminated strings are live for both calls.
    // This class receives only messages and never creates visible UI.
    let window = unsafe {
        RegisterClassExW(&description);
        CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            null_mut(),
            instance,
            null(),
        )
    };
    if window.is_null() {
        Err(io::Error::last_os_error())
    } else {
        Ok(window)
    }
}

struct Inbox {
    send: SyncSender<Request>,
    wake: Wake,
}
thread_local! {
    static INBOX: RefCell<Option<Inbox>> = const { RefCell::new(None) };
}

unsafe extern "system" fn receive(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_CLOSE {
        return 0;
    }
    if message != WM_COPYDATA {
        // SAFETY: on its own thread, pass through the exact parameters from Windows.
        return unsafe { DefWindowProcW(window, message, wparam, lparam) };
    }
    if lparam == 0 {
        return 0;
    }
    // SAFETY: while dispatching WM_COPYDATA, Windows supplies this structure
    // and its data for the duration of the message. The receiver only reads it.
    let data = unsafe { &*(lparam as *const COPYDATASTRUCT) };
    let len = data.cbData as usize;
    let Some((intent, activated)) = Intent::from_message(data.dwData) else {
        return 0;
    };
    if len > MAX_BYTES || (len != 0 && data.lpData.is_null()) {
        return 0;
    }
    let bytes = if len == 0 {
        &[]
    } else {
        // SAFETY: the message buffer has the given checked length and u8 alignment.
        unsafe { std::slice::from_raw_parts(data.lpData.cast::<u8>(), len) }
    };
    let Some(paths) = decode(bytes) else {
        return 0;
    };
    if intent.validate_count(paths.len()).is_err() {
        return 0;
    }
    let wake = INBOX.with(|slot| {
        let inbox = slot.borrow();
        let inbox = inbox.as_ref()?;
        inbox
            .send
            .try_send(Request {
                paths,
                activated,
                intent,
            })
            .ok()?;
        Some(
            inbox
                .wake
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clone(),
        )
    });
    if let Some(wake) = wake {
        if let Some(wake) = wake {
            wake();
        }
        1
    } else {
        0
    }
}

fn encode(paths: &[PathBuf]) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    for path in paths {
        let absolute = std::path::absolute(path)?;
        for unit in absolute.as_os_str().encode_wide().chain([0]) {
            if bytes.len() == MAX_BYTES {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "The open request is too large",
                ));
            }
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
    }
    Ok(bytes)
}

fn decode(bytes: &[u8]) -> Option<Vec<PathBuf>> {
    let (pairs, tail) = bytes.as_chunks::<2>();
    if !tail.is_empty() {
        return None;
    }
    let mut paths = Vec::new();
    let mut current = Vec::new();
    for pair in pairs {
        let unit = u16::from_le_bytes(*pair);
        if unit == 0 {
            let path = PathBuf::from(OsString::from_wide(&current));
            if !path.is_absolute() {
                return None;
            }
            paths.push(path);
            current.clear();
        } else {
            current.push(unit);
        }
    }
    current.is_empty().then_some(paths)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn native_paths_preserve_unpaired_utf16_and_empty_launches() {
        let units: Vec<_> = OsStr::new(r"C:\Archive\-Name ")
            .encode_wide()
            .chain([0xd800])
            .chain(OsStr::new(".zip").encode_wide())
            .collect();
        let path = PathBuf::from(OsString::from_wide(&units));
        let paths = [path, PathBuf::from(r"\\server\share\café.zip")];
        assert_eq!(decode(&encode(&paths).unwrap()).unwrap(), paths);
        assert!(decode(&encode(&[]).unwrap()).unwrap().is_empty());
    }

    #[test]
    fn truncated_relative_and_empty_paths_are_rejected() {
        assert!(decode(b"a").is_none());
        assert!(decode(b"a\0\0\0").is_none());
        assert!(decode(b"\0\0").is_none());
        let mut truncated = encode(&[PathBuf::from(r"C:\a.zip")]).unwrap();
        truncated.truncate(truncated.len() - 2);
        assert!(decode(&truncated).is_none());
    }

    #[test]
    fn opening_a_folder_needs_one_archive_and_preserves_activation() {
        let intent = Intent::OpenAsFolder;
        assert!(intent.validate_count(0).is_err());
        assert!(intent.validate_count(1).is_ok());
        assert!(intent.validate_count(2).is_err());
        for active in [true, false] {
            let code = intent.message(active);
            assert_eq!(Intent::from_message(code), Some((intent, active)));
            assert_ne!(code, Intent::OpenArchives.message(active));
        }
    }

    #[test]
    fn a_second_process_hands_over_its_native_paths() {
        const CHILD_PROFILE: &str = "ARCFORGE_TEST_WINDOWS_OPEN_PROFILE";
        const TEST: &str =
            "windows::desktop_open::tests::a_second_process_hands_over_its_native_paths";
        let relative = PathBuf::from("-Café archive.zip");
        if let Some(profile) = std::env::var_os(CHILD_PROFILE) {
            for intent in [
                Intent::OpenArchives,
                Intent::Compress,
                Intent::Extract,
                Intent::Test,
                Intent::OpenAsFolder,
            ] {
                let launch =
                    listen_or_forward(Path::new(&profile), std::slice::from_ref(&relative), intent)
                        .unwrap();
                assert!(matches!(launch, Launch::Forwarded));
            }
            return;
        }

        let directory = std::env::temp_dir();
        let profile = directory.join(format!("arcforge-open-test-{}", std::process::id()));
        let Launch::Primary(owner) =
            listen_or_forward(&profile, &[], Intent::OpenArchives).unwrap()
        else {
            panic!("a new settings profile must claim its desktop");
        };
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", TEST, "--nocapture"])
            .env(CHILD_PROFILE, &profile)
            .current_dir(&directory)
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("the second ArcForge launch did not return after handoff");
            }
            thread::sleep(Duration::from_millis(20));
        };
        assert!(status.success(), "sender returned {status}");
        let requests: Vec<_> = owner.take().collect();
        assert_eq!(
            requests
                .iter()
                .map(|request| request.intent)
                .collect::<Vec<_>>(),
            [
                Intent::OpenArchives,
                Intent::Compress,
                Intent::Extract,
                Intent::Test,
                Intent::OpenAsFolder,
            ]
        );
        let expected = std::path::absolute(directory.join(relative)).unwrap();
        for request in requests {
            assert_eq!(request.paths, std::slice::from_ref(&expected));
        }
    }
}
