//! A read-only Cloud Files provider: the archive is a sync root whose
//! placeholders are made folder by folder when something lists it, and
//! whose files are decoded when something reads them.

use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::offset_of;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use arcforge_core::archive::CancellationToken;
use serde_json::json;
use windows::Storage::Provider::{
    StorageProviderHardlinkPolicy, StorageProviderHydrationPolicy,
    StorageProviderHydrationPolicyModifier, StorageProviderInSyncPolicy,
    StorageProviderPopulationPolicy, StorageProviderProtectionMode, StorageProviderSyncRootInfo,
    StorageProviderSyncRootManager,
};
use windows::Storage::StorageFolder;
use windows::Win32::Foundation::NTSTATUS;
use windows::Win32::Storage::CloudFilters::*;
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_READONLY, FILE_BASIC_INFO,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::core::{GUID, HSTRING, PCWSTR};

use crate::log::Log;
use crate::source::{Source, ms};
use crate::tree::{Kind, ROOT};
use crate::win::{memory, string, user_sid, wide, wide_path};

const STATUS_ACCESS_DENIED: NTSTATUS = NTSTATUS(0xC000_0022_u32 as i32);
const STATUS_UNSUCCESSFUL: NTSTATUS = NTSTATUS(0xC000_0001_u32 as i32);
/// Transfers are whole 4 KiB pages, except the last one of a file.
const CHUNK: usize = 1024 * 1024;
const PLACEHOLDER_BATCH: usize = 8192;
const PROVIDER_ID: GUID = GUID::from_u128(0x6f2b_6a52_4c1e_4d36_9a52_7a3b_0e8f_8800);

struct State {
    source: Source,
    log: Log,
    transfers: Mutex<HashMap<i64, CancellationToken>>,
    placeholders: Mutex<u64>,
}

pub struct Options {
    pub archive: PathBuf,
    pub root: PathBuf,
    pub shell: bool,
    pub dehydrate: bool,
    pub stop_file: PathBuf,
    pub keep: bool,
}

pub fn serve(options: &Options, log: Log) -> Result<(), String> {
    crate::win::require_system_dll("cldapi.dll")?;
    let source = Source::open(&options.archive)?;
    log.event("opened", source.summary());
    std::fs::create_dir_all(&options.root).map_err(|error| error.to_string())?;
    let root = std::fs::canonicalize(&options.root).map_err(|error| error.to_string())?;
    let root = PathBuf::from(
        root.to_string_lossy()
            .trim_start_matches(r"\\?\")
            .to_string(),
    );
    let state = Arc::new(State {
        source,
        log,
        transfers: Mutex::new(HashMap::new()),
        placeholders: Mutex::new(0),
    });

    let started = Instant::now();
    let shell_id = if options.shell {
        Some(register_shell(&root, &options.archive, options.dehydrate)?)
    } else {
        register_plain(&root, &options.archive, options.dehydrate)?;
        None
    };
    state.log.event(
        "registered",
        json!({"shell": options.shell, "id": shell_id, "ms": ms(started), "root": root.display().to_string()}),
    );

    let table = [
        CF_CALLBACK_REGISTRATION {
            Type: CF_CALLBACK_TYPE_FETCH_PLACEHOLDERS,
            Callback: Some(on_fetch_placeholders),
        },
        CF_CALLBACK_REGISTRATION {
            Type: CF_CALLBACK_TYPE_FETCH_DATA,
            Callback: Some(on_fetch_data),
        },
        CF_CALLBACK_REGISTRATION {
            Type: CF_CALLBACK_TYPE_CANCEL_FETCH_DATA,
            Callback: Some(on_cancel_fetch_data),
        },
        CF_CALLBACK_REGISTRATION {
            Type: CF_CALLBACK_TYPE_NOTIFY_DELETE,
            Callback: Some(on_notify_delete),
        },
        CF_CALLBACK_REGISTRATION {
            Type: CF_CALLBACK_TYPE_NOTIFY_RENAME,
            Callback: Some(on_notify_rename),
        },
        CF_CALLBACK_REGISTRATION {
            Type: CF_CALLBACK_TYPE_NOTIFY_DEHYDRATE,
            Callback: Some(on_notify_dehydrate),
        },
        CF_CALLBACK_REGISTRATION {
            Type: CF_CALLBACK_TYPE_NONE,
            Callback: None,
        },
    ];
    let root_wide = wide_path(&root);
    let started = Instant::now();
    // SAFETY: the table ends with CF_CALLBACK_TYPE_NONE, and `state`
    // outlives the connection: it is disconnected below before the Arc
    // is dropped.
    let key = unsafe {
        CfConnectSyncRoot(
            PCWSTR(root_wide.as_ptr()),
            table.as_ptr(),
            Some(Arc::as_ptr(&state).cast::<c_void>()),
            CF_CONNECT_FLAG_REQUIRE_PROCESS_INFO | CF_CONNECT_FLAG_REQUIRE_FULL_FILE_PATH,
        )
    }
    .map_err(|error| format!("CfConnectSyncRoot: {error}"))?;
    state.log.event("ready", json!({"connect_ms": ms(started)}));

    while !options.stop_file.exists() {
        std::thread::sleep(Duration::from_millis(100));
    }

    state.log.event("stopping", json!({}));
    let started = Instant::now();
    // SAFETY: the key came from CfConnectSyncRoot above.
    let disconnected = unsafe { CfDisconnectSyncRoot(key) };
    let disconnect_ms = ms(started);
    state
        .log
        .event("disconnected", json!({"ms": disconnect_ms}));
    let started = Instant::now();
    let unregistered = match &shell_id {
        Some(id) => StorageProviderSyncRootManager::Unregister(&HSTRING::from(id.as_str()))
            .map_err(|error| error.to_string()),
        // SAFETY: a NUL-terminated path.
        None => unsafe { CfUnregisterSyncRoot(PCWSTR(root_wide.as_ptr())) }
            .map_err(|error| error.to_string()),
    };
    let unregister_ms = ms(started);
    state
        .log
        .event("unregistered", json!({"ms": unregister_ms}));
    let started = Instant::now();
    let removed = if options.keep {
        Ok(())
    } else {
        std::fs::remove_dir_all(&root).map_err(|error| error.to_string())
    };
    let (peak, private) = memory();
    state.log.event(
        "stopped",
        json!({
            "disconnect": disconnected.map_err(|error| error.to_string()).err(),
            "disconnect_ms": disconnect_ms,
            "unregister": unregistered.err(),
            "unregister_ms": unregister_ms,
            "remove": removed.err(),
            "remove_ms": ms(started),
            "placeholders": *state.placeholders.lock().unwrap(),
            "peak_working_set": peak,
            "private_bytes": private,
        }),
    );
    Ok(())
}

/// Remove a sync root that a provider left behind when it was killed.
pub fn unregister(root: &Path, id: Option<&str>) -> Result<serde_json::Value, String> {
    crate::win::require_system_dll("cldapi.dll")?;
    let root_wide = wide_path(root);
    let started = Instant::now();
    let result = match id {
        Some(id) => {
            // SAFETY: plain COM initialization of this thread.
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            StorageProviderSyncRootManager::Unregister(&HSTRING::from(id))
                .map_err(|error| error.to_string())
        }
        // SAFETY: a NUL-terminated path.
        None => unsafe { CfUnregisterSyncRoot(PCWSTR(root_wide.as_ptr())) }
            .map_err(|error| error.to_string()),
    };
    let unregister_ms = ms(started);
    let started = Instant::now();
    let removed = std::fs::remove_dir_all(root).map_err(|error| error.to_string());
    Ok(json!({
        "unregister": result.err(),
        "unregister_ms": unregister_ms,
        "remove": removed.err(),
        "remove_ms": ms(started),
        "root_left": root.exists(),
    }))
}

fn policies(dehydrate: bool) -> CF_SYNC_POLICIES {
    CF_SYNC_POLICIES {
        StructSize: size_of::<CF_SYNC_POLICIES>() as u32,
        Hydration: CF_HYDRATION_POLICY {
            Primary: CF_HYDRATION_POLICY_FULL,
            Modifier: if dehydrate {
                CF_HYDRATION_POLICY_MODIFIER_AUTO_DEHYDRATION_ALLOWED
            } else {
                CF_HYDRATION_POLICY_MODIFIER_NONE
            },
        },
        Population: CF_POPULATION_POLICY {
            Primary: CF_POPULATION_POLICY_FULL,
            Modifier: CF_POPULATION_POLICY_MODIFIER_NONE,
        },
        InSync: CF_INSYNC_POLICY_NONE,
        HardLink: CF_HARDLINK_POLICY_NONE,
        PlaceholderManagement: CF_PLACEHOLDER_MANAGEMENT_POLICY_DEFAULT,
    }
}

fn register_plain(root: &Path, archive: &Path, dehydrate: bool) -> Result<(), String> {
    let name = wide("ArcForge archive probe");
    let version = wide("0.1");
    let identity = archive.to_string_lossy().into_owned().into_bytes();
    let root_identity = (ROOT as u64).to_le_bytes();
    let registration = CF_SYNC_REGISTRATION {
        StructSize: size_of::<CF_SYNC_REGISTRATION>() as u32,
        ProviderName: PCWSTR(name.as_ptr()),
        ProviderVersion: PCWSTR(version.as_ptr()),
        SyncRootIdentity: identity.as_ptr().cast(),
        SyncRootIdentityLength: identity.len() as u32,
        FileIdentity: root_identity.as_ptr().cast(),
        FileIdentityLength: root_identity.len() as u32,
        ProviderId: PROVIDER_ID,
    };
    let policies = policies(dehydrate);
    let root = wide_path(root);
    // SAFETY: every pointer refers to a live local buffer.
    unsafe {
        CfRegisterSyncRoot(
            PCWSTR(root.as_ptr()),
            &registration,
            &policies,
            CF_REGISTER_FLAG_NONE,
        )
    }
    .map_err(|error| format!("CfRegisterSyncRoot: {error}"))
}

/// Register through the storage provider API, which also tells Explorer:
/// the navigation pane entry, the Status column and the cloud states.
fn register_shell(root: &Path, archive: &Path, dehydrate: bool) -> Result<String, String> {
    // SAFETY: plain COM initialization of this thread.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let sid = user_sid().map_err(|error| format!("SID: {error}"))?;
    let label = archive
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "archive".into());
    let id = format!("ArcForgeProbe!{sid}!{}", label.replace('!', "_"));
    let run = || -> windows::core::Result<()> {
        let info = StorageProviderSyncRootInfo::new()?;
        info.SetId(&HSTRING::from(id.as_str()))?;
        let folder =
            StorageFolder::GetFolderFromPathAsync(&HSTRING::from(root.as_os_str()))?.join()?;
        info.SetPath(&folder)?;
        info.SetDisplayNameResource(&HSTRING::from(format!("{label} (archive)")))?;
        info.SetIconResource(&HSTRING::from(r"%SystemRoot%\system32\imageres.dll,-174"))?;
        info.SetHydrationPolicy(StorageProviderHydrationPolicy::Full)?;
        info.SetHydrationPolicyModifier(if dehydrate {
            StorageProviderHydrationPolicyModifier::AutoDehydrationAllowed
        } else {
            StorageProviderHydrationPolicyModifier::None
        })?;
        info.SetPopulationPolicy(StorageProviderPopulationPolicy::Full)?;
        info.SetInSyncPolicy(StorageProviderInSyncPolicy::Default)?;
        info.SetHardlinkPolicy(StorageProviderHardlinkPolicy::None)?;
        info.SetShowSiblingsAsGroup(false)?;
        info.SetVersion(&HSTRING::from("0.1"))?;
        info.SetProtectionMode(StorageProviderProtectionMode::Unknown)?;
        info.SetAllowPinning(false)?;
        let context = windows::Security::Cryptography::CryptographicBuffer::ConvertStringToBinary(
            &HSTRING::from(archive.as_os_str()),
            windows::Security::Cryptography::BinaryStringEncoding::Utf8,
        )?;
        info.SetContext(&context)?;
        StorageProviderSyncRootManager::Register(&info)
    };
    run().map_err(|error| format!("StorageProviderSyncRootManager.Register: {error}"))?;
    Ok(id)
}

/// # Safety
/// `info` is the platform's callback information for this connection.
unsafe fn context<'a>(info: *const CF_CALLBACK_INFO) -> (&'a CF_CALLBACK_INFO, &'a State) {
    // SAFETY: the platform passes a valid CF_CALLBACK_INFO whose context
    // is the State pointer given to CfConnectSyncRoot.
    unsafe {
        let info = &*info;
        (info, &*(info.CallbackContext as *const State))
    }
}

/// The tree node a placeholder was made for: its file identity is the
/// node number. The root has the identity given at registration, or none.
fn node_of(info: &CF_CALLBACK_INFO) -> usize {
    if info.FileIdentity.is_null() || info.FileIdentityLength != 8 {
        return ROOT;
    }
    let mut bytes = [0u8; 8];
    // SAFETY: the identity is 8 bytes long, as checked above.
    unsafe {
        std::ptr::copy_nonoverlapping(info.FileIdentity.cast::<u8>(), bytes.as_mut_ptr(), 8);
    }
    u64::from_le_bytes(bytes) as usize
}

fn process(info: &CF_CALLBACK_INFO) -> String {
    if info.ProcessInfo.is_null() {
        return String::new();
    }
    // SAFETY: requested with CF_CONNECT_FLAG_REQUIRE_PROCESS_INFO; valid
    // for the callback.
    unsafe { string((*info.ProcessInfo).ImagePath) }
}

fn operation(info: &CF_CALLBACK_INFO, kind: CF_OPERATION_TYPE) -> CF_OPERATION_INFO {
    CF_OPERATION_INFO {
        StructSize: size_of::<CF_OPERATION_INFO>() as u32,
        Type: kind,
        ConnectionKey: info.ConnectionKey,
        TransferKey: info.TransferKey,
        CorrelationVector: info.CorrelationVector,
        SyncStatus: std::ptr::null(),
        RequestKey: info.RequestKey,
    }
}

const fn param_size<T>() -> u32 {
    (offset_of!(CF_OPERATION_PARAMETERS, Anonymous) + size_of::<T>()) as u32
}

fn filetime_info(modified: i64, folder: bool) -> FILE_BASIC_INFO {
    FILE_BASIC_INFO {
        CreationTime: modified,
        LastAccessTime: modified,
        LastWriteTime: modified,
        ChangeTime: modified,
        FileAttributes: if folder {
            FILE_ATTRIBUTE_DIRECTORY.0
        } else {
            FILE_ATTRIBUTE_READONLY.0
        },
    }
}

unsafe extern "system" fn on_fetch_placeholders(
    info: *const CF_CALLBACK_INFO,
    _parameters: *const CF_CALLBACK_PARAMETERS,
) {
    // SAFETY: called by the platform for this connection.
    let (info, state) = unsafe { context(info) };
    let started = Instant::now();
    let tree = &state.source.tree;
    let node = node_of(info).min(tree.nodes.len() - 1);
    let children = &tree.nodes[node].children;
    let names: Vec<Vec<u16>> = children
        .iter()
        .map(|&child| wide(&tree.nodes[child].name))
        .collect();
    let ids: Vec<[u8; 8]> = children
        .iter()
        .map(|&child| (child as u64).to_le_bytes())
        .collect();
    let mut infos: Vec<CF_PLACEHOLDER_CREATE_INFO> = children
        .iter()
        .enumerate()
        .map(|(index, &child)| {
            let child = &tree.nodes[child];
            let folder = child.kind == Kind::Folder;
            CF_PLACEHOLDER_CREATE_INFO {
                RelativeFileName: PCWSTR(names[index].as_ptr()),
                FsMetadata: CF_FS_METADATA {
                    BasicInfo: filetime_info(child.modified, folder),
                    FileSize: if folder { 0 } else { child.size as i64 },
                },
                FileIdentity: ids[index].as_ptr().cast(),
                FileIdentityLength: 8,
                Flags: CF_PLACEHOLDER_CREATE_FLAG_MARK_IN_SYNC,
                ..Default::default()
            }
        })
        .collect();
    let total = infos.len();
    let mut failed = 0usize;
    let mut error = None;
    let mut chunks: Vec<&mut [CF_PLACEHOLDER_CREATE_INFO]> =
        infos.chunks_mut(PLACEHOLDER_BATCH).collect();
    if chunks.is_empty() {
        chunks.push(&mut []);
    }
    for chunk in chunks {
        let op = operation(info, CF_OPERATION_TYPE_TRANSFER_PLACEHOLDERS);
        let mut parameters = CF_OPERATION_PARAMETERS {
            ParamSize: param_size::<CF_OPERATION_PARAMETERS_0_4>(),
            Anonymous: CF_OPERATION_PARAMETERS_0 {
                TransferPlaceholders: CF_OPERATION_PARAMETERS_0_4 {
                    Flags: CF_OPERATION_TRANSFER_PLACEHOLDERS_FLAG_DISABLE_ON_DEMAND_POPULATION,
                    CompletionStatus: NTSTATUS(0),
                    PlaceholderTotalCount: total as i64,
                    PlaceholderArray: chunk.as_mut_ptr(),
                    PlaceholderCount: chunk.len() as u32,
                    EntriesProcessed: 0,
                },
            },
        };
        // SAFETY: the array and the names and identities it points to
        // live until the call returns.
        if let Err(problem) = unsafe { CfExecute(&op, &mut parameters) } {
            error = Some(problem.to_string());
        }
        failed += chunk.iter().filter(|item| item.Result.is_err()).count();
    }
    *state.placeholders.lock().unwrap() += (total - failed) as u64;
    state.log.event(
        "fetch_placeholders",
        json!({
            "path": unsafe { string(info.NormalizedPath) },
            "node": node,
            "count": total,
            "failed": failed,
            "error": error,
            "ms": ms(started),
            "process": process(info),
        }),
    );
}

unsafe extern "system" fn on_fetch_data(
    info: *const CF_CALLBACK_INFO,
    parameters: *const CF_CALLBACK_PARAMETERS,
) {
    // SAFETY: called by the platform for this connection, with the
    // FetchData member of the parameters filled in.
    let (info, state) = unsafe { context(info) };
    let fetch = unsafe { (*parameters).Anonymous.FetchData };
    let started = Instant::now();
    let node = node_of(info).min(state.source.tree.nodes.len() - 1);
    let token = CancellationToken::new();
    state
        .transfers
        .lock()
        .unwrap()
        .insert(info.TransferKey, token.clone());

    let file_size = info.FileSize;
    let start = fetch.RequiredFileOffset & !4095;
    let mut buffer = vec![0u8; CHUNK];
    let mut filled = 0usize;
    let mut position = 0i64;
    let mut next = start;
    let mut first_transfer_ms = None;
    let mut transfer = |data: &[u8], offset: i64| -> std::io::Result<()> {
        let op = operation(info, CF_OPERATION_TYPE_TRANSFER_DATA);
        let mut parameters = CF_OPERATION_PARAMETERS {
            ParamSize: param_size::<CF_OPERATION_PARAMETERS_0_0>(),
            Anonymous: CF_OPERATION_PARAMETERS_0 {
                TransferData: CF_OPERATION_PARAMETERS_0_0 {
                    Flags: CF_OPERATION_TRANSFER_DATA_FLAG_NONE,
                    CompletionStatus: NTSTATUS(0),
                    Buffer: data.as_ptr().cast(),
                    Offset: offset,
                    Length: data.len() as i64,
                },
            },
        };
        // SAFETY: `data` lives until the call returns.
        unsafe { CfExecute(&op, &mut parameters) }.map_err(std::io::Error::other)?;
        if first_transfer_ms.is_none() {
            first_transfer_ms = Some(ms(started));
        }
        // SAFETY: keys of this callback.
        let _ = unsafe {
            CfReportProviderProgress(
                info.ConnectionKey,
                info.TransferKey,
                file_size,
                offset + data.len() as i64,
            )
        };
        Ok(())
    };
    let mut sink = |mut data: &[u8]| -> std::io::Result<()> {
        if position < start {
            let skip = ((start - position) as usize).min(data.len());
            data = &data[skip..];
            position += skip as i64;
        }
        while !data.is_empty() {
            let take = (CHUNK - filled).min(data.len());
            buffer[filled..filled + take].copy_from_slice(&data[..take]);
            filled += take;
            position += take as i64;
            data = &data[take..];
            if filled == CHUNK {
                transfer(&buffer, next)?;
                next += CHUNK as i64;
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
        Ok(bytes) if filled > 0 => transfer(&buffer[..filled], next)
            .map(|()| bytes)
            .map_err(|error| error.to_string()),
        other => other,
    };
    let status = match &result {
        Ok(_) => None,
        Err(_) if token.is_cancelled() => Some("canceled"),
        Err(_) => {
            let failure = if state.source.tree.nodes[node].encrypted {
                STATUS_ACCESS_DENIED
            } else {
                STATUS_UNSUCCESSFUL
            };
            let op = operation(info, CF_OPERATION_TYPE_TRANSFER_DATA);
            let mut parameters = CF_OPERATION_PARAMETERS {
                ParamSize: param_size::<CF_OPERATION_PARAMETERS_0_0>(),
                Anonymous: CF_OPERATION_PARAMETERS_0 {
                    TransferData: CF_OPERATION_PARAMETERS_0_0 {
                        Flags: CF_OPERATION_TRANSFER_DATA_FLAG_NONE,
                        CompletionStatus: failure,
                        Buffer: std::ptr::null(),
                        Offset: fetch.RequiredFileOffset,
                        Length: fetch.RequiredLength,
                    },
                },
            };
            // SAFETY: a failure report without a buffer.
            let _ = unsafe { CfExecute(&op, &mut parameters) };
            Some("failed")
        }
    };
    state.transfers.lock().unwrap().remove(&info.TransferKey);
    state.log.event(
        "fetch_data",
        json!({
            "path": unsafe { string(info.NormalizedPath) },
            "node": node,
            "offset": fetch.RequiredFileOffset,
            "length": fetch.RequiredLength,
            "file_size": file_size,
            "bytes": result.as_ref().ok(),
            "error": result.as_ref().err(),
            "status": status,
            "discarded": discarded,
            "first_transfer_ms": first_transfer_ms,
            "ms": ms(started),
            "process": process(info),
        }),
    );
}

unsafe extern "system" fn on_cancel_fetch_data(
    info: *const CF_CALLBACK_INFO,
    _parameters: *const CF_CALLBACK_PARAMETERS,
) {
    // SAFETY: called by the platform for this connection.
    let (info, state) = unsafe { context(info) };
    if let Some(token) = state.transfers.lock().unwrap().get(&info.TransferKey) {
        token.cancel();
    }
    state.log.event(
        "cancel_fetch_data",
        json!({"path": unsafe { string(info.NormalizedPath) }, "process": process(info)}),
    );
}

unsafe extern "system" fn on_notify_delete(
    info: *const CF_CALLBACK_INFO,
    _parameters: *const CF_CALLBACK_PARAMETERS,
) {
    // SAFETY: called by the platform for this connection.
    let (info, state) = unsafe { context(info) };
    let op = operation(info, CF_OPERATION_TYPE_ACK_DELETE);
    let mut parameters = CF_OPERATION_PARAMETERS {
        ParamSize: param_size::<CF_OPERATION_PARAMETERS_0_7>(),
        Anonymous: CF_OPERATION_PARAMETERS_0 {
            AckDelete: CF_OPERATION_PARAMETERS_0_7 {
                Flags: CF_OPERATION_ACK_DELETE_FLAG_NONE,
                CompletionStatus: STATUS_ACCESS_DENIED,
            },
        },
    };
    // SAFETY: an acknowledgment for this callback.
    let result = unsafe { CfExecute(&op, &mut parameters) };
    state.log.event(
        "deny_delete",
        json!({
            "path": unsafe { string(info.NormalizedPath) },
            "ack": result.err().map(|error| error.to_string()),
            "process": process(info),
        }),
    );
}

unsafe extern "system" fn on_notify_rename(
    info: *const CF_CALLBACK_INFO,
    parameters: *const CF_CALLBACK_PARAMETERS,
) {
    // SAFETY: called by the platform for this connection, with the
    // Rename member of the parameters filled in.
    let (info, state) = unsafe { context(info) };
    let target = unsafe { string((*parameters).Anonymous.Rename.TargetPath) };
    let op = operation(info, CF_OPERATION_TYPE_ACK_RENAME);
    let mut parameters = CF_OPERATION_PARAMETERS {
        ParamSize: param_size::<CF_OPERATION_PARAMETERS_0_6>(),
        Anonymous: CF_OPERATION_PARAMETERS_0 {
            AckRename: CF_OPERATION_PARAMETERS_0_6 {
                Flags: CF_OPERATION_ACK_RENAME_FLAG_NONE,
                CompletionStatus: STATUS_ACCESS_DENIED,
            },
        },
    };
    // SAFETY: an acknowledgment for this callback.
    let result = unsafe { CfExecute(&op, &mut parameters) };
    state.log.event(
        "deny_rename",
        json!({
            "path": unsafe { string(info.NormalizedPath) },
            "target": target,
            "ack": result.err().map(|error| error.to_string()),
            "process": process(info),
        }),
    );
}

unsafe extern "system" fn on_notify_dehydrate(
    info: *const CF_CALLBACK_INFO,
    parameters: *const CF_CALLBACK_PARAMETERS,
) {
    // SAFETY: called by the platform for this connection, with the
    // Dehydrate member of the parameters filled in.
    let (info, state) = unsafe { context(info) };
    let reason = unsafe { (*parameters).Anonymous.Dehydrate.Reason.0 };
    let op = operation(info, CF_OPERATION_TYPE_ACK_DEHYDRATE);
    let mut parameters = CF_OPERATION_PARAMETERS {
        ParamSize: param_size::<CF_OPERATION_PARAMETERS_0_5>(),
        Anonymous: CF_OPERATION_PARAMETERS_0 {
            AckDehydrate: CF_OPERATION_PARAMETERS_0_5 {
                Flags: CF_OPERATION_ACK_DEHYDRATE_FLAG_NONE,
                CompletionStatus: NTSTATUS(0),
                FileIdentity: info.FileIdentity,
                FileIdentityLength: info.FileIdentityLength,
            },
        },
    };
    // SAFETY: an acknowledgment for this callback; the identity is the
    // platform's own buffer, valid during the callback.
    let result = unsafe { CfExecute(&op, &mut parameters) };
    state.log.event(
        "dehydrate",
        json!({
            "path": unsafe { string(info.NormalizedPath) },
            "reason": reason,
            "ack": result.err().map(|error| error.to_string()),
            "process": process(info),
        }),
    );
}
