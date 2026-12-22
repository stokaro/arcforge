//! The archive behind a volume, wherever the user moves it.

use std::fs::{File, Metadata};
use std::io;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// An open file. It is still the same one under another name, in another
/// folder and in the Trash, as a disk image is for macOS.
pub struct Pin {
    file: File,
    first: Metadata,
}

impl Pin {
    pub fn new(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        let first = file.metadata()?;
        if !first.is_file() {
            return Err(io::Error::other("Select an archive file."));
        }
        Ok(Self { file, first })
    }

    fn same(&self, now: &Metadata) -> bool {
        let facts = |file: &Metadata| {
            let modified = (file.mtime(), file.mtime_nsec());
            (file.dev(), file.ino(), file.len(), modified)
        };
        now.nlink() > 0 && facts(now) == facts(&self.first)
    }

    /// Where the file is now. None if somebody changed or deleted it.
    pub fn path(&self) -> Option<PathBuf> {
        if !self.same(&self.file.metadata().ok()?) {
            return None;
        }
        let path = rustix::fs::getpath(&self.file).ok()?;
        let path = PathBuf::from(std::ffi::OsString::from_vec(path.into_bytes()));
        self.is_at(&path).then_some(path)
    }

    /// Whether this name leads to the unchanged file.
    pub fn is_at(&self, path: &Path) -> bool {
        std::fs::metadata(path).is_ok_and(|now| self.same(&now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_file_is_found_after_a_move_but_not_after_a_change() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().canonicalize().unwrap();
        let [first, second] = ["First.zip", "Second.zip"].map(|name| folder.join(name));
        fs::write(&first, b"archive").unwrap();
        let pin = Pin::new(&first).unwrap();
        assert_eq!(pin.path().as_ref(), Some(&first));
        fs::rename(&first, &second).unwrap();
        assert_eq!(pin.path().as_ref(), Some(&second));
        // Another file under the old name is not the archive.
        fs::write(&first, b"archive").unwrap();
        assert!(!pin.is_at(&first));
        fs::create_dir(folder.join("Later")).unwrap();
        let third = folder.join("Later/Third.zip");
        fs::rename(&second, &third).unwrap();
        assert_eq!(pin.path().as_ref(), Some(&third));
        fs::write(&third, b"another").unwrap();
        assert_eq!(pin.path(), None);

        let pin = Pin::new(&first).unwrap();
        fs::remove_file(&first).unwrap();
        assert_eq!(pin.path(), None);
        assert!(Pin::new(&folder).is_err());
    }
}
