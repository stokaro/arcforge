//! Cloud Files fetch and cancel callbacks. The OS may call them concurrently.
//! Only the synchronous callbacks see OS pointers. A request keeps its
//! source alive independently of a concurrent close or disconnect.

use std::collections::BTreeMap;
use std::io;
use std::mem::offset_of;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use windows_api::Win32::Foundation::{
    ERROR_CLOUD_FILE_REQUEST_CANCELED, NTSTATUS, STATUS_CLOUD_FILE_ACCESS_DENIED,
    STATUS_CLOUD_FILE_UNSUCCESSFUL,
};
use windows_api::Win32::Storage::CloudFilters::*;
use windows_api::core::HRESULT;

use super::{Source, TRANSFER_CHUNK, Transfer, fill, members};

/// How often a long read tells Windows about its progress.
const REPORT_INTERVAL: Duration = Duration::from_millis(250);

/// What Windows hands out for a file. Two requests for the same file can
/// carry equal keys: a reader that gives up and one that opens the file
/// right after it. Never tell requests apart by this key alone.
pub(super) type FileKey = (i64, i64, i64);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Windows refuses an answer to a canceled request with this error, which
/// can arrive before the cancel callback.
pub(super) fn canceled(error: &io::Error) -> bool {
    error.raw_os_error() == Some(HRESULT::from_win32(ERROR_CLOUD_FILE_REQUEST_CANCELED.0).0)
}

#[cfg(test)]
pub(super) fn refusal() -> io::Error {
    let code = HRESULT::from_win32(ERROR_CLOUD_FILE_REQUEST_CANCELED.0);
    windows_api::core::Error::from_hresult(code).into()
}

/// Let the callback of a cancellation find the request it means. Without
/// that request it would end the next one for the same file or folder.
pub(super) fn await_cancel(arrived: impl Fn() -> bool) {
    let until = Instant::now() + Duration::from_secs(1);
    while !arrived() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The work behind one request: first decode, then hand over the bytes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Work {
    decoded: u64,
    to_decode: u64,
    sent: u64,
    reported: Instant,
}

struct Pending {
    view: u64,
    key: FileKey,
    start: i64,
    end: i64,
    /// Stops the work, because the folder closed or nobody waits for it.
    cancel: Arc<AtomicBool>,
    /// None once the request is answered or Windows has given up on it.
    /// Holding this lock keeps an answer, a report and a cancel apart.
    work: Mutex<Option<Work>>,
}

impl Pending {
    /// Windows no longer waits for this request. An answer now would go to
    /// whoever reads the same file next, so there must not be one.
    fn abandon(&self) {
        *lock(&self.work) = None;
        self.cancel.store(true, Ordering::Release);
    }

    fn abandoned(&self) -> bool {
        lock(&self.work).is_none()
    }

    /// A cancel can cover a part of a request. The rest is still wanted.
    /// The chunk on its way may already count as delivered for Windows.
    fn covered_by(&self, start: i64, end: i64) -> bool {
        let sent = lock(&self.work).map_or(0, |work| work.sent) as i64;
        start <= self.start + sent + TRANSFER_CHUNK as i64 && end >= self.end
    }

    fn total(&self) -> u64 {
        (self.end - self.start) as u64
    }

    fn advance(&self, change: impl FnOnce(&mut Work)) {
        let mut slot = lock(&self.work);
        if let Some(work) = slot.as_mut() {
            change(work);
            if work.reported.elapsed() >= REPORT_INTERVAL {
                self.report(work);
            }
        }
    }

    /// An unchanged report also renews the Cloud Files timeout.
    fn report(&self, work: &mut Work) {
        work.reported = Instant::now();
        let total = work.to_decode.saturating_add(self.total());
        let done = work.decoded.saturating_add(work.sent).min(total);
        let scale = |bytes| i64::try_from(bytes).unwrap_or(i64::MAX);
        // SAFETY: plain values. The caller's lock pins the request, so its
        // key is not reused before this returns.
        let _ = unsafe {
            CfReportProviderProgress(
                CF_CONNECTION_KEY(self.key.0),
                self.key.1,
                scale(total),
                scale(done),
            )
        };
    }

    /// Answer the rest of the request with an error, once, if anyone still
    /// waits for it.
    fn fail(&self, send: impl FnOnce(i64, i64)) {
        if let Some(work) = lock(&self.work).take() {
            let at = self.start + work.sent as i64;
            if at < self.end {
                send(at, self.end - at);
            }
        }
    }
}

#[derive(Default)]
struct Registry {
    sources: BTreeMap<u64, Arc<dyn Source>>,
    /// In order of arrival.
    pending: Vec<Arc<Pending>>,
}

#[derive(Default)]
pub(super) struct State(Mutex<Registry>);

// A helper owns a single connection. Keep an empty registry alive even
// after a failed disconnect, rather than passing a borrowed context to C.
pub(super) static STATE: LazyLock<State> = LazyLock::new(State::default);

impl State {
    pub(super) fn attach(&self, id: u64, source: Arc<dyn Source>) {
        lock(&self.0).sources.insert(id, source);
    }

    pub(super) fn source(&self, id: u64) -> Option<Arc<dyn Source>> {
        lock(&self.0).sources.get(&id).cloned()
    }

    /// Readers of a closed folder still wait. Their requests end with an
    /// error as soon as the decoder notices.
    pub(super) fn detach(&self, id: u64) {
        let mut registry = lock(&self.0);
        for pending in &registry.pending {
            if pending.view == id {
                pending.cancel.store(true, Ordering::Release);
            }
        }
        let source = registry.sources.remove(&id);
        drop(registry);
        drop(source);
    }

    /// Renew the timeout of requests that wait for a decoder.
    pub(super) fn report(&self) {
        let requests = lock(&self.0).pending.clone();
        for pending in requests {
            if let Some(work) = lock(&pending.work).as_mut() {
                pending.report(work);
            }
        }
    }

    fn begin(&self, view: u64, key: FileKey, start: i64, end: i64) -> Option<Read<'_>> {
        let mut registry = lock(&self.0);
        let source = registry.sources.get(&view)?.clone();
        let pending = Arc::new(Pending {
            view,
            key,
            start,
            end,
            cancel: Arc::default(),
            work: Mutex::new(Some(Work {
                decoded: 0,
                to_decode: 0,
                sent: 0,
                reported: Instant::now(),
            })),
        });
        registry.pending.push(pending.clone());
        Some(Read {
            state: self,
            source,
            pending,
        })
    }

    /// Windows cancels a request once and before it asks for the file
    /// again. Its callbacks can still overtake each other, so the oldest
    /// live request with this key is the one it means.
    fn cancel(&self, key: FileKey, start: i64, end: i64) {
        let pending = lock(&self.0)
            .pending
            .iter()
            .find(|p| p.key == key && !p.abandoned() && p.covered_by(start, end))
            .cloned();
        if let Some(pending) = pending {
            pending.abandon();
        }
    }
}

struct Read<'a> {
    state: &'a State,
    source: Arc<dyn Source>,
    pending: Arc<Pending>,
}

impl Drop for Read<'_> {
    fn drop(&mut self) {
        *lock(&self.pending.work) = None;
        lock(&self.state.0)
            .pending
            .retain(|p| !Arc::ptr_eq(p, &self.pending));
    }
}

/// Where the source sends the bytes of one request.
struct Delivery<'a, F> {
    pending: &'a Pending,
    source: &'a dyn Source,
    send: F,
}

impl<F: Fn(i64, &[u8]) -> io::Result<()>> Transfer for Delivery<'_, F> {
    fn canceled(&self) -> Arc<AtomicBool> {
        self.pending.cancel.clone()
    }

    fn decoding(&self, done: u64, total: u64) {
        self.pending.advance(|work| {
            work.decoded = done;
            work.to_decode = total;
        });
    }

    fn send(&self, bytes: &[u8]) -> io::Result<()> {
        let sent = lock(&self.pending.work)
            .ok_or_else(|| io::Error::from(io::ErrorKind::Interrupted))?
            .sent;
        let left = self.pending.total() - sent;
        let whole = bytes.len() == TRANSFER_CHUNK || bytes.len() as u64 == left;
        if bytes.is_empty() || bytes.len() as u64 > left || !whole {
            return Err(io::Error::from(io::ErrorKind::InvalidInput));
        }
        if self.pending.cancel.load(Ordering::Acquire) {
            return Err(io::Error::from(io::ErrorKind::Interrupted));
        }
        if !self.source.current() {
            return Err(io::Error::other("The archive changed."));
        }
        (self.send)(self.pending.start + sent as i64, bytes).inspect_err(|error| {
            if canceled(error) {
                await_cancel(|| self.pending.abandoned());
                self.pending.abandon();
            }
        })?;
        self.pending.advance(|work| work.sent += bytes.len() as u64);
        Ok(())
    }
}

impl Read<'_> {
    /// Serve the request completely or fail the part that is missing.
    fn serve(
        &self,
        item: u64,
        send: impl Fn(i64, &[u8]) -> io::Result<()>,
        fail: impl FnOnce(i64, i64),
    ) {
        let pending = &self.pending;
        // A defect in a reader must not leave the program that waits for
        // the file hanging until the timeout.
        let _ = catch_unwind(AssertUnwindSafe(|| {
            let delivery = Delivery {
                pending,
                source: self.source.as_ref(),
                send,
            };
            self.source.read(item, pending.total(), &delivery)
        }));
        pending.fail(fail);
    }

    /// Ask Windows to start over. A cancel waits until that is done, so it
    /// cannot leave the call or its failure to the next reader of the file.
    fn restart(&self, restart: impl FnOnce() -> io::Result<()>, deny: impl FnOnce()) {
        let mut work = lock(&self.pending.work);
        if work.take().is_some()
            && let Err(error) = restart()
            && !canceled(&error)
        {
            deny();
        }
    }
}

pub(super) fn callbacks() -> [CF_CALLBACK_REGISTRATION; 4] {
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
            Type: CF_CALLBACK_TYPE_FETCH_PLACEHOLDERS,
            Callback: Some(fill::fetch),
        },
        CF_CALLBACK_REGISTRATION {
            Type: CF_CALLBACK_TYPE_NONE,
            Callback: None,
        },
    ]
}

pub(super) fn key(info: &CF_CALLBACK_INFO) -> FileKey {
    (info.ConnectionKey.0, info.TransferKey, info.RequestKey)
}

unsafe extern "system" fn cancel(
    raw: *const CF_CALLBACK_INFO,
    params: *const CF_CALLBACK_PARAMETERS,
) {
    // SAFETY: Cloud Files supplies both records for the callback's lifetime
    // and fills the range of a canceled FETCH_DATA.
    unsafe {
        if let (Some(info), Some(params)) = (raw.as_ref(), params.as_ref()) {
            let range = params.Anonymous.Cancel.Anonymous.FetchData;
            let end = range.FileOffset.saturating_add(range.Length);
            STATE.cancel(key(info), range.FileOffset, end);
        }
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
    let start = fetch.RequiredFileOffset;
    let Some(end) = start.checked_add(fetch.RequiredLength) else {
        return;
    };
    let denied = || {
        if start < end {
            let _ = transfer(
                info,
                start,
                end - start,
                STATUS_CLOUD_FILE_ACCESS_DENIED,
                None,
            );
        }
    };
    if start < 0 || start >= end || end != info.FileSize {
        return denied();
    }
    // SAFETY: the record's identity stays valid through our return.
    let Some((read, item)) = unsafe { members::identity_of(info) }
        .and_then(|(view, item)| Some((STATE.begin(view, key(info), start, end)?, item)))
    else {
        return denied();
    };
    if start > 0 {
        // Windows keeps the pieces of an attempt that ended early, and
        // nobody has checked them. It drops them now, and asks again for
        // the whole file. The program that reads it keeps waiting.
        return read.restart(|| restart(info).map_err(io::Error::from), denied);
    }
    read.serve(
        item,
        |at, bytes| {
            transfer(info, at, bytes.len() as i64, NTSTATUS(0), Some(bytes))
                .map_err(io::Error::from)
        },
        |at, length| {
            let _ = transfer(info, at, length, STATUS_CLOUD_FILE_UNSUCCESSFUL, None);
        },
    );
}

/// Address an operation to the request behind a callback.
pub(super) fn operation(info: &CF_CALLBACK_INFO, kind: CF_OPERATION_TYPE) -> CF_OPERATION_INFO {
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

fn restart(info: &CF_CALLBACK_INFO) -> windows_api::core::Result<()> {
    let op = operation(info, CF_OPERATION_TYPE_RESTART_HYDRATION);
    let mut params = CF_OPERATION_PARAMETERS {
        ParamSize: (offset_of!(CF_OPERATION_PARAMETERS, Anonymous)
            + size_of::<CF_OPERATION_PARAMETERS_0_3>()) as u32,
        Anonymous: CF_OPERATION_PARAMETERS_0 {
            // Without new metadata or a new identity both stay as they are.
            RestartHydration: CF_OPERATION_PARAMETERS_0_3 {
                Flags: CF_OPERATION_RESTART_HYDRATION_FLAG_MARK_IN_SYNC,
                ..Default::default()
            },
        },
    };
    // SAFETY: the parameters carry no pointers. They and the callback keys
    // remain live through CfExecute.
    unsafe { CfExecute(&op, &mut params) }
}

fn transfer(
    info: &CF_CALLBACK_INFO,
    at: i64,
    len: i64,
    status: NTSTATUS,
    data: Option<&[u8]>,
) -> windows_api::core::Result<()> {
    let op = operation(info, CF_OPERATION_TYPE_TRANSFER_DATA);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive_folders::Entry;
    use std::cell::{Cell, RefCell};

    const MIB: i64 = TRANSFER_CHUNK as i64;
    const FILE: FileKey = (1, 2, 0);

    /// Sends zeros. A step runs before each chunk, with its number.
    struct Zeros<F>(F);

    impl<F: Fn(u64, &dyn Transfer) -> io::Result<()> + Send + Sync + 'static> Source for Zeros<F> {
        fn current(&self) -> bool {
            true
        }

        fn children(&self, _: u64) -> io::Result<Vec<Entry>> {
            Ok(Vec::new())
        }

        fn read(&self, _: u64, length: u64, out: &dyn Transfer) -> io::Result<()> {
            let chunk = vec![0; TRANSFER_CHUNK];
            for n in 0..length / TRANSFER_CHUNK as u64 {
                (self.0)(n, out)?;
                out.send(&chunk)?;
            }
            Ok(())
        }
    }

    fn state(step: impl Fn(u64, &dyn Transfer) -> io::Result<()> + Send + Sync + 'static) -> State {
        let state = State::default();
        state.attach(7, Arc::new(Zeros(step)));
        state
    }

    /// What Windows gets: sent chunks as 0, failures as their length.
    fn answers(read: &Read<'_>) -> Vec<(i64, i64)> {
        let answers = RefCell::new(Vec::new());
        read.serve(
            1,
            |at, _| {
                answers.borrow_mut().push((at, 0));
                Ok(())
            },
            |at, length| answers.borrow_mut().push((at, length)),
        );
        answers.into_inner()
    }

    #[test]
    fn an_abandoned_read_never_answers_the_next_reader_of_the_file() {
        let state = state(|_, _| Ok(()));
        let first = state.begin(7, FILE, 0, 2 * MIB).unwrap();
        state.cancel(FILE, 0, 2 * MIB);
        // Windows asks again with the same key while the first is running.
        let second = state.begin(7, FILE, 0, 2 * MIB).unwrap();
        assert!(first.pending.cancel.load(Ordering::Acquire));
        assert_eq!(answers(&first), []);
        assert_eq!(answers(&second), [(0, 0), (MIB, 0)]);
    }

    #[test]
    fn a_refused_chunk_waits_for_its_cancellation_and_spares_the_next_reader() {
        let state = state(|_, _| Ok(()));
        let first = state.begin(7, FILE, 0, 2 * MIB).unwrap();
        let second = state.begin(7, FILE, 0, 2 * MIB).unwrap();
        std::thread::scope(|scope| {
            first.serve(
                1,
                |_, _| {
                    scope.spawn(|| {
                        std::thread::sleep(Duration::from_millis(50));
                        state.cancel(FILE, 0, 2 * MIB);
                    });
                    Err(refusal())
                },
                |_, _| panic!("answered a canceled request"),
            );
        });
        assert_eq!(answers(&second), [(0, 0), (MIB, 0)]);
    }

    #[test]
    fn a_canceled_restart_does_nothing_to_the_next_reader() {
        let state = state(|_, _| Ok(()));
        let begin = || state.begin(7, FILE, MIB, 2 * MIB).unwrap();
        let count = |read: &Read<'_>, result: io::Result<()>| {
            let (called, denied) = (Cell::new(0), Cell::new(0));
            let restart = || {
                called.set(called.get() + 1);
                result
            };
            read.restart(restart, || denied.set(denied.get() + 1));
            (called.get(), denied.get())
        };
        assert_eq!(count(&begin(), Ok(())), (1, 0));
        assert_eq!(count(&begin(), Err(io::Error::other("failed"))), (1, 1));
        assert_eq!(count(&begin(), Err(refusal())), (1, 0));
        let first = begin();
        let second = begin();
        state.cancel(FILE, MIB, 2 * MIB);
        assert_eq!(count(&first, Ok(())), (0, 0));
        assert_eq!(count(&second, Ok(())), (1, 0));
    }

    #[test]
    fn a_cancel_that_arrives_late_stops_the_older_request() {
        let state = state(|_, _| Ok(()));
        let first = state.begin(7, FILE, 0, MIB).unwrap();
        let second = state.begin(7, FILE, 0, MIB).unwrap();
        state.cancel(FILE, 0, MIB);
        assert!(first.pending.abandoned());
        assert_eq!(answers(&second), [(0, 0)]);
        // Another file and an unknown key have nothing to stop.
        let third = state.begin(7, (1, 3, 0), 0, MIB).unwrap();
        state.cancel((1, 4, 0), 0, MIB);
        assert_eq!(answers(&third), [(0, 0)]);
    }

    #[test]
    fn a_partial_cancel_keeps_the_rest_of_the_request() {
        let state = state(|_, _| Ok(()));
        let read = state.begin(7, FILE, 0, 4 * MIB).unwrap();
        state.cancel(FILE, 0, 2 * MIB);
        state.cancel(FILE, 2 * MIB, 4 * MIB);
        assert!(!read.pending.abandoned());
        assert_eq!(answers(&read).len(), 4);
    }

    #[test]
    fn a_cancel_after_some_chunks_names_what_is_left() {
        let state = Arc::new(state(|_, _| Ok(())));
        let read = state.begin(7, FILE, 0, 4 * MIB).unwrap();
        lock(&read.pending.work).as_mut().unwrap().sent = 2 * MIB as u64;
        state.cancel(FILE, 2 * MIB, 4 * MIB);
        assert!(read.pending.abandoned());
        assert_eq!(answers(&read), []);
    }

    #[test]
    fn a_failure_is_answered_once_for_the_missing_part() {
        let broken = state(|n, _| match n {
            2 => Err(io::Error::other("damaged")),
            _ => Ok(()),
        });
        let read = broken.begin(7, FILE, 0, 4 * MIB).unwrap();
        assert_eq!(answers(&read), [(0, 0), (MIB, 0), (2 * MIB, 2 * MIB)]);
        read.pending.fail(|_, _| panic!("answered twice"));
        let panics = state(|_, _| panic!("defect in a reader"));
        let read = panics.begin(7, FILE, 0, MIB).unwrap();
        assert_eq!(answers(&read), [(0, MIB)]);
    }

    #[test]
    fn closing_the_folder_answers_its_readers_and_no_others() {
        let state = state(|_, _| Ok(()));
        state.attach(8, Arc::new(Zeros(|_, _: &dyn Transfer| Ok(()))));
        let closed = state.begin(7, FILE, 0, MIB).unwrap();
        let open = state.begin(8, (1, 3, 0), 0, MIB).unwrap();
        state.detach(7);
        assert_eq!(answers(&closed), [(0, MIB)]);
        assert_eq!(answers(&open), [(0, 0)]);
        assert!(state.begin(7, FILE, 0, MIB).is_none());
        drop((closed, open));
        assert!(lock(&state.0).pending.is_empty());
    }

    #[test]
    fn decoding_and_delivery_count_toward_one_total() {
        let state = state(|n, out| {
            out.decoding(10 + n, 30);
            Ok(())
        });
        let read = state.begin(7, FILE, 0, 2 * MIB).unwrap();
        let pending = read.pending.clone();
        read.serve(
            1,
            |at, _| {
                let work = lock(&pending.work).unwrap();
                assert_eq!((work.to_decode, work.sent), (30, at as u64));
                assert_eq!(work.decoded, 10 + at as u64 / MIB as u64);
                Ok(())
            },
            |_, _| panic!("failed"),
        );
        assert!(pending.abandoned());
    }
}
