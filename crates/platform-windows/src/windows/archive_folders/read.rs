//! Cloud Files fetch and cancel callbacks. The OS may call them concurrently.
//! Only the synchronous callbacks see OS pointers. A request keeps its
//! source alive independently of a concurrent close or disconnect.

use std::collections::BTreeMap;
use std::mem::offset_of;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use windows_api::Win32::Foundation::{
    NTSTATUS, STATUS_CLOUD_FILE_ACCESS_DENIED, STATUS_CLOUD_FILE_REQUEST_ABORTED,
    STATUS_CLOUD_FILE_UNSUCCESSFUL,
};
use windows_api::Win32::Storage::CloudFilters::*;

use super::{Source, members};

const CHUNK: usize = 1 << 20;
type Request = (i64, i64, i64);

#[derive(Default)]
struct Registry {
    sources: BTreeMap<u64, Arc<dyn Source>>,
    pending: BTreeMap<Request, (u64, Arc<AtomicBool>)>,
}

#[derive(Default)]
pub(super) struct State(Mutex<Registry>);

// A helper owns a single connection. Keep an empty registry alive even
// after a failed disconnect, rather than passing a borrowed context to C.
pub(super) static STATE: LazyLock<State> = LazyLock::new(State::default);

impl State {
    pub(super) fn attach(&self, id: u64, source: Arc<dyn Source>) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .sources
            .insert(id, source);
    }

    pub(super) fn detach(&self, id: u64) {
        let mut registry = self.0.lock().unwrap_or_else(|e| e.into_inner());
        for (view, flag) in registry.pending.values() {
            if *view == id {
                flag.store(true, Ordering::Release);
            }
        }
        let source = registry.sources.remove(&id);
        drop(registry);
        drop(source);
    }

    fn begin(&self, view: u64, request: Request) -> Option<Read<'_>> {
        let mut registry = self.0.lock().ok()?;
        let source = registry.sources.get(&view)?.clone();
        if registry.pending.contains_key(&request) {
            return None;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        registry.pending.insert(request, (view, cancel.clone()));
        Some(Read {
            state: self,
            request,
            source,
            cancel,
        })
    }

    fn cancel(&self, request: Request) {
        if let Ok(registry) = self.0.lock()
            && let Some((_, flag)) = registry.pending.get(&request)
        {
            flag.store(true, Ordering::Release);
        }
    }
}

struct Read<'a> {
    state: &'a State,
    request: Request,
    source: Arc<dyn Source>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Read<'_> {
    fn drop(&mut self) {
        if let Ok(mut registry) = self.state.0.lock() {
            registry.pending.remove(&self.request);
        }
    }
}

pub(super) fn callbacks() -> [CF_CALLBACK_REGISTRATION; 3] {
    [
        CF_CALLBACK_REGISTRATION {
            Type: CF_CALLBACK_TYPE_FETCH_DATA,
            Callback: Some(fetch),
        },
        CF_CALLBACK_REGISTRATION {
            Type: CF_CALLBACK_TYPE_CANCEL_FETCH_DATA,
            Callback: Some(cancel),
        },
        CF_CALLBACK_REGISTRATION {
            Type: CF_CALLBACK_TYPE_NONE,
            Callback: None,
        },
    ]
}

fn request(info: &CF_CALLBACK_INFO) -> Request {
    (info.ConnectionKey.0, info.TransferKey, info.RequestKey)
}

unsafe extern "system" fn cancel(raw: *const CF_CALLBACK_INFO, _: *const CF_CALLBACK_PARAMETERS) {
    // SAFETY: Cloud Files supplies this record for the callback's lifetime.
    if let Some(info) = unsafe { raw.as_ref() } {
        STATE.cancel(request(info));
    }
}

unsafe extern "system" fn fetch(
    raw: *const CF_CALLBACK_INFO,
    params: *const CF_CALLBACK_PARAMETERS,
) {
    // SAFETY: the OS calls this function for FETCH_DATA with these two
    // records and the FetchData union member valid through our return.
    let (Some(info), Some(params)) = (unsafe { raw.as_ref() }, unsafe { params.as_ref() }) else {
        return;
    };
    let fetch = unsafe { params.Anonymous.FetchData };
    let mut at = fetch.RequiredFileOffset;
    let Some(end) = at.checked_add(fetch.RequiredLength) else {
        return;
    };
    let result = catch_unwind(AssertUnwindSafe(|| {
        if info.FileIdentity.is_null()
            || info.FileIdentityLength as usize != members::KEY_SIZE
            || at < 0
            || at % 4096 != 0
            || at >= end
            || end > info.FileSize
        {
            return Err(STATUS_CLOUD_FILE_ACCESS_DENIED);
        }
        // SAFETY: the platform supplied the checked number of identity
        // bytes. Decode as bytes without relying on pointer alignment.
        let key = unsafe {
            std::slice::from_raw_parts(info.FileIdentity.cast::<u8>(), members::KEY_SIZE)
        };
        let (view, item) = members::decode(key).ok_or(STATUS_CLOUD_FILE_ACCESS_DENIED)?;
        let read = STATE
            .begin(view, request(info))
            .ok_or(STATUS_CLOUD_FILE_ACCESS_DENIED)?;
        while at < end {
            let count = (end - at).min(CHUNK as i64) as usize;
            if read.cancel.load(Ordering::Acquire) {
                return Err(STATUS_CLOUD_FILE_REQUEST_ABORTED);
            }
            let bytes = read
                .source
                .read(item, at as u64, count, read.cancel.clone())
                .map_err(|_| STATUS_CLOUD_FILE_UNSUCCESSFUL)?;
            if bytes.len() != count || !read.source.current() {
                return Err(STATUS_CLOUD_FILE_UNSUCCESSFUL);
            }
            if read.cancel.load(Ordering::Acquire) {
                return Err(STATUS_CLOUD_FILE_REQUEST_ABORTED);
            }
            transfer(info, at, count as i64, NTSTATUS(0), Some(&bytes))
                .map_err(|_| STATUS_CLOUD_FILE_UNSUCCESSFUL)?;
            at += count as i64;
            // SAFETY: the keys belong to this callback. Progress describes
            // only the bytes transferred for this request.
            let _ = unsafe {
                CfReportProviderProgress(
                    info.ConnectionKey,
                    info.TransferKey,
                    fetch.RequiredLength,
                    at - fetch.RequiredFileOffset,
                )
            };
        }
        Ok(())
    }));
    if let Err(status) = result.unwrap_or(Err(STATUS_CLOUD_FILE_UNSUCCESSFUL))
        && at < end
    {
        let _ = transfer(info, at, end - at, status, None);
    }
}

fn transfer(
    info: &CF_CALLBACK_INFO,
    at: i64,
    len: i64,
    status: NTSTATUS,
    data: Option<&[u8]>,
) -> windows_api::core::Result<()> {
    let op = CF_OPERATION_INFO {
        StructSize: size_of::<CF_OPERATION_INFO>() as u32,
        Type: CF_OPERATION_TYPE_TRANSFER_DATA,
        ConnectionKey: info.ConnectionKey,
        TransferKey: info.TransferKey,
        CorrelationVector: info.CorrelationVector,
        RequestKey: info.RequestKey,
        ..Default::default()
    };
    let mut params = CF_OPERATION_PARAMETERS {
        ParamSize: (offset_of!(CF_OPERATION_PARAMETERS, Anonymous)
            + size_of::<CF_OPERATION_PARAMETERS_0_0>()) as u32,
        Anonymous: CF_OPERATION_PARAMETERS_0 {
            TransferData: CF_OPERATION_PARAMETERS_0_0 {
                Flags: CF_OPERATION_TRANSFER_DATA_FLAG_NONE,
                CompletionStatus: status,
                Buffer: data.map_or(std::ptr::null(), |v| v.as_ptr().cast()),
                Offset: at,
                Length: len,
            },
        },
    };
    // SAFETY: data covers the exact successful transfer. A failure carries
    // no pointer. All buffers and the callback keys remain live through CfExecute.
    unsafe { CfExecute(&op, &mut params) }
}
