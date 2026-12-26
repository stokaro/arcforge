//! What files have that no new archive keeps: extended attributes, access
//! lists, and an owner other than the user.

use std::path::Path;

use super::{ArchiveError, CancellationToken};

/// What at least one of the files has.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct InputExtras {
    /// Extended attributes that a user or a program gave them. On macOS
    /// these are Finder tags, comments and resource forks.
    pub attributes: bool,
    /// POSIX access lists, on Linux.
    pub access_lists: bool,
    /// They belong to somebody else.
    pub other_owner: bool,
}

impl InputExtras {
    /// Look at `files` until one of each is found. A file that cannot be
    /// read says nothing here: the plan has it with its reason.
    pub fn of<'a>(
        files: impl IntoIterator<Item = &'a Path>,
        cancel: &CancellationToken,
    ) -> Result<Self, ArchiveError> {
        let mut found = Self::default();
        for file in files {
            cancel.check()?;
            if found.is_complete() {
                break;
            }
            found.look_at(file);
        }
        Ok(found)
    }

    fn is_complete(self) -> bool {
        let lists = self.access_lists || !cfg!(target_os = "linux");
        !cfg!(any(target_os = "macos", target_os = "linux"))
            || self.attributes && self.other_owner && lists
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    fn look_at(&mut self, file: &Path) {
        use std::os::unix::fs::MetadataExt as _;
        if let Ok(metadata) = std::fs::symlink_metadata(file) {
            self.other_owner |= metadata.uid() != rustix::process::geteuid().as_raw();
        }
        for name in attribute_names(file) {
            self.attributes |= is_the_users(&name);
            self.access_lists |= name.starts_with(b"system.posix_acl_");
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    fn look_at(&mut self, _file: &Path) {}
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn attribute_names(file: &Path) -> Vec<Vec<u8>> {
    let read = || -> std::io::Result<Vec<u8>> {
        // Another program can add one between the two calls.
        let mut list = vec![0_u8; rustix::fs::llistxattr_query(file)? + 256];
        let length = rustix::fs::llistxattr(file, &mut list[..])?;
        list.truncate(length);
        Ok(list)
    };
    let names = read().unwrap_or_default();
    names
        .split(|byte| *byte == 0)
        .filter(|name| !name.is_empty())
        .map(<[u8]>::to_vec)
        .collect()
}

/// Whether a user would miss it. The system marks nearly every file with
/// where it came from and when it was opened.
#[cfg(target_os = "macos")]
fn is_the_users(name: &[u8]) -> bool {
    !name.starts_with(b"com.apple.")
        || matches!(
            name,
            b"com.apple.ResourceFork"
                | b"com.apple.FinderInfo"
                | b"com.apple.metadata:_kMDItemUserTags"
                | b"com.apple.metadata:kMDItemFinderComment"
        )
}

#[cfg(target_os = "linux")]
fn is_the_users(name: &[u8]) -> bool {
    name.starts_with(b"user.") && !name.starts_with(b"user.xdg.")
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests {
    use super::*;

    fn extras(files: &[&Path]) -> InputExtras {
        InputExtras::of(files.iter().copied(), &CancellationToken::new()).unwrap()
    }

    #[test]
    fn only_what_a_user_gave_a_file_counts() {
        let folder =
            std::env::temp_dir().join(format!("arcforge-input-extras-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let [plain, tagged] = ["plain.txt", "tagged.txt"].map(|name| folder.join(name));
        for file in [&plain, &tagged] {
            std::fs::write(file, b"text").unwrap();
        }
        let set = |file: &Path, name: &str| {
            rustix::fs::setxattr(file, name, b"value", rustix::fs::XattrFlags::empty())
        };
        let (system, own) = if cfg!(target_os = "macos") {
            ("com.apple.quarantine", "com.apple.ResourceFork")
        } else {
            ("user.xdg.origin.url", "user.note")
        };
        // Some file systems have no extended attributes.
        if set(&plain, system).is_ok() {
            assert_eq!(extras(&[&plain]), InputExtras::default());
            set(&tagged, own).unwrap();
            let found = extras(&[&plain, &tagged]);
            assert!(found.attributes && !found.other_owner && !found.access_lists);
        }
        let missing = folder.join("missing");
        assert_eq!(extras(&[&missing]), InputExtras::default());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_file_of_the_system_belongs_to_somebody_else() {
        if !rustix::process::geteuid().is_root() {
            assert!(extras(&[Path::new("/etc")]).other_owner);
        }
    }
}
