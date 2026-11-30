//! Win32 filesystem operations. This module has no UI dependencies.

use std::io;
use std::mem::{align_of, size_of};
use std::os::windows::io::{AsHandle, AsRawHandle};
use std::ptr;

use windows_sys::Wdk::Storage::FileSystem::{
    FILE_RENAME_INFORMATION, FileRenameInformation, NtSetInformationFile,
};
use windows_sys::Win32::Foundation::RtlNtStatusToDosError;
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_DISPOSITION_INFO, FILE_GENERIC_WRITE, FILE_READ_ATTRIBUTES, FILE_SHARE_READ,
    FileDispositionInfo, SetFileInformationByHandle,
};
use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;

/// Access for an exclusively created replacement. `DELETE` authorizes a
/// rename or discard through the file handle.
pub const REPLACEMENT_ACCESS: u32 = FILE_GENERIC_WRITE | FILE_READ_ATTRIBUTES | DELETE;

/// Keep other handles from writing or renaming the file during verification.
pub const REPLACEMENT_SHARING: u32 = FILE_SHARE_READ;

/// Rename a complete staged file over `name` in the opened directory.
/// Both handles remain borrowed while Windows performs the operation.
pub fn replace_open_file(
    file: &impl AsHandle,
    parent: &impl AsHandle,
    name: &str,
) -> io::Result<()> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidInput, "expected a single filename");
    if name.is_empty() || name.ends_with(['.', ' ']) || name.contains(['\0', '/', '\\', ':']) {
        return Err(invalid());
    }
    let mut wide: Vec<u16> = name.encode_utf16().take(256).collect();
    if wide.len() > 255 {
        return Err(invalid());
    }
    let name_bytes = (wide.len() * size_of::<u16>()) as u32;
    wide.push(0);
    let bytes = size_of::<FILE_RENAME_INFORMATION>() + wide.len() * size_of::<u16>();
    const { assert!(align_of::<usize>() >= align_of::<FILE_RENAME_INFORMATION>()) };
    let mut buffer = vec![0_usize; bytes.div_ceil(size_of::<usize>())];
    let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFORMATION>();
    let mut result = IO_STATUS_BLOCK::default();
    // SAFETY: The buffer has the structure's alignment and includes enough
    // initialized storage for its fields and the NUL-terminated filename.
    // The length describes UTF-16 bytes before the NUL. Both file handles
    // and the buffer remain valid for the synchronous API call.
    let status = unsafe {
        (*info).Anonymous.ReplaceIfExists = true;
        (*info).RootDirectory = parent.as_handle().as_raw_handle();
        (*info).FileNameLength = name_bytes;
        ptr::copy_nonoverlapping(
            wide.as_ptr(),
            ptr::addr_of_mut!((*info).FileName).cast(),
            wide.len(),
        );
        NtSetInformationFile(
            file.as_handle().as_raw_handle(),
            &mut result,
            info.cast(),
            bytes as u32,
            FileRenameInformation,
        )
    };
    if status < 0 {
        // SAFETY: This conversion accepts any returned NTSTATUS value.
        let error = unsafe { RtlNtStatusToDosError(status) };
        return Err(io::Error::from_raw_os_error(error as i32));
    }
    Ok(())
}

/// Mark this staged file for deletion when its handles close.
pub fn discard_open_file(file: &impl AsHandle) -> io::Result<()> {
    let info = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: `info` has the requested layout and remains live for the call.
    // The borrowed file handle remains valid until the operation returns.
    let ok = unsafe {
        SetFileInformationByHandle(
            file.as_handle().as_raw_handle(),
            FileDispositionInfo,
            ptr::from_ref(&info).cast(),
            size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
