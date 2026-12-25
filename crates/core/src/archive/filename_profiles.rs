//! Explicit, metadata-bound filename decisions. No source paths or payloads are stored.
//!
//! The GUI supplies its per-user configuration path. Headless callers use only an
//! explicitly named profile; this module never discovers ambient preferences.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;
use std::fs::{self, File, TryLockError};
use std::io::{self, Read, Write};
use std::path::Path;

use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::OpenOptions;
use serde::{Deserialize, Serialize};

use super::destination::DestinationParent;
use super::provider::place_new;
use super::{
    ArchiveError, ArchiveSnapshot, CancellationToken, EntryId, FilenameChoice, FilenameEncoding,
    FilenamePolicy, NameCandidateId,
};

pub const FILENAME_PROFILE_SCHEMA_VERSION: u32 = 1;
pub const MAX_FILENAME_PROFILE_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_REMEMBERED_FILENAME_PROFILES: usize = 64;
pub const MAX_FILENAME_PROFILE_OVERRIDES: usize = 4096;
pub const FILENAME_PROFILE_RETENTION_SECONDS: u64 = 180 * 24 * 60 * 60;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", content = "detail", rename_all = "snake_case")]
pub enum FilenameProfileError {
    Io(String),
    Invalid(String),
    UnsupportedVersion(u32),
    Stale {
        expected_revision: String,
        actual_revision: String,
    },
    LimitExceeded(String),
    PrivateArchive,
    Busy,
    Changed,
    Exists,
    Cancelled,
}

impl fmt::Display for FilenameProfileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(message) => write!(f, "filename profile I/O failed: {message}"),
            Self::Invalid(message) => write!(f, "invalid filename profile: {message}"),
            Self::UnsupportedVersion(version) => write!(f, "unsupported filename profile version {version}"),
            Self::Stale { .. } => f.write_str("filename profile does not match this archive's verified metadata; choose names again"),
            Self::LimitExceeded(message) => write!(f, "filename profile limit exceeded: {message}"),
            Self::PrivateArchive => f.write_str("encrypted archive filename decisions remain session-only"),
            Self::Busy => f.write_str("another process is updating filename preferences; retry after it finishes"),
            Self::Changed => f.write_str("filename preferences changed during the update; retry with the current file"),
            Self::Exists => f.write_str("filename profile destination already exists"),
            Self::Cancelled => f.write_str("filename profile operation canceled"),
        }
    }
}

impl std::error::Error for FilenameProfileError {}

impl From<io::Error> for FilenameProfileError {
    fn from(error: io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

impl From<ArchiveError> for FilenameProfileError {
    fn from(error: ArchiveError) -> Self {
        match error {
            ArchiveError::Cancelled => Self::Cancelled,
            other => Self::Io(other.to_string()),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilenameSnapshotIdentity {
    pub provider: String,
    pub format: String,
    pub metadata_revision: String,
    pub entry_count: u64,
}

impl FilenameSnapshotIdentity {
    pub fn for_snapshot(snapshot: &ArchiveSnapshot) -> Self {
        Self {
            provider: snapshot.capabilities().provider.clone(),
            format: snapshot.capabilities().format.id.clone(),
            metadata_revision: snapshot.metadata_revision.clone(),
            entry_count: snapshot.entries.len() as u64,
        }
    }

    fn validate(&self) -> Result<(), FilenameProfileError> {
        let identifier = |value: &str| {
            !value.is_empty()
                && value.len() <= 128
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-._".contains(&byte))
        };
        if !identifier(&self.provider)
            || !identifier(&self.format)
            || self.metadata_revision.len() != 64
            || !self
                .metadata_revision
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        {
            return Err(FilenameProfileError::Invalid(
                "invalid snapshot identity".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfileChoice {
    encoding: Option<String>,
    recovery: bool,
    representation: Option<String>,
}

impl From<FilenameChoice> for ProfileChoice {
    fn from(choice: FilenameChoice) -> Self {
        Self {
            encoding: choice.encoding.map(|encoding| encoding.as_str().to_owned()),
            recovery: choice.recovery,
            representation: choice.representation.map(|value| value.to_string()),
        }
    }
}

impl ProfileChoice {
    fn decode(&self) -> Result<FilenameChoice, FilenameProfileError> {
        let encoding = self
            .encoding
            .as_ref()
            .map(|value| {
                FilenameEncoding::parse(value)
                    .ok_or_else(|| FilenameProfileError::Invalid("unknown filename codec".into()))
            })
            .transpose()?;
        let representation = self
            .representation
            .as_ref()
            .map(|value| {
                NameCandidateId::parse(value).ok_or_else(|| {
                    FilenameProfileError::Invalid("unknown filename representation".into())
                })
            })
            .transpose()?;
        Ok(FilenameChoice {
            encoding,
            recovery: self.recovery,
            representation,
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfileEntry {
    entry_id: EntryId,
    choice: ProfileChoice,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilenameProfile {
    pub schema_version: u32,
    kind: String,
    pub identity: FilenameSnapshotIdentity,
    pub remembered_at_unix_seconds: u64,
    archive: ProfileChoice,
    entries: Vec<ProfileEntry>,
}

impl FilenameProfile {
    pub fn from_snapshot(
        snapshot: &ArchiveSnapshot,
        now: u64,
    ) -> Result<Self, FilenameProfileError> {
        if private_snapshot(snapshot) {
            return Err(FilenameProfileError::PrivateArchive);
        }
        let profile = Self {
            schema_version: FILENAME_PROFILE_SCHEMA_VERSION,
            kind: "arcforge-filename-profile".into(),
            identity: FilenameSnapshotIdentity::for_snapshot(snapshot),
            remembered_at_unix_seconds: now,
            archive: snapshot.policy.archive.into(),
            entries: snapshot
                .policy
                .entries
                .iter()
                .map(|(&entry_id, &choice)| ProfileEntry {
                    entry_id,
                    choice: choice.into(),
                })
                .collect(),
        };
        profile.decode_policy()?;
        Ok(profile)
    }

    pub fn policy_for(
        &self,
        snapshot: &ArchiveSnapshot,
    ) -> Result<FilenamePolicy, FilenameProfileError> {
        let policy = self.decode_policy()?;
        if private_snapshot(snapshot) {
            return Err(FilenameProfileError::PrivateArchive);
        }
        if self.identity != FilenameSnapshotIdentity::for_snapshot(snapshot) {
            return Err(FilenameProfileError::Stale {
                expected_revision: self.identity.metadata_revision.clone(),
                actual_revision: snapshot.metadata_revision.clone(),
            });
        }
        Ok(policy)
    }

    fn decode_policy(&self) -> Result<FilenamePolicy, FilenameProfileError> {
        check_version(self.schema_version)?;
        if self.kind != "arcforge-filename-profile" {
            return Err(FilenameProfileError::Invalid(
                "unexpected document kind".into(),
            ));
        }
        self.identity.validate()?;
        if self.entries.len() > MAX_FILENAME_PROFILE_OVERRIDES {
            return Err(FilenameProfileError::LimitExceeded(
                "entry override count".into(),
            ));
        }
        let mut entries = BTreeMap::new();
        for entry in &self.entries {
            if entry.entry_id >= self.identity.entry_count
                || entries
                    .insert(entry.entry_id, entry.choice.decode()?)
                    .is_some()
            {
                return Err(FilenameProfileError::Invalid(
                    "duplicate or out-of-range entry ID".into(),
                ));
            }
        }
        let policy = FilenamePolicy {
            archive: self.archive.decode()?,
            entries,
        };
        policy.validate().map_err(FilenameProfileError::Invalid)?;
        Ok(policy)
    }

    fn current_at(&self, now: u64) -> bool {
        now.checked_sub(self.remembered_at_unix_seconds)
            .is_some_and(|age| age <= FILENAME_PROFILE_RETENTION_SECONDS)
    }
}

fn check_version(version: u32) -> Result<(), FilenameProfileError> {
    if version != FILENAME_PROFILE_SCHEMA_VERSION {
        Err(FilenameProfileError::UnsupportedVersion(version))
    } else {
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfileStore {
    schema_version: u32,
    kind: String,
    profiles: Vec<FilenameProfile>,
}

impl Default for ProfileStore {
    fn default() -> Self {
        Self {
            schema_version: FILENAME_PROFILE_SCHEMA_VERSION,
            kind: "arcforge-filename-decisions".into(),
            profiles: Vec::new(),
        }
    }
}

impl ProfileStore {
    fn parse(bytes: &[u8]) -> Result<Self, FilenameProfileError> {
        let store: Self = serde_json::from_slice(bytes)
            .map_err(|error| FilenameProfileError::Invalid(error.to_string()))?;
        check_version(store.schema_version)?;
        if store.kind != "arcforge-filename-decisions" {
            return Err(FilenameProfileError::Invalid(
                "unexpected preferences document kind".into(),
            ));
        }
        if store.profiles.len() > MAX_REMEMBERED_FILENAME_PROFILES {
            return Err(FilenameProfileError::LimitExceeded(
                "remembered archive count".into(),
            ));
        }
        for (index, profile) in store.profiles.iter().enumerate() {
            profile.decode_policy()?;
            if store.profiles[..index]
                .iter()
                .any(|other| other.identity == profile.identity)
            {
                return Err(FilenameProfileError::Invalid(
                    "duplicate snapshot identity".into(),
                ));
            }
        }
        Ok(store)
    }
}

#[derive(Clone, Debug, Default)]
pub struct RememberedFilenamePolicy {
    pub policy: Option<FilenamePolicy>,
    pub diagnostic: Option<String>,
}

/// Read-only lookup: missing/corrupt preferences never prevent archive browsing.
/// A matching policy is still applied through the ordinary `reinterpret` path.
pub fn load_remembered_filename_policy(
    path: &Path,
    snapshot: &ArchiveSnapshot,
    now: u64,
    cancel: &CancellationToken,
) -> RememberedFilenamePolicy {
    let load = || -> Result<Option<FilenamePolicy>, FilenameProfileError> {
        check_cancel(cancel)?;
        if private_snapshot(snapshot) || !path.try_exists()? {
            return Ok(None);
        }
        require_private_parent(path)?;
        let target = DestinationParent::open_file(path, "filename preference file")?;
        let Some(bytes) = read_bounded(&target)? else {
            return Ok(None);
        };
        let store = ProfileStore::parse(&bytes)?;
        let identity = FilenameSnapshotIdentity::for_snapshot(snapshot);
        if let Some(profile) = store
            .profiles
            .iter()
            .find(|profile| profile.identity == identity && profile.current_at(now))
        {
            check_cancel(cancel)?;
            Ok(Some(profile.policy_for(snapshot)?))
        } else {
            Ok(None)
        }
    };
    match load() {
        Ok(policy) => RememberedFilenamePolicy {
            policy,
            diagnostic: None,
        },
        Err(error) => RememberedFilenamePolicy {
            policy: None,
            diagnostic: Some(error.to_string()),
        },
    }
}

pub fn remember_filename_policy(
    path: &Path,
    snapshot: &ArchiveSnapshot,
    now: u64,
    cancel: &CancellationToken,
) -> Result<(), FilenameProfileError> {
    let profile = FilenameProfile::from_snapshot(snapshot, now)?;
    update_store(path, now, cancel, |store| {
        store
            .profiles
            .retain(|existing| existing.identity != profile.identity);
        store.profiles.push(profile);
        store
            .profiles
            .sort_by_key(|item| item.remembered_at_unix_seconds);
        if store.profiles.len() > MAX_REMEMBERED_FILENAME_PROFILES {
            store.profiles.remove(0);
        }
        Ok(())
    })
}

pub fn forget_filename_policy(
    path: &Path,
    snapshot: &ArchiveSnapshot,
    now: u64,
    cancel: &CancellationToken,
) -> Result<bool, FilenameProfileError> {
    check_cancel(cancel)?;
    if !path.try_exists()? {
        return Ok(false);
    }
    let identity = FilenameSnapshotIdentity::for_snapshot(snapshot);
    let mut removed = false;
    update_store(path, now, cancel, |store| {
        let count = store.profiles.len();
        store
            .profiles
            .retain(|profile| profile.identity != identity);
        removed = count != store.profiles.len();
        Ok(())
    })?;
    Ok(removed)
}

/// Explicit CLI profiles do not consult the GUI store or its retention clock.
pub fn load_filename_profile(
    path: &Path,
    snapshot: &ArchiveSnapshot,
    cancel: &CancellationToken,
) -> Result<FilenamePolicy, FilenameProfileError> {
    check_cancel(cancel)?;
    let target = DestinationParent::open_file(path, "explicit filename profile file")?;
    let bytes = read_bounded(&target)?
        .ok_or_else(|| FilenameProfileError::Invalid("profile file does not exist".into()))?;
    let profile: FilenameProfile = serde_json::from_slice(&bytes)
        .map_err(|error| FilenameProfileError::Invalid(error.to_string()))?;
    check_cancel(cancel)?;
    profile.policy_for(snapshot)
}

/// Publish an explicitly requested profile only to a new filename.
pub fn write_filename_profile(
    path: &Path,
    profile: &FilenameProfile,
    cancel: &CancellationToken,
) -> Result<(), FilenameProfileError> {
    check_cancel(cancel)?;
    profile.decode_policy()?;
    let bytes = encode(profile)?;
    let target =
        DestinationParent::open_file(path, "new filename profile under an existing parent")?;
    atomic_write(&target, &bytes, None, false, cancel, || {})
}

fn update_store(
    path: &Path,
    now: u64,
    cancel: &CancellationToken,
    change: impl FnOnce(&mut ProfileStore) -> Result<(), FilenameProfileError>,
) -> Result<(), FilenameProfileError> {
    check_cancel(cancel)?;
    let parent = path
        .parent()
        .filter(|value| !value.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(parent)?;
    require_private_parent(path)?;
    let target = DestinationParent::open_file(path, "filename preference file")?;
    let _lock = lock_store(&target)?;
    let original = read_bounded(&target)?;
    let mut store = original
        .as_deref()
        .map(ProfileStore::parse)
        .transpose()?
        .unwrap_or_default();
    store.profiles.retain(|profile| profile.current_at(now));
    change(&mut store)?;
    let bytes = encode(&store)?;
    atomic_write(&target, &bytes, original.as_deref(), true, cancel, || {})
}

fn require_private_parent(path: &Path) -> Result<(), FilenameProfileError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let parent = path
            .parent()
            .filter(|value| !value.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        if fs::metadata(parent)?.permissions().mode() & 0o077 != 0 {
            return Err(FilenameProfileError::Invalid(
                "preference directory must be private to the current user (0700)".into(),
            ));
        }
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

struct StoreLock(File);

impl Drop for StoreLock {
    fn drop(&mut self) {
        // A child may briefly inherit the open file description during a
        // concurrent spawn. Release the lock at the end of this operation.
        let _ = self.0.unlock();
    }
}

fn lock_store(target: &DestinationParent) -> Result<StoreLock, FilenameProfileError> {
    let mut name = target.leaf.clone();
    name.push(".lock");
    let mut options = private_options();
    options.read(true).write(true).create(true);
    let file = target.parent.open_with(&name, &options)?.into_std();
    if !file.metadata()?.is_file() || file.metadata()?.len() != 0 {
        return Err(FilenameProfileError::Invalid(
            "preference lock is not an empty regular file".into(),
        ));
    }
    match file.try_lock() {
        Ok(()) => Ok(StoreLock(file)),
        Err(TryLockError::WouldBlock) => Err(FilenameProfileError::Busy),
        Err(TryLockError::Error(error)) => Err(error.into()),
    }
}

fn read_bounded(target: &DestinationParent) -> Result<Option<Vec<u8>>, FilenameProfileError> {
    match target.parent.symlink_metadata(&target.leaf) {
        Ok(metadata) if !metadata.is_file() => {
            return Err(FilenameProfileError::Invalid(
                "profile is not a regular file".into(),
            ));
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    let mut options = private_options();
    options.read(true);
    let file = target.parent.open_with(&target.leaf, &options)?;
    if !file.metadata()?.is_file() || file.metadata()?.len() > MAX_FILENAME_PROFILE_BYTES as u64 {
        return Err(FilenameProfileError::LimitExceeded(
            "profile file bytes".into(),
        ));
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILENAME_PROFILE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_FILENAME_PROFILE_BYTES {
        return Err(FilenameProfileError::LimitExceeded(
            "profile file bytes".into(),
        ));
    }
    Ok(Some(bytes))
}

fn private_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.follow(FollowSymlinks::No);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
}

fn encode(value: &impl Serialize) -> Result<Vec<u8>, FilenameProfileError> {
    struct BoundedBuffer {
        bytes: Vec<u8>,
        exceeded: bool,
    }
    impl Write for BoundedBuffer {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if bytes.len() > MAX_FILENAME_PROFILE_BYTES.saturating_sub(self.bytes.len()) {
                self.exceeded = true;
                return Err(io::Error::other("filename profile byte budget exceeded"));
            }
            self.bytes.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut buffer = BoundedBuffer {
        bytes: Vec::new(),
        exceeded: false,
    };
    if let Err(error) = serde_json::to_writer_pretty(&mut buffer, value) {
        return Err(if buffer.exceeded {
            FilenameProfileError::LimitExceeded("serialized profile bytes".into())
        } else {
            FilenameProfileError::Invalid(error.to_string())
        });
    }
    Ok(buffer.bytes)
}

/// Whether the archive's filename choices stay in the session: it has an
/// encrypted entry or list of files, or it was read from inside an
/// encrypted archive, which was decrypted to reach it (#54).
fn private_snapshot(snapshot: &ArchiveSnapshot) -> bool {
    snapshot.entries.iter().any(|entry| entry.encrypted)
        || snapshot.names_encrypted()
        || snapshot.inside_encrypted_layer()
}

struct TemporaryProfile<'a> {
    target: &'a DestinationParent,
    leaf: OsString,
}

impl Drop for TemporaryProfile<'_> {
    fn drop(&mut self) {
        let _ = self.target.parent.remove_file(&self.leaf);
    }
}

fn atomic_write(
    target: &DestinationParent,
    bytes: &[u8],
    original: Option<&[u8]>,
    replace: bool,
    cancel: &CancellationToken,
    before_publish: impl FnOnce(),
) -> Result<(), FilenameProfileError> {
    check_cancel(cancel)?;
    if bytes.len() > MAX_FILENAME_PROFILE_BYTES {
        return Err(FilenameProfileError::LimitExceeded(
            "serialized profile bytes".into(),
        ));
    }
    target.verify_parent()?;
    if !replace && target.parent.symlink_metadata(&target.leaf).is_ok() {
        return Err(FilenameProfileError::Exists);
    }
    let leaf = if replace {
        // All store writers hold lock_store. A fixed reserved name bounds crash
        // leftovers to one partial file; the next writer safely discards it.
        let mut leaf = target.leaf.clone();
        leaf.push(".pending");
        match target.parent.symlink_metadata(&leaf) {
            Ok(metadata) if metadata.is_file() => target.parent.remove_file(&leaf)?,
            Ok(_) => {
                return Err(FilenameProfileError::Invalid(
                    "preference staging name is not a regular file".into(),
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        leaf
    } else {
        let mut random = [0_u8; 16];
        getrandom::fill(&mut random)
            .map_err(|error| FilenameProfileError::Io(error.to_string()))?;
        let token: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
        format!(".arcforge-filename-{token}.tmp").into()
    };
    let stage = TemporaryProfile { target, leaf };
    let mut options = private_options();
    options.write(true).create_new(true);
    let mut file = target.parent.open_with(&stage.leaf, &options)?;
    file.write_all(bytes)?;
    crate::durable::sync_all(&file)?;
    // Retain the created inode until publication so a removed/recreated staging
    // name cannot inherit the same recycled identity or substitute other bytes.
    let identity = same_file::Handle::from_file(file.into_std())?;
    before_publish();
    check_cancel(cancel)?;
    target.verify_parent()?;
    if replace {
        if read_bounded(target)?.as_deref() != original {
            return Err(FilenameProfileError::Changed);
        }
        verify_staged_profile(&stage, &identity, bytes, cancel)?;
        target
            .parent
            .rename(&stage.leaf, &target.parent, &target.leaf)?;
    } else {
        verify_staged_profile(&stage, &identity, bytes, cancel)?;
        place_new(
            &target.parent,
            Path::new(&stage.leaf),
            identity.as_file(),
            target,
        )
        .map_err(|error| match error {
            ArchiveError::DestinationExists(_) => FilenameProfileError::Exists,
            ArchiveError::DestinationChanged => FilenameProfileError::Changed,
            ArchiveError::Io(message) => FilenameProfileError::Io(message),
            error => error.into(),
        })?;
    }
    // Publication is the commit point. Late cancellation cannot turn a saved
    // decision into a reported cancellation. Temporary-name cleanup is bounded.
    Ok(())
}

fn verify_staged_profile(
    stage: &TemporaryProfile<'_>,
    identity: &same_file::Handle,
    expected: &[u8],
    cancel: &CancellationToken,
) -> Result<(), FilenameProfileError> {
    check_cancel(cancel)?;
    let metadata = stage
        .target
        .parent
        .symlink_metadata(&stage.leaf)
        .map_err(|_| FilenameProfileError::Changed)?;
    if !metadata.is_file() {
        return Err(FilenameProfileError::Changed);
    }
    let mut options = private_options();
    options.read(true);
    let mut file = stage
        .target
        .parent
        .open_with(&stage.leaf, &options)
        .map_err(|_| FilenameProfileError::Changed)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() != expected.len() as u64 {
        return Err(FilenameProfileError::Changed);
    }
    let current = same_file::Handle::from_file(file.try_clone()?.into_std())?;
    if &current != identity {
        return Err(FilenameProfileError::Changed);
    }
    let mut buffer = [0_u8; 16 * 1024];
    for chunk in expected.chunks(buffer.len()) {
        check_cancel(cancel)?;
        let read = &mut buffer[..chunk.len()];
        file.read_exact(read)
            .map_err(|_| FilenameProfileError::Changed)?;
        if read != chunk {
            return Err(FilenameProfileError::Changed);
        }
    }
    check_cancel(cancel)?;
    if file.read(&mut buffer[..1])? != 0 {
        return Err(FilenameProfileError::Changed);
    }
    Ok(())
}

fn check_cancel(cancel: &CancellationToken) -> Result<(), FilenameProfileError> {
    if cancel.is_cancelled() {
        Err(FilenameProfileError::Cancelled)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests;
