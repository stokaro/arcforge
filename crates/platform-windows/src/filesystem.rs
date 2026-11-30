//! Win32 filesystem operations. This module has no UI dependencies.

use std::mem::{align_of, size_of};
use std::os::windows::io::{AsHandle, AsRawHandle, FromRawHandle};
use std::ptr;
use std::{fs, io};

use windows_sys::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows_sys::Wdk::Storage::FileSystem::{
    FILE_CREATE, FILE_DIRECTORY_FILE, FILE_RENAME_INFORMATION, FILE_SYNCHRONOUS_IO_NONALERT,
    FileRenameInformation, NtCreateFile, NtSetInformationFile,
};
use windows_sys::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, INVALID_HANDLE_VALUE, NTSTATUS, OBJ_CASE_INSENSITIVE, OBJ_DONT_REPARSE,
    RtlNtStatusToDosError, STATUS_REPARSE_POINT_ENCOUNTERED, UNICODE_STRING,
};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_ATTRIBUTE_NORMAL, FILE_DISPOSITION_INFO, FILE_GENERIC_WRITE, FILE_LIST_DIRECTORY,
    FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TRAVERSE, FILE_WRITE_ATTRIBUTES,
    FileDispositionInfo, SYNCHRONIZE, SetFileInformationByHandle,
};
use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;

/// Access for an exclusively created replacement. `DELETE` authorizes a
/// rename or discard through the file handle.
pub const REPLACEMENT_ACCESS: u32 = FILE_GENERIC_WRITE | FILE_READ_ATTRIBUTES | DELETE;

/// Keep other handles from writing or renaming the file during verification.
pub const REPLACEMENT_SHARING: u32 = FILE_SHARE_READ;

fn filename_utf16(name: &str) -> io::Result<Vec<u16>> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidInput, "expected a single filename");
    if name.is_empty() || name.ends_with(['.', ' ']) || name.contains(['\0', '/', '\\', ':']) {
        return Err(invalid());
    }
    let wide: Vec<u16> = name.encode_utf16().take(256).collect();
    if wide.len() > 255 {
        return Err(invalid());
    }
    Ok(wide)
}

fn nt_status(status: NTSTATUS) -> io::Result<()> {
    if status < 0 {
        // SAFETY: This conversion accepts any returned NTSTATUS value.
        let error = unsafe { RtlNtStatusToDosError(status) };
        return Err(io::Error::from_raw_os_error(error as i32));
    }
    Ok(())
}

/// Create a directory exclusively and return its handle with attribute access.
/// The directory inherits its access control from the opened parent.
pub fn create_metadata_directory(parent: &impl AsHandle, name: &str) -> io::Result<fs::File> {
    let mut wide = filename_utf16(name)?;
    let bytes = (wide.len() * size_of::<u16>()) as u16;
    let name = UNICODE_STRING {
        Length: bytes,
        MaximumLength: bytes,
        Buffer: wide.as_mut_ptr(),
    };
    let attributes = OBJECT_ATTRIBUTES {
        Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: parent.as_handle().as_raw_handle(),
        ObjectName: &name,
        Attributes: OBJ_CASE_INSENSITIVE | OBJ_DONT_REPARSE,
        SecurityDescriptor: ptr::null(),
        SecurityQualityOfService: ptr::null(),
    };
    let mut handle = ptr::null_mut();
    let mut result = IO_STATUS_BLOCK::default();
    // SAFETY: The borrowed parent, counted UTF-16 name, object attributes
    // and writable output slots stay live throughout the synchronous call.
    // FILE_CREATE refuses an existing leaf. The single component is never
    // resolved through a reparse point.
    // Match cap-std's directory sharing so operations that use the held
    // directory's path cannot race with a rename or deletion of that directory.
    let status = unsafe {
        NtCreateFile(
            &mut handle,
            FILE_LIST_DIRECTORY
                | FILE_TRAVERSE
                | FILE_READ_ATTRIBUTES
                | FILE_WRITE_ATTRIBUTES
                | SYNCHRONIZE,
            &attributes,
            &mut result,
            ptr::null(),
            FILE_ATTRIBUTE_NORMAL,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            FILE_CREATE,
            FILE_DIRECTORY_FILE | FILE_SYNCHRONOUS_IO_NONALERT,
            ptr::null(),
            0,
        )
    };
    if status == STATUS_REPARSE_POINT_ENCOUNTERED {
        return Err(io::Error::from_raw_os_error(ERROR_ALREADY_EXISTS as i32));
    }
    nt_status(status)?;
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::other(
            "Windows returned no handle for the created directory",
        ));
    }
    // SAFETY: A successful NtCreateFile returned an owned directory handle.
    Ok(unsafe { fs::File::from_raw_handle(handle) })
}

/// Rename a complete staged file over `name` in the opened directory.
/// Both handles remain borrowed while Windows performs the operation.
pub fn replace_open_file(
    file: &impl AsHandle,
    parent: &impl AsHandle,
    name: &str,
) -> io::Result<()> {
    let mut wide = filename_utf16(name)?;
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
    nt_status(status)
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
