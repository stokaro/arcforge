//! Publish only checked path components. The same opaque identity routes
//! callbacks and distinguishes our placeholders from unrelated local files.

use std::fs::{self, File};
use std::io;
use std::mem::offset_of;
use std::path::{Path, PathBuf};
use std::time::Instant;

use windows_api::Win32::Storage::CloudFilters::*;
use windows_api::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, FILE_BASIC_INFO,
};
use windows_api::core::PCWSTR;

use super::{Entry, Folder, Source, access, wide};

const TAG: &[u8; 16] = b"ArcForgeFolderV1";
const KEY_SIZE: usize = TAG.len() + 16;
const FIRST: u64 = 1;
/// Larger batches took no less time in total on the measured disks and
/// make a cancellation wait longer.
pub(super) const BATCH: usize = 1024;
const MAX_DEPTH: usize = 256;

fn identity(view: u64, item: u64) -> [u8; KEY_SIZE] {
    let mut value = [0; KEY_SIZE];
    value[..16].copy_from_slice(TAG);
    value[16..24].copy_from_slice(&view.to_le_bytes());
    value[24..].copy_from_slice(&item.to_le_bytes());
    value
}

fn decode(value: &[u8]) -> Option<(u64, u64)> {
    if value.len() != KEY_SIZE || !value.starts_with(TAG) {
        return None;
    }
    let view = u64::from_le_bytes(value[16..24].try_into().ok()?);
    let item = u64::from_le_bytes(value[24..].try_into().ok()?);
    (view != 0 && item != 0).then_some((view, item))
}

/// The view and item that a callback is about.
///
/// # Safety
/// The record must come from a running Cloud Files callback.
pub(super) unsafe fn identity_of(info: &CF_CALLBACK_INFO) -> Option<(u64, u64)> {
    if info.FileIdentity.is_null() || info.FileIdentityLength as usize != KEY_SIZE {
        return None;
    }
    // SAFETY: the platform supplied the checked number of identity
    // bytes. Decode as bytes without relying on pointer alignment.
    decode(unsafe { std::slice::from_raw_parts(info.FileIdentity.cast::<u8>(), KEY_SIZE) })
}

pub(super) fn validate(name: &str) -> io::Result<()> {
    if name.is_empty()
        || name.ends_with(['.', ' '])
        || name.encode_utf16().count() > 255
        || name.contains(['/', '\\', ':', '<', '>', '|', '"', '*', '?'])
        || name.chars().any(|c| c < ' ')
    {
        return Err(io::Error::other(
            "Windows cannot display this archive name.",
        ));
    }
    Ok(())
}

/// Placeholder records and the names and identities they point to.
pub(super) struct Rows {
    rows: Vec<CF_PLACEHOLDER_CREATE_INFO>,
    _names: Vec<Vec<u16>>,
    _keys: Vec<[u8; KEY_SIZE]>,
}

impl Rows {
    /// Windows asks for the content of a directory when a program opens
    /// it, unless `filled` promises that the caller creates it now.
    pub(super) fn new(view: u64, entries: &[Entry], filled: bool) -> io::Result<Self> {
        let mut names = Vec::with_capacity(entries.len());
        let mut keys = Vec::with_capacity(entries.len());
        for entry in entries {
            validate(&entry.name)?;
            names.push(wide(Path::new(&entry.name)));
            keys.push(identity(view, entry.id));
        }
        let mut rows = Vec::with_capacity(entries.len());
        for (i, entry) in entries.iter().enumerate() {
            let time = entry
                .modified
                .and_then(|seconds| seconds.checked_add(11_644_473_600))
                .and_then(|seconds| seconds.checked_mul(10_000_000))
                .filter(|t| *t > 0)
                .unwrap_or_default();
            let directory = entry.size.is_none();
            let mut flags = CF_PLACEHOLDER_CREATE_FLAG_MARK_IN_SYNC;
            if directory && (filled || entry.empty) {
                flags |= CF_PLACEHOLDER_CREATE_FLAG_DISABLE_ON_DEMAND_POPULATION;
            }
            let length = i64::try_from(entry.size.unwrap_or_default())
                .map_err(|_| io::Error::other("A file is too large for Explorer."))?;
            rows.push(CF_PLACEHOLDER_CREATE_INFO {
                RelativeFileName: PCWSTR(names[i].as_ptr()),
                FsMetadata: CF_FS_METADATA {
                    BasicInfo: FILE_BASIC_INFO {
                        CreationTime: time,
                        LastAccessTime: time,
                        LastWriteTime: time,
                        ChangeTime: time,
                        FileAttributes: if directory {
                            FILE_ATTRIBUTE_DIRECTORY
                        } else {
                            // Copies keep this. The folder's access list
                            // allows nobody to write here.
                            FILE_ATTRIBUTE_NORMAL
                        }
                        .0,
                    },
                    FileSize: length,
                },
                FileIdentity: keys[i].as_ptr().cast(),
                FileIdentityLength: KEY_SIZE as u32,
                Flags: flags,
                ..Default::default()
            });
        }
        Ok(Self {
            rows,
            _names: names,
            _keys: keys,
        })
    }

    pub(super) fn as_mut_slice(&mut self) -> &mut [CF_PLACEHOLDER_CREATE_INFO] {
        &mut self.rows
    }
}

fn create(parent: &Path, view: u64, entries: &[Entry], filled: bool) -> io::Result<()> {
    let base = wide(parent);
    let mut table = Rows::new(view, entries, filled)?;
    let rows = table.as_mut_slice();
    let mut count = 0;
    // SAFETY: the table owns all names, identities and rows until the
    // synchronous creation call returns. Never supersede.
    unsafe {
        CfCreatePlaceholders(
            PCWSTR(base.as_ptr()),
            rows,
            CF_CREATE_FLAG_STOP_ON_ERROR,
            Some(&mut count),
        )
    }
    .map_err(|e| io::Error::other(format!("Windows could not create the archive listing. {e}")))?;
    if count as usize != rows.len() {
        return Err(io::Error::other(
            "Windows did not finish creating the archive listing.",
        ));
    }
    for row in rows {
        row.Result.ok()?;
    }
    Ok(())
}

/// Create the folder that Explorer is about to show, complete and with
/// progress. Its subfolders fill when a program opens them. An archive
/// often holds a single folder. Continue there, so that the first folder
/// with a choice is ready too.
pub(super) fn publish(
    base: &Path,
    folder: &Folder,
    source: &dyn Source,
    cancel: &dyn Fn() -> bool,
    progress: &dyn Fn(u64, u64),
) -> io::Result<()> {
    let label = folder
        .path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| io::Error::other("Invalid archive folder name."))?;
    let locked = access::Permissions::new(false)?;
    let top = Entry {
        name: label.into(),
        id: FIRST,
        size: None,
        modified: None,
        empty: false,
    };
    create(base, folder.id, &[top], true)?;
    let (mut path, mut parent) = (folder.path.clone(), FIRST);
    for _ in 0..MAX_DEPTH {
        let guard = access::inspect(&path)?;
        if key(&guard)? != (folder.id, parent) {
            return Err(io::Error::other("The archive folder was replaced."));
        }
        // New placeholders inherit read and traverse permissions. The
        // provider can populate a parent with WRITE_DAC as its owner.
        locked.apply(&guard)?;
        let entries = source.children(parent)?;
        let only = match entries.as_slice() {
            [one] if one.size.is_none() && !one.empty => Some(one),
            _ => None,
        };
        let mut done = 0;
        for batch in entries.chunks(BATCH) {
            if cancel() || !source.current() {
                return Err(io::Error::other(
                    "The archive changed or opening was canceled.",
                ));
            }
            progress(done, entries.len() as u64);
            create(&path, folder.id, batch, only.is_some())?;
            done += batch.len() as u64;
        }
        let Some(only) = only else {
            return Ok(());
        };
        path.push(&only.name);
        parent = only.id;
    }
    Err(io::Error::other("The archive folder tree is too deep."))
}

fn key(file: &File) -> io::Result<(u64, u64)> {
    let mut words = [0u64; 64];
    let mut count = 0;
    let start = offset_of!(CF_PLACEHOLDER_STANDARD_INFO, FileIdentity);
    let changed = || io::Error::other("An archive placeholder was replaced or edited.");
    // SAFETY: the aligned output is larger than the fixed header and
    // identity. Check the returned byte count before interpreting either.
    unsafe {
        CfGetPlaceholderInfo(
            access::handle(file),
            CF_PLACEHOLDER_INFO_STANDARD,
            words.as_mut_ptr().cast(),
            size_of_val(&words) as u32,
            Some(&mut count),
        )?;
        if (count as usize) < start + KEY_SIZE {
            return Err(changed());
        }
        let info = &*words.as_ptr().cast::<CF_PLACEHOLDER_STANDARD_INFO>();
        if info.FileIdentityLength != KEY_SIZE as u32 || info.ModifiedDataSize != 0 {
            return Err(changed());
        }
        let bytes = std::slice::from_raw_parts(words.as_ptr().cast::<u8>().add(start), KEY_SIZE);
        decode(bytes).ok_or_else(changed)
    }
}

pub(super) fn show(folder: &Folder, canceled: &dyn Fn() -> bool) -> io::Result<()> {
    use std::process::{Command, Stdio};
    use windows_api::Win32::UI::Shell::FOLDERID_Windows;
    let windows = super::registration::known_folder(&FOLDERID_Windows)?;
    let guard = access::inspect(&folder.path)?;
    if key(&guard)? != (folder.id, FIRST) || !guard.metadata()?.is_dir() {
        return Err(io::Error::other("The archive folder was replaced."));
    }
    // Never wait for the user's shell on the provider command loop.
    // Launch the system Explorer with one absolute, pinned directory.
    // Explorer must not inherit the helper's private control streams.
    if canceled() {
        return Err(io::Error::other("Opening the folder was canceled."));
    }
    Command::new(windows.join("explorer.exe"))
        .current_dir(windows)
        .arg(&folder.path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| {
            io::Error::other(format!(
                "File Explorer could not open the archive folder. {error}"
            ))
        })?;
    Ok(())
}

/// Folders that an earlier helper left behind. Recovery only considers our
/// top-level markers. A normal file, a junction, or a marker from another
/// view cannot authorize removal.
pub(super) fn abandoned(root: &Path) -> io::Result<Vec<(u64, PathBuf)>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(root)? {
        let path = entry?.path();
        if let Ok((id, FIRST)) = access::inspect(&path).and_then(|file| key(&file)) {
            found.push((id, path));
        }
    }
    Ok(found)
}

/// False if time ran out first. The next call continues.
///
/// Everything that is still as ArcForge made it goes. A file that somebody
/// changed stays, with the folders above it, and the error names it.
pub(super) fn remove(path: &Path, view: u64, until: Instant) -> io::Result<bool> {
    let mut removal = Removal {
        view,
        permission: access::Permissions::new(true)?,
        until,
        removed: 0,
        kept: None,
        failed: None,
    };
    if !path.try_exists()? || removal.entry(path, 0) {
        return Ok(true);
    }
    // Entries that cannot go must not make this run again without a pause.
    if Instant::now() >= until && removal.removed > 0 {
        return Ok(false);
    }
    match (removal.kept, removal.failed) {
        (Some(kept), _) => Err(io::Error::other(format!(
            "“{}” was changed. ArcForge kept it in {}.",
            kept.file_name().unwrap_or_default().to_string_lossy(),
            kept.parent().unwrap_or(path).display(),
        ))),
        (None, Some(error)) => Err(error),
        (None, None) => Ok(false),
    }
}

struct Removal {
    view: u64,
    permission: access::Permissions,
    until: Instant,
    removed: usize,
    /// The first entry that is no longer ArcForge's.
    kept: Option<PathBuf>,
    /// The first entry that Windows did not let go.
    failed: Option<io::Error>,
}

impl Removal {
    /// True if the entry is gone.
    fn entry(&mut self, path: &Path, depth: usize) -> bool {
        let result = self.try_entry(path, depth);
        result.unwrap_or_else(|error| {
            self.failed.get_or_insert(error);
            false
        })
    }

    fn try_entry(&mut self, path: &Path, depth: usize) -> io::Result<bool> {
        let file = access::inspect(path).map_err(|e| describe("Inspect archive item.", e))?;
        let ours = key(&file).is_ok_and(|(owner, item)| {
            owner == self.view && (item == FIRST) == (depth == 0) && depth <= MAX_DEPTH + 1
        });
        if !ours {
            self.kept.get_or_insert_with(|| path.to_owned());
            return Ok(false);
        }
        if file.metadata()?.is_dir() {
            let mut empty = true;
            for entry in fs::read_dir(path)? {
                empty &= self.entry(&entry?.path(), depth + 1);
                if Instant::now() >= self.until {
                    return Ok(false);
                }
            }
            if !empty {
                return Ok(false);
            }
        }
        access::delete(path, file, &self.permission)
            .map_err(|e| describe("Remove archive item.", e))?;
        self.removed += 1;
        Ok(true)
    }
}

/// Keep the code of a file that a program still reads, because that is no failure.
fn describe(step: &str, error: io::Error) -> io::Error {
    if error.raw_os_error() == Some(super::ERROR_SHARING_VIOLATION) {
        error
    } else {
        io::Error::other(format!("{step} {error}"))
    }
}
