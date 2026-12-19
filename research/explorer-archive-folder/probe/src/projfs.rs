//! A read-only Projected File System provider: the archive's tree is
//! listed from memory, a placeholder is written when something opens a
//! name, and a file is decoded when something reads it.

use std::collections::HashMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use arcforge_core::archive::CancellationToken;
use serde_json::json;
use windows::Win32::Foundation::{
    E_ACCESSDENIED, ERROR_FILE_NOT_FOUND, ERROR_INSUFFICIENT_BUFFER, S_OK,
};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_READONLY};
use windows::Win32::Storage::ProjectedFileSystem::*;
use windows::core::{GUID, HRESULT, PCWSTR};

use crate::log::Log;
use crate::source::{Source, ms};
use crate::tree::Kind;
use crate::win::{memory, string, wide, wide_path};

const CHUNK: usize = 1024 * 1024;

pub struct Options {
    pub archive: PathBuf,
    pub root: PathBuf,
    pub stop_file: PathBuf,
    pub keep: bool,
    pub deny_new: bool,
    /// Start on a root that a killed provider left, project nothing, empty
    /// it and remove it.
    pub clean: bool,
}

struct Enumeration {
    node: usize,
    next: usize,
    pattern: Option<Vec<u16>>,
}

struct State {
    source: Source,
    names: Vec<Vec<u16>>,
    log: Log,
    deny_new: bool,
    alignment: AtomicU32,
    enumerations: Mutex<HashMap<u128, Enumeration>>,
    commands: Mutex<HashMap<i32, CancellationToken>>,
    listed: AtomicU64,
    placeholders: AtomicU64,
    /// Set when the folder is being emptied: nothing is projected any more
    /// and deletes are allowed.
    closing: AtomicBool,
}

fn not_found() -> HRESULT {
    HRESULT::from_win32(ERROR_FILE_NOT_FOUND.0)
}

pub fn serve(options: &Options, log: Log) -> Result<(), String> {
    crate::win::require_system_dll("ProjectedFSLib.dll")?;
    let mut source = Source::open(&options.archive)?;
    log.event("opened", source.summary());
    let started = Instant::now();
    let names: Vec<Vec<u16>> = source
        .tree
        .nodes
        .iter()
        .map(|node| wide(&node.name))
        .collect();
    for index in 0..source.tree.nodes.len() {
        let mut children = std::mem::take(&mut source.tree.nodes[index].children);
        children.sort_by(|&a, &b| {
            // SAFETY: both names are NUL-terminated.
            unsafe { PrjFileNameCompare(PCWSTR(names[a].as_ptr()), PCWSTR(names[b].as_ptr())) }
                .cmp(&0)
        });
        source.tree.nodes[index].children = children;
    }
    log.event("sorted", json!({"ms": ms(started)}));

    let reuse = options.clean && options.root.exists();
    std::fs::create_dir_all(&options.root).map_err(|error| error.to_string())?;
    let root = wide_path(&options.root);
    let started = Instant::now();
    if !reuse {
        let instance = GUID::new().map_err(|error| error.to_string())?;
        // SAFETY: a NUL-terminated path and a valid GUID.
        unsafe {
            PrjMarkDirectoryAsPlaceholder(PCWSTR(root.as_ptr()), PCWSTR::null(), None, &instance)
        }
        .map_err(|error| format!("PrjMarkDirectoryAsPlaceholder: {error}"))?;
    }
    let mark_ms = ms(started);

    let state = Arc::new(State {
        source,
        names,
        log,
        deny_new: options.deny_new,
        alignment: AtomicU32::new(4096),
        enumerations: Mutex::new(HashMap::new()),
        commands: Mutex::new(HashMap::new()),
        listed: AtomicU64::new(0),
        placeholders: AtomicU64::new(0),
        closing: AtomicBool::new(options.clean),
    });
    let callbacks = PRJ_CALLBACKS {
        StartDirectoryEnumerationCallback: Some(start_enumeration),
        EndDirectoryEnumerationCallback: Some(end_enumeration),
        GetDirectoryEnumerationCallback: Some(get_enumeration),
        GetPlaceholderInfoCallback: Some(get_placeholder_info),
        GetFileDataCallback: Some(get_file_data),
        QueryFileNameCallback: Some(query_file_name),
        NotificationCallback: Some(notification),
        CancelCommandCallback: Some(cancel_command),
    };
    let empty = wide("");
    let mut mappings = [PRJ_NOTIFICATION_MAPPING {
        NotificationBitMask: PRJ_NOTIFY_PRE_DELETE
            | PRJ_NOTIFY_PRE_RENAME
            | PRJ_NOTIFY_PRE_SET_HARDLINK
            | PRJ_NOTIFY_FILE_PRE_CONVERT_TO_FULL
            | PRJ_NOTIFY_NEW_FILE_CREATED
            | PRJ_NOTIFY_FILE_OVERWRITTEN,
        NotificationRoot: PCWSTR(empty.as_ptr()),
    }];
    let start_options = PRJ_STARTVIRTUALIZING_OPTIONS {
        Flags: PRJ_FLAG_USE_NEGATIVE_PATH_CACHE,
        PoolThreadCount: 0,
        ConcurrentThreadCount: 0,
        NotificationMappings: mappings.as_mut_ptr(),
        NotificationMappingsCount: mappings.len() as u32,
    };
    let started = Instant::now();
    // SAFETY: the callbacks and options live until PrjStopVirtualizing
    // below, and so does `state`.
    let context = unsafe {
        PrjStartVirtualizing(
            PCWSTR(root.as_ptr()),
            &callbacks,
            Some(Arc::as_ptr(&state).cast::<c_void>()),
            Some(&start_options),
        )
    }
    .map_err(|error| format!("PrjStartVirtualizing: {error}"))?;
    let mut instance_info = PRJ_VIRTUALIZATION_INSTANCE_INFO::default();
    // SAFETY: a valid context and output structure.
    if unsafe { PrjGetVirtualizationInstanceInfo(context, &mut instance_info) }.is_ok() {
        state
            .alignment
            .store(instance_info.WriteAlignment.max(1), Ordering::Relaxed);
    }
    state.log.event(
        "ready",
        json!({"mark_ms": mark_ms, "start_ms": ms(started), "write_alignment": instance_info.WriteAlignment}),
    );

    while !options.clean && !options.stop_file.exists() {
        std::thread::sleep(Duration::from_millis(100));
    }
    // A placeholder folder cannot be listed once the instance has stopped
    // (ERROR_FILE_SYSTEM_VIRTUALIZATION_UNAVAILABLE), so the folder is
    // emptied first, with nothing projected and deletes allowed.
    let started = Instant::now();
    let emptied = if options.keep {
        Ok(())
    } else {
        state.closing.store(true, Ordering::Relaxed);
        empty_folder(&options.root)
    };
    let empty_ms = ms(started);
    let started = Instant::now();
    // SAFETY: the context came from PrjStartVirtualizing.
    unsafe { PrjStopVirtualizing(context) };
    let stop_ms = ms(started);
    let started = Instant::now();
    let removed = if options.keep {
        Ok(())
    } else {
        // Deleting a projected item leaves a tombstone in the folder, so the
        // emptied folder still holds entries once virtualizing stops.
        emptied.and_then(|()| {
            std::fs::remove_dir_all(&options.root).map_err(|error| error.to_string())
        })
    };
    let (peak, private) = memory();
    state.log.event(
        "stopped",
        json!({
            "stop_ms": stop_ms,
            "empty_ms": empty_ms,
            "remove": removed.err(),
            "remove_ms": ms(started),
            "listed": state.listed.load(Ordering::Relaxed),
            "placeholders": state.placeholders.load(Ordering::Relaxed),
            "peak_working_set": peak,
            "private_bytes": private,
        }),
    );
    Ok(())
}

/// # Safety
/// `data` is the platform's callback data for this instance.
unsafe fn context<'a>(data: *const PRJ_CALLBACK_DATA) -> (&'a PRJ_CALLBACK_DATA, &'a State) {
    // SAFETY: ProjFS passes valid callback data whose instance context is
    // the State pointer given to PrjStartVirtualizing.
    unsafe {
        let data = &*data;
        (data, &*(data.InstanceContext as *const State))
    }
}

fn basic_info(state: &State, node: usize) -> PRJ_FILE_BASIC_INFO {
    let node = &state.source.tree.nodes[node];
    let folder = node.kind == Kind::Folder;
    PRJ_FILE_BASIC_INFO {
        IsDirectory: folder,
        FileSize: if folder { 0 } else { node.size as i64 },
        CreationTime: node.modified,
        LastAccessTime: node.modified,
        LastWriteTime: node.modified,
        ChangeTime: node.modified,
        FileAttributes: if folder {
            FILE_ATTRIBUTE_DIRECTORY.0
        } else {
            FILE_ATTRIBUTE_READONLY.0
        },
    }
}

unsafe extern "system" fn start_enumeration(
    data: *const PRJ_CALLBACK_DATA,
    id: *const GUID,
) -> HRESULT {
    // SAFETY: called by ProjFS for this instance.
    let (data, state) = unsafe { context(data) };
    let path = unsafe { string(data.FilePathName) };
    let Some(node) = state.source.tree.lookup(&path) else {
        return not_found();
    };
    // SAFETY: the enumeration ID is valid during the callback.
    let id = unsafe { (*id).to_u128() };
    state.enumerations.lock().unwrap().insert(
        id,
        Enumeration {
            node,
            next: 0,
            pattern: None,
        },
    );
    state.log.event(
        "start_enumeration",
        json!({"path": path, "process": unsafe { string(data.TriggeringProcessImageFileName) }}),
    );
    S_OK
}

unsafe extern "system" fn end_enumeration(
    data: *const PRJ_CALLBACK_DATA,
    id: *const GUID,
) -> HRESULT {
    // SAFETY: called by ProjFS for this instance.
    let (_, state) = unsafe { context(data) };
    // SAFETY: the enumeration ID is valid during the callback.
    let id = unsafe { (*id).to_u128() };
    state.enumerations.lock().unwrap().remove(&id);
    S_OK
}

unsafe extern "system" fn get_enumeration(
    data: *const PRJ_CALLBACK_DATA,
    id: *const GUID,
    expression: PCWSTR,
    buffer: PRJ_DIR_ENTRY_BUFFER_HANDLE,
) -> HRESULT {
    // SAFETY: called by ProjFS for this instance.
    let (data, state) = unsafe { context(data) };
    // SAFETY: the enumeration ID is valid during the callback.
    let id = unsafe { (*id).to_u128() };
    let mut sessions = state.enumerations.lock().unwrap();
    let Some(session) = sessions.get_mut(&id) else {
        return E_ACCESSDENIED;
    };
    let restart = data.Flags.0 & PRJ_CB_DATA_FLAG_ENUM_RESTART_SCAN.0 != 0;
    if restart || session.pattern.is_none() {
        // SAFETY: the expression is null or a NUL-terminated string.
        let text = unsafe { string(expression) };
        session.pattern = Some(wide(&text));
        session.next = 0;
    }
    let single = data.Flags.0 & PRJ_CB_DATA_FLAG_ENUM_RETURN_SINGLE_ENTRY.0 != 0;
    let pattern = session.pattern.clone().unwrap_or_default();
    let match_all = pattern.len() <= 1 || pattern == wide("*");
    let children: &[usize] = if state.closing.load(Ordering::Relaxed) {
        &[]
    } else {
        &state.source.tree.nodes[session.node].children
    };
    let mut added = 0u64;
    while let Some(&child) = children.get(session.next) {
        let name = PCWSTR(state.names[child].as_ptr());
        // SAFETY: both strings are NUL-terminated.
        if !match_all && !unsafe { PrjFileNameMatch(name, PCWSTR(pattern.as_ptr())) } {
            session.next += 1;
            continue;
        }
        let info = basic_info(state, child);
        // SAFETY: the name and the information live during the call; the
        // buffer handle is the one ProjFS passed.
        match unsafe { PrjFillDirEntryBuffer(name, Some(&info), buffer) } {
            Ok(()) => {
                added += 1;
                session.next += 1;
                if single {
                    break;
                }
            }
            Err(error) if error.code() == HRESULT::from_win32(ERROR_INSUFFICIENT_BUFFER.0) => {
                if added == 0 {
                    return error.code();
                }
                break;
            }
            Err(error) => return error.code(),
        }
    }
    state.listed.fetch_add(added, Ordering::Relaxed);
    S_OK
}

unsafe extern "system" fn get_placeholder_info(data: *const PRJ_CALLBACK_DATA) -> HRESULT {
    // SAFETY: called by ProjFS for this instance.
    let (data, state) = unsafe { context(data) };
    let path = unsafe { string(data.FilePathName) };
    if state.closing.load(Ordering::Relaxed) {
        return not_found();
    }
    let Some(node) = state.source.tree.lookup(&path) else {
        return not_found();
    };
    let mut info = PRJ_PLACEHOLDER_INFO {
        FileBasicInfo: basic_info(state, node),
        ..Default::default()
    };
    info.VersionInfo.ProviderID[..8].copy_from_slice(b"ArcForge");
    info.VersionInfo.ContentID[..8].copy_from_slice(&(node as u64).to_le_bytes());
    let canonical = wide(&state.source.tree.path(node));
    // SAFETY: valid context from the callback, a NUL-terminated name and a
    // complete placeholder structure.
    let result = unsafe {
        PrjWritePlaceholderInfo(
            data.NamespaceVirtualizationContext,
            PCWSTR(canonical.as_ptr()),
            &info,
            size_of::<PRJ_PLACEHOLDER_INFO>() as u32,
        )
    };
    state.placeholders.fetch_add(1, Ordering::Relaxed);
    state.log.event(
        "placeholder",
        json!({
            "path": path,
            "error": result.as_ref().err().map(|error| error.to_string()),
            "process": unsafe { string(data.TriggeringProcessImageFileName) },
        }),
    );
    match result {
        Ok(()) => S_OK,
        Err(error) => error.code(),
    }
}

fn node_of(state: &State, data: &PRJ_CALLBACK_DATA) -> Option<usize> {
    if !data.VersionInfo.is_null() {
        // SAFETY: ProjFS passes the version information written with the
        // placeholder.
        let version = unsafe { &*data.VersionInfo };
        if &version.ProviderID[..8] == b"ArcForge" {
            let mut bytes = [0u8; 8];
            bytes.copy_from_slice(&version.ContentID[..8]);
            let node = u64::from_le_bytes(bytes) as usize;
            if node < state.source.tree.nodes.len() {
                return Some(node);
            }
        }
    }
    // SAFETY: the path is a NUL-terminated string.
    state
        .source
        .tree
        .lookup(&unsafe { string(data.FilePathName) })
}

struct Aligned {
    pointer: *mut c_void,
}

impl Drop for Aligned {
    fn drop(&mut self) {
        // SAFETY: allocated with PrjAllocateAlignedBuffer.
        unsafe { PrjFreeAlignedBuffer(self.pointer) };
    }
}

unsafe extern "system" fn get_file_data(
    data: *const PRJ_CALLBACK_DATA,
    offset: u64,
    length: u32,
) -> HRESULT {
    // SAFETY: called by ProjFS for this instance.
    let (data, state) = unsafe { context(data) };
    let started = Instant::now();
    let Some(node) = node_of(state, data) else {
        return not_found();
    };
    let token = CancellationToken::new();
    state
        .commands
        .lock()
        .unwrap()
        .insert(data.CommandId, token.clone());
    let alignment = state.alignment.load(Ordering::Relaxed) as usize;
    let chunk = CHUNK.div_ceil(alignment) * alignment;
    // SAFETY: a valid context; the buffer is freed by `Aligned`.
    let pointer = unsafe { PrjAllocateAlignedBuffer(data.NamespaceVirtualizationContext, chunk) };
    if pointer.is_null() {
        return HRESULT::from_win32(8);
    }
    let aligned = Aligned { pointer };
    // SAFETY: the allocation holds `chunk` bytes.
    let buffer = unsafe { std::slice::from_raw_parts_mut(aligned.pointer.cast::<u8>(), chunk) };
    let end = offset + u64::from(length);
    let mut filled = 0usize;
    let mut position = 0u64;
    let mut next = offset;
    let mut first_write_ms = None;
    let context = data.NamespaceVirtualizationContext;
    let stream = data.DataStreamId;
    let mut write = |bytes: &[u8], at: u64| -> std::io::Result<()> {
        // SAFETY: `bytes` is inside the aligned buffer, which lives until
        // the call returns.
        unsafe {
            PrjWriteFileData(
                context,
                &stream,
                bytes.as_ptr().cast(),
                at,
                bytes.len() as u32,
            )
        }
        .map_err(std::io::Error::other)?;
        if first_write_ms.is_none() {
            first_write_ms = Some(ms(started));
        }
        Ok(())
    };
    let mut sink = |mut bytes: &[u8]| -> std::io::Result<()> {
        if position < offset {
            let skip = ((offset - position) as usize).min(bytes.len());
            bytes = &bytes[skip..];
            position += skip as u64;
        }
        if position >= end {
            return Ok(());
        }
        let wanted = ((end - position) as usize).min(bytes.len());
        bytes = &bytes[..wanted];
        while !bytes.is_empty() {
            let take = (chunk - filled).min(bytes.len());
            buffer[filled..filled + take].copy_from_slice(&bytes[..take]);
            filled += take;
            position += take as u64;
            bytes = &bytes[take..];
            if filled == chunk {
                write(&buffer[..chunk], next)?;
                next += chunk as u64;
                filled = 0;
            }
        }
        Ok(())
    };
    let mut discarded = 0u64;
    let result = state
        .source
        .read(node, &token, &mut sink, &mut |_, skipped| {
            discarded = skipped;
        });
    let result = match result {
        Ok(bytes) if filled > 0 => write(&buffer[..filled], next)
            .map(|()| bytes)
            .map_err(|error| error.to_string()),
        other => other,
    };
    drop(aligned);
    state.commands.lock().unwrap().remove(&data.CommandId);
    state.log.event(
        "file_data",
        json!({
            "path": unsafe { string(data.FilePathName) },
            "offset": offset,
            "length": length,
            "bytes": result.as_ref().ok(),
            "error": result.as_ref().err(),
            "canceled": token.is_cancelled(),
            "discarded": discarded,
            "first_write_ms": first_write_ms,
            "ms": ms(started),
            "process": unsafe { string(data.TriggeringProcessImageFileName) },
        }),
    );
    match result {
        Ok(_) => S_OK,
        Err(_) if state.source.tree.nodes[node].encrypted => E_ACCESSDENIED,
        Err(_) => HRESULT::from_win32(1117),
    }
}

unsafe extern "system" fn query_file_name(data: *const PRJ_CALLBACK_DATA) -> HRESULT {
    // SAFETY: called by ProjFS for this instance.
    let (data, state) = unsafe { context(data) };
    match state
        .source
        .tree
        .lookup(&unsafe { string(data.FilePathName) })
    {
        Some(_) => S_OK,
        None => not_found(),
    }
}

unsafe extern "system" fn cancel_command(data: *const PRJ_CALLBACK_DATA) {
    // SAFETY: called by ProjFS for this instance.
    let (data, state) = unsafe { context(data) };
    if let Some(token) = state.commands.lock().unwrap().get(&data.CommandId) {
        token.cancel();
    }
    state
        .log
        .event("cancel", json!({"command": data.CommandId}));
}

unsafe extern "system" fn notification(
    data: *const PRJ_CALLBACK_DATA,
    folder: bool,
    kind: PRJ_NOTIFICATION,
    destination: PCWSTR,
    _parameters: *mut PRJ_NOTIFICATION_PARAMETERS,
) -> HRESULT {
    // SAFETY: called by ProjFS for this instance.
    let (data, state) = unsafe { context(data) };
    if state.closing.load(Ordering::Relaxed) {
        return S_OK;
    }
    let (name, deny) = match kind {
        PRJ_NOTIFICATION_PRE_DELETE => ("pre_delete", true),
        PRJ_NOTIFICATION_PRE_RENAME => ("pre_rename", true),
        PRJ_NOTIFICATION_PRE_SET_HARDLINK => ("pre_set_hardlink", true),
        PRJ_NOTIFICATION_FILE_PRE_CONVERT_TO_FULL => ("pre_convert_to_full", true),
        PRJ_NOTIFICATION_NEW_FILE_CREATED => ("new_file_created", state.deny_new),
        PRJ_NOTIFICATION_FILE_OVERWRITTEN => ("file_overwritten", state.deny_new),
        _ => ("other", false),
    };
    state.log.event(
        "notification",
        json!({
            "kind": name,
            "code": kind.0,
            "folder": folder,
            "path": unsafe { string(data.FilePathName) },
            "destination": unsafe { string(destination) },
            "denied": deny,
            "process": unsafe { string(data.TriggeringProcessImageFileName) },
        }),
    );
    if deny { E_ACCESSDENIED } else { S_OK }
}

/// Delete everything inside the virtualization root, but not the root.
fn empty_folder(root: &Path) -> Result<(), String> {
    for entry in std::fs::read_dir(root).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let path = entry.path();
        let kind = entry.file_type().map_err(|error| error.to_string())?;
        if kind.is_dir() {
            std::fs::remove_dir_all(&path)
        } else {
            let mut permissions = entry
                .metadata()
                .map_err(|error| error.to_string())?
                .permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            permissions.set_readonly(false);
            let _ = std::fs::set_permissions(&path, permissions);
            std::fs::remove_file(&path)
        }
        .map_err(|error| format!("{}: {error}", path.display()))?;
    }
    Ok(())
}
