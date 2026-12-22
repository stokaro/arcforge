//! Handle-based access for an owned placeholder. Do not follow a link,
//! unlock a tree recursively, or delete an object by path after checking it.

use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;

use windows_api::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
use windows_api::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_api::Win32::Security::{
    DACL_SECURITY_INFORMATION, GetTokenInformation, PROTECTED_DACL_SECURITY_INFORMATION,
    PSECURITY_DESCRIPTOR, SetKernelObjectSecurity, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_api::Win32::Storage::FileSystem::*;
use windows_api::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows_api::core::{PCWSTR, PWSTR};

/// The current user's SID as text, for the ID of a sync root.
fn user_sid() -> windows_api::core::Result<String> {
    // SAFETY: each call gets valid buffers; the token and the string are
    // released before return.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let mut length = 0u32;
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut length);
        if length < size_of::<TOKEN_USER>() as u32 {
            let _ = CloseHandle(token);
            return Err(windows_api::core::Error::from_thread());
        }
        let mut buffer = vec![0u64; (length as usize).div_ceil(8)];
        let result = GetTokenInformation(
            token,
            TokenUser,
            Some(buffer.as_mut_ptr().cast::<c_void>()),
            length,
            &mut length,
        );
        let _ = CloseHandle(token);
        result?;
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        let mut text = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut text)?;
        let sid = text.to_string();
        let _ = LocalFree(Some(HLOCAL(text.0.cast())));
        Ok(sid?)
    }
}

pub(super) fn handle(file: &File) -> HANDLE {
    HANDLE(file.as_raw_handle())
}

/// Keep directories pinned during traversal. Cloud placeholders are
/// reparse points, so inspecting the link itself is intentional.
pub(super) fn inspect(path: &Path) -> io::Result<File> {
    open(
        path,
        WRITE_DAC | FILE_READ_ATTRIBUTES,
        FILE_SHARE_READ | FILE_SHARE_WRITE,
    )
}

fn open(path: &Path, access: FILE_ACCESS_RIGHTS, sharing: FILE_SHARE_MODE) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(access.0)
        .share_mode(sharing.0)
        .custom_flags((FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS).0)
        .open(path)
}

pub(super) fn file_id(file: &File) -> io::Result<(u32, i64)> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle and writable output live for the call.
    unsafe { GetFileInformationByHandle(handle(file), &mut info)? };
    let number = (i64::from(info.nFileIndexHigh) << 32) | i64::from(info.nFileIndexLow);
    Ok((info.dwVolumeSerialNumber, number))
}

pub(super) struct Permissions(PSECURITY_DESCRIPTOR);

impl Permissions {
    pub(super) fn new(removing: bool) -> io::Result<Self> {
        // The owner retains WRITE_DAC so the provider can populate and
        // close this directory. No process gets write access to its data.
        let sid = user_sid()?;
        // Cleanup grants DELETE and FILE_WRITE_ATTRIBUTES on the verified
        // object only. Do not propagate either right to its descendants.
        let rights = if removing { "0x001301a9" } else { "FRFX" };
        let inheritance = if removing { "" } else { "OICI" };
        let sddl: Vec<_> = format!("D:P(A;{inheritance};{rights};;;{sid})(A;OICI;FA;;;SY)")
            .encode_utf16()
            .chain([0])
            .collect();
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: the string is terminated. On success the descriptor
        // belongs to this object until LocalFree in Drop.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(sddl.as_ptr()),
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )?;
        }
        Ok(Self(descriptor))
    }

    pub(super) fn apply(&self, file: &File) -> io::Result<()> {
        // SAFETY: both the file and descriptor outlive this call. Set only
        // this handle's DACL. No traversal of unknown directory entries.
        unsafe {
            SetKernelObjectSecurity(
                handle(file),
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                self.0,
            )?;
        }
        Ok(())
    }
}

impl Drop for Permissions {
    fn drop(&mut self) {
        // SAFETY: the conversion returned this one LocalAlloc allocation.
        unsafe {
            let _ = LocalFree(Some(HLOCAL(self.0.0)));
        }
    }
}

pub(super) fn delete(path: &Path, owned: File, permissions: &Permissions) -> io::Result<()> {
    let id = file_id(&owned)?;
    permissions
        .apply(&owned)
        .map_err(|e| io::Error::other(format!("Allow removal. {e}")))?;
    // DELETE access is checked when opening. Compare the newly opened
    // object's file ID before disposing it, including its volume.
    drop(owned);
    let file = open(
        path,
        DELETE | FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES,
        FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
    )?;
    if file_id(&file)? != id {
        return Err(io::Error::other(
            "The archive folder changed during cleanup.",
        ));
    }
    use std::os::windows::fs::MetadataExt as _;
    if file.metadata()?.file_attributes() & FILE_ATTRIBUTE_READONLY.0 != 0 {
        let attributes = FILE_BASIC_INFO {
            FileAttributes: FILE_ATTRIBUTE_NORMAL.0,
            ..Default::default()
        };
        // SAFETY: clear read-only only on this validated, pinned file.
        unsafe {
            SetFileInformationByHandle(
                handle(&file),
                FileBasicInfo,
                std::ptr::from_ref(&attributes).cast(),
                size_of::<FILE_BASIC_INFO>() as u32,
            )
        }
        .map_err(|e| io::Error::other(format!("Clear read-only. {e}")))?;
    }
    let disposition = FILE_DISPOSITION_INFO_EX {
        Flags: FILE_DISPOSITION_INFO_EX_FLAGS(
            FILE_DISPOSITION_FLAG_DELETE.0
                | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS.0
                | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE.0,
        ),
    };
    // SAFETY: the validated file and exact disposition buffer live for
    // the duration of this synchronous call.
    unsafe {
        SetFileInformationByHandle(
            handle(&file),
            FileDispositionInfoEx,
            std::ptr::from_ref(&disposition).cast(),
            size_of::<FILE_DISPOSITION_INFO_EX>() as u32,
        )
        .map_err(|e| io::Error::other(format!("Dispose of placeholder. {e}")))?;
    }
    Ok(())
}
