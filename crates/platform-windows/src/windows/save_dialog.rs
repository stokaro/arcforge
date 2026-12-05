//! The common item Save dialog with a "Save as type" list (#502). The
//! dialog's own list chooses the type; an event sink keeps the name's suffix
//! with the chosen type and notes the name as typed. The dialog, the sink
//! and every string they read live in `save_file`'s frame on one COM thread
//! until the dialog closes.

use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use std::rc::Rc;

use windows_api::Win32::Foundation::{E_NOTIMPL, ERROR_CANCELLED, HWND, RPC_E_CHANGED_MODE};
use windows_api::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance,
    CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows_api::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows_api::Win32::UI::Shell::{
    FDE_OVERWRITE_RESPONSE, FDE_SHAREVIOLATION_RESPONSE, FOS_FORCEFILESYSTEM, FOS_NOREADONLYRETURN,
    FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, FileSaveDialog, IFileDialog, IFileDialogEvents,
    IFileDialogEvents_Impl, IFileSaveDialog, IShellItem, SHCreateItemFromParsingName,
    SIGDN_FILESYSPATH,
};
use windows_api::core::{HRESULT, PCWSTR, PWSTR, Ref, implement};

use crate::save_name::{name_for_type, typed_name};
use crate::{OwnerWindow, SaveDialog};

/// COM for this thread, single-threaded as the file dialog requires and
/// without OLE 1 DDE, as Microsoft's file dialog samples start it.
struct Apartment(bool);

impl Apartment {
    fn enter() -> Result<Self, String> {
        // SAFETY: The reserved pointer is None; Drop balances a successful
        // call (S_OK or S_FALSE) on this thread.
        let result =
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        if result.is_ok() {
            Ok(Self(true))
        } else if result == RPC_E_CHANGED_MODE {
            // Another library chose the mode; COM is usable as it is.
            Ok(Self(false))
        } else {
            Err(format!("COM could not start ({:#010x})", result.0))
        }
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: Balances the successful CoInitializeEx above, on the
            // same thread, after every interface from it was released.
            unsafe { CoUninitialize() };
        }
    }
}

/// A NUL-terminated UTF-16 copy of `text`.
fn wide(text: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

/// Take a string the dialog allocated with CoTaskMemAlloc.
///
/// # Safety
/// `text` is null or a NUL-terminated UTF-16 string from CoTaskMemAlloc,
/// owned by the caller and not used again.
unsafe fn take(text: PWSTR) -> Option<OsString> {
    if text.is_null() {
        return None;
    }
    // SAFETY: The caller passes a NUL-terminated string.
    let value = OsString::from_wide(unsafe { text.as_wide() });
    // SAFETY: The caller owns the allocation, which is not used again.
    unsafe { CoTaskMemFree(Some(text.0 as *const std::ffi::c_void)) };
    Some(value)
}

/// The dialog's events: a change of type renames, and Save notes the name
/// as typed. The others keep the dialog's own behavior, including its
/// overwrite question.
#[implement(IFileDialogEvents)]
struct TypeFollower {
    extensions: Vec<String>,
    /// The one input's name, which keeps its suffix before a stream's.
    input: Option<String>,
    /// The type before the change, from 0.
    current: Cell<usize>,
    /// The name field's text when the user chose Save.
    typed: Rc<RefCell<Option<OsString>>>,
}

impl IFileDialogEvents_Impl for TypeFollower_Impl {
    /// Note the name as typed, before the dialog adds its default suffix
    /// to a suffix it does not know. Save always goes ahead.
    fn OnFileOk(&self, dialog: Ref<IFileDialog>) -> windows_api::core::Result<()> {
        if let Ok(dialog) = dialog.ok() {
            // SAFETY: The dialog calls this on its own thread while it shows.
            if let Ok(text) = unsafe { dialog.GetFileName() } {
                // SAFETY: GetFileName hands back a CoTaskMemAlloc string that
                // `take` owns from here on and frees.
                *self.typed.borrow_mut() = unsafe { take(text) };
            }
        }
        Ok(())
    }

    fn OnFolderChanging(
        &self,
        _: Ref<IFileDialog>,
        _: Ref<IShellItem>,
    ) -> windows_api::core::Result<()> {
        Ok(())
    }

    fn OnFolderChange(&self, _: Ref<IFileDialog>) -> windows_api::core::Result<()> {
        Ok(())
    }

    fn OnSelectionChange(&self, _: Ref<IFileDialog>) -> windows_api::core::Result<()> {
        Ok(())
    }

    fn OnShareViolation(
        &self,
        _: Ref<IFileDialog>,
        _: Ref<IShellItem>,
    ) -> windows_api::core::Result<FDE_SHAREVIOLATION_RESPONSE> {
        Err(E_NOTIMPL.into())
    }

    /// Give the name the chosen type's suffix and make that suffix the
    /// one the dialog adds to a name typed without one.
    fn OnTypeChange(&self, dialog: Ref<IFileDialog>) -> windows_api::core::Result<()> {
        let dialog = dialog.ok()?;
        // SAFETY: The dialog calls this on its own thread while it shows.
        let index = unsafe { dialog.GetFileTypeIndex() }?;
        let Some(chosen) = (index as usize)
            .checked_sub(1)
            .filter(|chosen| *chosen < self.extensions.len())
        else {
            return Ok(());
        };
        let previous = self.current.replace(chosen);
        let extensions: Vec<&str> = self.extensions.iter().map(String::as_str).collect();
        // SAFETY: GetFileName hands back a CoTaskMemAlloc string that this
        // function owns from here on.
        let typed = unsafe { take(dialog.GetFileName()?) }.unwrap_or_default();
        // A name that is not Unicode is left as typed.
        if let Some(typed) = typed.to_str() {
            let renamed =
                name_for_type(typed, &extensions, self.input.as_deref(), previous, chosen);
            if renamed != typed {
                let renamed = wide(&renamed);
                // SAFETY: The NUL-terminated buffer outlives the call; the
                // dialog copies it.
                unsafe { dialog.SetFileName(PCWSTR(renamed.as_ptr())) }?;
            }
        }
        let extension = wide(&self.extensions[chosen]);
        // SAFETY: As above.
        unsafe { dialog.SetDefaultExtension(PCWSTR(extension.as_ptr())) }
    }

    fn OnOverwrite(
        &self,
        _: Ref<IFileDialog>,
        _: Ref<IShellItem>,
    ) -> windows_api::core::Result<FDE_OVERWRITE_RESPONSE> {
        Err(E_NOTIMPL.into())
    }
}

pub(crate) fn save_file(
    owner: Option<OwnerWindow>,
    request: &SaveDialog<'_>,
) -> Result<Option<(PathBuf, usize)>, String> {
    let failed = |what: &str, error: windows_api::core::Error| {
        format!(
            "The Save dialog could not {what} ({:#010x})",
            error.code().0
        )
    };
    let _apartment = Apartment::enter()?;
    // SAFETY: FileSaveDialog is the in-process class of IFileSaveDialog,
    // created on this COM thread and released before the apartment ends.
    let dialog: IFileSaveDialog =
        unsafe { CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER) }
            .map_err(|error| failed("start", error))?;

    let names: Vec<Vec<u16>> = request.types.iter().map(|(name, _)| wide(name)).collect();
    let patterns: Vec<Vec<u16>> = request
        .types
        .iter()
        .map(|(_, extension)| wide(format!("*.{extension}")))
        .collect();
    let specs: Vec<COMDLG_FILTERSPEC> = names
        .iter()
        .zip(&patterns)
        .map(|(name, pattern)| COMDLG_FILTERSPEC {
            pszName: PCWSTR(name.as_ptr()),
            pszSpec: PCWSTR(pattern.as_ptr()),
        })
        .collect();
    let title = wide(request.title);
    let name = wide(request.name);
    let extension = wide(request.types[request.selected].1);
    let selected = u32::try_from(request.selected + 1)
        .map_err(|_| "The Save dialog has too many file types".to_owned())?;

    // SAFETY: Every pointer refers to a NUL-terminated buffer or the spec
    // array above, all alive until this function returns; the dialog copies
    // what it keeps. The calls run on the dialog's COM thread.
    unsafe {
        let options = dialog
            .GetOptions()
            .map_err(|error| failed("read its options", error))?;
        dialog
            .SetOptions(
                options
                    | FOS_OVERWRITEPROMPT
                    | FOS_FORCEFILESYSTEM
                    | FOS_PATHMUSTEXIST
                    | FOS_NOREADONLYRETURN,
            )
            .map_err(|error| failed("set its options", error))?;
        dialog
            .SetTitle(PCWSTR(title.as_ptr()))
            .map_err(|error| failed("set its title", error))?;
        dialog
            .SetFileTypes(&specs)
            .map_err(|error| failed("list the file types", error))?;
        dialog
            .SetFileTypeIndex(selected)
            .map_err(|error| failed("select the file type", error))?;
        dialog
            .SetDefaultExtension(PCWSTR(extension.as_ptr()))
            .map_err(|error| failed("set the default suffix", error))?;
        dialog
            .SetFileName(PCWSTR(name.as_ptr()))
            .map_err(|error| failed("suggest the name", error))?;
    }
    if let Some(directory) = request.directory {
        let directory = wide(directory);
        // SAFETY: The NUL-terminated path outlives the call, which hands
        // back an owned IShellItem on success.
        let folder: windows_api::core::Result<IShellItem> =
            unsafe { SHCreateItemFromParsingName(PCWSTR(directory.as_ptr()), None) };
        // A folder that has gone away leaves the dialog in its own choice.
        if let Ok(folder) = folder {
            // SAFETY: The item is alive for the call; the dialog keeps its
            // own reference.
            let _ = unsafe { dialog.SetFolder(&folder) };
        }
    }

    let typed = Rc::new(RefCell::new(None));
    let events: IFileDialogEvents = TypeFollower {
        extensions: request
            .types
            .iter()
            .map(|(_, extension)| (*extension).to_owned())
            .collect(),
        input: request.input.map(str::to_owned),
        current: Cell::new(request.selected),
        typed: Rc::clone(&typed),
    }
    .into();
    // SAFETY: The sink is alive until Unadvise below; the dialog holds its
    // own reference while advised.
    let cookie = unsafe { dialog.Advise(&events) }.ok();
    let owner = owner.map(|owner| HWND(owner as *mut std::ffi::c_void));
    // SAFETY: The owner is the app's own window or None. Show runs the
    // dialog's modal loop on this thread until the user answers.
    let shown = unsafe { dialog.Show(owner) };
    if let Some(cookie) = cookie {
        // SAFETY: The cookie is the one Advise returned for this dialog.
        let _ = unsafe { dialog.Unadvise(cookie) };
    }
    match shown {
        Ok(()) => {}
        Err(error) if error.code() == HRESULT::from_win32(ERROR_CANCELLED.0) => {
            return Ok(None);
        }
        Err(error) => return Err(failed("open", error)),
    }

    // SAFETY: Show succeeded, so the dialog has a type and a result item.
    // GetDisplayName hands back a CoTaskMemAlloc string that `take` frees
    // at once.
    let (index, path) = unsafe {
        let index = dialog
            .GetFileTypeIndex()
            .map_err(|error| failed("return the file type", error))?;
        let item = dialog
            .GetResult()
            .map_err(|error| failed("return the file", error))?;
        let path = item
            .GetDisplayName(SIGDN_FILESYSPATH)
            .map_err(|error| failed("name the file", error))?;
        (index, take(path))
    };
    let path = path.ok_or("The Save dialog returned no file path")?;
    let index = (index as usize)
        .checked_sub(1)
        .filter(|index| *index < request.types.len())
        .ok_or("The Save dialog returned an unknown file type")?;
    let mut path = PathBuf::from(path);
    // A suffix typed for another type is reported as typed, without the
    // suffix the dialog added to it; New Archive then switches to that type.
    let extensions: Vec<&str> = request
        .types
        .iter()
        .map(|(_, extension)| *extension)
        .collect();
    let typed = typed.borrow_mut().take();
    if let (Some(result), Some(typed)) = (
        path.file_name().and_then(|name| name.to_str()),
        typed.as_deref().and_then(|typed| typed.to_str()),
    ) && let Some(name) = typed_name(result, typed, &extensions, request.input, index)
    {
        path.set_file_name(name);
    }
    Ok(Some((path, index)))
}
