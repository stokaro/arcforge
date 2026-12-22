use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::mem::offset_of;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use windows::Win32::Foundation::{
    HANDLE, NTSTATUS, STATUS_CLOUD_FILE_REQUEST_ABORTED, STATUS_CLOUD_FILE_UNSUCCESSFUL,
};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{
    DACL_SECURITY_INFORMATION, GetTokenInformation, PROTECTED_DACL_SECURITY_INFORMATION,
    PSECURITY_DESCRIPTOR, SetKernelObjectSecurity, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows::Win32::Storage::CloudFilters::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentThreadId, OpenProcessToken};
use windows::core::{GUID, PCWSTR, PWSTR, w};

use crate::{Any, ms};

const TOP: u64 = 1;
const KEY: usize = 8;

pub fn byte(at: u64) -> u8 {
    (at % 251) as u8
}

/// Files that the provider sends piece by piece.
pub const PARTIAL: [(u64, &str, u64); 7] = [
    (30, "Huge.bin", 5 << 30),
    (31, "Resume.bin", 64 << 20),
    (32, "Tail.bin", 16 << 20),
    (33, "Restart.bin", 16 << 20),
    (34, "Dehydrate.bin", 16 << 20),
    (35, "During.bin", 64 << 20),
    (36, "Odd.bin", (16 << 20) + 12345),
];

#[derive(Clone, Copy)]
pub enum Layout {
    Flat(u64),
    Nested(u64),
    Reads,
}

struct Row {
    id: u64,
    name: String,
    size: Option<u64>,
}

impl Layout {
    pub fn parse(name: &str, count: u64) -> Self {
        if name == "flat" {
            Self::Flat(count)
        } else {
            Self::Nested(count)
        }
    }

    fn children(self, parent: u64) -> Vec<Row> {
        let file = |id: u64| Row {
            id,
            name: format!("File {:07}.txt", id % 10_000_000),
            size: Some(1024),
        };
        match (self, parent) {
            (Self::Flat(count), TOP) => (0..count).map(|n| file(10_000_000 + n)).collect(),
            (Self::Nested(count), TOP) => (0..count / 100)
                .map(|n| Row {
                    id: 100 + n,
                    name: format!("Folder {n:05}"),
                    size: None,
                })
                .collect(),
            (Self::Nested(_), parent) => (0..100).map(|n| file(parent * 10_000_000 + n)).collect(),
            (Self::Reads, TOP) => {
                let named = [
                    "Stop.bin",
                    "Fail.bin",
                    "Late.bin",
                    "Silent.bin",
                    "Steady.bin",
                ];
                named
                    .iter()
                    .enumerate()
                    .map(|(n, name)| Row {
                        id: 10 + n as u64,
                        name: (*name).into(),
                        size: Some(8 << 20),
                    })
                    .chain(PARTIAL.iter().map(|(id, name, size)| Row {
                        id: *id,
                        name: (*name).into(),
                        size: Some(*size),
                    }))
                    .chain((0..120).map(|n| Row {
                        id: 1000 + n,
                        name: format!("Crowd {n:03}.bin"),
                        size: Some(65536),
                    }))
                    .collect()
            }
            _ => Vec::new(),
        }
    }
}

#[derive(Clone, Copy)]
pub struct Rules {
    pub demand: bool,
    pub batch: usize,
    pub blocking: bool,
    /// Batches of one folder that are sent at the same time.
    pub threads: usize,
    /// 1: fail with the last-batch flag. 2: without it. 3: never answer.
    pub refuse: u8,
}

struct State {
    layout: Layout,
    rules: Rules,
    started: Instant,
    events: Mutex<Vec<Value>>,
    requests: Mutex<BTreeMap<(i64, i64), Arc<AtomicBool>>>,
    active: AtomicUsize,
    peak: AtomicUsize,
    detached: AtomicBool,
    first: Mutex<Option<f64>>,
    /// Fetches of each file so far.
    fetches: Mutex<BTreeMap<u64, u32>>,
}

static STATE: LazyLock<Mutex<Option<Arc<State>>>> = LazyLock::new(Mutex::default);

fn state() -> Arc<State> {
    STATE.lock().unwrap().clone().expect("provider")
}

impl State {
    fn first(&self) {
        self.first
            .lock()
            .unwrap()
            .get_or_insert_with(|| ms(self.started));
    }

    fn log(&self, event: &str, value: Value) {
        let mut row = json!({"event": event, "at_ms": ms(self.started)});
        for (key, value) in value.as_object().expect("object") {
            row[key] = value.clone();
        }
        self.events.lock().unwrap().push(row);
    }
}

pub fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn open(path: &Path, access: u32) -> std::io::Result<File> {
    OpenOptions::new()
        .access_mode(access)
        .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE).0)
        .custom_flags((FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS).0)
        .open(path)
}

pub struct Provider {
    key: Option<CF_CONNECTION_KEY>,
    root: PathBuf,
}

impl Provider {
    pub fn start(base: &Path, layout: Layout, rules: Rules) -> Any<Self> {
        std::fs::create_dir_all(base)?;
        let root = base.join(format!("Root {}", std::process::id()));
        std::fs::create_dir(&root)?;
        *STATE.lock().unwrap() = Some(Arc::new(State {
            layout,
            rules,
            started: Instant::now(),
            events: Mutex::default(),
            requests: Mutex::default(),
            active: AtomicUsize::new(0),
            peak: AtomicUsize::new(0),
            detached: AtomicBool::new(false),
            first: Mutex::default(),
            fetches: Mutex::default(),
        }));
        let marker = b"explorer-progress-probe";
        let registration = CF_SYNC_REGISTRATION {
            StructSize: size_of::<CF_SYNC_REGISTRATION>() as u32,
            ProviderName: w!("Explorer progress probe"),
            ProviderVersion: w!("1"),
            ProviderId: GUID::from_u128(0x3b0f_9a11_7d5c_4d61_8a0e_5b1f_2c6d_9101),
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
                Primary: if rules.demand {
                    CF_POPULATION_POLICY_FULL
                } else {
                    CF_POPULATION_POLICY_ALWAYS_FULL
                },
                Modifier: CF_POPULATION_POLICY_MODIFIER_NONE,
            },
            InSync: CF_INSYNC_POLICY_NONE,
            HardLink: CF_HARDLINK_POLICY_NONE,
            PlaceholderManagement: CF_PLACEHOLDER_MANAGEMENT_POLICY_DEFAULT,
        };
        let flags = if rules.demand {
            CF_REGISTER_FLAG_DISABLE_ON_DEMAND_POPULATION_ON_ROOT
        } else {
            CF_REGISTER_FLAG_NONE
        };
        let name = wide(&root);
        let table = [
            (CF_CALLBACK_TYPE_FETCH_DATA, fetch as CallbackFn),
            (CF_CALLBACK_TYPE_CANCEL_FETCH_DATA, cancel_data),
            (CF_CALLBACK_TYPE_FETCH_PLACEHOLDERS, placeholders),
            (
                CF_CALLBACK_TYPE_CANCEL_FETCH_PLACEHOLDERS,
                cancel_placeholders,
            ),
        ]
        .map(|(kind, call)| CF_CALLBACK_REGISTRATION {
            Type: kind,
            Callback: Some(call),
        });
        let mut table = table.to_vec();
        table.push(CF_CALLBACK_REGISTRATION {
            Type: CF_CALLBACK_TYPE_NONE,
            Callback: None,
        });
        // SAFETY: every borrowed input lives through its call, and the
        // callbacks are static functions.
        let key = unsafe {
            CfRegisterSyncRoot(PCWSTR(name.as_ptr()), &registration, &policies, flags)?;
            CfConnectSyncRoot(
                PCWSTR(name.as_ptr()),
                table.as_ptr(),
                None,
                CF_CONNECT_FLAG_BLOCK_SELF_IMPLICIT_HYDRATION
                    | CF_CONNECT_FLAG_REQUIRE_PROCESS_INFO,
            )?
        };
        Ok(Self {
            key: Some(key),
            root,
        })
    }

    pub fn publish_top(&self) -> Any<PathBuf> {
        let row = Row {
            id: TOP,
            name: "Archive.zip".into(),
            size: None,
        };
        create(&self.root, &[row], state().rules.demand)?;
        Ok(self.root.join("Archive.zip"))
    }

    /// Create one folder after another. Batches of one folder can overlap.
    pub fn publish_all(&self, view: &Path) -> Any<()> {
        let state = state();
        let mut todo = vec![(view.to_owned(), TOP)];
        while let Some((path, id)) = todo.pop() {
            let rows = state.layout.children(id);
            let batches: Vec<_> = rows.chunks(state.rules.batch).collect();
            let next = AtomicUsize::new(0);
            let failed = AtomicBool::new(false);
            std::thread::scope(|scope| {
                for _ in 0..state.rules.threads {
                    scope.spawn(|| {
                        while let Some(rows) = batches.get(next.fetch_add(1, Ordering::Relaxed)) {
                            if create(&path, rows, false).is_err() {
                                failed.store(true, Ordering::Release);
                            }
                            state.first();
                        }
                    });
                }
            });
            if failed.load(Ordering::Acquire) {
                return Err("a batch failed".into());
            }
            todo.extend(
                rows.iter()
                    .filter(|r| r.size.is_none())
                    .map(|r| (path.join(&r.name), r.id)),
            );
        }
        Ok(())
    }

    pub fn first_batch(&self) -> Option<f64> {
        *state().first.lock().unwrap()
    }

    /// Bytes of the file that the platform keeps on the disk.
    pub fn present(&self, path: &Path) -> Any<Value> {
        let file = open(path, FILE_READ_ATTRIBUTES.0)?;
        let mut ranges = [CF_FILE_RANGE::default(); 32];
        let mut bytes = 0;
        // SAFETY: a live handle and an output of the stated size.
        let result = unsafe {
            CfGetPlaceholderRangeInfo(
                HANDLE(file.as_raw_handle()),
                CF_PLACEHOLDER_RANGE_INFO_ONDISK,
                0,
                i64::MAX,
                ranges.as_mut_ptr().cast(),
                size_of_val(&ranges) as u32,
                Some(&mut bytes),
            )
        };
        let rows: Vec<_> = ranges[..bytes as usize / size_of::<CF_FILE_RANGE>()]
            .iter()
            .map(|r| json!([r.StartingOffset, r.Length]))
            .collect();
        Ok(json!({"result": format!("{result:?}"), "ranges": rows}))
    }

    pub fn dehydrate(&self, path: &Path) -> String {
        // SAFETY: a live handle and no overlapped structure.
        let result =
            open(path, (FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES).0).map(|file| unsafe {
                CfDehydratePlaceholder(
                    HANDLE(file.as_raw_handle()),
                    0,
                    -1,
                    CF_DEHYDRATE_FLAG_NONE,
                    None,
                )
            });
        format!("{result:?}")
    }

    pub fn state(&self, path: &Path) -> Any<String> {
        let file = open(path, FILE_READ_ATTRIBUTES.0)?;
        let attributes = file.metadata()?.file_attributes();
        let mut info = FILE_ATTRIBUTE_TAG_INFO::default();
        // SAFETY: a live handle and an output of the stated size.
        let state = unsafe {
            GetFileInformationByHandleEx(
                HANDLE(file.as_raw_handle()),
                FileAttributeTagInfo,
                std::ptr::from_mut(&mut info).cast(),
                size_of_val(&info) as u32,
            )?;
            CfGetPlaceholderStateFromAttributeTag(info.FileAttributes, info.ReparseTag)
        };
        Ok(format!("attributes {attributes:#x}, state {:#x}", state.0))
    }

    /// The product's read-only list: this user reads, the system has all.
    pub fn lock(&self, path: &Path) -> Any<()> {
        permissions(path, "OICI", "FRFX")
    }

    pub fn unlock(&self, path: &Path) -> Any<()> {
        permissions(path, "", "0x001301a9")
    }

    pub fn detach(&self) {
        state().detached.store(true, Ordering::Release);
        state().events.lock().unwrap().clear();
    }

    pub fn events(&self) -> Vec<Value> {
        let state = state();
        let mut rows = state.events.lock().unwrap().clone();
        rows.push(
            json!({"event": "summary", "peak_callbacks": state.peak.load(Ordering::Acquire)}),
        );
        rows
    }

    pub fn stop(mut self) -> Any<()> {
        // A fresh process removes the root, so that a leftover request or
        // folder cannot hang this one.
        let name = wide(&self.root);
        // SAFETY: the key came from the connection. The path is terminated.
        unsafe {
            CfDisconnectSyncRoot(self.key.take().expect("key"))?;
            CfUnregisterSyncRoot(PCWSTR(name.as_ptr()))?;
        }
        if self.root.exists() {
            for row in std::fs::read_dir(&self.root)? {
                let _ = permissions(&row?.path(), "OICI", "FA");
            }
            std::fs::remove_dir_all(&self.root)?;
        }
        Ok(())
    }
}

fn permissions(path: &Path, inherit: &str, rights: &str) -> Any<()> {
    let file = open(path, (WRITE_DAC | FILE_READ_ATTRIBUTES).0)?;
    let sddl = format!("D:P(A;{inherit};{rights};;;{})(A;OICI;FA;;;SY)", sid()?);
    let sddl: Vec<u16> = sddl.encode_utf16().chain([0]).collect();
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: a terminated string, a live handle and output. The small
    // descriptor stays allocated until this short process ends.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(sddl.as_ptr()),
            SDDL_REVISION_1,
            &mut descriptor,
            None,
        )?;
        SetKernelObjectSecurity(
            HANDLE(file.as_raw_handle()),
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            descriptor,
        )?;
    }
    Ok(())
}

fn sid() -> Any<String> {
    // SAFETY: an aligned buffer large enough for a user SID. The token
    // and the text stay allocated until this short process ends.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let mut buffer = [0u64; 64];
        let mut length = 0;
        GetTokenInformation(
            token,
            TokenUser,
            Some(buffer.as_mut_ptr().cast()),
            512,
            &mut length,
        )?;
        let mut text = PWSTR::null();
        ConvertSidToStringSidW((*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut text)?;
        Ok(text.to_string()?)
    }
}

struct Table {
    _names: Vec<Vec<u16>>,
    _keys: Vec<[u8; KEY]>,
    rows: Vec<CF_PLACEHOLDER_CREATE_INFO>,
}

fn table(entries: &[Row], demand: bool) -> Table {
    let names: Vec<_> = entries.iter().map(|e| wide(Path::new(&e.name))).collect();
    let keys: Vec<_> = entries.iter().map(|e| e.id.to_le_bytes()).collect();
    let rows = entries
        .iter()
        .enumerate()
        .map(|(n, entry)| {
            let mut flags = CF_PLACEHOLDER_CREATE_FLAG_MARK_IN_SYNC;
            if entry.size.is_none() && !demand {
                flags |= CF_PLACEHOLDER_CREATE_FLAG_DISABLE_ON_DEMAND_POPULATION;
            }
            let time = 133_800_000_000_000_000;
            CF_PLACEHOLDER_CREATE_INFO {
                RelativeFileName: PCWSTR(names[n].as_ptr()),
                FsMetadata: CF_FS_METADATA {
                    BasicInfo: FILE_BASIC_INFO {
                        CreationTime: time,
                        LastAccessTime: time,
                        LastWriteTime: time,
                        ChangeTime: time,
                        FileAttributes: if entry.size.is_none() {
                            FILE_ATTRIBUTE_DIRECTORY.0
                        } else {
                            FILE_ATTRIBUTE_READONLY.0
                        },
                    },
                    FileSize: entry.size.unwrap_or_default() as i64,
                },
                FileIdentity: keys[n].as_ptr().cast(),
                FileIdentityLength: KEY as u32,
                Flags: flags,
                ..Default::default()
            }
        })
        .collect();
    Table {
        _names: names,
        _keys: keys,
        rows,
    }
}

fn create(parent: &Path, entries: &[Row], demand: bool) -> Any<()> {
    let base = wide(parent);
    let mut table = table(entries, demand);
    let mut count = 0;
    // SAFETY: the table owns every pointer in its rows.
    unsafe {
        CfCreatePlaceholders(
            PCWSTR(base.as_ptr()),
            &mut table.rows,
            CF_CREATE_FLAG_STOP_ON_ERROR,
            Some(&mut count),
        )?
    };
    if count as usize != entries.len() {
        return Err("short batch".into());
    }
    Ok(())
}

type CallbackFn = unsafe extern "system" fn(*const CF_CALLBACK_INFO, *const CF_CALLBACK_PARAMETERS);

/// The values a request needs after its callback returns.
#[derive(Clone, Copy)]
struct Request {
    connection: i64,
    transfer: i64,
    request: i64,
    id: u64,
    size: i64,
    process: u32,
}

impl Request {
    unsafe fn new(raw: *const CF_CALLBACK_INFO) -> Self {
        // SAFETY: the platform supplies a valid record and process info.
        unsafe {
            let info = &*raw;
            let mut id = [0; KEY];
            if info.FileIdentityLength as usize == KEY {
                std::ptr::copy_nonoverlapping(info.FileIdentity.cast::<u8>(), id.as_mut_ptr(), KEY);
            }
            Self {
                connection: info.ConnectionKey.0,
                transfer: info.TransferKey,
                request: info.RequestKey,
                id: u64::from_le_bytes(id),
                size: info.FileSize,
                process: info.ProcessInfo.as_ref().map_or(0, |p| p.ProcessId),
            }
        }
    }

    fn json(&self) -> Value {
        json!({"transfer": format!("{:x}", self.transfer), "request": format!("{:x}", self.request),
               "id": self.id, "size": self.size, "process": self.process,
               // SAFETY: no arguments.
               "thread": unsafe { GetCurrentThreadId() }})
    }

    fn operation(&self, kind: CF_OPERATION_TYPE) -> CF_OPERATION_INFO {
        CF_OPERATION_INFO {
            StructSize: size_of::<CF_OPERATION_INFO>() as u32,
            Type: kind,
            ConnectionKey: CF_CONNECTION_KEY(self.connection),
            TransferKey: self.transfer,
            RequestKey: self.request,
            ..Default::default()
        }
    }

    fn placeholders(
        &self,
        entries: &[Row],
        total: usize,
        flags: CF_OPERATION_TRANSFER_PLACEHOLDERS_FLAGS,
        status: NTSTATUS,
    ) -> Result<(), String> {
        let mut table = table(entries, true);
        let mut params = CF_OPERATION_PARAMETERS {
            ParamSize: (offset_of!(CF_OPERATION_PARAMETERS, Anonymous)
                + size_of::<CF_OPERATION_PARAMETERS_0_4>()) as u32,
            Anonymous: CF_OPERATION_PARAMETERS_0 {
                TransferPlaceholders: CF_OPERATION_PARAMETERS_0_4 {
                    Flags: flags,
                    CompletionStatus: status,
                    PlaceholderTotalCount: total as i64,
                    PlaceholderArray: table.rows.as_mut_ptr(),
                    PlaceholderCount: table.rows.len() as u32,
                    EntriesProcessed: 0,
                },
            },
        };
        // SAFETY: the table owns the rows and their pointers.
        let sent = unsafe {
            CfExecute(
                &self.operation(CF_OPERATION_TYPE_TRANSFER_PLACEHOLDERS),
                &mut params,
            )
        };
        let failed = table.rows.iter().filter(|r| r.Result.is_err()).count();
        if sent.is_err() || failed > 0 {
            return Err(format!("{sent:?}, {failed} failed rows"));
        }
        Ok(())
    }

    /// Ask the platform to drop what it has of the file and start again.
    fn restart(&self) -> windows::core::Result<()> {
        let mut params = CF_OPERATION_PARAMETERS {
            ParamSize: (offset_of!(CF_OPERATION_PARAMETERS, Anonymous)
                + size_of::<CF_OPERATION_PARAMETERS_0_3>()) as u32,
            Anonymous: CF_OPERATION_PARAMETERS_0 {
                RestartHydration: CF_OPERATION_PARAMETERS_0_3 {
                    Flags: CF_OPERATION_RESTART_HYDRATION_FLAG_MARK_IN_SYNC,
                    ..Default::default()
                },
            },
        };
        // SAFETY: no pointers in the parameters.
        unsafe {
            CfExecute(
                &self.operation(CF_OPERATION_TYPE_RESTART_HYDRATION),
                &mut params,
            )
        }
    }

    fn transfer(
        &self,
        offset: i64,
        length: i64,
        status: NTSTATUS,
        data: Option<&[u8]>,
    ) -> windows::core::Result<()> {
        let mut params = CF_OPERATION_PARAMETERS {
            ParamSize: (offset_of!(CF_OPERATION_PARAMETERS, Anonymous)
                + size_of::<CF_OPERATION_PARAMETERS_0_0>()) as u32,
            Anonymous: CF_OPERATION_PARAMETERS_0 {
                TransferData: CF_OPERATION_PARAMETERS_0_0 {
                    Flags: CF_OPERATION_TRANSFER_DATA_FLAG_NONE,
                    CompletionStatus: status,
                    Buffer: data.map_or(std::ptr::null(), |d| d.as_ptr().cast()),
                    Offset: offset,
                    Length: length,
                },
            },
        };
        // SAFETY: the data and parameters outlive the call.
        unsafe {
            CfExecute(
                &self.operation(CF_OPERATION_TYPE_TRANSFER_DATA),
                &mut params,
            )
        }
    }
}

struct Active(Arc<State>);

impl Active {
    fn new(state: &Arc<State>) -> Self {
        let now = state.active.fetch_add(1, Ordering::AcqRel) + 1;
        state.peak.fetch_max(now, Ordering::AcqRel);
        Self(state.clone())
    }
}

impl Drop for Active {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::AcqRel);
    }
}

unsafe extern "system" fn fetch(
    raw: *const CF_CALLBACK_INFO,
    params: *const CF_CALLBACK_PARAMETERS,
) {
    let state = state();
    let active = Active::new(&state);
    // SAFETY: the platform's record for this callback type.
    let (request, data) = unsafe { (Request::new(raw), (*params).Anonymous.FetchData) };
    let mut row = request.json();
    row["range"] = json!([
        data.RequiredFileOffset,
        data.RequiredLength,
        data.OptionalFileOffset,
        data.OptionalLength
    ]);
    row["flags"] = data.Flags.0.into();
    state.log("fetch", row);
    let cancel = Arc::new(AtomicBool::new(false));
    let old = state
        .requests
        .lock()
        .unwrap()
        .insert((request.transfer, request.request), cancel.clone());
    if old.is_some() {
        state.log("duplicate key", request.json());
    }
    let work = move || {
        serve(
            &state,
            request,
            data.RequiredFileOffset,
            data.RequiredLength,
            &cancel,
        )
    };
    if crate::provider::state().rules.blocking {
        work();
    } else {
        drop(active);
        std::thread::spawn(work);
    }
}

/// Send a file in order, and check what the platform does with a part of it.
fn pieces(state: &State, request: Request, offset: i64, length: i64, cancel: &AtomicBool) {
    let attempt = {
        let mut fetches = state.fetches.lock().unwrap();
        let count = fetches.entry(request.id).or_default();
        *count += 1;
        *count
    };
    let end = offset + length;
    if request.id == 33 && attempt == 2 {
        let result = request.restart();
        state.log(
            "restart",
            json!({"id": request.id, "result": format!("{result:?}")}),
        );
        return;
    }
    // Wrong bytes in the first attempt show whether they survive.
    let wrong = (matches!(request.id, 33 | 34) && attempt == 1) as u8;
    let pause = if matches!(request.id, 31 | 35) { 50 } else { 0 };
    let mut at = offset;
    let mut result = Ok(());
    let mut chunk = Vec::with_capacity(1 << 20);
    while at < end && result.is_ok() && !cancel.load(Ordering::Acquire) {
        let count = (end - at).min(1 << 20);
        let last = at + count == end;
        if last
            && matches!(request.id, 32 | 33 | 34 | 36)
            && attempt <= 2
            && !(attempt == 2 && request.id == 34)
        {
            let failed = request.transfer(at, count, STATUS_CLOUD_FILE_UNSUCCESSFUL, None);
            state.log(
                "tail failed",
                json!({"id": request.id, "at": at, "count": count, "result": format!("{failed:?}")}),
            );
            return;
        }
        chunk.clear();
        chunk.extend((at..at + count).map(|n| byte(n as u64).wrapping_add(wrong)));
        result = request.transfer(at, count, NTSTATUS(0), Some(&chunk));
        at += count;
        if pause > 0 {
            std::thread::sleep(Duration::from_millis(pause));
        }
    }
    let mut row = request.json();
    row["at"] = at.into();
    row["result"] = format!("{result:?}").into();
    row["canceled"] = cancel.load(Ordering::Acquire).into();
    state.log("pieces", row);
}

fn serve(state: &State, request: Request, offset: i64, length: i64, cancel: &AtomicBool) {
    if (30..40).contains(&request.id) {
        pieces(state, request, offset, length, cancel);
        state
            .requests
            .lock()
            .unwrap()
            .remove(&(request.transfer, request.request));
        return;
    }
    // Stop, Fail and Late differ after a cancel. Silent never reports.
    let (delay, report) = match request.id {
        10 | 11 => (4, true),
        12 => (4, true),
        13 => (75, false),
        14 => (75, true),
        _ => (if request.id >= 1000 { 3 } else { 0 }, true),
    };
    let until = Instant::now() + Duration::from_secs(delay);
    let mut reported = Instant::now();
    while Instant::now() < until {
        if cancel.load(Ordering::Acquire) && request.id != 12 {
            let answer = (request.id == 11).then(|| {
                format!(
                    "{:?}",
                    request.transfer(offset, length, STATUS_CLOUD_FILE_REQUEST_ABORTED, None)
                )
            });
            let mut row = request.json();
            row["answer"] = json!(answer);
            state.log("stopped", row);
            state
                .requests
                .lock()
                .unwrap()
                .remove(&(request.transfer, request.request));
            return;
        }
        if report && reported.elapsed() > Duration::from_secs(5) {
            reported = Instant::now();
            // SAFETY: plain values of a request without a completion yet.
            let result = unsafe {
                CfReportProviderProgress(
                    CF_CONNECTION_KEY(request.connection),
                    request.transfer,
                    length,
                    0,
                )
            };
            if result.is_err() {
                state.log("report failed", json!({"error": format!("{result:?}")}));
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut at = offset;
    let mut result = Ok(());
    while at < offset + length && result.is_ok() {
        let count = (offset + length - at).min(1 << 20);
        let bytes: Vec<u8> = (at..at + count).map(|n| byte(n as u64)).collect();
        result = request.transfer(at, count, NTSTATUS(0), Some(&bytes));
        at += count;
    }
    let mut row = request.json();
    row["result"] = format!("{result:?}").into();
    row["canceled"] = cancel.load(Ordering::Acquire).into();
    state.log("served", row);
    state
        .requests
        .lock()
        .unwrap()
        .remove(&(request.transfer, request.request));
}

unsafe extern "system" fn cancel_data(
    raw: *const CF_CALLBACK_INFO,
    params: *const CF_CALLBACK_PARAMETERS,
) {
    let state = state();
    // SAFETY: the platform's record for this callback type.
    let (request, cancel) = unsafe { (Request::new(raw), (*params).Anonymous.Cancel) };
    // SAFETY: a cancel of FETCH_DATA fills this member.
    let range = unsafe { cancel.Anonymous.FetchData };
    let mut row = request.json();
    row["flags"] = cancel.Flags.0.into();
    row["range"] = json!([range.FileOffset, range.Length]);
    let requests = state.requests.lock().unwrap();
    let exact = requests.get(&(request.transfer, request.request));
    row["same_keys"] = exact.is_some().into();
    row["same_transfer"] = requests
        .keys()
        .filter(|(t, _)| *t == request.transfer)
        .count()
        .into();
    if let Some(flag) = exact {
        flag.store(true, Ordering::Release);
    }
    drop(requests);
    state.log("cancel", row);
}

unsafe extern "system" fn placeholders(
    raw: *const CF_CALLBACK_INFO,
    _: *const CF_CALLBACK_PARAMETERS,
) {
    let state = state();
    let _active = Active::new(&state);
    let started = Instant::now();
    // SAFETY: the platform's record for this callback type.
    let request = unsafe { Request::new(raw) };
    let refuse = if state.detached.load(Ordering::Acquire) {
        1
    } else {
        state.rules.refuse
    };
    let mut row = request.json();
    if refuse != 0 {
        if refuse < 3 {
            let flags = if refuse == 1 {
                CF_OPERATION_TRANSFER_PLACEHOLDERS_FLAG_DISABLE_ON_DEMAND_POPULATION
            } else {
                CF_OPERATION_TRANSFER_PLACEHOLDERS_FLAG_NONE
            };
            let sent = request.placeholders(&[], 0, flags, STATUS_CLOUD_FILE_UNSUCCESSFUL);
            row["result"] = format!("{sent:?}").into();
        }
        state.log("refused placeholders", row);
        return;
    }
    let entries = state.layout.children(request.id);
    let total = entries.len();
    let batches: Vec<_> = entries.chunks(state.rules.batch).collect();
    let (last, others) = batches.split_last().expect("rows");
    let next = AtomicUsize::new(0);
    let errors = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..state.rules.threads.min(others.len()) {
            scope.spawn(|| {
                while let Some(rows) = others.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if let Err(e) = request.placeholders(
                        rows,
                        total,
                        CF_OPERATION_TRANSFER_PLACEHOLDERS_FLAG_NONE,
                        NTSTATUS(0),
                    ) {
                        errors.lock().unwrap().push(e);
                    }
                    state.first();
                }
            });
        }
    });
    if let Err(e) = request.placeholders(
        last,
        total,
        CF_OPERATION_TRANSFER_PLACEHOLDERS_FLAG_DISABLE_ON_DEMAND_POPULATION,
        NTSTATUS(0),
    ) {
        errors.lock().unwrap().push(e);
    }
    state.first();
    row["rows"] = total.into();
    row["ms"] = ms(started).into();
    row["errors"] = json!(errors.into_inner().unwrap());
    state.log("placeholders", row);
}

unsafe extern "system" fn cancel_placeholders(
    raw: *const CF_CALLBACK_INFO,
    _: *const CF_CALLBACK_PARAMETERS,
) {
    // SAFETY: the platform's record for this callback type.
    let request = unsafe { Request::new(raw) };
    state().log("cancel placeholders", request.json());
}
