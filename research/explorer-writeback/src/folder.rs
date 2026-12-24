use std::ffi::c_void;
use std::fs::{self, File, OpenOptions};
use std::io::BufRead as _;
use std::mem::offset_of;
use std::os::windows::ffi::OsStrExt as _;
use std::os::windows::fs::{MetadataExt as _, OpenOptionsExt as _};
use std::os::windows::io::AsRawHandle as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use windows::Win32::Foundation::{HANDLE, NTSTATUS};
use windows::Win32::Storage::CloudFilters::*;
use windows::Win32::Storage::FileSystem::*;
use windows::core::{GUID, PCWSTR, w};

const ID: GUID = GUID::from_u128(0x5d1f0f3e_6f0e_4a55_9a8b_7f0a3d2c9110);
const STATUS_UNSUCCESSFUL: NTSTATUS = NTSTATUS(0xC000_CF10_u32 as i32);

struct Shared {
    root: PathBuf,
    /// The paths below SOURCE. A placeholder's identity is the number of its path here.
    paths: Vec<PathBuf>,
    source: PathBuf,
    started: Instant,
    events: Mutex<Vec<Value>>,
}

static SHARED: OnceLock<Shared> = OnceLock::new();

fn shared() -> &'static Shared {
    SHARED.get().expect("set in run")
}

fn note(what: &str, name: &str, more: Value) {
    let shared = shared();
    let name = name
        .rsplit_once(&*root_name())
        .map_or(name, |(_, rest)| rest);
    let mut event = json!({
        "ms": shared.started.elapsed().as_millis() as u64,
        "what": what,
        "name": name.trim_start_matches('\\'),
    });
    if let Value::Object(more) = more {
        event.as_object_mut().unwrap().extend(more);
    }
    shared.events.lock().unwrap().push(event);
}

fn root_name() -> String {
    shared()
        .root
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn handle(file: &File) -> HANDLE {
    HANDLE(file.as_raw_handle())
}

pub fn run(root: PathBuf, source: PathBuf) {
    let mut paths = Vec::new();
    collect(&source, Path::new(""), &mut paths);
    SHARED
        .set(Shared {
            root: root.clone(),
            paths,
            source,
            started: Instant::now(),
            events: Mutex::default(),
        })
        .ok()
        .unwrap();
    let is_new = !root.exists();
    if is_new {
        fs::create_dir_all(&root).unwrap();
    }
    answer("register", register(&root, !is_new).map(|()| Value::Null));
    let key = connect(&root);
    answer(
        "connect",
        key.as_ref().map(|_| Value::Null).map_err(Clone::clone),
    );
    std::thread::spawn(watch);
    if is_new {
        answer("create", create(Path::new("")).map(|()| Value::Null));
    }
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        let (command, argument) = line.split_once(' ').unwrap_or((&line, ""));
        let result = match command {
            "events" => Ok(Value::Array(std::mem::take(
                &mut *shared().events.lock().unwrap(),
            ))),
            "state" => Ok(Value::Array(state())),
            "update" => update(&root.join(argument), false),
            "update-checked" => update(&root.join(argument), true),
            "quit" | "unregister" => {
                if let Ok(key) = &key {
                    // SAFETY: the key comes from the connection and is used once.
                    let _ = unsafe { CfDisconnectSyncRoot(*key) };
                }
                if command == "unregister" {
                    let name = wide(&root);
                    // SAFETY: a terminated path that lives through the call.
                    let result = unsafe { CfUnregisterSyncRoot(PCWSTR(name.as_ptr())) };
                    answer(command, result.map(|()| Value::Null));
                } else {
                    answer(command, Ok::<_, windows::core::Error>(Value::Null));
                }
                return;
            }
            _ => panic!("unknown command {command}"),
        };
        answer(command, result);
    }
}

fn answer(command: &str, result: Result<Value, impl std::fmt::Display>) {
    let line = match result {
        Ok(value) => json!({"command": command, "ok": value}),
        Err(error) => json!({"command": command, "error": error.to_string()}),
    };
    println!("{line}");
}

fn collect(base: &Path, folder: &Path, paths: &mut Vec<PathBuf>) {
    let mut names: Vec<_> = fs::read_dir(base.join(folder))
        .unwrap()
        .map(|item| item.unwrap().file_name())
        .collect();
    names.sort();
    for name in names {
        let path = folder.join(name);
        paths.push(path.clone());
        if base.join(&path).is_dir() {
            collect(base, &path, paths);
        }
    }
}

fn register(root: &Path, update: bool) -> windows::core::Result<()> {
    let marker = b"arcforge-writeback-probe";
    let registration = CF_SYNC_REGISTRATION {
        StructSize: size_of::<CF_SYNC_REGISTRATION>() as u32,
        ProviderName: w!("ArcForge write-back probe"),
        ProviderVersion: w!("1"),
        ProviderId: ID,
        SyncRootIdentity: marker.as_ptr().cast(),
        SyncRootIdentityLength: marker.len() as u32,
        ..Default::default()
    };
    let policies = CF_SYNC_POLICIES {
        StructSize: size_of::<CF_SYNC_POLICIES>() as u32,
        Hydration: CF_HYDRATION_POLICY {
            Primary: CF_HYDRATION_POLICY_FULL,
            Modifier: CF_HYDRATION_POLICY_MODIFIER_NONE,
        },
        Population: CF_POPULATION_POLICY {
            Primary: CF_POPULATION_POLICY_ALWAYS_FULL,
            Modifier: CF_POPULATION_POLICY_MODIFIER_NONE,
        },
        InSync: CF_INSYNC_POLICY_NONE,
        HardLink: CF_HARDLINK_POLICY_NONE,
        PlaceholderManagement: CF_PLACEHOLDER_MANAGEMENT_POLICY_DEFAULT,
    };
    let flags = if update {
        CF_REGISTER_FLAG_UPDATE
    } else {
        CF_REGISTER_FLAG_NONE
    };
    let name = wide(root);
    // SAFETY: all inputs live until the call returns.
    unsafe { CfRegisterSyncRoot(PCWSTR(name.as_ptr()), &registration, &policies, flags) }
}

fn connect(root: &Path) -> windows::core::Result<CF_CONNECTION_KEY> {
    let entry = |kind, callback| CF_CALLBACK_REGISTRATION {
        Type: kind,
        Callback: callback,
    };
    let table = [
        entry(CF_CALLBACK_TYPE_FETCH_DATA, Some(fetch as _)),
        entry(
            CF_CALLBACK_TYPE_NOTIFY_FILE_OPEN_COMPLETION,
            Some(opened as _),
        ),
        entry(
            CF_CALLBACK_TYPE_NOTIFY_FILE_CLOSE_COMPLETION,
            Some(closed as _),
        ),
        entry(CF_CALLBACK_TYPE_NOTIFY_DELETE, Some(deleting as _)),
        entry(
            CF_CALLBACK_TYPE_NOTIFY_DELETE_COMPLETION,
            Some(deleted as _),
        ),
        entry(CF_CALLBACK_TYPE_NOTIFY_RENAME, Some(renaming as _)),
        entry(
            CF_CALLBACK_TYPE_NOTIFY_RENAME_COMPLETION,
            Some(renamed as _),
        ),
        entry(CF_CALLBACK_TYPE_NONE, None),
    ];
    let name = wide(root);
    // SAFETY: the table ends with NONE, and the callbacks are static.
    unsafe {
        CfConnectSyncRoot(
            PCWSTR(name.as_ptr()),
            table.as_ptr(),
            None,
            CF_CONNECT_FLAG_REQUIRE_PROCESS_INFO | CF_CONNECT_FLAG_REQUIRE_FULL_FILE_PATH,
        )
    }
}

/// The placeholders of one folder of SOURCE, and then of the folders in it.
fn create(folder: &Path) -> windows::core::Result<()> {
    let shared = shared();
    let items: Vec<_> = shared
        .paths
        .iter()
        .enumerate()
        .filter(|(_, path)| path.parent() == Some(folder))
        .collect();
    let base = wide(&shared.root.join(folder));
    for (index, path) in &items {
        let data = fs::metadata(shared.source.join(path)).unwrap();
        let name = wide(Path::new(path.file_name().unwrap()));
        let identity = (*index as u32).to_le_bytes();
        let time = data.last_write_time() as i64;
        let mut row = [CF_PLACEHOLDER_CREATE_INFO {
            RelativeFileName: PCWSTR(name.as_ptr()),
            FsMetadata: CF_FS_METADATA {
                BasicInfo: FILE_BASIC_INFO {
                    CreationTime: time,
                    LastAccessTime: time,
                    LastWriteTime: time,
                    ChangeTime: time,
                    FileAttributes: if data.is_dir() {
                        FILE_ATTRIBUTE_DIRECTORY.0
                    } else {
                        FILE_ATTRIBUTE_NORMAL.0
                    },
                },
                FileSize: if data.is_dir() { 0 } else { data.len() as i64 },
            },
            FileIdentity: identity.as_ptr().cast(),
            FileIdentityLength: 4,
            // Windows refuses a folder that it would have to fill later: the
            // policy of this root says that every folder is complete.
            Flags: if data.is_dir() {
                CF_PLACEHOLDER_CREATE_FLAG_MARK_IN_SYNC
                    | CF_PLACEHOLDER_CREATE_FLAG_DISABLE_ON_DEMAND_POPULATION
            } else {
                CF_PLACEHOLDER_CREATE_FLAG_MARK_IN_SYNC
            },
            ..Default::default()
        }];
        let mut count = 0;
        // SAFETY: the names and the identity live until the call returns.
        unsafe {
            CfCreatePlaceholders(
                PCWSTR(base.as_ptr()),
                &mut row,
                CF_CREATE_FLAG_STOP_ON_ERROR,
                Some(&mut count),
            )?;
        }
        row[0].Result.ok()?;
    }
    for (_, path) in items {
        if shared.source.join(path).is_dir() {
            create(path)?;
        }
    }
    Ok(())
}

/// What is in the folder now, and what Windows knows about each file.
fn state() -> Vec<Value> {
    let root = &shared().root;
    let mut paths = Vec::new();
    collect(root, Path::new(""), &mut paths);
    paths.iter().map(|path| describe(root, path)).collect()
}

fn describe(root: &Path, path: &Path) -> Value {
    let full = root.join(path);
    let mut found = json!({"name": path.to_string_lossy()});
    let flags = FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS;
    let file = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES.0)
        .custom_flags(flags.0)
        .open(&full);
    let file = match file {
        Ok(file) => file,
        Err(error) => {
            found["error"] = error.to_string().into();
            return found;
        }
    };
    let data = file.metadata().unwrap();
    let attributes = data.file_attributes();
    found["folder"] = data.is_dir().into();
    found["size"] = data.len().into();
    match placeholder(&file) {
        Ok(info) => found["placeholder"] = info,
        Err(_) => found["placeholder"] = Value::Null,
    }
    if !data.is_dir() {
        let online = attributes & (FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0) != 0;
        found["online"] = online.into();
        if !online {
            match fs::read(&full) {
                Ok(bytes) => {
                    let digest = Sha256::digest(&bytes);
                    let hex: String = digest[..6]
                        .iter()
                        .map(|byte| format!("{byte:02x}"))
                        .collect();
                    found["sha256"] = hex.into();
                }
                Err(error) => found["error"] = error.to_string().into(),
            }
        }
    }
    found
}

fn placeholder(file: &File) -> windows::core::Result<Value> {
    let mut buffer = [0_u64; 64];
    // SAFETY: an aligned buffer that is larger than the header with our identity.
    unsafe {
        CfGetPlaceholderInfo(
            handle(file),
            CF_PLACEHOLDER_INFO_STANDARD,
            buffer.as_mut_ptr().cast(),
            size_of_val(&buffer) as u32,
            None,
        )?;
        let info = &*buffer.as_ptr().cast::<CF_PLACEHOLDER_STANDARD_INFO>();
        let identity = buffer
            .as_ptr()
            .cast::<u8>()
            .add(offset_of!(CF_PLACEHOLDER_STANDARD_INFO, FileIdentity))
            .cast::<u32>()
            .read_unaligned();
        Ok(json!({
            "entry": shared().paths.get(identity as usize).map(|path| path.to_string_lossy()),
            "in_sync": info.InSyncState == CF_IN_SYNC_STATE_IN_SYNC,
            "modified_bytes": info.ModifiedDataSize,
        }))
    }
}

/// What the program would do after the archive itself changed: give the
/// placeholder a new size and drop its bytes.
fn update(path: &Path, checked: bool) -> windows::core::Result<Value> {
    let name = wide(path);
    let mut flags = CF_UPDATE_FLAG_MARK_IN_SYNC | CF_UPDATE_FLAG_DEHYDRATE;
    if checked {
        flags |= CF_UPDATE_FLAG_VERIFY_IN_SYNC;
    }
    // SAFETY: the protected handle is closed once, and the metadata lives through the call.
    unsafe {
        let file = CfOpenFileWithOplock(PCWSTR(name.as_ptr()), CF_OPEN_FILE_FLAG_EXCLUSIVE)?;
        let metadata = CF_FS_METADATA {
            FileSize: 3,
            ..Default::default()
        };
        let result = CfUpdatePlaceholder(file, Some(&metadata), None, 0, None, flags, None, None);
        CfCloseHandle(file);
        result.map(|()| Value::Null)
    }
}

/// The names that a program sees when it watches the folder.
fn watch() {
    let root = &shared().root;
    let folder = OpenOptions::new()
        .access_mode(FILE_LIST_DIRECTORY.0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
        .open(root)
        .unwrap();
    let mut buffer = vec![0_u64; 16 << 10];
    loop {
        let mut count = 0;
        // SAFETY: a synchronous call with a buffer that it may fill.
        let result = unsafe {
            ReadDirectoryChangesW(
                handle(&folder),
                buffer.as_mut_ptr().cast(),
                (buffer.len() * 8) as u32,
                true,
                FILE_NOTIFY_CHANGE_FILE_NAME
                    | FILE_NOTIFY_CHANGE_DIR_NAME
                    | FILE_NOTIFY_CHANGE_SIZE
                    | FILE_NOTIFY_CHANGE_LAST_WRITE,
                Some(&mut count),
                None,
                None,
            )
        };
        if result.is_err() || count == 0 {
            note("watch lost events", "", Value::Null);
            if result.is_err() {
                return;
            }
            continue;
        }
        let mut at = 0;
        loop {
            // SAFETY: Windows wrote a chain of records, each with its name behind it.
            let (next, action, name) = unsafe {
                let record = &*buffer
                    .as_ptr()
                    .cast::<u8>()
                    .add(at)
                    .cast::<FILE_NOTIFY_INFORMATION>();
                let name = std::slice::from_raw_parts(
                    record.FileName.as_ptr(),
                    record.FileNameLength as usize / 2,
                );
                (
                    record.NextEntryOffset as usize,
                    record.Action,
                    String::from_utf16_lossy(name),
                )
            };
            let action = match action {
                FILE_ACTION_ADDED => "added",
                FILE_ACTION_REMOVED => "removed",
                FILE_ACTION_MODIFIED => "modified",
                FILE_ACTION_RENAMED_OLD_NAME => "renamed from",
                FILE_ACTION_RENAMED_NEW_NAME => "renamed to",
                _ => "other",
            };
            note(&format!("watch: {action}"), &name, Value::Null);
            if next == 0 {
                break;
            }
            at += next;
        }
    }
}

/// The path, the program and the entry behind a callback.
///
/// # Safety
/// `raw` must be the record that Windows gave to the callback.
unsafe fn who(raw: *const CF_CALLBACK_INFO) -> (String, Value) {
    unsafe {
        let info = &*raw;
        let program = info.ProcessInfo.as_ref().map(|process| {
            let image = process.ImagePath.to_string().unwrap_or_default();
            image.rsplit('\\').next().unwrap_or_default().to_owned()
        });
        let entry = (info.FileIdentityLength == 4)
            .then(|| info.FileIdentity.cast::<u32>().read_unaligned())
            .and_then(|index| shared().paths.get(index as usize))
            .map(|path| path.to_string_lossy());
        (
            info.NormalizedPath.to_string().unwrap_or_default(),
            json!({"program": program, "entry": entry}),
        )
    }
}

fn operation(info: &CF_CALLBACK_INFO, kind: CF_OPERATION_TYPE) -> CF_OPERATION_INFO {
    CF_OPERATION_INFO {
        StructSize: size_of::<CF_OPERATION_INFO>() as u32,
        Type: kind,
        ConnectionKey: info.ConnectionKey,
        TransferKey: info.TransferKey,
        CorrelationVector: info.CorrelationVector,
        RequestKey: info.RequestKey,
        ..Default::default()
    }
}

fn parameters<T>(of: CF_OPERATION_PARAMETERS_0) -> CF_OPERATION_PARAMETERS {
    CF_OPERATION_PARAMETERS {
        ParamSize: (offset_of!(CF_OPERATION_PARAMETERS, Anonymous) + size_of::<T>()) as u32,
        Anonymous: of,
    }
}

unsafe extern "system" fn fetch(
    raw: *const CF_CALLBACK_INFO,
    params: *const CF_CALLBACK_PARAMETERS,
) {
    // SAFETY: Windows calls this with the two records of FETCH_DATA.
    unsafe {
        let (name, more) = who(raw);
        note("fetch data", &name, more);
        let info = &*raw;
        let wanted = (*params).Anonymous.FetchData;
        let index = info.FileIdentity.cast::<u32>().read_unaligned() as usize;
        let shared = shared();
        let bytes = shared
            .paths
            .get(index)
            .and_then(|path| fs::read(shared.source.join(path)).ok())
            .unwrap_or_default();
        let start = wanted.RequiredFileOffset as usize;
        let end = start + wanted.RequiredLength as usize;
        let piece = bytes.get(start..end);
        let mut params = parameters::<CF_OPERATION_PARAMETERS_0_0>(CF_OPERATION_PARAMETERS_0 {
            TransferData: CF_OPERATION_PARAMETERS_0_0 {
                CompletionStatus: if piece.is_some() {
                    NTSTATUS(0)
                } else {
                    STATUS_UNSUCCESSFUL
                },
                Buffer: piece
                    .map_or(std::ptr::null(), <[u8]>::as_ptr)
                    .cast::<c_void>(),
                Offset: wanted.RequiredFileOffset,
                Length: wanted.RequiredLength,
                ..Default::default()
            },
        });
        if let Err(error) = CfExecute(
            &operation(info, CF_OPERATION_TYPE_TRANSFER_DATA),
            &mut params,
        ) {
            note(
                "transfer failed",
                &name,
                json!({"error": error.to_string()}),
            );
        }
    }
}

unsafe extern "system" fn opened(raw: *const CF_CALLBACK_INFO, _: *const CF_CALLBACK_PARAMETERS) {
    // SAFETY: Windows calls this with its record.
    let (name, more) = unsafe { who(raw) };
    note("open", &name, more);
}

unsafe extern "system" fn closed(raw: *const CF_CALLBACK_INFO, _: *const CF_CALLBACK_PARAMETERS) {
    // SAFETY: Windows calls this with its record.
    let (name, more) = unsafe { who(raw) };
    note("close", &name, more);
}

unsafe extern "system" fn deleting(raw: *const CF_CALLBACK_INFO, _: *const CF_CALLBACK_PARAMETERS) {
    // SAFETY: Windows calls this with its record, and waits for the answer.
    unsafe {
        let (name, more) = who(raw);
        note("delete?", &name, more);
        let mut params = parameters::<CF_OPERATION_PARAMETERS_0_7>(CF_OPERATION_PARAMETERS_0 {
            AckDelete: CF_OPERATION_PARAMETERS_0_7::default(),
        });
        let _ = CfExecute(&operation(&*raw, CF_OPERATION_TYPE_ACK_DELETE), &mut params);
    }
}

unsafe extern "system" fn deleted(raw: *const CF_CALLBACK_INFO, _: *const CF_CALLBACK_PARAMETERS) {
    // SAFETY: Windows calls this with its record.
    let (name, more) = unsafe { who(raw) };
    note("deleted", &name, more);
}

unsafe extern "system" fn renaming(
    raw: *const CF_CALLBACK_INFO,
    params: *const CF_CALLBACK_PARAMETERS,
) {
    // SAFETY: Windows calls this with its records, and waits for the answer.
    unsafe {
        let (name, mut more) = who(raw);
        let rename = (*params).Anonymous.Rename;
        more["to"] = rename.TargetPath.to_string().unwrap_or_default().into();
        note("rename?", &name, more);
        let mut params = parameters::<CF_OPERATION_PARAMETERS_0_6>(CF_OPERATION_PARAMETERS_0 {
            AckRename: CF_OPERATION_PARAMETERS_0_6::default(),
        });
        let _ = CfExecute(&operation(&*raw, CF_OPERATION_TYPE_ACK_RENAME), &mut params);
    }
}

unsafe extern "system" fn renamed(
    raw: *const CF_CALLBACK_INFO,
    params: *const CF_CALLBACK_PARAMETERS,
) {
    // SAFETY: Windows calls this with its records.
    unsafe {
        let (name, mut more) = who(raw);
        let from = (*params).Anonymous.RenameCompletion.SourcePath;
        more["from"] = from.to_string().unwrap_or_default().into();
        note("renamed", &name, more);
    }
}
