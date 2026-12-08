use std::mem::ManuallyDrop;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use windows_api::Win32::System::Com::{CLSCTX_LOCAL_SERVER, CoCreateInstance, IDispatch};
use windows_api::Win32::System::Variant::{
    VARENUM, VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_DISPATCH, VT_I4, VariantClear,
};
use windows_api::Win32::UI::Shell::{
    Folder2, IShellFolderViewDual, IShellWindows, IWebBrowserApp, SVSI_ENSUREVISIBLE, SVSI_FOCUSED,
    SVSI_SELECT, ShellWindows,
};
use windows_core::{BSTR, Interface};
use windows_sys::Win32::UI::Shell::Common::ITEMIDLIST;
use windows_sys::Win32::UI::Shell::{
    ILCreateFromPathW, ILFree, ILIsEqual, SHOpenFolderAndSelectItems,
};
use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

use super::ComApartment;

static REVEAL_REQUEST: AtomicU64 = AtomicU64::new(0);
const VIEW_TIMEOUT: Duration = Duration::from_millis(1500);
const VIEW_POLL: Duration = Duration::from_millis(32);

struct ShellItemId(NonNull<ITEMIDLIST>);

impl ShellItemId {
    fn from_wide(mut path: Vec<u16>) -> Option<Self> {
        path.push(0);
        // SAFETY: the UTF-16 path is NUL terminated and lives through the call.
        NonNull::new(unsafe { ILCreateFromPathW(path.as_ptr()) }).map(Self)
    }

    fn from_path(path: &Path) -> Option<Self> {
        Self::from_wide(path.as_os_str().encode_wide().collect())
    }

    fn matches(&self, path: &BSTR) -> bool {
        Self::from_wide(path.to_vec()).is_some_and(|candidate| {
            // SAFETY: the two Shell PIDLs are owned and remain valid here.
            unsafe { ILIsEqual(self.0.as_ptr(), candidate.0.as_ptr()) != 0 }
        })
    }
}

impl Drop for ShellItemId {
    fn drop(&mut self) {
        // SAFETY: the pointer was allocated by ILCreateFromPathW and is freed once.
        unsafe { ILFree(self.0.as_ptr()) };
    }
}

/// Open Explorer at the parent of `path` and select that filesystem item.
pub(crate) fn reveal(path: &Path) -> Result<(), String> {
    let request = REVEAL_REQUEST
        .fetch_add(1, Ordering::Relaxed)
        .wrapping_add(1);
    let _apartment = ComApartment::enter()?;
    let item = ShellItemId::from_path(path).ok_or("The file is not there")?;
    // SAFETY: with zero children the Shell opens the parent of the live PIDL.
    let result = unsafe { SHOpenFolderAndSelectItems(item.0.as_ptr(), 0, std::ptr::null(), 0) };
    if result != 0 {
        return Err(format!("Explorer could not show it ({result:#010x})"));
    }
    // A newly opened Explorer window can return success before its folder view
    // accepts the file selection. Select in that view once the Shell registers it.
    if let Some((parent, name)) = path.parent().zip(path.file_name())
        && let Some(parent) = ShellItemId::from_path(parent)
    {
        let name = BSTR::from_wide(&name.encode_wide().collect::<Vec<_>>());
        select_in_ready_view(&parent, &item, &name, request);
    }
    Ok(())
}

fn select_in_ready_view(parent: &ShellItemId, item: &ShellItemId, name: &BSTR, request: u64) {
    // COM calls themselves are synchronous. The deadline bounds the retries
    // and prevents a slow observation from acting on a later user selection.
    let deadline = Instant::now() + VIEW_TIMEOUT;
    // SAFETY: this worker owns an initialized COM apartment until reveal returns.
    let Ok(windows) =
        (unsafe { CoCreateInstance::<_, IShellWindows>(&ShellWindows, None, CLSCTX_LOCAL_SERVER) })
    else {
        return;
    };
    while Instant::now() < deadline && REVEAL_REQUEST.load(Ordering::Relaxed) == request {
        // SAFETY: GetForegroundWindow only observes the current native handle.
        let foreground = unsafe { GetForegroundWindow() } as isize;
        if foreground != 0
            && let Some((view, dispatch)) = ready_item(&windows, foreground, parent, item, name)
        {
            match observed_selection(&view, item) {
                Some(Selection::Requested | Selection::Other) => return,
                Some(Selection::Empty) => {
                    // SAFETY: the handle comparison does not dereference the window.
                    if unsafe { GetForegroundWindow() } as isize != foreground
                        || REVEAL_REQUEST.load(Ordering::Relaxed) != request
                        || Instant::now() >= deadline
                    {
                        return;
                    }
                    if select_item(&view, dispatch)
                        && matches!(
                            observed_selection(&view, item),
                            Some(Selection::Requested | Selection::Other)
                        )
                    {
                        return;
                    }
                }
                None => {}
            }
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        std::thread::sleep(remaining.min(VIEW_POLL));
    }
}

fn ready_item(
    windows: &IShellWindows,
    foreground: isize,
    parent: &ShellItemId,
    item: &ShellItemId,
    name: &BSTR,
) -> Option<(IShellFolderViewDual, IDispatch)> {
    // SAFETY: the COM references belong to this initialized apartment. The
    // index is a scalar VARIANT and owns no resources.
    unsafe {
        (0..windows.Count().ok()?).find_map(|index| {
            let index = variant(VT_I4, VARIANT_0_0_0 { lVal: index });
            let window = windows.Item(&index).ok()?.cast::<IWebBrowserApp>().ok()?;
            if window.HWND().ok()?.0 != foreground || window.Visible().ok()?.0 == 0 {
                return None;
            }
            let view = window
                .Document()
                .ok()?
                .cast::<IShellFolderViewDual>()
                .ok()?;
            let folder = view.Folder().ok()?;
            if !parent.matches(&folder.cast::<Folder2>().ok()?.Self_().ok()?.Path().ok()?) {
                return None;
            }
            let file = folder.ParseName(name).ok()?;
            if !item.matches(&file.Path().ok()?) {
                return None;
            }
            Some((view, file.cast().ok()?))
        })
    }
}

enum Selection {
    Empty,
    Requested,
    Other,
}

fn observed_selection(view: &IShellFolderViewDual, item: &ShellItemId) -> Option<Selection> {
    // SAFETY: the folder view and its items belong to the initialized COM
    // apartment. The scalar index VARIANT does not own resources.
    unsafe {
        let selection = view.SelectedItems().ok()?;
        match selection.Count().ok()? {
            0 => Some(Selection::Empty),
            1 => {
                let index = variant(VT_I4, VARIANT_0_0_0 { lVal: 0 });
                if item.matches(&selection.Item(&index).ok()?.Path().ok()?) {
                    Some(Selection::Requested)
                } else {
                    Some(Selection::Other)
                }
            }
            _ => Some(Selection::Other),
        }
    }
}

fn select_item(view: &IShellFolderViewDual, file: IDispatch) -> bool {
    let mut file = variant(
        VT_DISPATCH,
        VARIANT_0_0_0 {
            pdispVal: ManuallyDrop::new(Some(file)),
        },
    );
    let flags = SVSI_SELECT.0 | SVSI_ENSUREVISIBLE.0 | SVSI_FOCUSED.0;
    // SAFETY: the typed VARIANT owns the live dispatch pointer. SelectItem
    // borrows it for the call, and VariantClear releases it afterward.
    unsafe {
        let result = view.SelectItem(&file, flags);
        let _ = VariantClear(&mut file);
        result.is_ok()
    }
}

fn variant(vt: VARENUM, value: VARIANT_0_0_0) -> VARIANT {
    VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: ManuallyDrop::new(VARIANT_0_0 {
                vt,
                Anonymous: value,
                ..VARIANT_0_0::default()
            }),
        },
    }
}
