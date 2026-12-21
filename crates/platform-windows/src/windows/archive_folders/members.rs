//! Publish only checked path components. The same opaque identity routes
//! callbacks and distinguishes our placeholders from unrelated local files.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io;
use std::mem::offset_of;
use std::path::Path;

use windows_api::Win32::Storage::CloudFilters::*;
use windows_api::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_READONLY, FILE_BASIC_INFO,
};
use windows_api::core::PCWSTR;

use super::{Entry, Folder, Source, access, wide};

const TAG: &[u8; 16] = b"ArcForgeFolderV1";
pub(super) const KEY_SIZE: usize = TAG.len() + 16;
const FIRST: u64 = 1;
const BATCH: usize = 1024;
const MAX_DEPTH: usize = 256;

fn identity(view: u64, item: u64) -> [u8; KEY_SIZE] {
    let mut value = [0; KEY_SIZE];
    value[..16].copy_from_slice(TAG);
    value[16..24].copy_from_slice(&view.to_le_bytes());
    value[24..].copy_from_slice(&item.to_le_bytes());
    value
}

pub(super) fn decode(value: &[u8]) -> Option<(u64, u64)> {
    if value.len() != KEY_SIZE || !value.starts_with(TAG) {
        return None;
    }
    let view = u64::from_le_bytes(value[16..24].try_into().ok()?);
    let item = u64::from_le_bytes(value[24..].try_into().ok()?);
    (view != 0 && item != 0).then_some((view, item))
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

fn create(parent: &Path, view: u64, entries: &[Entry]) -> io::Result<()> {
    let base = wide(parent);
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
        if directory {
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
                        FILE_ATTRIBUTE_READONLY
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
    let mut count = 0;
    // SAFETY: all names, identities and the row slice stay alive and
    // stable until the synchronous creation call returns. Never supersede.
    unsafe {
        CfCreatePlaceholders(
            PCWSTR(base.as_ptr()),
            &mut rows,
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

pub(super) fn publish(
    base: &Path,
    folder: &Folder,
    source: &dyn Source,
    cancel: &dyn Fn() -> bool,
) -> io::Result<()> {
    let label = folder
        .path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| io::Error::other("Invalid archive folder name."))?;
    let locked = access::Permissions::new(false)?;
    create(
        base,
        folder.id,
        &[Entry {
            name: label.into(),
            id: FIRST,
            size: None,
            modified: None,
        }],
    )?;
    let mut visited = BTreeSet::new();
    let mut todo = vec![(folder.path.clone(), FIRST, 0)];
    while let Some((path, parent, depth)) = todo.pop() {
        if cancel() || !source.current() {
            return Err(io::Error::other(
                "The archive changed or opening was canceled.",
            ));
        }
        if depth > MAX_DEPTH || !visited.insert(parent) {
            return Err(io::Error::other(
                "The archive folder tree is too deep or cyclic.",
            ));
        }
        let guard = access::inspect(&path)?;
        if key(&guard)? != (folder.id, parent) {
            return Err(io::Error::other("The archive folder was replaced."));
        }
        // New placeholders inherit read and traverse permissions. The
        // provider can populate a parent with WRITE_DAC as its owner.
        locked.apply(&guard)?;
        for entries in source.children(parent)?.chunks(BATCH) {
            if cancel() || !source.current() {
                return Err(io::Error::other(
                    "The archive changed or opening was canceled.",
                ));
            }
            create(&path, folder.id, entries)?;
            for item in entries.iter().filter(|e| e.size.is_none()) {
                todo.push((path.join(&item.name), item.id, depth + 1));
            }
        }
    }
    Ok(())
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

/// Recovery only considers our top-level folder markers. A normal file,
/// a junction, or a marker from another view cannot authorize removal.
pub(super) fn recover(root: &Path) -> io::Result<()> {
    for entry in fs::read_dir(root)? {
        let path = entry?.path();
        if let Ok((id, FIRST)) = access::inspect(&path).and_then(|file| key(&file)) {
            remove(&path, id)?;
        }
    }
    Ok(())
}

pub(super) fn remove(path: &Path, view: u64) -> io::Result<()> {
    let permission = access::Permissions::new(true)?;
    if !path.try_exists()? {
        return Ok(());
    }
    remove_entry(path, view, &permission, 0)
}

fn remove_entry(
    path: &Path,
    view: u64,
    permission: &access::Permissions,
    depth: usize,
) -> io::Result<()> {
    let file = access::inspect(path)
        .map_err(|e| io::Error::other(format!("Inspect archive item. {e}")))?;
    let (owner, item) =
        key(&file).map_err(|e| io::Error::other(format!("Check archive item identity. {e}")))?;
    if owner != view || (item == FIRST) != (depth == 0) || depth > MAX_DEPTH + 1 {
        return Err(io::Error::other(
            "A file does not belong to this archive folder.",
        ));
    }
    if file.metadata()?.is_dir() {
        for entry in fs::read_dir(path)? {
            remove_entry(&entry?.path(), view, permission, depth + 1)?;
        }
    }
    access::delete(path, file, permission).map_err(|e| {
        if e.raw_os_error() == Some(32) {
            e
        } else {
            io::Error::other(format!("Remove archive item. {e}"))
        }
    })
}
