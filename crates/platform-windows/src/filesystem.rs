//! Win32 filesystem operations. This module has no UI dependencies.

use std::ffi::OsStr;
use std::mem::{align_of, size_of};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::{AsHandle, AsRawHandle, FromRawHandle};
use std::path::Path;
use std::ptr;
use std::{fs, io};

use windows_sys::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows_sys::Wdk::Storage::FileSystem::{
    FILE_CREATE, FILE_DIRECTORY_FILE, FILE_RENAME_INFORMATION, FILE_SYNCHRONOUS_IO_NONALERT,
    FileFsDeviceInformation, FileFsFullSizeInformation, FileRenameInformation, NtCreateFile,
    NtQueryVolumeInformationFile, NtSetInformationFile,
};
use windows_sys::Wdk::System::SystemServices::{
    FILE_FS_DEVICE_INFORMATION, FILE_FS_FULL_SIZE_INFORMATION, FILE_REMOTE_DEVICE,
    FILE_REMOTE_DEVICE_VSMB,
};
use windows_sys::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED,
    INVALID_HANDLE_VALUE, NTSTATUS, OBJ_CASE_INSENSITIVE, OBJ_DONT_REPARSE, RtlNtStatusToDosError,
    STATUS_REPARSE_POINT_ENCOUNTERED, UNICODE_STRING,
};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_REPARSE_POINT, FILE_BASIC_INFO,
    FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_GENERIC_WRITE, FILE_ID_INFO, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TRAVERSE, FILE_WRITE_ATTRIBUTES, FileBasicInfo,
    FileDispositionInfo, FileIdInfo, GetFileInformationByHandleEx, SYNCHRONIZE,
    SetFileInformationByHandle,
};
use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;

/// Access for an exclusively created replacement. `DELETE` authorizes a
/// rename or discard through the file handle.
pub const REPLACEMENT_ACCESS: u32 = FILE_GENERIC_WRITE | FILE_READ_ATTRIBUTES | DELETE;

/// Keep other handles from writing or renaming the file during verification.
pub const REPLACEMENT_SHARING: u32 = FILE_SHARE_READ;

/// Exclude concurrent writes while allowing readers and rename.
pub const READ_WITHOUT_WRITE_SHARING: u32 = FILE_SHARE_READ | FILE_SHARE_DELETE;

/// Identity of a live filesystem object, including the full ID on ReFS.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FileIdentity {
    volume: u64,
    file: [u8; 16],
}

impl FileIdentity {
    pub fn parts(self) -> (u64, [u8; 16]) {
        (self.volume, self.file)
    }
}

/// Access required to inspect an existing input without reading its contents.
pub const INPUT_METADATA_ACCESS: u32 = FILE_READ_ATTRIBUTES;

/// Observe the filesystem change time in addition to the read-sharing guard.
pub fn file_change_time(file: &fs::File) -> io::Result<i64> {
    let mut info = FILE_BASIC_INFO::default();
    // SAFETY: The open handle is borrowed and the buffer has exactly the
    // size and alignment required for FileBasicInfo.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileBasicInfo,
            (&raw mut info).cast(),
            size_of::<FILE_BASIC_INFO>() as u32,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(info.ChangeTime)
}

/// Open a disk input for attributes only, without following a final reparse
/// point. The caller can use the same API for a file or a directory.
pub fn open_input_metadata(path: &Path) -> io::Result<fs::File> {
    fs::File::options()
        .access_mode(INPUT_METADATA_ACCESS)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

/// Query the identity on the handle that supplies the reviewed metadata or
/// payload. Every kind of reparse point is refused.
pub fn input_file_identity(file: &fs::File) -> io::Result<FileIdentity> {
    if file.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "reparse points cannot be ZIP inputs",
        ));
    }
    let unsupported = || {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "the filesystem does not provide a stable file identifier for this input",
        )
    };
    let mut info = FILE_ID_INFO::default();
    // SAFETY: The handle is borrowed for the call. The writable, aligned
    // buffer matches the size and layout requested by FileIdInfo.
    let success = unsafe {
        GetFileInformationByHandleEx(
            file.as_handle().as_raw_handle(),
            FileIdInfo,
            (&raw mut info).cast(),
            size_of::<FILE_ID_INFO>() as u32,
        )
    };
    if success == 0 {
        let error = io::Error::last_os_error();
        return Err(match error.raw_os_error().map(|code| code as u32) {
            Some(ERROR_INVALID_FUNCTION | ERROR_INVALID_PARAMETER | ERROR_NOT_SUPPORTED) => {
                unsupported()
            }
            _ => error,
        });
    }
    if info.FileId.Identifier == [0; 16] {
        return Err(unsupported());
    }
    Ok(FileIdentity {
        volume: info.VolumeSerialNumber,
        file: info.FileId.Identifier,
    })
}

fn filename_utf16(name: &OsStr) -> io::Result<Vec<u16>> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidInput, "expected a single filename");
    let wide: Vec<u16> = name.encode_wide().take(256).collect();
    let invalid_characters = b"/\\:<>\"|?*".map(u16::from);
    if wide.is_empty()
        || wide.len() > 255
        || wide.ends_with(&[u16::from(b'.')])
        || wide.ends_with(&[u16::from(b' ')])
        || wide
            .iter()
            .any(|unit| *unit < 32 || invalid_characters.contains(unit))
    {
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
    let mut wide = filename_utf16(OsStr::new(name))?;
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
    rename_open_file(file, parent, OsStr::new(name), true)
}

/// Publish a complete staged file in the opened directory with no replacement.
pub fn publish_open_file(
    file: &impl AsHandle,
    parent: &impl AsHandle,
    name: &OsStr,
) -> io::Result<()> {
    rename_open_file(file, parent, name, false)
}

fn rename_open_file(
    file: &impl AsHandle,
    parent: &impl AsHandle,
    name: &OsStr,
    replace: bool,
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
        (*info).Anonymous.ReplaceIfExists = replace;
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

/// Space on one volume, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VolumeSpace {
    /// What this user can still write, after disk quotas.
    pub available: u64,
    /// The size of the volume.
    pub total: u64,
}

/// Space on the volume that holds `file`, or `None` when the volume reports
/// no size and so says nothing about its free space.
pub fn volume_space(file: &impl AsHandle) -> io::Result<Option<VolumeSpace>> {
    let mut info = FILE_FS_FULL_SIZE_INFORMATION::default();
    let mut result = IO_STATUS_BLOCK::default();
    // SAFETY: The handle is borrowed for the synchronous call, and `info` is
    // a writable structure of the length passed. The query needs no access
    // right on the handle.
    let status = unsafe {
        NtQueryVolumeInformationFile(
            file.as_handle().as_raw_handle(),
            &mut result,
            ptr::addr_of_mut!(info).cast(),
            size_of::<FILE_FS_FULL_SIZE_INFORMATION>() as u32,
            FileFsFullSizeInformation,
        )
    };
    nt_status(status)?;
    let unit = u64::from(info.SectorsPerAllocationUnit) * u64::from(info.BytesPerSector);
    let bytes = |units: i64| u64::try_from(units).unwrap_or(0).saturating_mul(unit);
    let total = bytes(info.TotalAllocationUnits);
    Ok((total > 0).then(|| VolumeSpace {
        available: bytes(info.CallerAvailableAllocationUnits),
        total,
    }))
}

/// Whether the volume that holds `file` is remote: a share reached through a
/// network redirector such as SMB, NFS or WebDAV, under a UNC path, a mapped
/// drive letter or a link, or a Hyper-V container share.
pub fn remote_volume(file: &impl AsHandle) -> io::Result<bool> {
    let mut info = FILE_FS_DEVICE_INFORMATION::default();
    let mut result = IO_STATUS_BLOCK::default();
    // SAFETY: The handle is borrowed for the synchronous call, and `info` is
    // a writable structure of the length passed. The query needs no access
    // right on the handle.
    let status = unsafe {
        NtQueryVolumeInformationFile(
            file.as_handle().as_raw_handle(),
            &mut result,
            ptr::addr_of_mut!(info).cast(),
            size_of::<FILE_FS_DEVICE_INFORMATION>() as u32,
            FileFsDeviceInformation,
        )
    };
    nt_status(status)?;
    Ok(info.Characteristics & (FILE_REMOTE_DEVICE | FILE_REMOTE_DEVICE_VSMB) != 0)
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
