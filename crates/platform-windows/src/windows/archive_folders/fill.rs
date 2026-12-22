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
/// How long to wait before a refused batch goes out again.
const PAUSE: Duration = Duration::from_millis(100);
const LONGEST_PAUSE: Duration = Duration::from_secs(1);

struct Fill {
    view: u64,
    key: FileKey,
    stop: AtomicBool,
    /// Another request for the same folder waits.
    next: AtomicBool,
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

    /// Wait for another request that fills the same folder. When programs
    /// give up on a listing, Windows asks again, dozens of times. If those
    /// requests send their batches side by side, it loses track of them, and
    /// the next listing waits for minutes.
    ///
    /// Look the source up under the lock. A folder that is closing either
    /// has no source any more or finds this request and stops it.
    fn begin(
        &self,
        view: u64,
        key: FileKey,
        source: impl FnOnce(u64) -> Option<Arc<dyn Source>>,
    ) -> Option<Running<'_>> {
        let mut running = self.running();
        while let Some(other) = running.iter().find(|fill| fill.key == key) {
            if !other.next.swap(true, Ordering::AcqRel) {
                self.changed.notify_all();
            }
            running = self
                .changed
                .wait(running)
                .unwrap_or_else(|e| e.into_inner());
        }
        let source = source(view)?;
        let fill = Arc::new(Fill {
            view,
            key,
            stop: AtomicBool::new(false),
            next: AtomicBool::new(false),
        });
        running.push(fill.clone());
        Some(Running {
            fills: self,
            source,
            fill,
        })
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
        self.changed.notify_all();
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
    ///
    /// Windows refuses a batch when the program that asked has given up. It
    /// can still attach the next program to this request without a word, so
    /// silence would leave that one waiting. Offer the batch again until
    /// Windows takes it, sends a new request or the folder closes.
    fn serve(
        &self,
        item: u64,
        send: impl Fn(&[Entry], usize, bool) -> io::Result<()>,
        fail: impl FnOnce(),
    ) {
        let done = catch_unwind(AssertUnwindSafe(|| -> io::Result<()> {
            let entries = self.source.children(item)?;
            let mut left = entries.as_slice();
            let mut pause = PAUSE;
            loop {
                if self.fill.stop.load(Ordering::Acquire) {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                if !self.source.current() {
                    return Err(io::Error::other("The archive changed."));
                }
                let (batch, rest) = left.split_at(left.len().min(BATCH));
                match send(batch, entries.len(), rest.is_empty()) {
                    Err(error) if read::canceled(&error) => {
                        if self.fill.next.load(Ordering::Acquire) {
                            return Ok(());
                        }
                        self.wait(pause);
                        pause = LONGEST_PAUSE.min(pause * 2);
                        continue;
                    }
                    sent => sent?,
                }
                if rest.is_empty() {
                    return Ok(());
                }
                pause = PAUSE;
                left = rest;
            }
        }));
        if matches!(done, Ok(Ok(()))) {
            return;
        }
        if !self.fill.stop.load(Ordering::Acquire) {
            self.fills.failures().insert(self.fill.view);
        }
        fail();
    }

    fn wait(&self, time: Duration) {
        let fill = &self.fill;
        let ended = self
            .fills
            .changed
            .wait_timeout_while(self.fills.running(), time, |_| {
                !fill.next.load(Ordering::Acquire) && !fill.stop.load(Ordering::Acquire)
            });
        drop(ended);
    }
}

/// Probe only: note the callback and do nothing.
pub(super) unsafe extern "system" fn cancel(
    raw: *const CF_CALLBACK_INFO,
    _: *const CF_CALLBACK_PARAMETERS,
) {
    // SAFETY: Cloud Files supplies the record for the callback's lifetime.
    if let Some(info) = unsafe { raw.as_ref() } {
        read::note(format_args!("fill cancel key={:x}", info.TransferKey));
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
    read::note(format_args!("fill end key={:x}", info.TransferKey));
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

    fn folder(view: u64) -> FileKey {
        (1, 2, view as i64)
    }

    fn begin(fills: &Fills, view: u64, count: usize) -> Running<'_> {
        fills
            .begin(view, folder(view), |_| Some(Arc::new(Children(count))))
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

    /// Windows refuses some batches after a program gave up.
    #[test]
    fn a_refused_batch_goes_out_again_until_windows_takes_it() {
        let fills = Fills::default();
        let n = BATCH as isize;
        let (taken, refusals) = (RefCell::new(Vec::new()), Cell::new(0));
        begin(&fills, 7, 2 * BATCH + 1).serve(
            1,
            |rows, _, last| {
                if taken.borrow().len() == 1 && refusals.get() < 2 {
                    refusals.set(refusals.get() + 1);
                    return Err(read::refusal());
                }
                let n = rows.len() as isize;
                taken.borrow_mut().push(if last { -n } else { n });
                Ok(())
            },
            || panic!("answered a canceled request"),
        );
        assert_eq!((taken.into_inner(), refusals.get()), (vec![n, n, -1], 2));
        assert!(!fills.failed(7));
    }

    #[test]
    fn a_refused_request_gives_way_to_the_next_one() {
        let fills = Fills::default();
        let n = BATCH as isize;
        let first = begin(&fills, 7, 3 * BATCH);
        std::thread::scope(|scope| {
            let next = scope.spawn(|| answers(&begin(&fills, 7, 3 * BATCH), |_| {}));
            first.serve(
                1,
                |_, _, _| Err(read::refusal()),
                || panic!("answered a canceled request"),
            );
            drop(first);
            assert_eq!(next.join().unwrap(), (vec![n, n, -n], false));
        });
        assert!(!fills.failed(7));
    }

    #[test]
    fn closing_ends_a_request_that_windows_refuses() {
        let fills = Fills::default();
        let failed = Cell::new(0);
        let offered = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let running = begin(&fills, 7, 1);
            scope.spawn(|| {
                while !offered.load(Ordering::Acquire) {
                    std::thread::yield_now();
                }
                fills.settle(7);
            });
            running.serve(
                1,
                |_, _, _| {
                    offered.store(true, Ordering::Release);
                    Err(read::refusal())
                },
                || failed.set(failed.get() + 1),
            );
            drop(running);
        });
        assert_eq!(failed.get(), 1);
        assert!(!fills.failed(7));
        assert!(fills.running().is_empty());
    }

    #[test]
    fn requests_for_one_folder_take_turns() {
        let fills = Fills::default();
        let first = begin(&fills, 7, 1);
        let open = AtomicBool::new(true);
        let looked = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let next = scope.spawn(|| {
                let source = |_| {
                    looked.store(true, Ordering::Release);
                    let open = open.load(Ordering::Acquire);
                    open.then(|| Arc::new(Children(1)) as Arc<dyn Source>)
                };
                fills.begin(7, folder(7), source).is_none()
            });
            // Another folder does not wait.
            assert_eq!(answers(&begin(&fills, 8, 1), |_| {}), (vec![-1], false));
            std::thread::sleep(Duration::from_millis(50));
            assert!(!looked.load(Ordering::Acquire));
            // The folder closes before the next request has its turn.
            open.store(false, Ordering::Release);
            drop(first);
            assert!(next.join().unwrap());
        });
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
        assert!(fills.begin(7, folder(7), |_| None).is_none());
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
}
