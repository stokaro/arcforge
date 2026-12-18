//! The part of the WCX packer plugin interface that the worker calls.
//!
//! Written for this project from the facts in the published reference,
//! "Plugin Interface version 2.21 second edition" (`wcx_ref2.21se_chm.zip`
//! from ghisler.com); `docs/research/plugins.md` names the sources and their
//! digests. The header itself has no license and is not copied here. The
//! sizes and offsets below were computed from it with clang for the three
//! MSVC targets.

use std::ffi::c_void;
use std::mem::{offset_of, size_of};

pub const OPEN_LIST: i32 = 0;
pub const OPEN_EXTRACT: i32 = 1;

pub const SKIP: i32 = 0;
pub const EXTRACT: i32 = 2;

pub const END_ARCHIVE: i32 = 10;
pub const NO_MEMORY: i32 = 11;
pub const BAD_DATA: i32 = 12;
pub const BAD_ARCHIVE: i32 = 13;
pub const UNKNOWN_FORMAT: i32 = 14;
pub const OPEN_ERROR: i32 = 15;
pub const CREATE_ERROR: i32 = 16;
pub const CLOSE_ERROR: i32 = 17;
pub const READ_ERROR: i32 = 18;
pub const WRITE_ERROR: i32 = 19;
pub const ABORTED: i32 = 21;
pub const NOT_SUPPORTED: i32 = 24;

pub const ATTRIBUTE_DIRECTORY: i32 = 0x10;
pub const CAPS_MULTIPLE: i32 = 4;
pub const BACKGROUND_UNPACK: i32 = 1;

/// The name fields' size in UTF-16 units, the NUL included.
pub const NAME_UNITS: usize = 1024;

#[repr(C)]
pub struct OpenArchiveDataW {
    pub archive_name: *const u16,
    pub open_mode: i32,
    pub open_result: i32,
    pub comment: *mut u16,
    pub comment_capacity: i32,
    pub comment_size: i32,
    pub comment_state: i32,
}

/// The reference's C header pads before `comment` on 64-bit systems; its
/// Pascal unit says `packed` and does not. Only `comment` and what follows
/// it move, so the worker reads nothing from there.
#[repr(C)]
pub struct HeaderDataExW {
    pub archive_name: [u16; NAME_UNITS],
    pub file_name: [u16; NAME_UNITS],
    pub flags: i32,
    pub packed_size: u32,
    pub packed_size_high: u32,
    pub size: u32,
    pub size_high: u32,
    pub host_system: i32,
    pub crc32: i32,
    pub time: i32,
    pub unpack_version: i32,
    pub method: i32,
    pub attributes: i32,
    pub comment: *mut u8,
    pub comment_capacity: i32,
    pub comment_size: i32,
    pub comment_state: i32,
    pub reserved: [u8; 1024],
}

#[repr(C)]
pub struct DefaultParams {
    pub size: i32,
    pub version_low: u32,
    pub version_high: u32,
    pub settings_file: [u8; 260],
}

const WIDE: bool = cfg!(target_pointer_width = "64");
const _: () = {
    assert!(size_of::<OpenArchiveDataW>() == if WIDE { 40 } else { 28 });
    assert!(offset_of!(OpenArchiveDataW, open_result) == if WIDE { 12 } else { 8 });
    assert!(size_of::<HeaderDataExW>() == if WIDE { 5192 } else { 5180 });
    assert!(offset_of!(HeaderDataExW, packed_size) == 4100);
    assert!(offset_of!(HeaderDataExW, size_high) == 4112);
    assert!(offset_of!(HeaderDataExW, crc32) == 4120);
    assert!(offset_of!(HeaderDataExW, attributes) == 4136);
    assert!(offset_of!(HeaderDataExW, comment) == if WIDE { 4144 } else { 4140 });
    assert!(size_of::<DefaultParams>() == 272);
};

pub type Handle = *mut c_void;
/// Told the name (or null) and the bytes since the last call, or a negative
/// percentage. Zero asks the module to stop.
pub type ProcessDataW = unsafe extern "system" fn(*const u16, i32) -> i32;
/// Asked for the next volume. Zero means that there is none.
pub type ChangeVolumeW = unsafe extern "system" fn(*mut u16, i32) -> i32;

pub type OpenArchiveW = unsafe extern "system" fn(*mut OpenArchiveDataW) -> Handle;
pub type ReadHeaderExW = unsafe extern "system" fn(Handle, *mut HeaderDataExW) -> i32;
pub type ProcessFileW = unsafe extern "system" fn(Handle, i32, *const u16, *const u16) -> i32;
pub type CloseArchive = unsafe extern "system" fn(Handle) -> i32;
pub type SetProcessDataProcW = unsafe extern "system" fn(Handle, Option<ProcessDataW>);
pub type SetChangeVolProcW = unsafe extern "system" fn(Handle, Option<ChangeVolumeW>);
pub type GetPackerCaps = unsafe extern "system" fn() -> i32;
pub type PackSetDefaultParams = unsafe extern "system" fn(*mut DefaultParams);
