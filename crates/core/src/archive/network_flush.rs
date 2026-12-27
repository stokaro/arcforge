//! Flushing extracted files on a network destination (#424).
//!
//! A network file system (SMB, NFS, AFP, WebDAV) often reports a write error,
//! such as a full quota or a lost connection, only when the file is flushed
//! or closed, and Rust ignores the error from closing a file. On such a
//! destination extraction flushes each file before it counts it as written,
//! so the entry fails instead of reporting a verified CRC for data the server
//! never stored. A local disk reports most write errors, such as a full disk,
//! from the write itself, so extraction does not flush there, as other
//! archivers do not: a flush per file that empties the drive's cache, as
//! `sync_all` does on macOS and `fsync` does on Linux, makes many small files
//! several times slower.

use std::io;
use std::path::Path;

use cap_std::fs::{Dir, File};

/// Whether extraction flushes each file it writes before counting it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Volume {
    /// A local disk: write errors come from the writes, and the file is not
    /// flushed.
    Local,
    /// A network or FUSE file system, or one the system did not describe:
    /// write errors may wait for the flush.
    Network,
}

impl Volume {
    /// The volume that holds the opened destination `root`, asked once per
    /// extraction. `path` is the destination as given, for the Windows UNC
    /// check. A failed query counts as network: a needless flush costs time,
    /// a missed one can lose a file.
    pub(crate) fn of(root: &Dir, path: &Path) -> Self {
        #[cfg(test)]
        if let Some(volume) = test_volume::get() {
            return volume;
        }
        detect(root, path)
    }

    /// The volume that holds the file or folder at `path`.
    #[cfg(unix)]
    pub(crate) fn at(path: &Path) -> Self {
        #[cfg(test)]
        if let Some(volume) = test_volume::get() {
            return volume;
        }
        #[cfg(target_os = "macos")]
        let volume = rustix::fs::statfs(path).map(|volume| macos_volume(volume.f_flags));
        #[cfg(target_os = "linux")]
        let volume = rustix::fs::statfs(path).map(|volume| linux_volume(volume.f_type as u32));
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        let volume =
            Dir::open_ambient_dir(path.parent().unwrap_or(path), cap_std::ambient_authority())
                .map(|folder| detect(&folder, path));
        volume.unwrap_or(Volume::Network)
    }
}

#[cfg(target_os = "macos")]
fn detect(root: &Dir, _path: &Path) -> Volume {
    rustix::fs::fstatfs(root).map_or(Volume::Network, |volume| macos_volume(volume.f_flags))
}

#[cfg(target_os = "linux")]
fn detect(root: &Dir, _path: &Path) -> Volume {
    rustix::fs::fstatfs(root).map_or(Volume::Network, |volume| linux_volume(volume.f_type as u32))
}

#[cfg(windows)]
fn detect(root: &Dir, path: &Path) -> Volume {
    windows_volume(
        &path.to_string_lossy(),
        arcforge_platform_fs::remote_volume(root).ok(),
    )
}

#[cfg(target_os = "freebsd")]
fn detect(root: &Dir, _path: &Path) -> Volume {
    if private_volume(root).unwrap_or(false) {
        Volume::Local
    } else {
        Volume::Network
    }
}

/// FreeBSD sys/mount.h. Limit private folders to local filesystems with
/// Unix modes. Inherited ACLs need their own checks before enabling them.
#[cfg(target_os = "freebsd")]
pub(super) fn private_volume(root: &Dir) -> io::Result<bool> {
    const MNT_LOCAL: u64 = 0x1000;
    const MNT_ACLS: u64 = 0x0800_0000;
    const MNT_NFS4ACLS: u64 = 0x0010;
    let volume = rustix::fs::fstatfs(root)?;
    Ok(
        volume.f_flags & (MNT_LOCAL | MNT_ACLS | MNT_NFS4ACLS) == MNT_LOCAL
            && ufs_or_tmpfs(&volume),
    )
}

/// The two file systems of FreeBSD that ArcForge is checked on. Names that
/// differ in case are two names on both.
#[cfg(target_os = "freebsd")]
pub(super) fn ufs_or_tmpfs(volume: &rustix::fs::StatFs) -> bool {
    let name = volume
        .f_fstypename
        .iter()
        .map(|&ch| ch as u8)
        .take_while(|&ch| ch != 0);
    name.clone().eq(b"ufs".iter().copied()) || name.eq(b"tmpfs".iter().copied())
}

#[cfg(not(any(
    target_os = "macos",
    target_os = "linux",
    target_os = "freebsd",
    windows
)))]
fn detect(_root: &Dir, _path: &Path) -> Volume {
    Volume::Network
}

/// Whether `root` is on FAT or exFAT and the system does not map the names
/// that these cannot hold, as Linux does not. macOS maps them.
#[cfg(target_os = "linux")]
pub(super) fn fat_names(root: &Dir) -> bool {
    rustix::fs::fstatfs(root).is_ok_and(|volume| fat_volume(volume.f_type as u32))
}

#[cfg(any(target_os = "linux", test))]
const fn fat_volume(kind: u32) -> bool {
    const MSDOS_SUPER_MAGIC: u32 = 0x4d44;
    const EXFAT_SUPER_MAGIC: u32 = 0x2011_bab0;
    matches!(kind, MSDOS_SUPER_MAGIC | EXFAT_SUPER_MAGIC)
}

/// Whether `file` is on a share that the Linux client of SMB has mounted.
#[cfg(target_os = "linux")]
pub(super) fn is_smb(file: &std::fs::File) -> bool {
    rustix::fs::fstatfs(file).is_ok_and(|volume| smb_volume(volume.f_type as u32))
}

/// Whether the system makes up the inode numbers of the volume with this
/// device number when it opens a file, and forgets them with files that are
/// closed. Linux does so for FAT and exFAT, for an SMB server without numbers
/// of its own, and for some volumes behind FUSE. A volume that the mount table does not have keeps its numbers.
#[cfg(target_os = "linux")]
pub(super) fn makes_up_inode_numbers(device: u64) -> bool {
    use std::cell::Cell;
    use std::time::{Duration, Instant};

    /// Another volume can get the number of one that is gone.
    const KNOWN_FOR: Duration = Duration::from_secs(1);
    thread_local! {
        static LAST: Cell<Option<(u64, bool, Instant)>> = const { Cell::new(None) };
    }
    if let Some((known, answer, at)) = LAST.get()
        && known == device
        && at.elapsed() < KNOWN_FOR
    {
        return answer;
    }
    let number = format!(
        "{}:{}",
        rustix::fs::major(device),
        rustix::fs::minor(device)
    );
    let answer = std::fs::read("/proc/self/mountinfo")
        .is_ok_and(|table| forgetful_mount(&table, number.as_bytes()));
    LAST.set(Some((device, answer, Instant::now())));
    answer
}

/// Whether the mount table `table` has the device `number` with a file
/// system that keeps no inode numbers.
#[cfg(any(target_os = "linux", test))]
fn forgetful_mount(table: &[u8], number: &[u8]) -> bool {
    table.split(|&byte| byte == b'\n').any(|line| {
        let mut fields = line.split(|&byte| byte == b' ');
        if fields.nth(2) != Some(number) {
            return false;
        }
        // The file system comes after the optional fields and a dash.
        fields.find(|&field| field == b"-");
        match fields.next() {
            Some(b"vfat" | b"msdos" | b"exfat" | b"vboxsf") => true,
            // The numbers of an SMB server last, if it has any.
            Some(b"cifs" | b"smb3") => fields.nth(1).is_some_and(|options| {
                options
                    .split(|&byte| byte == b',')
                    .any(|option| option == b"noserverino")
            }),
            Some(name) => name.starts_with(b"fuse"),
            None => false,
        }
    })
}

#[cfg(any(target_os = "linux", test))]
const fn smb_volume(kind: u32) -> bool {
    const SMB_SUPER_MAGIC: u32 = 0x517b;
    const CIFS_SUPER_MAGIC: u32 = 0xff53_4d42;
    const SMB2_SUPER_MAGIC: u32 = 0xfe53_4d42;
    matches!(kind, SMB_SUPER_MAGIC | CIFS_SUPER_MAGIC | SMB2_SUPER_MAGIC)
}

/// A macOS volume from its `statfs` flags. Darwin marks every volume on a
/// local device with `MNT_LOCAL` (sys/mount.h); SMB, NFS, AFP and WebDAV
/// mounts, and macFUSE mounts without the `local` option, lack it.
#[cfg(any(test, target_os = "macos"))]
fn macos_volume(flags: u32) -> Volume {
    const MNT_LOCAL: u32 = 0x1000;
    if flags & MNT_LOCAL == 0 {
        Volume::Network
    } else {
        Volume::Local
    }
}

/// A Linux volume from its `statfs` file system type (linux/magic.h and the
/// drivers' own sources). Linux has no local flag, so the network file
/// systems are named. FUSE counts as network because its server is unknown:
/// it may be sshfs, a WebDAV or cloud client, or a host share in a VM.
#[cfg(any(test, target_os = "linux"))]
fn linux_volume(filesystem: u32) -> Volume {
    const NFS_SUPER_MAGIC: u32 = 0x6969;
    const FUSE_SUPER_MAGIC: u32 = 0x6573_5546;
    const V9FS_MAGIC: u32 = 0x0102_1997;
    const CEPH_SUPER_MAGIC: u32 = 0x00c3_6400;
    const CODA_SUPER_MAGIC: u32 = 0x7375_7245;
    const AFS_SUPER_MAGIC: u32 = 0x5346_414f;
    const AFS_FS_MAGIC: u32 = 0x6b41_4653;
    const NCP_SUPER_MAGIC: u32 = 0x564c;
    const ORANGEFS_SUPER_MAGIC: u32 = 0x2003_0528;
    const LUSTRE_SUPER_MAGIC: u32 = 0x0bd0_0bd0;
    const GPFS_SUPER_MAGIC: u32 = 0x4750_4653;
    // Host folders shared into a VirtualBox or Parallels guest: the host
    // may report a write error only when the guest flushes.
    const VBOXSF_MAGIC: u32 = 0x786f_4256;
    const PRL_FS_MAGIC: u32 = 0x7c7c_6673;
    match filesystem {
        _ if smb_volume(filesystem) => Volume::Network,
        NFS_SUPER_MAGIC | FUSE_SUPER_MAGIC | V9FS_MAGIC | CEPH_SUPER_MAGIC | CODA_SUPER_MAGIC
        | AFS_SUPER_MAGIC | AFS_FS_MAGIC | NCP_SUPER_MAGIC | ORANGEFS_SUPER_MAGIC
        | LUSTRE_SUPER_MAGIC | GPFS_SUPER_MAGIC | VBOXSF_MAGIC | PRL_FS_MAGIC => Volume::Network,
        _ => Volume::Local,
    }
}

/// A Windows volume from the destination path and whether the volume that
/// holds the opened destination is remote. A UNC path names a share. A
/// mapped drive letter, or a link into a share, is found by the volume's
/// remote-device flag; `None` means that query failed.
#[cfg(any(test, windows))]
fn windows_volume(path: &str, remote: Option<bool>) -> Volume {
    if unc_path(path) || remote != Some(false) {
        Volume::Network
    } else {
        Volume::Local
    }
}

/// `\\server\share`, `\\?\UNC\server\share` or `\\.\UNC\server\share`, with
/// either slash. `\\?\C:\` and other device paths are not shares.
#[cfg(any(test, windows))]
fn unc_path(path: &str) -> bool {
    let separator = |byte: &u8| matches!(byte, b'\\' | b'/');
    let bytes = path.as_bytes();
    let [first, second, third, rest @ ..] = bytes else {
        return false;
    };
    if !separator(first) || !separator(second) {
        return false;
    }
    match (third, rest) {
        (b'?' | b'.', [slash, rest @ ..]) if separator(slash) => match rest {
            [u, n, c, slash, server, ..] => {
                [*u, *n, *c].eq_ignore_ascii_case(b"UNC") && separator(slash) && !separator(server)
            }
            _ => false,
        },
        (b'?' | b'.', _) => false,
        (third, _) => !separator(third),
    }
}

/// Flush `file` so that a write error the file system held back is reported
/// now. A plain `fsync` is enough to reach the server; it does not empty the
/// drive's cache as `sync_all` does on macOS with `F_FULLFSYNC`. Windows has
/// only `FlushFileBuffers`.
pub(crate) fn flush(file: &File) -> io::Result<()> {
    #[cfg(unix)]
    {
        rustix::fs::fsync(file).map_err(io::Error::from)
    }
    #[cfg(not(unix))]
    {
        file.sync_data()
    }
}

/// Tests choose the volume that extractions on this thread find.
#[cfg(test)]
pub(crate) mod test_volume {
    use std::cell::Cell;

    use super::Volume;

    thread_local! {
        static VOLUME: Cell<Option<Volume>> = const { Cell::new(None) };
    }

    pub(crate) fn get() -> Option<Volume> {
        VOLUME.with(Cell::get)
    }

    /// Report `volume` until the guard is dropped.
    pub(crate) fn set(volume: Volume) -> Reset {
        VOLUME.with(|cell| cell.set(Some(volume)));
        Reset
    }

    pub(crate) struct Reset;

    impl Drop for Reset {
        fn drop(&mut self) {
            VOLUME.with(|cell| cell.set(None));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_macos_volume_without_the_local_flag_is_network() {
        // MNT_LOCAL | MNT_JOURNALED | MNT_DOVOLFS, as on an APFS data volume.
        assert_eq!(macos_volume(0x1000 | 0x0080_0000 | 0x8000), Volume::Local);
        // An SMB mount: MNT_NOSUID | MNT_NODEV | MNT_ASYNC, no MNT_LOCAL.
        assert_eq!(macos_volume(0x08 | 0x10 | 0x40), Volume::Network);
        assert_eq!(macos_volume(0), Volume::Network);
    }

    /// ntfs3 and a FUSE file system take the names that Linux allows, or
    /// refuse them by their own options.
    #[test]
    fn the_mount_table_says_which_volume_forgets_inode_numbers() {
        let table = b"\
753 387 7:2 / /mnt/a\\040stick rw,relatime - vfat /dev/loop2 rw,utf8
754 387 8:17 / /mnt/card rw shared:9 master:3 - exfat /dev/sdb1 rw
755 387 0:71 / /mnt/ssh rw - fuse.sshfs host:/ rw
756 387 0:72 / /mnt/share rw shared:1 - cifs //server/share rw,vers=3.1.1,noserverino,soft
757 387 0:73 / /mnt/other rw shared:1 - cifs //server/other rw,vers=3.1.1,serverino,soft
22 1 254:0 / / rw,relatime shared:1 - ext4 /dev/vda rw
23 1 0:5 /vfat /exfat rw - tmpfs vfat rw
";
        for number in ["7:2", "8:17", "0:71", "0:72"] {
            assert!(forgetful_mount(table, number.as_bytes()), "{number}");
        }
        for number in ["254:0", "0:5", "0:73", "7:20", "7", ""] {
            assert!(!forgetful_mount(table, number.as_bytes()), "{number}");
        }
    }

    #[test]
    fn only_fat_and_exfat_have_fat_names() {
        assert!(fat_volume(0x4d44) && fat_volume(0x2011_bab0));
        for other in [0xef53, 0x9123_683e, 0x7366_746e, 0x6573_5546, 0x0102_1994] {
            assert!(!fat_volume(other), "{other:#x}");
        }
    }

    #[test]
    fn linux_network_and_fuse_file_systems_are_network() {
        for local in [
            0xef53,      // ext2/3/4
            0x9123_683e, // Btrfs
            0x5846_5342, // XFS
            0x0102_1994, // tmpfs
            0x794c_7630, // OverlayFS
            0x2fc1_2fc1, // ZFS
            0x7366_746e, // ntfs3
            0x4d44,      // FAT
            0x2011_bab0, // exFAT
        ] {
            assert_eq!(linux_volume(local), Volume::Local, "{local:#x}");
        }
        for network in [
            0x6969,      // NFS
            0x517b,      // SMB
            0xff53_4d42, // CIFS
            0xfe53_4d42, // SMB2 and SMB3
            0x6573_5546, // FUSE, including sshfs and davfs2
            0x0102_1997, // 9P
            0x00c3_6400, // Ceph
            0x786f_4256, // VirtualBox shared folder
            0x7c7c_6673, // Parallels shared folder
        ] {
            assert_eq!(linux_volume(network), Volume::Network, "{network:#x}");
        }
        // A 32-bit statfs reports CIFS as a negative number.
        assert_eq!(linux_volume(-11_317_950_i32 as u32), Volume::Network);
    }

    #[test]
    fn windows_shares_are_found_by_path_or_by_the_remote_flag() {
        for share in [
            r"\\server\share\folder",
            "//server/share",
            r"\\?\UNC\server\share\folder",
            r"\\?\unc\server\share",
            r"\\.\UNC\server\share",
        ] {
            assert!(unc_path(share), "{share}");
            assert_eq!(windows_volume(share, Some(false)), Volume::Network);
        }
        for local in [
            r"C:\Users\me\Desktop",
            r"\\?\C:\Users\me",
            r"\\.\C:\Users",
            r"\\.\PhysicalDrive0",
            r"\Users\me",
            r"\\\server\share",
            r"\\?\UNC\\server",
            "relative",
            "",
        ] {
            assert!(!unc_path(local), "{local}");
        }
        assert_eq!(windows_volume(r"C:\out", Some(false)), Volume::Local);
        // A mapped drive letter is a share too.
        assert_eq!(windows_volume(r"Z:\out", Some(true)), Volume::Network);
        assert_eq!(windows_volume(r"C:\out", None), Volume::Network);
    }

    #[test]
    fn the_local_temporary_folder_needs_no_flush() {
        // Every supported CI runner keeps its temporary folder on a local
        // disk. This runs the platform query that the pure rules above
        // decide from.
        let path = std::env::temp_dir();
        let root = Dir::open_ambient_dir(&path, cap_std::ambient_authority()).unwrap();
        assert_eq!(detect(&root, &path), Volume::Local);
    }
}
