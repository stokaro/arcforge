//! The Recycle Bin without a window, for an action nobody confirms again.

use std::cell::RefCell;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use windows_api::Win32::Foundation::E_ABORT;
use windows_api::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize,
};
use windows_api::Win32::UI::Shell::{
    FOF_NO_UI, FOFX_ADDUNDORECORD, FOFX_EARLYFAILURE, FOFX_RECYCLEONDELETE, FileOperation,
    IFileOperation, IFileOperationProgressSink, IFileOperationProgressSink_Impl, IShellItem,
    SHCreateItemFromParsingName, SIGDN_FILESYSPATH, TSF_DELETE_RECYCLE_IF_POSSIBLE,
};
use windows_core::{HRESULT, PCWSTR, Ref, Result as ComResult, implement};

/// Move `path` to the Recycle Bin and say where it is there, when Windows
/// does.
///
/// Where Windows would delete it for good instead, this fails and the item
/// stays: on a volume without a Recycle Bin, with the bin turned off, and
/// for an item larger than the bin takes.
pub fn recycle(path: &Path) -> Result<Option<PathBuf>, String> {
    let path = path.to_owned();
    // A thread of its own gets the single-threaded apartment the Shell
    // needs, whatever the caller's thread is used for.
    std::thread::spawn(move || {
        let _apartment = Apartment::enter()?;
        recycle_here(&path)
    })
    .join()
    .unwrap_or_else(|_| Err("Windows could not be asked to recycle it".into()))
}

struct Apartment;

impl Apartment {
    fn enter() -> Result<Self, String> {
        // SAFETY: The thread is new and has no apartment yet. `Drop` leaves
        // it, after every interface of `recycle_here` is released.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }
            .ok()
            .map_err(|error| describe(&error))?;
        Ok(Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: Balances the successful call in `enter`, on its thread.
        unsafe { CoUninitialize() };
    }
}

fn recycle_here(path: &Path) -> Result<Option<PathBuf>, String> {
    let wide = plain(path);
    let seen = Rc::new(RefCell::new(Seen::default()));
    let sink: IFileOperationProgressSink = Sink(Rc::clone(&seen)).into();
    let _decline = DeclineWarning::install()?;
    let done = (|| -> ComResult<bool> {
        // SAFETY: The thread is in an apartment. `wide` ends with a zero and
        // lives through the calls, and the interfaces are owned here.
        unsafe {
            let operation: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            operation.SetOperationFlags(
                FOF_NO_UI
                    | windows_api::Win32::UI::Shell::FOF_WANTNUKEWARNING
                    | FOFX_ADDUNDORECORD
                    | FOFX_RECYCLEONDELETE
                    | FOFX_EARLYFAILURE,
            )?;
            let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None)?;
            operation.DeleteItem(&item, &sink)?;
            operation.PerformOperations()?;
            Ok(!operation.GetAnyOperationsAborted()?.as_bool())
        }
    })();
    let done = done.map_err(|error| describe(&error));
    result(seen.take(), done, || {
        std::fs::symlink_metadata(path).is_ok()
    })
}

// The size check can happen after PreDeleteItem, even with RECYCLEONDELETE.
// Require the shell warning and decline it during initialization on this
// private file-operation thread. There is no user to confirm a post-action.
struct DeclineWarning(windows_sys::Win32::UI::WindowsAndMessaging::HHOOK);

impl DeclineWarning {
    fn install() -> Result<Self, String> {
        use windows_sys::Win32::System::Threading::GetCurrentThreadId;
        use windows_sys::Win32::UI::WindowsAndMessaging::{SetWindowsHookExW, WH_CALLWNDPROCRET};

        // SAFETY: Only this operation's STA thread runs the callback.
        let hook = unsafe {
            SetWindowsHookExW(
                WH_CALLWNDPROCRET,
                Some(decline),
                std::ptr::null_mut(),
                GetCurrentThreadId(),
            )
        };
        if hook.is_null() {
            Err("Could not prepare to move the item safely to the Recycle Bin".into())
        } else {
            Ok(Self(hook))
        }
    }
}

impl Drop for DeclineWarning {
    fn drop(&mut self) {
        // SAFETY: This guard owns one hook on the registering thread.
        unsafe { windows_sys::Win32::UI::WindowsAndMessaging::UnhookWindowsHookEx(self.0) };
    }
}

unsafe extern "system" fn decline(code: i32, w: usize, l: isize) -> isize {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CWPRETSTRUCT, CallNextHookEx, EndDialog, HC_ACTION, IDCANCEL, WM_INITDIALOG,
    };
    if code == HC_ACTION as i32 && l != 0 {
        // SAFETY: The record is provided by Windows for WH_CALLWNDPROCRET.
        let record = unsafe { *(l as *const CWPRETSTRUCT) };
        if record.message == WM_INITDIALOG {
            // SAFETY: EndDialog is valid during initialization, before
            // this worker's shell dialog is shown. Never accept a prompt.
            let end = unsafe { EndDialog(record.hwnd, IDCANCEL as isize) };
            eprintln!("declining shell request {end}");
        }
    }
    // SAFETY: Pass the unmodified hook parameters along.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, w, l) }
}

/// What the operation did, from what its sink saw and how it ended.
fn result(
    seen: Seen,
    done: Result<bool, String>,
    still_there: impl FnOnce() -> bool,
) -> Result<Option<PathBuf>, String> {
    if seen.refused {
        return Err(
            "Windows would delete it for good, because the Recycle Bin of its volume does not take it"
                .into(),
        );
    }
    if seen.without_place && !still_there() {
        return Err("Windows deleted it for good instead of moving it to the Recycle Bin".into());
    }
    match done? {
        true if seen.recycled => Ok(seen.location),
        _ => Err("Windows did not move it to the Recycle Bin".into()),
    }
}

/// `path` as the Shell takes it, with a zero at the end.
fn plain(path: &Path) -> Vec<u16> {
    const VERBATIM: [u16; 4] = [b'\\' as u16, b'\\' as u16, b'?' as u16, b'\\' as u16];
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide.starts_with(&VERBATIM) && wide.get(5) == Some(&u16::from(b':')) {
        wide.drain(..VERBATIM.len());
    }
    wide.push(0);
    wide
}

fn describe(error: &windows_core::Error) -> String {
    let message = error.message();
    let message = message.trim();
    if message.is_empty() {
        format!("Windows returned {:#010x}", error.code().0)
    } else {
        format!("{message} ({:#010x})", error.code().0)
    }
}

#[derive(Default)]
struct Seen {
    refused: bool,
    recycled: bool,
    /// Windows reported success without an item in the Recycle Bin. That is
    /// how it reports an item that it deleted for good.
    without_place: bool,
    location: Option<PathBuf>,
}

/// Watches the one deletion of an operation.
#[implement(IFileOperationProgressSink)]
struct Sink(Rc<RefCell<Seen>>);

#[allow(non_snake_case)]
impl IFileOperationProgressSink_Impl for Sink_Impl {
    fn PreDeleteItem(&self, flags: u32, _: Ref<IShellItem>) -> ComResult<()> {
        // Windows leaves the flag out for an item it would delete for good.
        // The error ends the operation before the item is touched.
        if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
            self.0.borrow_mut().refused = true;
            return Err(E_ABORT.into());
        }
        Ok(())
    }

    fn PostDeleteItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        result: HRESULT,
        recycled: Ref<IShellItem>,
    ) -> ComResult<()> {
        let mut seen = self.0.borrow_mut();
        seen.recycled = result.is_ok() && recycled.is_some();
        seen.without_place = result.is_ok() && recycled.is_none();
        if let Some(item) = recycled.as_ref() {
            // SAFETY: The item is live for this call. The returned text ends
            // with a zero and is freed once, after it was copied.
            unsafe {
                if let Ok(text) = item.GetDisplayName(SIGDN_FILESYSPATH) {
                    seen.location = Some(std::ffi::OsString::from_wide(text.as_wide()).into());
                    CoTaskMemFree(Some(text.0.cast()));
                }
            }
        }
        Ok(())
    }

    fn StartOperations(&self) -> ComResult<()> {
        Ok(())
    }

    fn FinishOperations(&self, _: HRESULT) -> ComResult<()> {
        Ok(())
    }

    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> ComResult<()> {
        Ok(())
    }

    fn PostRenameItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> ComResult<()> {
        Ok(())
    }

    fn PreMoveItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
    ) -> ComResult<()> {
        Ok(())
    }

    fn PostMoveItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> ComResult<()> {
        Ok(())
    }

    fn PreCopyItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
    ) -> ComResult<()> {
        Ok(())
    }

    fn PostCopyItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> ComResult<()> {
        Ok(())
    }

    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> ComResult<()> {
        Ok(())
    }

    fn PostNewItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: &PCWSTR,
        _: u32,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> ComResult<()> {
        Ok(())
    }

    fn UpdateProgress(&self, _: u32, _: u32) -> ComResult<()> {
        Ok(())
    }

    fn ResetTimer(&self) -> ComResult<()> {
        Ok(())
    }

    fn PauseTimer(&self) -> ComResult<()> {
        Ok(())
    }

    fn ResumeTimer(&self) -> ComResult<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires an empty, disposable small volume with the default Windows Recycle Bin"]
    fn oversized_post_action_keeps_the_original_file() {
        let volume =
            std::env::var_os("ARCFORGE_RECYCLE_FIXTURE").expect("disposable test directory");
        let dir = Path::new(&volume).join(format!("arcforge-bin-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let small = dir.join("small.zip");
        std::fs::write(&small, b"save this file").unwrap();
        let saved = recycle(&small)
            .unwrap()
            .expect("item reached the Recycle Bin");
        assert!(!small.exists());
        assert_eq!(std::fs::read(saved).unwrap(), b"save this file");
        let path = dir.join("oversized.zip");
        let bytes = 40 * 1024 * 1024;
        std::fs::File::create_new(&path)
            .unwrap()
            .set_len(bytes)
            .unwrap();
        let result = recycle(&path);
        assert!(path.exists(), "original missing after {result:?}");
        assert!(result.is_err());
        assert_eq!(std::fs::metadata(&path).unwrap().len(), bytes);
    }

    #[test]
    fn the_shell_gets_a_drive_path_without_its_prefix() {
        let text = |path: &str| {
            String::from_utf16(&plain(Path::new(path)))
                .unwrap()
                .trim_end_matches('\0')
                .to_owned()
        };
        assert_eq!(text(r"\\?\C:\a b\-c.zip"), r"C:\a b\-c.zip");
        assert_eq!(text(r"C:\a.zip"), r"C:\a.zip");
        assert_eq!(text(r"\\server\share\a.zip"), r"\\server\share\a.zip");
    }

    #[test]
    #[ignore = "uses the Recycle Bin of this computer"]
    fn a_file_and_a_folder_go_to_the_bin_and_can_come_back() {
        let folder = std::env::temp_dir().join(format!("arcforge-bin-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("sub")).unwrap();
        std::fs::write(folder.join("a.txt"), b"a file").unwrap();
        std::fs::write(folder.join("sub/b.txt"), b"another").unwrap();
        for name in ["a.txt", "sub"] {
            let path = folder.join(name);
            let location = recycle(&path).unwrap().expect("Windows says where it went");
            assert!(!path.exists());
            assert!(location.exists(), "{}", location.display());
            std::fs::rename(&location, &path).unwrap();
        }
        assert_eq!(std::fs::read(folder.join("a.txt")).unwrap(), b"a file");
        assert_eq!(std::fs::read(folder.join("sub/b.txt")).unwrap(), b"another");
        assert!(recycle(&folder.join("missing")).is_err());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
