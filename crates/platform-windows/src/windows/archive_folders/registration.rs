//! One application-owned registration per user. Reconnect after a crash only
//! if both the directory's file ID and the existing provider marker match.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::mem::offset_of;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use windows_api::Win32::Storage::CloudFilters::*;
use windows_api::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_DELETE_ON_CLOSE, FILE_FLAG_OPEN_REPARSE_POINT,
};
use windows_api::Win32::System::Com::CoTaskMemFree;
use windows_api::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows_api::Win32::UI::Shell::{FOLDERID_LocalAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
use windows_api::core::{GUID, PCWSTR, w};

use super::{access, members, read, wide};

const ID: GUID = GUID::from_u128(0x0621df01_afd0_42b1_a529_34b7397f21ea);
const MARKER: &[u8] = b"org.stokaro.arcforge/archive-folders/v1";

pub(super) struct Registration {
    path: PathBuf,
    key: Option<CF_CONNECTION_KEY>,
    directory: Option<File>,
    _lock: File,
    _base: File,
}

fn home() -> io::Result<PathBuf> {
    // SAFETY: ask Windows for the current user's local profile, copy the
    // terminated path and free the shell allocation exactly once.
    let mut path = unsafe {
        let local = SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None)?;
        use std::os::windows::ffi::OsStringExt as _;
        let result = PathBuf::from(std::ffi::OsString::from_wide(local.as_wide()));
        CoTaskMemFree(Some(local.0.cast()));
        result
    };
    path.push("ArcForge");
    fs::create_dir_all(&path)?;
    Ok(path)
}

impl Registration {
    pub(super) fn start() -> io::Result<Self> {
        // SAFETY: load only the system component. The helper keeps it
        // loaded for its lifetime, including all Cloud Files callbacks.
        unsafe { LoadLibraryExW(w!("cldapi.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }.map_err(
            |_| io::Error::other("Open as folder needs Windows Cloud Files. Use Extract instead."),
        )?;
        let base = home()?;
        let pin = access::inspect(&base)?;
        if pin.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
            return Err(io::Error::other(
                "Choose local storage for the ArcForge application folder.",
            ));
        }
        let lock = OpenOptions::new()
            .create_new(true)
            .write(true)
            .share_mode(0)
            .custom_flags((FILE_FLAG_DELETE_ON_CLOSE | FILE_FLAG_OPEN_REPARSE_POINT).0)
            .open(base.join(".archive-folders.lock"))
            .map_err(|_| io::Error::other("Another ArcForge process is using archive folders."))?;
        let path = base.join("Archive folders");
        let created = match fs::create_dir(&path) {
            Ok(()) => true,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => false,
            Err(error) => return Err(error),
        };
        let directory = access::inspect(&path)?;
        if created && let Err(error) = register(&path) {
            drop(directory);
            let _ = fs::remove_dir(&path);
            return Err(error);
        }
        if !owned(&directory)? {
            return Err(io::Error::other(
                "The folder in this location does not belong to ArcForge.",
            ));
        }
        let table = read::callbacks();
        let name = wide(&path);
        // SAFETY: terminated wide path and callback table. Callback
        // functions are static and never dereference a context pointer.
        let key = unsafe {
            CfConnectSyncRoot(
                PCWSTR(name.as_ptr()),
                table.as_ptr(),
                None,
                CF_CONNECT_FLAG_BLOCK_SELF_IMPLICIT_HYDRATION,
            )
        }
        .map_err(|e| {
            io::Error::other(format!("Windows could not connect the archive folder. {e}"))
        })?;
        let registration = Self {
            path,
            key: Some(key),
            directory: Some(directory),
            _lock: lock,
            _base: pin,
        };
        members::recover(&registration.path)?;
        Ok(registration)
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn state(&self) -> &'static read::State {
        &read::STATE
    }

    pub(super) fn stop(&mut self) -> io::Result<()> {
        let Some(key) = self.key.take() else {
            return Ok(());
        };
        // SAFETY: disconnect exactly once, before releasing the guard and
        // registration. The OS may still invoke a callback until return.
        unsafe { CfDisconnectSyncRoot(key)? };
        let file = self
            .directory
            .take()
            .ok_or_else(|| io::Error::other("Missing root handle."))?;
        if !owned(&file)? || fs::read_dir(&self.path)?.next().is_some() {
            return Err(io::Error::other(
                "Some files remain in the archive folder. ArcForge kept them.",
            ));
        }
        let path = wide(&self.path);
        // SAFETY: a live handle pins the checked root and the UTF-16
        // path remains terminated and live for the unregister operation.
        unsafe { CfUnregisterSyncRoot(PCWSTR(path.as_ptr()))? };
        drop(file);
        fs::remove_dir(&self.path)
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

fn register(path: &Path) -> io::Result<()> {
    let descriptor = CF_SYNC_REGISTRATION {
        StructSize: size_of::<CF_SYNC_REGISTRATION>() as u32,
        ProviderName: w!("ArcForge"),
        ProviderVersion: w!("1"),
        ProviderId: ID,
        SyncRootIdentity: MARKER.as_ptr().cast(),
        SyncRootIdentityLength: MARKER.len() as u32,
        ..Default::default()
    };
    let policies = CF_SYNC_POLICIES {
        StructSize: size_of::<CF_SYNC_POLICIES>() as u32,
        Hydration: CF_HYDRATION_POLICY {
            Primary: CF_HYDRATION_POLICY_FULL,
            Modifier: CF_HYDRATION_POLICY_MODIFIER_NONE,
        },
        Population: CF_POPULATION_POLICY {
            Primary: CF_POPULATION_POLICY_ALWAYS_FULL,
            Modifier: CF_POPULATION_POLICY_MODIFIER_NONE,
        },
        InSync: CF_INSYNC_POLICY_NONE,
        HardLink: CF_HARDLINK_POLICY_NONE,
        PlaceholderManagement: CF_PLACEHOLDER_MANAGEMENT_POLICY_DEFAULT,
    };
    let name = wide(path);
    // SAFETY: registration inputs remain valid until the call returns.
    // No UPDATE flag. Never take over an existing sync provider.
    unsafe { CfRegisterSyncRoot(PCWSTR(name.as_ptr()), &descriptor, &policies, CF_REGISTER_FLAG_NONE) }
        .map_err(|e| io::Error::other(format!("Open as folder needs local NTFS storage and Windows Cloud Files. Use Extract instead. {e}")))
}

fn owned(file: &File) -> io::Result<bool> {
    let mut buffer = [0_u64; 2048];
    let mut count = 0;
    let offset = offset_of!(CF_SYNC_ROOT_STANDARD_INFO, SyncRootIdentity);
    // SAFETY: an aligned, initialized output covers the fixed header and
    // the variable identity. Only compare the exact expected marker.
    unsafe {
        CfGetSyncRootInfoByHandle(
            access::handle(file),
            CF_SYNC_ROOT_INFO_STANDARD,
            buffer.as_mut_ptr().cast(),
            size_of_val(&buffer) as u32,
            Some(&mut count),
        )?;
        if (count as usize) < offset + MARKER.len() {
            return Ok(false);
        }
        let info = &*buffer.as_ptr().cast::<CF_SYNC_ROOT_STANDARD_INFO>();
        Ok(info.SyncRootIdentityLength as usize == MARKER.len()
            && info.SyncRootFileId == access::file_id(file)?.1
            && std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>().add(offset), MARKER.len())
                == MARKER)
    }
}
