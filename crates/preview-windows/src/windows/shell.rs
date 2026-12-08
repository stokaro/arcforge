//! The user's locale and the Shell: numbers, sizes, dates and name order as
//! Explorer shows them, and system icons and type names looked up by
//! extension alone. `SHGFI_USEFILEATTRIBUTES` keeps the Shell from opening
//! any file: an archive member is never on disk.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::HashMap;

use arcforge_core::archive::{ModifiedTime, PreviewNode};
use windows_api::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows_api::Win32::Globalization::{
    DATE_SHORTDATE, GetDateFormatEx, GetLocaleInfoEx, GetNumberFormatEx, GetTimeFormatEx,
    LOCALE_SDECIMAL, TIME_NOSECONDS,
};
use windows_api::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, FILE_FLAGS_AND_ATTRIBUTES,
};
use windows_api::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows_api::Win32::UI::Controls::HIMAGELIST;
use windows_api::Win32::UI::Shell::{
    SFBS_FLAGS_ROUND_TO_NEAREST_DISPLAYED_DIGIT, SHFILEINFOW, SHGFI_SMALLICON, SHGFI_SYSICONINDEX,
    SHGFI_TYPENAME, SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW, StrCmpLogicalW, StrFormatByteSizeEx,
    StrFormatKBSizeW,
};
use windows_api::core::PCWSTR;

use crate::outline::is_folder;
use crate::text::Formats;

/// A NUL-terminated UTF-16 copy of `text`.
pub(super) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn until_nul(buffer: &[u16]) -> String {
    let end = buffer
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

/// What an icon or type name is looked up by: the lowercase extension of a
/// file, or a folder.
fn lookup_key(node: &PreviewNode) -> String {
    if is_folder(node) {
        return "/".to_owned();
    }
    match node.label.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() && !extension.is_empty() => {
            format!(".{}", extension.to_lowercase())
        }
        _ => String::new(),
    }
}

/// The Shell's answer for a key, without touching the disk.
fn file_info(key: &str, flags: windows_api::Win32::UI::Shell::SHGFI_FLAGS) -> Option<SHFILEINFOW> {
    let (path, attributes): (Vec<u16>, FILE_FLAGS_AND_ATTRIBUTES) = if key == "/" {
        (wide("folder"), FILE_ATTRIBUTE_DIRECTORY)
    } else {
        (wide(&format!("file{key}")), FILE_ATTRIBUTE_NORMAL)
    };
    let mut info = SHFILEINFOW::default();
    // SAFETY: `path` is NUL-terminated and alive for the call; `info` is
    // writable and its size is passed. USEFILEATTRIBUTES makes the Shell
    // use the name and attributes alone.
    let result = unsafe {
        SHGetFileInfoW(
            PCWSTR(path.as_ptr()),
            attributes,
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            flags | SHGFI_USEFILEATTRIBUTES,
        )
    };
    (result != 0).then_some(info)
}

/// The system image list of small icons, which the list shares and never
/// destroys.
pub(super) fn system_small_icons() -> Option<HIMAGELIST> {
    let path = wide("folder");
    let mut info = SHFILEINFOW::default();
    // SAFETY: As in `file_info`; with SYSICONINDEX the result is the
    // system image list's handle, owned by the Shell.
    let list = unsafe {
        SHGetFileInfoW(
            PCWSTR(path.as_ptr()),
            FILE_ATTRIBUTE_DIRECTORY,
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX | SHGFI_SMALLICON | SHGFI_USEFILEATTRIBUTES,
        )
    };
    (list != 0).then_some(HIMAGELIST(list as isize))
}

/// Locale formats and cached Shell lookups for one view.
#[derive(Default)]
pub(super) struct Shell {
    icons: RefCell<HashMap<String, i32>>,
    types: RefCell<HashMap<String, String>>,
    decimal: RefCell<Option<String>>,
}

impl Shell {
    /// The node's index in the system image list.
    pub(super) fn icon(&self, node: &PreviewNode) -> i32 {
        let key = lookup_key(node);
        if let Some(index) = self.icons.borrow().get(&key) {
            return *index;
        }
        let index =
            file_info(&key, SHGFI_SYSICONINDEX | SHGFI_SMALLICON).map_or(0, |info| info.iIcon);
        self.icons.borrow_mut().insert(key, index);
        index
    }

    fn decimal(&self) -> String {
        if let Some(decimal) = self.decimal.borrow().as_ref() {
            return decimal.clone();
        }
        let mut buffer = [0_u16; 8];
        // SAFETY: The buffer is writable for its length.
        let length = unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_SDECIMAL, Some(&mut buffer)) };
        let decimal = if length > 0 {
            until_nul(&buffer)
        } else {
            ".".to_owned()
        };
        *self.decimal.borrow_mut() = Some(decimal.clone());
        decimal
    }
}

/// The local wall-clock time of `time`. A UTC time is converted with the
/// user's time zone; an MS-DOS time already is local to whoever wrote it
/// and is shown as recorded, as Explorer shows it.
fn local_time(time: ModifiedTime) -> Option<SYSTEMTIME> {
    const UNIX_TO_FILETIME_SECONDS: i64 = 11_644_473_600;
    if let Some(seconds) = time.utc_seconds {
        let ticks = seconds
            .checked_add(UNIX_TO_FILETIME_SECONDS)?
            .checked_mul(10_000_000)?;
        let ticks = u64::try_from(ticks).ok()?;
        let filetime = FILETIME {
            dwLowDateTime: ticks as u32,
            dwHighDateTime: (ticks >> 32) as u32,
        };
        let mut utc = SYSTEMTIME::default();
        let mut local = SYSTEMTIME::default();
        // SAFETY: Both structures are valid for the calls; None selects the
        // current time zone.
        unsafe {
            FileTimeToSystemTime(&filetime, &mut utc).ok()?;
            SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).ok()?;
        }
        return Some(local);
    }
    let (year, month, day, hour, minute, second) = crate::text::civil(time.dos_seconds?)?;
    Some(SYSTEMTIME {
        wYear: u16::try_from(year).ok()?,
        wMonth: month as u16,
        wDay: day as u16,
        wHour: hour as u16,
        wMinute: minute as u16,
        wSecond: second as u16,
        ..SYSTEMTIME::default()
    })
}

impl Formats for Shell {
    fn count(&self, value: u64) -> String {
        let digits = wide(&value.to_string());
        let mut buffer = [0_u16; 64];
        // SAFETY: `digits` is a NUL-terminated number and the buffer is
        // writable for its length. A null format uses the user's locale.
        let length = unsafe {
            GetNumberFormatEx(
                PCWSTR::null(),
                0,
                PCWSTR(digits.as_ptr()),
                None,
                Some(&mut buffer),
            )
        };
        if length <= 0 {
            return value.to_string();
        }
        let formatted = until_nul(&buffer);
        // The locale's format adds decimals to an integer; drop them.
        match formatted.rfind(&self.decimal()) {
            Some(end) => formatted[..end].to_owned(),
            None => formatted,
        }
    }

    fn size(&self, bytes: u64) -> String {
        let mut buffer = [0_u16; 64];
        // SAFETY: The buffer is writable for its length.
        match unsafe {
            StrFormatByteSizeEx(
                bytes,
                SFBS_FLAGS_ROUND_TO_NEAREST_DISPLAYED_DIGIT,
                &mut buffer,
            )
        } {
            Ok(()) => until_nul(&buffer),
            Err(_) => format!("{} bytes", self.count(bytes)),
        }
    }

    fn size_column(&self, bytes: u64) -> String {
        let mut buffer = [0_u16; 64];
        let Ok(value) = i64::try_from(bytes) else {
            return self.size(bytes);
        };
        // SAFETY: The buffer is writable for its length.
        let result = unsafe { StrFormatKBSizeW(value, &mut buffer) };
        if result.is_null() {
            self.size(bytes)
        } else {
            until_nul(&buffer)
        }
    }

    fn date(&self, time: ModifiedTime) -> Option<String> {
        let local = local_time(time)?;
        let mut date = [0_u16; 80];
        let mut clock = [0_u16; 80];
        // SAFETY: `local` is a valid SYSTEMTIME and both buffers are
        // writable for their length; null names use the user's locale.
        let (date_length, clock_length) = unsafe {
            (
                GetDateFormatEx(
                    PCWSTR::null(),
                    DATE_SHORTDATE,
                    Some(&local),
                    PCWSTR::null(),
                    Some(&mut date),
                    PCWSTR::null(),
                ),
                GetTimeFormatEx(
                    PCWSTR::null(),
                    TIME_NOSECONDS,
                    Some(&local),
                    PCWSTR::null(),
                    Some(&mut clock),
                ),
            )
        };
        (date_length > 0 && clock_length > 0)
            .then(|| format!("{} {}", until_nul(&date), until_nul(&clock)))
    }

    fn compare_names(&self, a: &str, b: &str) -> Ordering {
        let (a, b) = (wide(a), wide(b));
        // SAFETY: Both strings are NUL-terminated and alive for the call.
        // StrCmpLogicalW is the order Explorer uses for names.
        let order = unsafe { StrCmpLogicalW(PCWSTR(a.as_ptr()), PCWSTR(b.as_ptr())) };
        order.cmp(&0)
    }

    fn type_name(&self, node: &PreviewNode) -> String {
        let key = lookup_key(node);
        if let Some(name) = self.types.borrow().get(&key) {
            return name.clone();
        }
        let name = file_info(&key, SHGFI_TYPENAME)
            .map(|info| until_nul(&info.szTypeName))
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "File".to_owned());
        self.types.borrow_mut().insert(key, name.clone());
        name
    }
}
