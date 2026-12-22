//! One application-owned registration per user. Reconnect after a crash only
//! if both the directory's file ID and the existing provider marker match.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::mem::offset_of;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use windows_api::Win32::Storage::CloudFilters::*;
use windows_api::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_DELETE_ON_CLOSE, FILE_FLAG_OPEN_REPARSE_POINT,
};
use windows_api::Win32::System::Com::CoTaskMemFree;
use windows_api::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows_api::Win32::UI::Shell::{FOLDERID_LocalAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
use windows_api::core::{GUID, PCWSTR, w};

use super::{access, read, wide};

const ID: GUID = GUID::from_u128(0x0621df01_afd0_42b1_a529_34b7397f21ea);
const MARKER: &[u8] = b"org.stokaro.arcforge/archive-folders/v2";
/// Earlier versions created every folder in advance and told Windows so.
const EAGER_MARKER: &[u8] = b"org.stokaro.arcforge/archive-folders/v1";

/// One process at a time owns the root. The next one leaves a note.
const LOCK: &str = ".archive-folders.lock";
const NEXT: &str = ".archive-folders.next";
/// The helper of a closed window looks for the note about once a second.
const HANDOVER: Duration = Duration::from_secs(5);

pub(super) struct Registration {
    path: PathBuf,
    key: Option<CF_CONNECTION_KEY>,
    directory: Option<File>,
    _lock: File,
    _base: File,
}

pub(super) fn known_folder(id: &GUID) -> io::Result<PathBuf> {
    // SAFETY: ask Windows for a known directory and copy the terminated
    // path before freeing the shell allocation exactly once.
    let path = unsafe {
        let local = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None)?;
        use std::os::windows::ffi::OsStringExt as _;
        let result = PathBuf::from(std::ffi::OsString::from_wide(local.as_wide()));
        CoTaskMemFree(Some(local.0.cast()));
        result
    };
    if !path.is_absolute() {
        return Err(io::Error::other("Windows did not provide a local folder."));
    }
    Ok(path)
}

fn home() -> io::Result<PathBuf> {
    let mut path = known_folder(&FOLDERID_LocalAppData)?;
    path.push("ArcForge");
    fs::create_dir_all(&path)?;
    Ok(path)
}

fn validate_volume(name: &str, flags: u32) -> io::Result<()> {
    use windows_api::Win32::System::SystemServices::{
        FILE_PERSISTENT_ACLS, FILE_SUPPORTS_REPARSE_POINTS,
    };
    let required = FILE_PERSISTENT_ACLS | FILE_SUPPORTS_REPARSE_POINTS;
    if name.eq_ignore_ascii_case("NTFS") && flags & required == required {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Open as folder needs local NTFS storage with access controls and placeholders. Use Extract instead.",
        ))
    }
}

fn check_volume(directory: &File) -> io::Result<()> {
    use windows_api::Win32::Storage::FileSystem::GetVolumeInformationByHandleW;

    let mut name = [0u16; 64];
    let mut flags = 0;
    // SAFETY: the directory stays open for this call. The API writes only
    // to the borrowed flags and the supplied file system name buffer.
    unsafe {
        GetVolumeInformationByHandleW(
            access::handle(directory),
            None,
            None,
            None,
            Some(&mut flags),
            Some(&mut name),
        )?;
    }
    let end = name.iter().position(|c| *c == 0).unwrap_or(name.len());
    validate_volume(&String::from_utf16_lossy(&name[..end]), flags)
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
        check_volume(&pin)?;
        let lock = acquire(&base, HANDOVER)?;
        let (path, directory) = reserve(&base)?;
        // A writable parent with FILE_DELETE_CHILD could let Explorer
        // rename even an individually read-only archive folder.
        access::Permissions::new(false)?.apply(&directory)?;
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
        Ok(registration)
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    /// Whether another helper waits for this root.
    pub(super) fn wanted(&self) -> bool {
        wanted(self.path.parent().unwrap_or(&self.path))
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
        access::Permissions::new(true)?.apply(&file)?;
        let path = wide(&self.path);
        // SAFETY: a live handle pins the checked root and the UTF-16
        // path remains terminated and live for the unregister operation.
        unsafe { CfUnregisterSyncRoot(PCWSTR(path.as_ptr()))? };
        drop(file);
        fs::remove_dir(&self.path)
    }
}

fn reservation(base: &Path, name: &str) -> io::Result<File> {
    OpenOptions::new()
        .create_new(true)
        .write(true)
        .share_mode(0)
        .custom_flags((FILE_FLAG_DELETE_ON_CLOSE | FILE_FLAG_OPEN_REPARSE_POINT).0)
        .open(base.join(name))
}

/// The helper of a closed window can still be removing a large folder. Ask
/// it to leave the rest to us.
fn acquire(base: &Path, patience: Duration) -> io::Result<File> {
    let until = Instant::now() + patience;
    let mut note = None;
    loop {
        if let Ok(lock) = reservation(base, LOCK) {
            return Ok(lock);
        }
        if Instant::now() >= until {
            return Err(io::Error::other(
                "Another ArcForge process is using archive folders.",
            ));
        }
        if note.is_none() {
            note = reservation(base, NEXT).ok();
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn wanted(base: &Path) -> bool {
    base.join(NEXT).try_exists().unwrap_or(false)
}

impl Drop for Registration {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

/// Prefer an existing, verifiably owned root after a crash. A crash
/// between mkdir and register, or between unregister and rmdir, can
/// leave an ordinary directory. Never claim it, even when it is empty.
fn reserve(base: &Path) -> io::Result<(PathBuf, File)> {
    let candidate = |n| match n {
        1 => base.join("Archive folders"),
        _ => base.join(format!("Archive folders ({n})")),
    };
    for n in 1..=32 {
        let path = candidate(n);
        if let Ok(file) = access::inspect(&path)
            && let Ok(Some(marker)) = marker(&file)
        {
            if marker != MARKER {
                register(&path, CF_REGISTER_FLAG_UPDATE)?;
            }
            return Ok((path, file));
        }
    }
    for n in 1..=32 {
        let path = candidate(n);
        match fs::create_dir(&path) {
            Ok(()) => (),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
        let directory = access::inspect(&path)?;
        if directory.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
            return Err(io::Error::other("The archive folder changed during setup."));
        }
        if let Err(error) = register(&path, CF_REGISTER_FLAG_NONE) {
            drop(directory);
            let _ = fs::remove_dir(&path);
            return Err(error);
        }
        if !owned(&directory)? {
            return Err(io::Error::other(
                "Windows did not register the archive folder.",
            ));
        }
        return Ok((path, directory));
    }
    Err(io::Error::other(
        "There is no available archive folder location.",
    ))
}

/// Only a root with one of our markers may be updated. Never take over
/// another sync provider.
fn register(path: &Path, flag: CF_REGISTER_FLAGS) -> io::Result<()> {
    // The helper alone puts folders into the root. Windows must not ask
    // for the content of the root itself.
    let flags = flag | CF_REGISTER_FLAG_DISABLE_ON_DEMAND_POPULATION_ON_ROOT;
    register_as(path, MARKER, CF_POPULATION_POLICY_FULL, flags)
}

fn register_as(
    path: &Path,
    marker: &[u8],
    population: CF_POPULATION_POLICY_PRIMARY,
    flags: CF_REGISTER_FLAGS,
) -> io::Result<()> {
    let descriptor = CF_SYNC_REGISTRATION {
        StructSize: size_of::<CF_SYNC_REGISTRATION>() as u32,
        ProviderName: w!("ArcForge"),
        ProviderVersion: w!("1"),
        ProviderId: ID,
        SyncRootIdentity: marker.as_ptr().cast(),
        SyncRootIdentityLength: marker.len() as u32,
        ..Default::default()
    };
    let policies = CF_SYNC_POLICIES {
        StructSize: size_of::<CF_SYNC_POLICIES>() as u32,
        Hydration: CF_HYDRATION_POLICY {
            Primary: CF_HYDRATION_POLICY_FULL,
            Modifier: CF_HYDRATION_POLICY_MODIFIER_NONE,
        },
        Population: CF_POPULATION_POLICY {
            Primary: population,
            Modifier: CF_POPULATION_POLICY_MODIFIER_NONE,
        },
        InSync: CF_INSYNC_POLICY_NONE,
        HardLink: CF_HARDLINK_POLICY_NONE,
        PlaceholderManagement: CF_PLACEHOLDER_MANAGEMENT_POLICY_DEFAULT,
    };
    let name = wide(path);
    // SAFETY: registration inputs remain valid until the call returns.
    unsafe { CfRegisterSyncRoot(PCWSTR(name.as_ptr()), &descriptor, &policies, flags) }
        .map_err(|e| io::Error::other(format!("Open as folder needs local NTFS storage and Windows Cloud Files. Use Extract instead. {e}")))
}

fn owned(file: &File) -> io::Result<bool> {
    Ok(marker(file)?.is_some())
}

/// Our marker on this very directory, if it has one.
fn marker(file: &File) -> io::Result<Option<&'static [u8]>> {
    let mut buffer = [0_u64; 2048];
    let mut count = 0;
    let offset = offset_of!(CF_SYNC_ROOT_STANDARD_INFO, SyncRootIdentity);
    // SAFETY: an aligned, initialized output covers the fixed header and
    // the variable identity. Only compare the exact expected markers.
    unsafe {
        CfGetSyncRootInfoByHandle(
            access::handle(file),
            CF_SYNC_ROOT_INFO_STANDARD,
            buffer.as_mut_ptr().cast(),
            size_of_val(&buffer) as u32,
            Some(&mut count),
        )?;
        let info = &*buffer.as_ptr().cast::<CF_SYNC_ROOT_STANDARD_INFO>();
        let length = info.SyncRootIdentityLength as usize;
        if (count as usize) < offset
            || count as usize - offset < length
            || info.SyncRootFileId != access::file_id(file)?.1
        {
            return Ok(None);
        }
        let found = std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>().add(offset), length);
        Ok([MARKER, EAGER_MARKER]
            .into_iter()
            .find(|marker| *marker == found))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_api::Win32::System::SystemServices::{
        FILE_PERSISTENT_ACLS, FILE_SUPPORTS_REPARSE_POINTS,
    };

    #[test]
    fn the_next_helper_asks_for_the_root_and_reports_one_that_stays() {
        let name = format!("arcforge-root-{}", std::process::id());
        let base = &std::env::temp_dir().join(name);
        fs::create_dir(base).unwrap();
        let lock = acquire(base, Duration::ZERO).unwrap();
        assert!(!wanted(base));
        let error = acquire(base, Duration::from_millis(60)).unwrap_err();
        assert!(error.to_string().contains("Another ArcForge process"));
        assert!(!wanted(base));
        std::thread::scope(|scope| {
            let next = scope.spawn(|| acquire(base, Duration::from_secs(20)));
            while !wanted(base) {
                std::thread::yield_now();
            }
            drop(lock);
            next.join().unwrap().unwrap();
        });
        // Fails if a lock or a note is left.
        fs::remove_dir(base).unwrap();
    }

    /// A crash of an earlier version leaves its root and files behind.
    #[test]
    fn a_root_of_an_earlier_version_is_updated_in_place() {
        let base = &std::env::temp_dir().join(format!("arcforge-older-{}", std::process::id()));
        let old = base.join("Archive folders");
        fs::create_dir_all(&old).unwrap();
        register_as(
            &old,
            EAGER_MARKER,
            CF_POPULATION_POLICY_ALWAYS_FULL,
            CF_REGISTER_FLAG_NONE,
        )
        .unwrap();
        fs::write(old.join("Left behind.txt"), "x").unwrap();
        let found = reserve(base).map(|(path, file)| (path, marker(&file).unwrap()));
        let again = reserve(base).map(|(path, _)| path);
        let left = fs::read(old.join("Left behind.txt"));
        // SAFETY: the terminated path outlives the call.
        unsafe { CfUnregisterSyncRoot(PCWSTR(wide(&old).as_ptr())) }.unwrap();
        fs::remove_dir_all(base).unwrap();
        assert_eq!(found.unwrap(), (old.clone(), Some(MARKER)));
        assert_eq!(again.unwrap(), old);
        assert_eq!(left.unwrap(), b"x");
    }

    #[test]
    fn only_a_volume_that_can_hold_and_protect_placeholders_can_host_the_root() {
        let required = FILE_PERSISTENT_ACLS | FILE_SUPPORTS_REPARSE_POINTS;
        for (name, flags) in [
            ("exFAT", 0),
            ("FAT32", 0),
            ("NTFS", FILE_PERSISTENT_ACLS),
            ("NTFS", FILE_SUPPORTS_REPARSE_POINTS),
            ("ReFS", required),
        ] {
            let error = validate_volume(name, flags).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::Unsupported);
            assert!(error.to_string().contains("NTFS"));
            assert!(error.to_string().contains("Extract"));
        }
        validate_volume("NTFS", required | 0x100).unwrap();
    }
}
