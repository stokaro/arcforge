//! Moving and renaming the archive file itself (#141), not entries inside
//! it. On one volume the file is renamed. Across volumes it is copied next
//! to the destination, the copy is compared with the source byte for byte,
//! and only then is it put in place and the source removed. A failure or a
//! cancellation before that point keeps the source where it was.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use sha2::{Digest, Sha256};

use super::destination::DestinationParent;
use super::folder::{self, ReplacementFolder};
use super::provider::CarriedMark;
use super::{ArchiveError, CancellationToken};

/// Bytes read at a time while comparing a copy with its source.
const CHUNK: usize = 1024 * 1024;

/// Where the file went.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MovedFile {
    pub path: PathBuf,
    /// The destination is on another volume, so the file was copied and
    /// verified rather than renamed.
    pub copied: bool,
    /// The verified copy is in place but the source could not be removed;
    /// the reason, for the user to remove it themselves.
    pub source_kept: Option<String>,
}

/// Move the file at `source` to `destination`, a full path including the
/// new name. An existing destination is replaced only when `replace` is
/// set, after the user confirmed it; a folder is never replaced.
pub fn move_file(
    source: &Path,
    destination: &Path,
    replace: bool,
    cancel: &CancellationToken,
) -> Result<MovedFile, ArchiveError> {
    super::capabilities::require_editing()?;
    cancel.check()?;
    let metadata = fs::symlink_metadata(source).map_err(|error| io_error("the archive", &error))?;
    if !metadata.is_file() {
        return Err(ArchiveError::InvalidDestination(
            "only a regular archive file can be moved".into(),
        ));
    }
    let folder = destination
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .ok_or_else(|| ArchiveError::InvalidDestination("the destination has no folder".into()))?;
    if !folder.is_dir() {
        return Err(ArchiveError::InvalidDestination(format!(
            "the folder {} is not there",
            folder.display()
        )));
    }
    if same_file(source, destination) {
        return Err(ArchiveError::InvalidDestination(
            "the archive is already there".into(),
        ));
    }
    match fs::symlink_metadata(destination) {
        Ok(existing) if existing.is_dir() => {
            return Err(ArchiveError::DestinationExists(format!(
                "{} is a folder",
                destination.display()
            )));
        }
        Ok(_) if !replace => {
            return Err(ArchiveError::DestinationExists(
                destination.display().to_string(),
            ));
        }
        Ok(_) | Err(_) => {}
    }
    match fs::rename(source, destination) {
        Ok(()) => Ok(MovedFile {
            path: destination.to_owned(),
            copied: false,
            source_kept: None,
        }),
        Err(error) if crosses_devices(&error) => {
            copy_then_remove(source, destination, &metadata, replace, cancel)
        }
        Err(error) if folder::not_granted(&error) => Err(folder::needed(folder)),
        Err(error) => Err(io_error("the archive could not be moved", &error)),
    }
}

fn crosses_devices(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::CrossesDevices
        // ERROR_NOT_SAME_DEVICE, for Windows builds whose standard library
        // reports it without the kind.
        || (cfg!(windows) && error.raw_os_error() == Some(17))
}

fn same_file(left: &Path, right: &Path) -> bool {
    match (left.canonicalize(), right.canonicalize()) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

fn copy_then_remove(
    source: &Path,
    destination: &Path,
    metadata: &fs::Metadata,
    replace: bool,
    cancel: &CancellationToken,
) -> Result<MovedFile, ArchiveError> {
    let mut partial = partial_path(destination);
    // `fs::copy` keeps what the platform copies with a file: permissions,
    // and on macOS and Windows the extended attributes and streams that
    // hold the download mark.
    let mark = CarriedMark::at(source).unwrap_or_default();
    let mut copy = fs::copy(source, &partial);
    let elsewhere;
    if copy.as_ref().is_err_and(folder::not_granted) {
        let target = DestinationParent::open_file(destination, "choose a new name")?;
        elsewhere = ReplacementFolder::new(&target)?;
        partial = elsewhere.path().join("copy");
        copy = fs::copy(source, &partial);
    }
    let result = copy
        .map_err(|error| io_error("the archive could not be copied", &error))
        .and_then(|_| {
            if let Ok(modified) = metadata.modified() {
                set_modified(&partial, modified);
            }
            // The source is removed next. A network volume can report a
            // write error only now, and a power loss must not leave neither
            // the archive nor its copy, so the copy is flushed first.
            sync_copy(&partial).map_err(|error| {
                io_error(
                    "the copy could not be written to its volume, so the archive was kept",
                    &error,
                )
            })?;
            cancel.check()?;
            let copied = digest(&partial, cancel)?;
            let original = digest(source, cancel)?;
            if copied != original {
                return Err(ArchiveError::Io(
                    "the copy differs from the archive, so the archive was kept".into(),
                ));
            }
            // The source must still be the file that was copied.
            let now =
                fs::symlink_metadata(source).map_err(|error| io_error("the archive", &error))?;
            if now.len() != metadata.len() || now.modified().ok() != metadata.modified().ok() {
                return Err(ArchiveError::SourceChanged);
            }
            if !replace && fs::symlink_metadata(destination).is_ok() {
                return Err(ArchiveError::DestinationExists(
                    destination.display().to_string(),
                ));
            }
            fs::rename(&partial, destination)
                .map_err(|error| io_error("the copy could not be put in place", &error))?;
            mark.restore_at(destination).map_err(|error| {
                let _ = fs::remove_file(destination);
                io_error("the copy could not keep the download mark", &error)
            })
        });
    if let Err(error) = result {
        let _ = fs::remove_file(&partial);
        return Err(error);
    }
    // The rename must be on the volume before the original goes, or a power
    // loss could leave the copy only under its hidden name.
    let source_kept = match sync_folder(destination) {
        Ok(()) => fs::remove_file(source).err().map(|error| error.to_string()),
        Err(error) => Some(format!(
            "the copy's folder could not be flushed to its volume ({error})"
        )),
    };
    Ok(MovedFile {
        path: destination.to_owned(),
        copied: true,
        source_kept,
    })
}

/// Flush a file that `fs::copy` wrote.
pub(super) fn sync_copy(path: &Path) -> io::Result<()> {
    match fs::OpenOptions::new().write(true).open(path) {
        Ok(file) => crate::durable::sync_all(&file),
        // `fs::copy` keeps a read-only mode. A read handle flushes on
        // Unix; Windows needs write access, so such a copy is not
        // flushed there, as before.
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            if cfg!(unix) {
                fs::File::open(path).and_then(|file| crate::durable::sync_all(&file))
            } else {
                Ok(())
            }
        }
        Err(error) => Err(error),
    }
}

/// Flush the folder that holds `path`. A file system that cannot flush a
/// folder says `EINVAL` or `ENOTSUP`; nothing more can be done there, so
/// that counts as flushed. Windows has no folder flush through std, and
/// NTFS journals the rename.
pub(super) fn sync_folder(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use rustix::io::Errno;
        let folder = match path.parent() {
            Some(folder) if !folder.as_os_str().is_empty() => folder,
            _ => Path::new("."),
        };
        let opened = match fs::File::open(folder) {
            Err(error) if folder::not_granted(&error) => {
                folder::open(folder).map(cap_std::fs::Dir::into_std_file)
            }
            opened => opened,
        };
        match opened.and_then(|folder| crate::durable::sync_all(&folder)) {
            Err(error)
                if [Errno::INVAL, Errno::NOTSUP]
                    .iter()
                    .any(|refused| error.raw_os_error() == Some(refused.raw_os_error())) =>
            {
                Ok(())
            }
            result => result,
        }
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

/// A hidden name beside the destination for the copy in progress.
fn partial_path(destination: &Path) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let name = destination
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    destination.with_file_name(format!(
        ".{name}.arcforge-move-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ))
}

fn set_modified(path: &Path, modified: SystemTime) {
    if let Ok(file) = fs::OpenOptions::new().write(true).open(path) {
        let _ = file.set_modified(modified);
    }
}

fn digest(path: &Path, cancel: &CancellationToken) -> Result<[u8; 32], ArchiveError> {
    let mut file =
        super::source::open_regular(path).map_err(|error| io_error("the archive", &error))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; CHUNK];
    loop {
        cancel.check()?;
        let read = file
            .read(&mut buffer)
            .map_err(|error| io_error("the archive could not be read", &error))?;
        if read == 0 {
            return Ok(hasher.finalize().into());
        }
        hasher.update(&buffer[..read]);
    }
}

fn io_error(what: &str, error: &io::Error) -> ArchiveError {
    ArchiveError::Io(format!("{what}: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "arcforge-relocation-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_move_on_one_volume_renames_and_keeps_the_bytes() {
        let folder = Folder::new();
        let source = folder.0.join("report.zip");
        fs::write(&source, b"PK archive bytes").unwrap();
        fs::create_dir(folder.0.join("Documents")).unwrap();
        let destination = folder.0.join("Documents/report.zip");
        let moved = move_file(&source, &destination, false, &CancellationToken::new()).unwrap();
        assert_eq!(moved.path, destination);
        assert!(!moved.copied);
        assert!(!source.exists());
        assert_eq!(fs::read(&destination).unwrap(), b"PK archive bytes");
    }

    #[test]
    fn an_existing_file_is_replaced_only_when_confirmed_and_a_folder_never() {
        let folder = Folder::new();
        let source = folder.0.join("report.zip");
        let destination = folder.0.join("renamed.zip");
        fs::write(&source, b"new").unwrap();
        fs::write(&destination, b"old").unwrap();
        let cancel = CancellationToken::new();
        assert!(matches!(
            move_file(&source, &destination, false, &cancel),
            Err(ArchiveError::DestinationExists(_))
        ));
        assert_eq!(fs::read(&source).unwrap(), b"new", "the source stays");
        move_file(&source, &destination, true, &cancel).unwrap();
        assert_eq!(fs::read(&destination).unwrap(), b"new");

        let source = folder.0.join("other.zip");
        fs::write(&source, b"other").unwrap();
        let taken = folder.0.join("taken.zip");
        fs::create_dir(&taken).unwrap();
        assert!(move_file(&source, &taken, true, &cancel).is_err());
        assert!(source.exists());
    }

    #[test]
    fn a_move_onto_itself_or_into_a_missing_folder_changes_nothing() {
        let folder = Folder::new();
        let source = folder.0.join("report.zip");
        fs::write(&source, b"bytes").unwrap();
        let cancel = CancellationToken::new();
        assert!(move_file(&source, &source, true, &cancel).is_err());
        assert!(
            move_file(
                &source,
                &folder.0.join("missing/report.zip"),
                false,
                &cancel
            )
            .is_err()
        );
        let cancelled = CancellationToken::new();
        cancelled.cancel();
        assert!(matches!(
            move_file(&source, &folder.0.join("moved.zip"), false, &cancelled),
            Err(ArchiveError::Cancelled)
        ));
        assert_eq!(fs::read(&source).unwrap(), b"bytes");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_stop_before_verification_removes_the_stage_and_preserves_both_files() {
        let folder = Folder::new();
        let source = folder.0.join("report.zip");
        let destination = folder.0.join("copied.zip");
        fs::write(&source, b"source").unwrap();
        fs::write(&destination, b"previous").unwrap();
        let metadata = fs::symlink_metadata(&source).unwrap();
        let cancel = CancellationToken::new();
        // Enter the cross-volume branch directly. Its first cancellation
        // check follows the copy and flush, before publication.
        cancel.cancel();
        let result = copy_then_remove(&source, &destination, &metadata, true, &cancel);
        assert!(matches!(result, Err(ArchiveError::Cancelled)), "{result:?}");
        assert_eq!(fs::read(&source).unwrap(), b"source");
        assert_eq!(fs::read(&destination).unwrap(), b"previous");
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 2);
    }

    #[test]
    fn the_verified_copy_replaces_the_source_and_keeps_its_date() {
        // The cross-volume path, run on one volume.
        let folder = Folder::new();
        let source = folder.0.join("report.zip");
        let bytes: Vec<u8> = (0..3 * CHUNK + 17)
            .map(|index| (index % 251) as u8)
            .collect();
        fs::write(&source, &bytes).unwrap();
        let modified = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        set_modified(&source, modified);
        let metadata = fs::symlink_metadata(&source).unwrap();
        let destination = folder.0.join("copied.zip");
        let moved = copy_then_remove(
            &source,
            &destination,
            &metadata,
            false,
            &CancellationToken::new(),
        )
        .unwrap();
        assert!(moved.copied);
        assert_eq!(moved.source_kept, None);
        assert!(!source.exists());
        assert_eq!(fs::read(&destination).unwrap(), bytes);
        assert_eq!(
            fs::metadata(&destination).unwrap().modified().unwrap(),
            modified
        );
        let leftovers: Vec<_> = fs::read_dir(&folder.0)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .contains("arcforge-move")
            })
            .collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn a_read_only_archive_is_copied_and_flushed_with_its_mode() {
        let folder = Folder::new();
        let source = folder.0.join("report.zip");
        fs::write(&source, b"read-only bytes").unwrap();
        let mut permissions = fs::metadata(&source).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&source, permissions).unwrap();
        let metadata = fs::symlink_metadata(&source).unwrap();
        let destination = folder.0.join("copied.zip");
        let moved = copy_then_remove(
            &source,
            &destination,
            &metadata,
            false,
            &CancellationToken::new(),
        )
        .unwrap();
        assert!(moved.copied);
        assert_eq!(fs::read(&destination).unwrap(), b"read-only bytes");
        assert!(fs::metadata(&destination).unwrap().permissions().readonly());
        // Windows does not delete a read-only file, so the source stays
        // there and the move says so.
        if cfg!(unix) {
            assert_eq!(moved.source_kept, None);
        }
        for path in [&source, &destination] {
            if let Ok(metadata) = fs::metadata(path) {
                let mut permissions = metadata.permissions();
                #[allow(clippy::permissions_set_readonly_false)]
                permissions.set_readonly(false);
                let _ = fs::set_permissions(path, permissions);
            }
        }
    }

    #[test]
    fn a_source_changed_during_the_copy_is_kept_and_the_copy_removed() {
        let folder = Folder::new();
        let source = folder.0.join("report.zip");
        fs::write(&source, b"first").unwrap();
        let before = fs::symlink_metadata(&source).unwrap();
        fs::write(&source, b"second, longer").unwrap();
        let destination = folder.0.join("copied.zip");
        let result = copy_then_remove(
            &source,
            &destination,
            &before,
            false,
            &CancellationToken::new(),
        );
        assert!(
            matches!(result, Err(ArchiveError::SourceChanged)),
            "{result:?}"
        );
        assert_eq!(fs::read(&source).unwrap(), b"second, longer");
        assert!(!destination.exists());
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 1);
    }
}
