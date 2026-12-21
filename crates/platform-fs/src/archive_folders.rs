//! Read-only ArcForge mounts in the caller's Linux mount namespace.
//!
//! The mount table is authoritative. Never traverse a mount, probe its files
//! or ask the decoder for names to populate the menu. Doing so would also
//! keep idle mounts alive. A private label is only a display hint.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read};
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use rustix::fs::{Mode, OFlags};
use rustix::process::geteuid;

/// These package environments do not provide ArcForge's host mount helper.
/// This is a feature hint only. The kernel and fusermount3 enforce access.
pub fn unavailable_reason() -> Option<&'static str> {
    let present = |name| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    if present("FLATPAK_ID") {
        Some("Open as Folder is unavailable in Flatpak. You can still extract files.")
    } else if present("SNAP") && present("SNAP_NAME") {
        Some("Open as Folder is unavailable in Snap. You can still extract files.")
    } else {
        None
    }
}

/// The Linux mount ID and its directory. A menu selection can be stale.
/// Always look up both in the current namespace before acting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MountKey {
    pub id: u64,
    pub path: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MountedArchive {
    pub key: MountKey,
    /// The archive's filename, or the mount point's name for an older helper.
    pub label: String,
}

impl MountKey {
    /// Check again after a menu or command has been waiting for a user.
    pub fn check(&self) -> io::Result<()> {
        if mounted_archives()?
            .iter()
            .any(|m| m.key.id == self.id && m.key.path.as_os_str() == self.path.as_os_str())
        {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::NotFound,
                "This archive folder is no longer mounted.",
            ))
        }
    }

    /// A normal unmount refuses a busy folder. Do not detach it forcibly.
    pub fn unmount(&self) -> io::Result<()> {
        self.check()?;
        let mut helper = Command::new("fusermount3")
            .arg("-u")
            .arg(&self.path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| io::Error::other(format!("Cannot run fusermount3. {error}")))?;
        let start = Instant::now();
        loop {
            match helper.try_wait() {
                Ok(Some(status)) if status.success() => return Ok(()),
                Ok(Some(_)) => {
                    return Err(io::Error::other(
                        "Cannot unmount the archive. Close files in the folder and try again.",
                    ));
                }
                Ok(None) if start.elapsed() < Duration::from_secs(10) => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                result => {
                    let _ = helper.kill();
                    let _ = helper.wait();
                    result?;
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "The file system did not finish unmounting.",
                    ));
                }
            }
        }
    }
}

/// Location of a label next to a mount. Only the helper writes this file.
pub fn label_path(point: &Path) -> PathBuf {
    let mut name = std::ffi::OsString::from(".");
    name.push(point.file_name().unwrap_or_default());
    name.push(".label");
    point.with_file_name(name)
}

fn label(point: &Path) -> Option<String> {
    let descriptor = rustix::fs::open(
        label_path(point),
        OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK,
        Mode::empty(),
    )
    .ok()?;
    let file = File::from(descriptor);
    let meta = file.metadata().ok()?;
    if !meta.is_file()
        || meta.uid() != geteuid().as_raw()
        || meta.mode() & 0o077 != 0
        || meta.len() > 1024
    {
        return None;
    }
    let mut name = String::new();
    file.take(1025).read_to_string(&mut name).ok()?;
    if name.is_empty()
        || name.len() > 1024
        || name.contains('/')
        || name.chars().any(char::is_control)
    {
        return None;
    }
    Some(name)
}

/// A directory belonging to this user, with no access for other users.
pub fn check_private_directory(path: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_dir()
        || metadata.uid() != geteuid().as_raw()
        || metadata.mode() & 0o777 != 0o700
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "expected a private directory owned by the current user (mode 0700)",
        ));
    }
    Ok(())
}

pub fn mount_directory(runtime: &Path) -> io::Result<PathBuf> {
    if !runtime.is_absolute() {
        return Err(io::Error::other("XDG_RUNTIME_DIR must be an absolute path"));
    }
    check_private_directory(runtime)?;
    let holder = runtime.canonicalize()?.join("arcforge");
    if holder
        .as_os_str()
        .as_encoded_bytes()
        .iter()
        .any(u8::is_ascii_control)
    {
        return Err(io::Error::other(
            "XDG_RUNTIME_DIR contains a control character",
        ));
    }
    Ok(holder)
}

/// List live ArcForge mounts without touching the root of any mounted folder.
pub fn mounted_archives() -> io::Result<Vec<MountedArchive>> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").ok_or_else(|| {
        io::Error::other("Set XDG_RUNTIME_DIR to your private session directory.")
    })?;
    let holder = mount_directory(Path::new(&runtime))?;
    match check_private_directory(&holder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        other => other?,
    }
    let table = BufReader::new(File::open("/proc/self/mountinfo")?);
    let mut result = Vec::new();
    for (name, id) in folders(table, &holder, geteuid().as_raw())? {
        let path = holder.join(&name);
        result.push(MountedArchive {
            label: label(&path).unwrap_or(name),
            key: MountKey { id, path },
        });
    }
    result.sort_by(|a, b| a.label.cmp(&b.label));
    Ok(result)
}

// Linux escapes spaces and backslashes in mountinfo. Control characters
// cannot occur in a mount directory created by this helper.
fn folders(input: impl BufRead, holder: &Path, uid: u32) -> io::Result<BTreeMap<String, u64>> {
    let mut prefix = Vec::new();
    for &byte in holder.as_os_str().as_encoded_bytes() {
        match byte {
            b' ' => prefix.extend_from_slice(br"\040"),
            b'\\' => prefix.extend_from_slice(br"\134"),
            _ => prefix.push(byte),
        }
    }
    prefix.push(b'/');
    let owner = format!("user_id={uid}");
    let mut seen = std::collections::BTreeSet::new();
    let mut found = BTreeMap::new();
    for line in input.split(b'\n') {
        let line = line?;
        let mut fields = line.split(|&v| v == b' ');
        let id = fields.next();
        let root = fields.nth(2);
        let Some(name) = fields
            .next()
            .and_then(|path| path.strip_prefix(prefix.as_slice()))
        else {
            continue;
        };
        let Some(suffix) = name.strip_prefix(b"archive-") else {
            continue;
        };
        if suffix.len() != 6 || !suffix.iter().all(u8::is_ascii_alphanumeric) {
            continue;
        }
        let name = String::from_utf8_lossy(name).into_owned();
        // Another mount on top makes this path ambiguous.
        if !seen.insert(name.clone()) {
            found.remove(&name);
            continue;
        }
        let ro = fields
            .next()
            .is_some_and(|options| options.split(|&b| b == b',').any(|o| o == b"ro"));
        if root != Some(b"/")
            || !ro
            || !fields.any(|f| f == b"-")
            || fields.next() != Some(b"fuse.arcforge")
            || fields.next() != Some(b"arcforge")
            || !fields
                .next()
                .is_some_and(|options| options.split(|&b| b == b',').any(|o| o == owner.as_bytes()))
        {
            continue;
        }
        if let Some(id) = id
            .and_then(|t| std::str::from_utf8(t).ok())
            .and_then(|s| s.parse().ok())
        {
            found.insert(name, id);
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENTRY: &str = r"43 27 0:46 / /run/a\040b\134c/arcforge/archive-aB123x ro,nosuid,nodev,noexec shared:2 - fuse.arcforge arcforge rw,user_id=71,group_id=72";

    fn table(line: &str) -> BTreeMap<String, u64> {
        folders(line.as_bytes(), Path::new(r"/run/a b\c/arcforge"), 71).unwrap()
    }

    #[test]
    fn only_list_mounts_from_the_private_holder_in_this_namespace() {
        assert_eq!(
            table(ENTRY),
            BTreeMap::from([("archive-aB123x".into(), 43)])
        );
        for change in [
            ENTRY.replace("ro,", "rw,"),
            ENTRY.replace(" / /run", " /inner /run"),
            ENTRY.replace("user_id=71", "user_id=710"),
            ENTRY.replace("fuse.arcforge", "fuse.other"),
            ENTRY.replace(" arcforge rw", " other rw"),
            ENTRY.replace("arcforge/", "arcforge2/"),
            ENTRY.replace("aB123x", "aB123x/inner"),
            ENTRY.replace("aB123x", ".."),
            ENTRY.replace("43 27", "x 27"),
        ] {
            assert!(table(&change).is_empty(), "{change}");
        }
    }

    #[test]
    fn ignore_stacked_mounts_even_if_one_layer_is_an_archive() {
        let layer = ENTRY.replace("fuse.arcforge", "ext4");
        for text in [format!("{ENTRY}\n{layer}"), format!("{layer}\n{ENTRY}")] {
            assert!(table(&text).is_empty());
        }
    }
}
