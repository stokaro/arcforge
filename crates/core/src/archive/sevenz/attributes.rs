//! The attributes of a 7z entry: those of Windows, and above them the mode of
//! Unix, as 7-Zip and bsdtar write them.
//!
//! An entry without attributes has no permissions for other programs. bsdtar,
//! the `tar` of macOS and Windows, makes its folders without the right to
//! enter them (#1149).

use sevenz_rust2::ArchiveEntry as SevenZipEntry;

const READ_ONLY: u32 = 0x1;
const DIRECTORY: u32 = 0x10;
const ARCHIVE: u32 = 0x20;
/// The upper half is a mode of Unix.
const UNIX_EXTENSION: u32 = 0x8000;
/// The permissions of a read-only file of Windows, which ArcForge gives it in
/// the formats that hold a mode.
const READ_ONLY_FILE: u32 = 0o444;

/// The attributes of a file or a folder with the permissions `mode`.
pub(super) fn of(directory: bool, mode: u32) -> u32 {
    let mode = mode & 0o777;
    let read_only = if mode & 0o222 == 0 { READ_ONLY } else { 0 };
    let (kind, file_type) = if directory {
        (DIRECTORY, 0o040_000)
    } else {
        (ARCHIVE, 0o100_000)
    };
    (file_type | mode) << 16 | UNIX_EXTENSION | kind | read_only
}

/// Give a new `record` its attributes.
pub(super) fn set(record: &mut SevenZipEntry, mode: u32) {
    record.has_windows_attributes = true;
    record.windows_attributes = of(record.is_directory, mode);
}

/// The Unix mode that p7zip, 7-Zip and bsdtar keep above the attributes of
/// Windows, with the bit that says so.
pub(super) fn unix_mode(record: &SevenZipEntry) -> Option<u32> {
    let attributes = record.windows_attributes;
    (record.has_windows_attributes && attributes & UNIX_EXTENSION != 0).then_some(attributes >> 16)
}

/// The permissions of a file or a folder. An archive that Windows made has no
/// mode: a read-only file gets the one that ArcForge stores for it on
/// Windows, and what the others may do is not known.
pub(super) fn permissions(record: &SevenZipEntry) -> Option<u32> {
    match unix_mode(record) {
        Some(mode) => (mode != 0).then_some(mode & 0o7777),
        None => (record.has_windows_attributes
            && !record.is_directory
            && record.windows_attributes & READ_ONLY != 0)
            .then_some(READ_ONLY_FILE),
    }
}
