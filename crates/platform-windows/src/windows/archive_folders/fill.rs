//! Fill a folder when a program first looks into it. Windows holds the
//! listing back until the last batch, so nobody sees a part as the whole.

use std::collections::BTreeSet;
use std::io;
use std::mem::offset_of;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard};
use std::time::Duration;

use windows_api::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, NTSTATUS, STATUS_CLOUD_FILE_UNSUCCESSFUL,
};
use windows_api::Win32::Storage::CloudFilters::*;
use windows_api::core::HRESULT;

use super::members::{self, BATCH, Rows};
use super::read::{self, FileKey};
use super::{Entry, Source};

/// A batch takes well under a second. Do not let a stuck one hold up the
/// cleanup of other folders, which tries again later.
const SETTLE: Duration = Duration::from_secs(10);

struct Fill {
    view: u64,
    key: FileKey,
    stop: AtomicBool,
    /// Windows gave up on this request and must not get an answer.
    abandoned: AtomicBool,
    refused: AtomicBool,
    /// Windows refuses the batches of this request at the moment.
    parked: AtomicBool,
    /// Another request for the same folder waits.
    next: AtomicBool,
}

/// Probe only: keep filling after a cancellation.
fn offers() -> bool {
    matches!(mode(), "join-offer" | "join-resume")
}

/// Probe only: rows that Windows has taken, by folder.
static TAKEN: LazyLock<Mutex<std::collections::BTreeMap<FileKey, usize>>> =
    LazyLock::new(Default::default);

fn taken() -> MutexGuard<'static, std::collections::BTreeMap<FileKey, usize>> {
    TAKEN.lock().unwrap_or_else(|e| e.into_inner())
}

/// Probe only: what to do with a canceled listing.
fn mode() -> &'static str {
    static MODE: LazyLock<String> =
        LazyLock::new(|| std::env::var("ARCFORGE_FILL_MODE").unwrap_or_default());
    &MODE
}

impl Fill {
    fn abandon(&self) {
        self.abandoned.store(true, Ordering::Release);
        self.stop.store(true, Ordering::Release);
    }

    fn abandoned(&self) -> bool {
        self.abandoned.load(Ordering::Acquire)
    }
}

#[derive(Default)]
pub(super) struct Fills {
    running: Mutex<Vec<Arc<Fill>>>,
    changed: Condvar,
    failed: Mutex<BTreeSet<u64>>,
}

pub(super) static FILLS: LazyLock<Fills> = LazyLock::new(Fills::default);

impl Fills {
    fn running(&self) -> MutexGuard<'_, Vec<Arc<Fill>>> {
        self.running.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Look the source up under the lock. A folder that is closing either
    /// has no source any more or finds this request and stops it.
    fn begin(
        &self,
        view: u64,
        key: FileKey,
        source: impl FnOnce(u64) -> Option<Arc<dyn Source>>,
    ) -> Option<Running<'_>> {
        let mut running = self.running();
        let source = source(view)?;
        let fill = Arc::new(Fill {
            view,
            key,
            stop: AtomicBool::new(false),
            abandoned: AtomicBool::new(false),
            refused: AtomicBool::new(false),
            parked: AtomicBool::new(false),
            next: AtomicBool::new(false),
        });
        if mode().starts_with("join") {
            while let Some(other) = running.iter().find(|fill| fill.key == key) {
                other.next.store(true, Ordering::Release);
                running = self
                    .changed
                    .wait(running)
                    .unwrap_or_else(|e| e.into_inner());
            }
        }
        running.push(fill.clone());
        Some(Running {
            fills: self,
            source,
            fill,
        })
    }

    fn cancel(&self, key: FileKey) {
        if mode() == "join-ignore" || offers() {
            return;
        }
        let running = self.running();
        let live = |fill: &&Arc<Fill>| fill.key == key && !fill.abandoned();
        if let Some(fill) = running.iter().find(live) {
            fill.abandon();
        }
    }

    fn failures(&self) -> MutexGuard<'_, BTreeSet<u64>> {
        self.failed.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether a request of this archive folder failed. To other programs
    /// a directory that Windows could not fill looks empty, so the folder
    /// cannot stay open.
    pub(super) fn failed(&self, view: u64) -> bool {
        self.failures().contains(&view)
    }

    /// Stop the requests of a closed folder and wait for them, so that no
    /// file appears while the folder is being removed.
    pub(super) fn settle(&self, view: u64) {
        let running = self.running();
        for fill in running.iter().filter(|fill| fill.view == view) {
            fill.stop.store(true, Ordering::Release);
        }
        let ended = self.changed.wait_timeout_while(running, SETTLE, |running| {
            running.iter().any(|fill| fill.view == view)
        });
        drop(ended);
        self.failures().remove(&view);
    }
}

struct Running<'a> {
    fills: &'a Fills,
    source: Arc<dyn Source>,
    fill: Arc<Fill>,
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.fills
            .running()
            .retain(|fill| !Arc::ptr_eq(fill, &self.fill));
        self.fills.changed.notify_all();
    }
}

impl Running<'_> {
    /// Send every child, the last batch marked as such, or fail once.
    fn serve(
        &self,
        item: u64,
        send: impl Fn(&[Entry], usize, bool) -> io::Result<()>,
        fail: impl FnOnce(),
    ) {
        let done = catch_unwind(AssertUnwindSafe(|| -> io::Result<()> {
            let entries = self.source.children(item)?;
            let mut left = entries.as_slice();
            if mode() == "join-resume" {
                let had = taken().get(&self.fill.key).copied().unwrap_or(0);
                read::note(format_args!("fill resume {had}"));
                left = &left[had..];
            }
            loop {
                if self.fill.stop.load(Ordering::Acquire) {
                    if self.fill.abandoned() {
                        // Probe: touch the canceled request once more.
                        match mode() {
                            "join-last" => {
                                let (batch, _) = left.split_at(left.len().min(BATCH));
                                let done = send(batch, entries.len(), false);
                                read::note(format_args!("fill extra {done:?}"));
                            }
                            "join-empty" => {
                                let done = send(&[], entries.len(), false);
                                read::note(format_args!("fill extra {done:?}"));
                            }
                            _ => {}
                        }
                    }
                    return Err(io::ErrorKind::Interrupted.into());
                }
                if !self.source.current() {
                    return Err(io::Error::other("The archive changed."));
                }
                let (batch, rest) = left.split_at(left.len().min(BATCH));
                let sent = send(batch, entries.len(), rest.is_empty());
                if offers() {
                    if sent.as_ref().is_err_and(read::canceled) {
                        self.fill.parked.store(true, Ordering::Release);
                        if self.fill.next.load(Ordering::Acquire) {
                            self.fill.abandon();
                            return Err(io::ErrorKind::Interrupted.into());
                        }
                        std::thread::sleep(Duration::from_millis(100));
                        continue;
                    }
                    if sent.is_ok() {
                        if self.fill.parked.swap(false, Ordering::AcqRel) {
                            read::note(format_args!("fill unparked"));
                        }
                        taken().insert(self.fill.key, entries.len() - rest.len());
                    }
                }
                if (mode().ends_with("persist") || mode() == "join-ignore")
                    && sent.as_ref().is_err_and(read::canceled)
                {
                    // Go on as if Windows had taken the batch.
                } else {
                    sent.inspect_err(|error| {
                        if read::canceled(error) {
                            read::await_cancel(|| self.fill.abandoned());
                            if !self.fill.abandoned() {
                                self.fill.refused.store(true, Ordering::Release);
                            }
                            self.fill.abandon();
                        }
                    })?;
                }
                if rest.is_empty() {
                    return Ok(());
                }
                left = rest;
            }
        }));
        if matches!(done, Ok(Ok(()))) || self.fill.abandoned() {
            return;
        }
        if !self.fill.stop.load(Ordering::Acquire) {
            self.fills.failures().insert(self.fill.view);
        }
        fail();
    }
}

pub(super) unsafe extern "system" fn cancel(
    raw: *const CF_CALLBACK_INFO,
    _: *const CF_CALLBACK_PARAMETERS,
) {
    // SAFETY: Cloud Files supplies the record for the callback's lifetime.
    if let Some(info) = unsafe { raw.as_ref() } {
        read::note(format_args!(
            "fill cancel key={:x} request={}",
            info.TransferKey, info.RequestKey
        ));
        FILLS.cancel(read::key(info));
    }
}

pub(super) unsafe extern "system" fn fetch(
    raw: *const CF_CALLBACK_INFO,
    _: *const CF_CALLBACK_PARAMETERS,
) {
    // SAFETY: Cloud Files supplies the record for the callback's lifetime.
    let Some(info) = (unsafe { raw.as_ref() }) else {
        return;
    };
    let fail = || {
        // Do not mark the directory as complete.
        let flags = CF_OPERATION_TRANSFER_PLACEHOLDERS_FLAG_NONE;
        let _ = transfer(info, None, 0, flags, STATUS_CLOUD_FILE_UNSUCCESSFUL);
    };
    // SAFETY: the record's identity stays valid through our return.
    let request = unsafe { members::identity_of(info) };
    let Some((running, view, item)) = request.and_then(|(view, item)| {
        let running = FILLS.begin(view, read::key(info), |view| read::STATE.source(view))?;
        Some((running, view, item))
    }) else {
        return fail();
    };
    read::note(format_args!(
        "fill begin key={:x} request={} item={item}",
        info.TransferKey, info.RequestKey
    ));
    running.serve(
        item,
        |entries, total, last| {
            let count = entries.len();
            let mut rows = Rows::new(view, entries, false)?;
            let flags = if last {
                CF_OPERATION_TRANSFER_PLACEHOLDERS_FLAG_DISABLE_ON_DEMAND_POPULATION
            } else {
                CF_OPERATION_TRANSFER_PLACEHOLDERS_FLAG_NONE
            };
            let done = transfer(info, Some(&mut rows), total, flags, NTSTATUS(0));
            read::note(format_args!(
                "fill sent key={:x} {count} last={last} {done:?}",
                info.TransferKey
            ));
            done
        },
        fail,
    );
    if running.fill.refused.load(Ordering::Acquire) {
        let answer = match mode() {
            "fail" | "join-fail" => Some(STATUS_CLOUD_FILE_UNSUCCESSFUL),
            "canceled" => Some(windows_api::Win32::Foundation::STATUS_CLOUD_FILE_REQUEST_CANCELED),
            _ => None,
        };
        if let Some(status) = answer {
            let done = transfer(
                info,
                None,
                0,
                CF_OPERATION_TRANSFER_PLACEHOLDERS_FLAG_NONE,
                status,
            );
            read::note(format_args!(
                "fill answered key={:x} {status:?} {done:?}",
                info.TransferKey
            ));
        }
    }
    read::note(format_args!(
        "fill end key={:x} abandoned={}",
        info.TransferKey,
        running.fill.abandoned()
    ));
}

fn transfer(
    info: &CF_CALLBACK_INFO,
    rows: Option<&mut Rows>,
    total: usize,
    flags: CF_OPERATION_TRANSFER_PLACEHOLDERS_FLAGS,
    status: NTSTATUS,
) -> io::Result<()> {
    let rows = rows.map_or(&mut [][..], Rows::as_mut_slice);
    let mut params = CF_OPERATION_PARAMETERS {
        ParamSize: (offset_of!(CF_OPERATION_PARAMETERS, Anonymous)
            + size_of::<CF_OPERATION_PARAMETERS_0_4>()) as u32,
        Anonymous: CF_OPERATION_PARAMETERS_0 {
            TransferPlaceholders: CF_OPERATION_PARAMETERS_0_4 {
                Flags: flags,
                CompletionStatus: status,
                PlaceholderTotalCount: total as i64,
                PlaceholderArray: rows.as_mut_ptr(),
                PlaceholderCount: rows.len() as u32,
                EntriesProcessed: 0,
            },
        },
    };
    let operation = read::operation(info, CF_OPERATION_TYPE_TRANSFER_PLACEHOLDERS);
    // SAFETY: the rows own every name and identity they point to, and
    // outlive this synchronous call.
    let sent = unsafe { CfExecute(&operation, &mut params) };
    // An earlier, canceled request can have left some of the files behind.
    // Nobody else may write here, so they are the same ones.
    let exists = HRESULT::from_win32(ERROR_ALREADY_EXISTS.0);
    let failed = rows
        .iter()
        .map(|row| row.Result)
        .find(|result| result.is_err() && *result != exists);
    match (failed, sent) {
        (Some(result), _) => result.ok().map_err(io::Error::from),
        (None, Err(error)) if error.code() != exists => Err(error.into()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::Transfer;
    use super::*;
    use std::cell::{Cell, RefCell};

    struct Children(usize);

    impl Source for Children {
        fn current(&self) -> bool {
            true
        }

        fn children(&self, _: u64) -> io::Result<Vec<Entry>> {
            Ok((0..self.0)
                .map(|n| Entry {
                    id: n as u64 + 2,
                    name: format!("{n}"),
                    size: Some(0),
                    modified: None,
                    empty: false,
                })
                .collect())
        }

        fn read(&self, _: u64, _: u64, _: u64, _: &dyn Transfer) -> io::Result<()> {
            Err(io::ErrorKind::Unsupported.into())
        }
    }

    const FOLDER: FileKey = (1, 2, 0);

    fn begin(fills: &Fills, view: u64, count: usize) -> Running<'_> {
        fills
            .begin(view, FOLDER, |_| Some(Arc::new(Children(count))))
            .unwrap()
    }

    /// Batch sizes, the last one negated, and whether the request failed.
    fn answers(running: &Running<'_>, before: impl Fn(usize)) -> (Vec<isize>, bool) {
        let (sent, failed) = (RefCell::new(Vec::new()), Cell::new(false));
        running.serve(
            1,
            |rows, _, last| {
                let n = rows.len() as isize;
                sent.borrow_mut().push(if last { -n } else { n });
                before(sent.borrow().len());
                Ok(())
            },
            || failed.set(true),
        );
        (sent.into_inner(), failed.get())
    }

    #[test]
    fn only_the_last_batch_completes_a_folder() {
        let fills = Fills::default();
        let n = BATCH as isize;
        for (count, sent) in [
            (0, vec![0]),
            (3, vec![-3]),
            (BATCH, vec![-n]),
            (2 * BATCH + 1, vec![n, n, -1]),
        ] {
            assert_eq!(answers(&begin(&fills, 7, count), |_| {}), (sent, false));
        }
        assert!(fills.running().is_empty());
    }

    #[test]
    fn a_canceled_listing_stops_unanswered_and_the_next_one_is_complete() {
        let fills = Fills::default();
        let n = BATCH as isize;
        let first = begin(&fills, 7, 3 * BATCH);
        let second = begin(&fills, 7, 3 * BATCH);
        assert_eq!(answers(&first, |_| fills.cancel(FOLDER)), (vec![n], false));
        assert_eq!(answers(&second, |_| {}), (vec![n, n, -n], false));
    }

    #[test]
    fn closing_waits_for_its_own_requests_and_answers_them() {
        let fills = Fills::default();
        let other = begin(&fills, 8, 1);
        let sending = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let running = begin(&fills, 7, 3 * BATCH);
            let closed = scope.spawn(|| {
                while !sending.load(Ordering::Acquire) {
                    std::thread::yield_now();
                }
                fills.settle(7);
                fills.running().iter().all(|fill| fill.view == 8)
            });
            let (sent, failed) = answers(&running, |_| {
                sending.store(true, Ordering::Release);
                while !running.fill.stop.load(Ordering::Acquire) {
                    std::thread::yield_now();
                }
            });
            assert_eq!((sent.len(), failed), (1, true));
            assert!(!fills.failed(7));
            drop(running);
            assert!(closed.join().unwrap());
        });
        assert_eq!(answers(&other, |_| {}), (vec![-1], false));
        assert!(fills.begin(7, FOLDER, |_| None).is_none());
    }

    #[test]
    fn a_failed_batch_or_reader_reports_the_archive_folder_once() {
        let fills = Fills::default();
        let failed = Cell::new(0);
        begin(&fills, 7, 2 * BATCH).serve(
            1,
            |_, _, _| Err(io::Error::other("disk full")),
            || failed.set(failed.get() + 1),
        );
        begin(&fills, 7, 1).serve(
            1,
            |_, _, _| panic!("defect"),
            || failed.set(failed.get() + 1),
        );
        assert_eq!(failed.get(), 2);
        assert!(fills.failed(7) && !fills.failed(8));
        fills.settle(7);
        assert!(!fills.failed(7));
        assert!(fills.running().is_empty());
    }

    #[test]
    fn a_refused_answer_to_a_canceled_listing_keeps_the_folder_and_the_next_one() {
        let fills = Fills::default();
        let first = begin(&fills, 7, 3 * BATCH);
        let second = begin(&fills, 7, 3 * BATCH);
        std::thread::scope(|scope| {
            // Windows refuses the batch first and calls back a bit later.
            first.serve(
                1,
                |_, _, _| {
                    scope.spawn(|| {
                        std::thread::sleep(Duration::from_millis(50));
                        fills.cancel(FOLDER);
                    });
                    Err(read::refusal())
                },
                || panic!("answered a canceled request"),
            );
        });
        assert!(!fills.failed(7));
        let n = BATCH as isize;
        assert_eq!(answers(&second, |_| {}), (vec![n, n, -n], false));
    }
}
