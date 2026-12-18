use std::ffi::OsString;
use std::fs;
use std::io::{self, Read as _, Write as _};
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

use arcforge_core::archive::{ArchiveError, FilenamePolicy};
use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
use cap_std::ambient_authority;
use cap_std::fs::{
    Dir, MetadataExt as _, OpenOptions, OpenOptionsExt as _, Permissions, PermissionsExt as _,
};
use rustix::fs::{OFlags, RenameFlags, renameat_with};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const VERSION: u8 = 1;
const MAX_DESCRIPTOR: u64 = 2 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Descriptor {
    version: u8,
    source: Vec<u8>,
    pub stamp: SourceStamp,
    pub policy: FilenamePolicy,
    pub revision: String,
}

impl Descriptor {
    pub(super) fn new(
        source: PathBuf,
        stamp: SourceStamp,
        policy: FilenamePolicy,
        revision: String,
    ) -> Self {
        Self {
            version: VERSION,
            source: source.as_os_str().as_bytes().to_vec(),
            stamp,
            policy,
            revision,
        }
    }

    pub(super) fn save(&self, directory: &Path) -> io::Result<PathBuf> {
        let directory = fs::canonicalize(directory)?;
        verify_mc_path(&directory)?;
        let dir = private_directory(&directory)?;
        let bytes = serde_json::to_vec(self).map_err(io::Error::other)?;
        if bytes.len() as u64 > MAX_DESCRIPTOR {
            return Err(io::Error::other("the prepared view exceeds 2 MiB"));
        }
        let leaf = filename(&bytes);
        let mut random = [0; 16];
        getrandom::fill(&mut random).map_err(io::Error::other)?;
        let stage = format!(".arcforge-view-{:032x}.tmp", u128::from_ne_bytes(random));
        let mut options = OpenOptions::new();
        options
            .write(true)
            .create_new(true)
            .mode(0o600)
            .follow(FollowSymlinks::No);
        let mut file = dir.open_with(&stage, &options)?;
        let published = (|| {
            file.write_all(&bytes)?;
            file.set_permissions(Permissions::from_mode(0o400))?;
            file.sync_all()?;
            verify_directory_name(&directory, &dir)?;
            match renameat_with(&dir, &stage, &dir, &leaf, RenameFlags::NOREPLACE) {
                Ok(()) => {}
                Err(rustix::io::Errno::EXIST) => {
                    if read(&dir, Path::new(&leaf))? != bytes {
                        return Err(io::Error::other(
                            "a different file already has the prepared view name",
                        ));
                    }
                }
                Err(error) => return Err(error.into()),
            }
            dir.open(".")?.sync_all()
        })();
        let removed = dir.remove_file(stage);
        published?;
        match removed {
            Ok(()) => {
                dir.open(".")?.sync_all()?;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        verify_directory_name(&directory, &dir)?;
        if read(&dir, Path::new(&leaf))? != bytes {
            return Err(io::Error::other("the published descriptor changed"));
        }
        verify_directory_name(&directory, &dir)?;
        Ok(directory.join(leaf))
    }

    pub(super) fn load(path: &Path) -> io::Result<(Self, PathBuf)> {
        let invalid =
            || io::Error::other("open the original private descriptor from mc prepare-view");
        if !path.is_absolute() {
            return Err(invalid());
        }
        let dir = private_directory(path.parent().ok_or_else(invalid)?)?;
        let leaf = path
            .file_name()
            .and_then(|value| value.to_str())
            .ok_or_else(invalid)?;
        let bytes = read(&dir, Path::new(leaf))?;
        if leaf != filename(&bytes) {
            return Err(invalid());
        }
        let descriptor: Self = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
        descriptor.policy.validate().map_err(io::Error::other)?;
        let source = PathBuf::from(OsString::from_vec(descriptor.source.clone()));
        if descriptor.version != VERSION || !source.is_absolute() || descriptor.source.contains(&0)
        {
            return Err(invalid());
        }
        Ok((descriptor, source))
    }
}

pub(super) fn verify_mc_path(path: &Path) -> io::Result<()> {
    if path.to_str().is_some_and(|path| {
        !path.chars().any(char::is_control)
            && !path
                .split('/')
                .any(|component| component.starts_with("#enc:"))
    }) {
        Ok(())
    } else {
        Err(io::Error::other(
            "the prepared view path is not representable as a Midnight Commander path",
        ))
    }
}

pub(super) fn private_directory(path: &Path) -> io::Result<Dir> {
    let dir = Dir::open_ambient_dir(path, ambient_authority())?;
    super::super::report::verify_directory(&dir, 0o077)?;
    #[cfg(target_os = "macos")]
    if arcforge_platform_fs::has_extended_acl(&dir)? {
        return Err(io::Error::other(
            "the prepared view directory must not have an extended ACL",
        ));
    }
    Ok(dir)
}

fn verify_directory_name(path: &Path, held: &Dir) -> io::Result<()> {
    let expected = held.dir_metadata()?;
    let named = private_directory(path)?.dir_metadata()?;
    if named.dev() != expected.dev() || named.ino() != expected.ino() {
        return Err(io::Error::other("the prepared view directory changed"));
    }
    Ok(())
}

fn read(dir: &Dir, leaf: &Path) -> io::Result<Vec<u8>> {
    let mut options = OpenOptions::new();
    options
        .read(true)
        .follow(FollowSymlinks::No)
        .custom_flags(OFlags::NONBLOCK.bits() as i32);
    let file = dir.open_with(leaf, &options)?;
    let metadata = file.metadata()?;
    if !metadata.is_file()
        || metadata.uid() != rustix::process::geteuid().as_raw()
        || metadata.nlink() != 1
        || metadata.mode() & 0o7777 != 0o400
    {
        return Err(io::Error::other(
            "the prepared view must be an owned mode-0400 file with one link",
        ));
    }
    #[cfg(target_os = "macos")]
    if arcforge_platform_fs::has_extended_acl(&file)? {
        return Err(io::Error::other(
            "the prepared view must not have an extended ACL",
        ));
    }
    let mut bytes = Vec::new();
    file.take(MAX_DESCRIPTOR + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_DESCRIPTOR {
        return Err(io::Error::other("the prepared view exceeds 2 MiB"));
    }
    Ok(bytes)
}

/// What `mc prune-views` did in one directory.
pub(super) struct Pruned {
    pub removed: usize,
    pub kept: usize,
}

/// Removes prepared views whose archive is gone or has changed, or every
/// prepared view with `all`. A view whose archive changed can no longer
/// be opened, so it only takes space. Files that are not intact views of
/// this user keep their bytes: they are counted as kept.
pub(super) fn prune(directory: &Path, all: bool) -> io::Result<Pruned> {
    let directory = fs::canonicalize(directory)?;
    let dir = private_directory(&directory)?;
    let mut pruned = Pruned {
        removed: 0,
        kept: 0,
    };
    for entry in dir.entries()? {
        let name = entry?.file_name();
        let Some(leaf) = name.to_str().filter(|leaf| is_view_name(leaf)) else {
            continue;
        };
        let stale = Descriptor::load(&directory.join(leaf))
            .is_ok_and(|(view, source)| all || view.stamp.verify(&source).is_err());
        if stale {
            verify_directory_name(&directory, &dir)?;
            dir.remove_file(leaf)?;
            pruned.removed += 1;
        } else {
            pruned.kept += 1;
        }
    }
    if pruned.removed > 0 {
        dir.open(".")?.sync_all()?;
    }
    Ok(pruned)
}

fn is_view_name(leaf: &str) -> bool {
    leaf.strip_prefix(&format!("arcforge-v{VERSION}-"))
        .and_then(|rest| rest.strip_suffix(".afview"))
        .is_some_and(|digest| {
            digest.len() == 64
                && digest
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        })
}

fn filename(bytes: &[u8]) -> String {
    format!("arcforge-v{VERSION}-{:x}.afview", Sha256::digest(bytes))
}

#[derive(PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SourceStamp {
    device: u64,
    inode: u64,
    size: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl SourceStamp {
    pub(super) fn read(path: &Path) -> io::Result<Self> {
        let metadata = fs::symlink_metadata(path)?;
        if !metadata.is_file() {
            return Err(io::Error::other(
                "the prepared source must be a regular file",
            ));
        }
        Ok(Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            size: metadata.size(),
            modified: (metadata.mtime(), metadata.mtime_nsec()),
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        })
    }

    pub(super) fn verify(&self, path: &Path) -> Result<(), ArchiveError> {
        if Self::read(path).is_ok_and(|observed| observed == *self) {
            Ok(())
        } else {
            Err(ArchiveError::SourceChanged)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_replacement_directory_does_not_verify_as_the_held_view_root() {
        let base = tempfile::tempdir().unwrap();
        let name = base.path().join("view");
        let moved = base.path().join("moved");
        fs::create_dir(&name).unwrap();
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(&name, fs::Permissions::from_mode(0o700)).unwrap();
        let held = private_directory(&name).unwrap();
        verify_directory_name(&name, &held).unwrap();
        fs::rename(&name, moved).unwrap();
        fs::create_dir(&name).unwrap();
        fs::set_permissions(&name, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(verify_directory_name(&name, &held).is_err());
        assert_eq!(fs::read_dir(name).unwrap().count(), 0);
    }
}
