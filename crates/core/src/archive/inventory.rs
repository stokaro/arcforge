//! Versioned inventory for external archive adapters.

use std::fmt::Write as _;
use std::io::{self, BufWriter, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use serde::{Serialize, Serializer};
use sha2::{Digest, Sha256};

use super::{
    ArchiveCapabilities, ArchiveCapability, ArchiveEntry, ArchiveError, ArchiveLimits,
    ArchiveSnapshot, CancellationToken, EntryId, EntryKind, FilenameEncoding, FilenamePolicy,
    ModifiedTime, NameProvenance, NameState, escape_display,
};

const SCHEMA: &str = "arcforge.archive-inventory";
const VERSION: u32 = 1;

#[derive(Serialize)]
struct Inventory<'a> {
    schema: &'static str,
    version: u32,
    source: Source<'a>,
    view_revision: String,
    filename_policy: &'a FilenamePolicy,
    capabilities: &'a ArchiveCapabilities,
    entries: Entries<'a>,
}

#[derive(Serialize)]
struct Source<'a> {
    display_path: String,
    native_path: NativePath,
    metadata_revision: &'a str,
}

#[derive(Serialize)]
struct NativePath {
    encoding: &'static str,
    hex: String,
}

/// A path written to JSON for people and for programs: `display_path`
/// is escaped text, which loses a name that is not valid UTF-8, and
/// `native_path` its raw bytes, as the inventory's `source` has them.
#[derive(Serialize)]
struct PathRecord {
    display_path: String,
    native_path: NativePath,
}

/// Serialize a file name as the file system has it, `{encoding, hex}`,
/// the shape of the inventory's `native_path`, so a script can pass back a
/// name that is not UTF-8.
pub(super) fn native_name<S: Serializer>(
    name: &std::ffi::OsStr,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    NativePath::new(Path::new(name)).serialize(serializer)
}

/// Serialize a path as a `{display_path, native_path}` record.
pub(super) fn native_path<S: Serializer>(
    path: &std::path::Path,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    PathRecord {
        display_path: escape_display(&path.to_string_lossy()),
        native_path: NativePath::new(path),
    }
    .serialize(serializer)
}

/// Serialize paths as `{display_path, native_path}` records.
pub(super) fn native_paths<S: Serializer>(
    paths: &[std::path::PathBuf],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(paths.iter().map(|path| PathRecord {
        display_path: escape_display(&path.to_string_lossy()),
        native_path: NativePath::new(path),
    }))
}

impl NativePath {
    fn new(path: &Path) -> Self {
        let mut hex = String::new();
        #[cfg(unix)]
        let encoding = {
            use std::os::unix::ffi::OsStrExt;
            let bytes = path.as_os_str().as_bytes();
            hex.reserve(bytes.len() * 2);
            for byte in bytes {
                write!(hex, "{byte:02x}").expect("write to string");
            }
            "unix-bytes"
        };
        #[cfg(windows)]
        let encoding = {
            use std::os::windows::ffi::OsStrExt;
            for unit in path.as_os_str().encode_wide() {
                let [low, high] = unit.to_le_bytes();
                write!(hex, "{low:02x}{high:02x}").expect("write to string");
            }
            "windows-utf16le"
        };
        Self { encoding, hex }
    }
}

#[derive(Serialize)]
struct Entry<'a> {
    id: EntryId,
    kind: EntryKind,
    name: Name<'a>,
    bytes: u64,
    packed_bytes: u64,
    compression_method: u16,
    crc32: u32,
    encrypted: bool,
    modified: ModifiedTime,
    posix_permissions: Option<u32>,
}

#[derive(Serialize)]
struct Name<'a> {
    path: Option<&'a str>,
    display: String,
    raw_hex: &'a str,
    state: NameState,
    provenance: NameProvenance,
    encoding: Option<FilenameEncoding>,
}

impl<'a> From<&'a ArchiveEntry> for Entry<'a> {
    fn from(entry: &'a ArchiveEntry) -> Self {
        Self {
            id: entry.id,
            kind: entry.kind,
            name: Name {
                path: (entry.name.state == NameState::Resolved).then_some(&entry.name.display),
                display: entry.name.shown(),
                raw_hex: &entry.raw_name_hex,
                state: entry.name.state,
                provenance: entry.name.provenance,
                encoding: entry.name.encoding,
            },
            bytes: entry.size,
            packed_bytes: entry.compressed_size,
            compression_method: entry.compression_method,
            crc32: entry.crc32,
            encrypted: entry.encrypted,
            modified: entry.modified_time,
            posix_permissions: entry.posix_permissions,
        }
    }
}

/// Serialize entries in provider order without allocating a second listing.
struct Entries<'a>(&'a [ArchiveEntry]);

impl Serialize for Entries<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter().map(Entry::from))
    }
}

pub(super) fn verify_view_revision(
    snapshot: &ArchiveSnapshot,
    expected: &str,
) -> Result<(), ArchiveError> {
    let revision = view_revision(snapshot, &NativePath::new(snapshot.path()))?;
    if revision != expected {
        return Err(ArchiveError::SourceChanged);
    }
    Ok(())
}

/// The revision that [`verify_view_revision`] accepts for the snapshot.
pub(super) fn current_view_revision(snapshot: &ArchiveSnapshot) -> Result<String, ArchiveError> {
    view_revision(snapshot, &NativePath::new(snapshot.path()))
}

fn view_revision(
    snapshot: &ArchiveSnapshot,
    native_path: &NativePath,
) -> Result<String, ArchiveError> {
    let identity = serde_json::to_vec(&(
        SCHEMA,
        VERSION,
        native_path,
        &snapshot.metadata_revision,
        &snapshot.capabilities().provider,
        &snapshot.capabilities().provider_version,
        &snapshot.capabilities().format.id,
        &snapshot.policy,
    ))
    .map_err(|error| ArchiveError::Io(format!("could not encode the archive view: {error}")))?;
    Ok(format!("{:x}", Sha256::digest(identity)))
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
pub(super) fn mc_view_revision(snapshot: &ArchiveSnapshot) -> Result<String, ArchiveError> {
    view_revision(snapshot, &NativePath::new(snapshot.path()))
}

/// Distinguish invalid source views from failures writing the protocol.
#[derive(Debug)]
pub enum InventoryError {
    Archive(ArchiveError),
    Output(io::Error),
}

impl std::fmt::Display for InventoryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Archive(error) => error.fmt(f),
            Self::Output(error) => write!(f, "inventory output failed: {error}"),
        }
    }
}

impl std::error::Error for InventoryError {}

impl From<ArchiveError> for InventoryError {
    fn from(error: ArchiveError) -> Self {
        Self::Archive(error)
    }
}

impl From<io::Error> for InventoryError {
    fn from(error: io::Error) -> Self {
        if let Some(cause) = error
            .get_ref()
            .and_then(|inner| inner.downcast_ref::<ArchiveError>())
        {
            Self::Archive(cause.clone())
        } else {
            Self::Output(error)
        }
    }
}

struct InventoryOutput<'a> {
    sink: &'a mut dyn Write,
    cancel: &'a CancellationToken,
    started: Instant,
    timeout: Duration,
}

impl InventoryOutput<'_> {
    fn check(&self) -> io::Result<()> {
        self.cancel.check().map_err(io::Error::other)?;
        if self.started.elapsed() >= self.timeout {
            return Err(io::Error::other(ArchiveError::LimitExceeded(
                "inventory timeout".into(),
            )));
        }
        Ok(())
    }
}

impl Write for InventoryOutput<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.check()?;
        self.sink.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.check()?;
        self.sink.flush()
    }
}

/// Write a compact, versioned JSON object and one terminating LF. The caller
/// must discard an incomplete object if its output sink fails.
pub fn write_archive_inventory(
    snapshot: &ArchiveSnapshot,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    output: &mut dyn Write,
) -> Result<(), InventoryError> {
    let started = Instant::now();
    snapshot.require(ArchiveCapability::List)?;
    cancel.check()?;
    snapshot.session.verify_metadata(limits, cancel)?;
    let native_path = NativePath::new(snapshot.path());
    let inventory = Inventory {
        schema: SCHEMA,
        version: VERSION,
        view_revision: view_revision(snapshot, &native_path)?,
        source: Source {
            display_path: escape_display(&snapshot.source),
            native_path,
            metadata_revision: &snapshot.metadata_revision,
        },
        filename_policy: &snapshot.policy,
        capabilities: snapshot.capabilities(),
        entries: Entries(&snapshot.entries),
    };
    let mut buffer = BufWriter::with_capacity(
        32 * 1024,
        InventoryOutput {
            sink: output,
            cancel,
            started,
            timeout: limits.operation_timeout,
        },
    );
    let result = serde_json::to_writer(&mut buffer, &inventory)
        .map_err(io::Error::from)
        .and_then(|()| buffer.write_all(b"\n"))
        .and_then(|()| buffer.flush());
    // Drop buffered bytes after a write error without retrying the flush.
    let _ = buffer.into_parts();
    result.map_err(InventoryError::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_and_timeout_are_archive_errors_during_output() {
        let cancel = CancellationToken::new();
        let mut bytes = Vec::new();
        let mut output = InventoryOutput {
            sink: &mut bytes,
            cancel: &cancel,
            started: Instant::now(),
            timeout: Duration::ZERO,
        };
        assert!(matches!(
            output.write_all(b"entry").map_err(InventoryError::from),
            Err(InventoryError::Archive(ArchiveError::LimitExceeded(_)))
        ));
        cancel.cancel();
        output.timeout = Duration::from_secs(30);
        assert!(matches!(
            output.flush().map_err(InventoryError::from),
            Err(InventoryError::Archive(ArchiveError::Cancelled))
        ));
        assert!(bytes.is_empty());
    }
}
