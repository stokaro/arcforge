//! A save-completion notice from a cooperating editor. A notice identifies
//! one owned copy and the exact version the editor finished writing.

use std::io::{self, Read as _, Write as _};
use std::path::{Component, Path};

use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt as _};
use cap_std::fs::{Dir, OpenOptions};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::{
    EditorCopy, InputStamp, check_regular, modified_nanos, open_folder, open_regular_at,
    read_stamp, read_version, same_stamp,
};
use crate::archive::temporary::copy::{CopyRecord, PAYLOAD_DIR, RECORD_FILE};
use crate::archive::temporary::scan::session_id;
use crate::archive::temporary::session::{
    APPLICATION, COPY_PREFIX, LOCK_FILE, MARKER_FILE, Marker,
};
use crate::archive::temporary::{RECORD_FORMAT, ScanLimits, Session, hex, private, recovery_root};
use crate::archive::{ArchiveError, CancellationToken};

const RECEIPT_FILE: &str = "editor-saved.json";
const RECEIPT_LOCK: &str = "editor-saved.lock";
const RECEIPT_BYTES: u64 = 2048;

#[derive(Debug, Deserialize, Eq, PartialEq, Serialize)]
struct VersionKey {
    size: u64,
    modified: Option<u64>,
    identity: (u64, [u8; 16]),
    change_time: (i64, i64),
}

impl VersionKey {
    fn new(stamp: InputStamp, metadata: &std::fs::Metadata) -> Option<Self> {
        Some(Self {
            size: metadata.len(),
            modified: modified_nanos(metadata),
            identity: stamp.review_identity(),
            change_time: stamp.change_time?,
        })
    }
}

#[derive(Deserialize, Serialize)]
struct Receipt {
    binding: String,
    version: VersionKey,
    digest: [u8; 32],
}

pub(in crate::archive::temporary) fn completion_binding(relative: &Path) -> String {
    let mut digest = Sha256::new();
    for component in relative.components() {
        digest.update(component.as_os_str().as_encoded_bytes());
        digest.update([0]);
    }
    hex(&digest.finalize())
}

impl EditorCopy {
    pub(super) fn completion_digest(
        &self,
        stamp: InputStamp,
        metadata: &std::fs::Metadata,
    ) -> Option<[u8; 32]> {
        let binding = self.completion_binding.as_deref()?;
        let Component::Normal(folder) = self.payload.components().next()? else {
            return None;
        };
        let copy = open_folder(self.session.dir().ok()?.as_ref(), folder).ok()?;
        let receipt: Receipt = read_json(&copy, RECEIPT_FILE, RECEIPT_BYTES).ok()?;
        (receipt.binding == binding
            && VersionKey::new(stamp, metadata).as_ref() == Some(&receipt.version))
        .then_some(receipt.digest)
    }
}

/// Record a completed save with the digest of the bytes the editor wrote.
/// Ordinary paths, abandoned copies, and stale versions return false.
pub fn record_editor_save(
    path: &Path,
    saved_digest: [u8; 32],
    cancel: &CancellationToken,
) -> Result<bool, ArchiveError> {
    let path = std::path::absolute(path)?;
    let root = recovery_root()?;
    let alias = root.file_name().map(|name| std::env::temp_dir().join(name));
    let relative = path.strip_prefix(&root).ok().or_else(|| {
        alias
            .as_deref()
            .and_then(|alias| path.strip_prefix(alias).ok())
    });
    match relative {
        Some(relative) => record_in_root(&root, relative, saved_digest, cancel),
        None => Ok(false),
    }
}

impl Session {
    /// Record a successful editor save through the owning session, for
    /// callers that start sessions in a different recovery root.
    pub fn record_editor_save(
        &self,
        path: &Path,
        saved_digest: [u8; 32],
        cancel: &CancellationToken,
    ) -> Result<bool, ArchiveError> {
        if !path.starts_with(self.path()) {
            return Ok(false);
        }
        let relative = path
            .strip_prefix(self.root())
            .map_err(|error| ArchiveError::Io(error.to_string()))?;
        record_in_root(self.root(), relative, saved_digest, cancel)
    }
}

fn record_in_root(
    root: &Path,
    relative: &Path,
    saved_digest: [u8; 32],
    cancel: &CancellationToken,
) -> Result<bool, ArchiveError> {
    cancel.check()?;
    let mut components = relative.components();
    let (Some(Component::Normal(session_name)), Some(Component::Normal(copy_name))) =
        (components.next(), components.next())
    else {
        return Ok(false);
    };
    let Some(id) = session_name.to_str().and_then(session_id) else {
        return Ok(false);
    };
    let numeric_copy = copy_name
        .to_str()
        .and_then(|name| name.strip_prefix(COPY_PREFIX))
        .and_then(|number| number.parse::<u64>().ok());
    let payload = components.as_path();
    if numeric_copy.is_none()
        || components.next() != Some(Component::Normal(PAYLOAD_DIR.as_ref()))
        || components.as_path().as_os_str().is_empty()
        || relative
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Ok(false);
    }

    let root_dir = private::open_root(root).map_err(|error| ArchiveError::Io(error.to_string()))?;
    let Some(session) = owned_folder(&root_dir, session_name)? else {
        return Ok(false);
    };
    let Some(copy) = owned_folder(&session, copy_name)? else {
        return Ok(false);
    };
    let limit = ScanLimits::default().record_bytes;
    let Some(marker): Option<Marker> = absent(read_json(&session, MARKER_FILE, limit))? else {
        return Ok(false);
    };
    if marker.format != RECORD_FORMAT
        || marker.application != APPLICATION
        || marker.session != id
        || marker.user != private::current_user()?
    {
        return Ok(false);
    }
    let Some(lock) = absent(open_regular_at(&session, Path::new(LOCK_FILE)))? else {
        return Ok(false);
    };
    match lock.try_lock() {
        Err(std::fs::TryLockError::WouldBlock) => {}
        Ok(()) => return Ok(false),
        Err(error) => return Err(ArchiveError::Io(error.to_string())),
    }

    let Some(record): Option<CopyRecord> = absent(read_json(&copy, RECORD_FILE, limit))? else {
        return Ok(false);
    };
    let binding = completion_binding(relative);
    if record.format != RECORD_FORMAT
        || record.retained
        || record.completion_binding.as_deref() != Some(&binding)
    {
        return Ok(false);
    }
    let Some(mut file) = absent(open_regular_at(&copy, payload))? else {
        return Ok(false);
    };
    let metadata = file.metadata()?;
    let stamp = InputStamp::from_file(
        &file,
        &cap_std::fs::Metadata::from_just_metadata(metadata.clone()),
    )?;
    let Some(version) = VersionKey::new(stamp, &metadata) else {
        return Err(ArchiveError::Unsupported(
            "The filesystem could not identify this saved version. Approve the change in ArcForge."
                .into(),
        ));
    };
    let Some(digest) = read_version(
        &mut file,
        version.size,
        &mut io::sink(),
        cancel,
        &mut |_| {},
    )?
    else {
        return Ok(false);
    };
    if digest != saved_digest {
        return Ok(false);
    }
    // Keep an older hook from replacing a newer receipt between this final
    // name check and the atomic publication.
    let _publication = lock_receipt(&copy, cancel)?;
    let Some(named) = absent(open_regular_at(&copy, payload))? else {
        return Ok(false);
    };
    if !same_stamp(stamp, read_stamp(&file)?) || !same_stamp(stamp, read_stamp(&named)?) {
        return Ok(false);
    }
    cancel.check()?;
    write_receipt(
        &copy,
        &Receipt {
            binding,
            version,
            digest,
        },
    )?;
    Ok(true)
}

fn lock_receipt(dir: &Dir, cancel: &CancellationToken) -> Result<std::fs::File, ArchiveError> {
    let file = dir.open_with(
        RECEIPT_LOCK,
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .follow(FollowSymlinks::No),
    )?;
    check_regular(&file.metadata()?)?;
    let file = file.into_std();
    loop {
        cancel.check()?;
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(std::fs::TryLockError::WouldBlock) => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(error) => return Err(ArchiveError::Io(error.to_string())),
        }
    }
}

fn absent<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn owned_folder(root: &Dir, name: &std::ffi::OsStr) -> io::Result<Option<Dir>> {
    let Some(folder) = absent(open_folder(root, name))? else {
        return Ok(None);
    };
    Ok(private::owned(&folder)?.then_some(folder))
}

fn read_json<T: serde::de::DeserializeOwned>(dir: &Dir, name: &str, limit: u64) -> io::Result<T> {
    let mut bytes = Vec::new();
    open_regular_at(dir, Path::new(name))?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::other("the editor save record is too large"));
    }
    serde_json::from_slice(&bytes).map_err(io::Error::other)
}

fn write_receipt(dir: &Dir, receipt: &Receipt) -> io::Result<()> {
    let bytes = serde_json::to_vec(receipt).map_err(io::Error::other)?;
    let mut nonce = [0; 16];
    getrandom::fill(&mut nonce).map_err(io::Error::other)?;
    let name = format!(".editor-saved-{}", hex(&nonce));
    let mut file = dir.open_with(
        &name,
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .follow(FollowSymlinks::No),
    )?;
    let written = file
        .write_all(&bytes)
        .and_then(|()| crate::durable::sync_all(&file));
    drop(file);
    if let Err(error) = written.and_then(|()| dir.rename(&name, dir, RECEIPT_FILE)) {
        let _ = dir.remove_file(&name);
        return Err(error);
    }
    Ok(())
}
