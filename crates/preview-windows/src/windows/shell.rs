//! The user's locale and the Shell: numbers, sizes, dates and name order as
//! Explorer shows them, and system icons and type names looked up by
//! extension alone. `SHGFI_USEFILEATTRIBUTES` keeps the Shell from opening
//! any file: an archive member is never on disk.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{OsString, c_void};
use std::os::windows::ffi::OsStringExt as _;
use std::path::PathBuf;

use arcforge_core::archive::{ModifiedTime, PreviewNode};
use windows_api::Win32::Foundation::{FILETIME, LPARAM, SYSTEMTIME};
use windows_api::Win32::Globalization::{
    DATE_SHORTDATE, GetDateFormatEx, GetLocaleInfoEx, GetNumberFormatEx, GetTimeFormatEx,
    LCMAP_SORTKEY, LCMapStringEx, LOCALE_SDECIMAL, NORM_IGNORECASE, SORT_DIGITSASNUMBERS,
    TIME_NOSECONDS,
};
use windows_api::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, FILE_FLAGS_AND_ATTRIBUTES,
};
use windows_api::Win32::System::Com::CoTaskMemFree;
use windows_api::Win32::System::Time::{
    FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
};
use windows_api::Win32::UI::Controls::HIMAGELIST;
use windows_api::Win32::UI::Shell::{
    KF_FLAG_DEFAULT, SFBS_FLAGS_ROUND_TO_NEAREST_DISPLAYED_DIGIT, SHFILEINFOW, SHGFI_SMALLICON,
    SHGFI_SYSICONINDEX, SHGFI_TYPENAME, SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW,
    SHGetKnownFolderPath, StrFormatByteSizeEx, StrFormatKBSizeW,
};
use windows_api::core::{GUID, PCWSTR};

use crate::outline::is_folder;
use crate::text::Formats;

/// A NUL-terminated UTF-16 copy of `text`.
pub(super) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// A known folder in the current user's profile.
pub(super) fn known_folder_path(folder: &GUID) -> Option<PathBuf> {
    // SAFETY: A known folder ID and no token. The Shell allocates the result.
    let path = unsafe { SHGetKnownFolderPath(folder, KF_FLAG_DEFAULT, None) }.ok()?;
    if path.is_null() {
        return None;
    }
    // SAFETY: A NUL-terminated path the Shell returned.
    let folder = OsString::from_wide(unsafe { path.as_wide() });
    // SAFETY: The string came from CoTaskMemAlloc and is not used again.
    unsafe { CoTaskMemFree(Some(path.0 as *const c_void)) };
    (!folder.is_empty()).then(|| PathBuf::from(folder))
}

/// The user locale's sort key for `name`, as Explorer orders names:
/// ignoring case and reading digits as numbers ("File 2" before
/// "File 10"), the rule `StrCmpLogicalW` follows. Names the locale ranks
/// equal are then ordered by their UTF-16 code units, so distinct names
/// never tie.
pub(super) fn name_key(name: &str) -> Vec<u8> {
    let source: Vec<u16> = name.encode_utf16().collect();
    let mut key = Vec::new();
    if !source.is_empty() {
        let flags = LCMAP_SORTKEY | NORM_IGNORECASE.0;
        // Digits as numbers first; a system that refuses the flag still
        // sorts by the locale.
        for flags in [flags | SORT_DIGITSASNUMBERS.0, flags] {
            if let Some(sort_key) = sort_key(&source, flags) {
                key = sort_key;
                break;
            }
        }
    }
    if key.is_empty() {
        key = name.to_lowercase().into_bytes();
        key.push(0);
    }
    // A sort key ends with its only zero byte, so what follows only breaks
    // ties between names whose keys are equal.
    key.extend(source.iter().flat_map(|unit| unit.to_be_bytes()));
    key
}

/// LCMapStringEx's sort key for `source` with `flags`.
fn sort_key(source: &[u16], flags: u32) -> Option<Vec<u8>> {
    // SAFETY: Asks for the size: a readable source and no destination.
    let size = unsafe { LCMapStringEx(PCWSTR::null(), flags, source, None, None, None, LPARAM(0)) };
    let size = usize::try_from(size).ok().filter(|size| *size > 0)?;
    // With LCMAP_SORTKEY the destination is bytes, and the binding passes
    // the slice's length in u16 units as its size: a buffer of `size`
    // units declares `size` bytes and holds twice that.
    let mut buffer = vec![0_u16; size];
    // SAFETY: The destination holds at least the bytes it declares.
    let written = unsafe {
        LCMapStringEx(
            PCWSTR::null(),
            flags,
            source,
            Some(&mut buffer),
            None,
            None,
            LPARAM(0),
        )
    };
    let written = usize::try_from(written)
        .ok()
        .filter(|written| *written > 0)?;
    let bytes: Vec<u8> = buffer.iter().flat_map(|unit| unit.to_ne_bytes()).collect();
    Some(bytes[..written.min(size)].to_vec())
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

/// 1970-01-01 00:00 in seconds since 1601-01-01, where a FILETIME starts.
const UNIX_TO_FILETIME_SECONDS: i64 = 11_644_473_600;

/// The local wall-clock time of `time`. A UTC time is converted with the
/// user's time zone; an MS-DOS time already is local to whoever wrote it
/// and is shown as recorded, as Explorer shows it.
fn local_time(time: ModifiedTime) -> Option<SYSTEMTIME> {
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

/// `local` in the user's short date format, as Explorer's Date modified
/// column shows it.
fn format_date(local: &SYSTEMTIME) -> Option<String> {
    let mut buffer = [0_u16; 80];
    // SAFETY: `local` is a valid SYSTEMTIME and the buffer is writable for
    // its length; null names use the user's locale.
    let length = unsafe {
        GetDateFormatEx(
            PCWSTR::null(),
            DATE_SHORTDATE,
            Some(local),
            PCWSTR::null(),
            Some(&mut buffer),
            PCWSTR::null(),
        )
    };
    (length > 0).then(|| until_nul(&buffer))
}

/// `local` in the user's short time format, without seconds.
fn format_time(local: &SYSTEMTIME) -> Option<String> {
    let mut buffer = [0_u16; 80];
    // SAFETY: As in `format_date`.
    let length = unsafe {
        GetTimeFormatEx(
            PCWSTR::null(),
            TIME_NOSECONDS,
            Some(local),
            PCWSTR::null(),
            Some(&mut buffer),
        )
    };
    (length > 0).then(|| until_nul(&buffer))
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
        Some(format!("{} {}", format_date(&local)?, format_time(&local)?))
    }

    fn clock_seconds(&self, time: ModifiedTime) -> Option<i64> {
        let local = local_time(time)?;
        let mut filetime = FILETIME::default();
        // SAFETY: Both structures are valid for the call.
        unsafe { SystemTimeToFileTime(&local, &mut filetime) }.ok()?;
        let ticks = u64::from(filetime.dwHighDateTime) << 32 | u64::from(filetime.dwLowDateTime);
        Some(i64::try_from(ticks / 10_000_000).ok()? - UNIX_TO_FILETIME_SECONDS)
    }

    fn short_date(&self, time: ModifiedTime) -> Option<String> {
        format_date(&local_time(time)?)
    }

    fn name_key(&self, name: &str) -> Vec<u8> {
        name_key(name)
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

#[cfg(test)]
mod tests {
    use super::name_key;

    #[test]
    fn name_keys_sort_as_explorer_does() {
        let mut names = vec![
            "file 10.txt",
            "File 2.txt",
            "file 1.txt",
            "Beach",
            "beach",
            "café.txt",
            "cafe.txt",
            "Zebra",
            "apple",
        ];
        names.sort_by_key(|name| name_key(name));
        let position = |name| names.iter().position(|item| *item == name).unwrap();
        assert!(position("apple") < position("Beach"), "{names:?}");
        assert!(position("file 1.txt") < position("File 2.txt"), "{names:?}");
        assert!(
            position("File 2.txt") < position("file 10.txt"),
            "{names:?}"
        );
        assert!(position("file 10.txt") < position("Zebra"), "{names:?}");
        // Names the locale ranks equal still get distinct keys.
        assert_ne!(name_key("Beach"), name_key("beach"));
        assert_ne!(name_key("café.txt"), name_key("cafe.txt"));
    }
}
