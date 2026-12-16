//! Stopping a command on Ctrl+C, SIGTERM, the end of its terminal or a
//! console request to end, without leaving a stage, a private copy or a
//! program of a post-action behind (#53, #458).
//!
//! A command the user runs has no time limit, so a signal is how it is
//! stopped. The first Ctrl+C, SIGTERM or SIGHUP, which the end of the
//! terminal sends (on Windows: Ctrl+C, Ctrl+Break, closing the console
//! window, signing out or shutting down) sets the flag that every token from [`cancellation`] shares. The running operation
//! stops at its next check, removes its private stage, publishes nothing
//! and returns Cancelled. The command then writes its message, [`finish`]
//! removes the private copies that an `--inner` entry or a window of a
//! larger file needed and the process's temporary session (#39), and
//! [`end_if_interrupted`] ends the process the way the signal would have:
//! on Unix usually by the signal itself, which a shell reports as 130 for
//! Ctrl+C, 143 for SIGTERM and 129 for SIGHUP. Linux PID 1 exits with those
//! same numeric codes. On Windows the process exits with code 130.
//!
//! After Ctrl+C or SIGTERM (on Windows: Ctrl+C or Ctrl+Break) the command
//! waits for the operation's true end, however long that takes, so that
//! what it reports is what happened (#57). A second signal makes the
//! handler end the programs that run, remove the copies and the session
//! itself and end the process at once; a person at the terminal is told so
//! when the stop takes longer than [`NOTE_AFTER`]. After SIGHUP, or when the
//! console closes, the user signs out or the system shuts down, nobody is
//! left to send a second signal, so an operation that has not returned
//! within [`GRACE`] (one blocked in a system call, or one that does not
//! check the flag) is ended the same way, and so is a password prompt at
//! once, before any work started. What a process killed outright leaves
//! is offered for deletion by the desktop's next start.

use std::io::{IsTerminal as _, Write as _};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use arcforge_core::archive::CancellationToken;
use arcforge_core::archive::source::{PrivateCopiesRemoved, remove_private_copies};
use arcforge_core::archive::temporary::end_process_session;

/// The exit status of a command that Ctrl+C stopped, as a shell reports a
/// process that SIGINT ended.
const INTERRUPTED_EXIT: u8 = 130;

/// How long the running operation has to stop by itself, after a signal
/// that no second one can follow, before the handler ends the process.
const GRACE: Duration = Duration::from_secs(2);

/// How long a stop may take before the terminal is told how to end the
/// command at once.
const NOTE_AFTER: Duration = Duration::from_secs(1);

/// What the handler and the command share once [`install`] ran.
struct Interrupt {
    /// The flag of every token [`cancellation`] returns. The first signal
    /// sets it.
    cancel: Arc<AtomicBool>,
    /// The number of the last signal received, or 0. Windows records
    /// every console request as SIGINT.
    signal: Arc<AtomicUsize>,
    /// The command has returned and [`finish`] is cleaning up, so the
    /// handler leaves the ending to it unless another signal comes.
    finishing: AtomicBool,
    /// Whether a slow stop is explained on standard error, when that is a
    /// terminal. Off with `--json`, whose standard error holds documents.
    tell: AtomicBool,
}

static INTERRUPT: OnceLock<Interrupt> = OnceLock::new();

fn shared() -> &'static Interrupt {
    INTERRUPT.get_or_init(|| Interrupt {
        cancel: Arc::default(),
        signal: Arc::default(),
        finishing: AtomicBool::new(false),
        tell: AtomicBool::new(true),
    })
}

/// A token that the first signal cancels once [`install`] ran. Without
/// the handler, as in the Midnight Commander commands, which handle Ctrl+C
/// themselves, it is a token of its own.
pub(crate) fn cancellation() -> CancellationToken {
    INTERRUPT
        .get()
        .map_or_else(CancellationToken::new, |shared| {
            CancellationToken::from_shared_flag(Arc::clone(&shared.cancel))
        })
}

/// Remove this process's private copies and then its session folder, its
/// marker and its lock. The guard holds back new copies while it lives.
/// Only this process's own session is touched; one that still holds
/// something keeps its folder for the next startup scan.
fn remove_session() -> PrivateCopiesRemoved {
    let held = remove_private_copies();
    end_process_session();
    held
}

/// Leave nothing in the temporary folder when a command returns, whether
/// it ended or a signal stopped it. Every snapshot is gone by then, so this
/// usually finds nothing to do; it does not hold back new copies
/// afterwards.
pub fn finish() {
    if let Some(shared) = INTERRUPT.get() {
        shared.finishing.store(true, Ordering::Release);
    }
    drop(remove_session());
}

/// The exit status a cancelled command reports, which is the status the
/// shell sees when the process then ends by the signal: 128 plus its
/// number, so 130 for Ctrl+C, 143 for SIGTERM and 129 for SIGHUP on Unix,
/// and 130 on Windows. 130 when no signal came.
pub(crate) fn cancelled_exit() -> u8 {
    let signal = INTERRUPT
        .get()
        .map_or(0, |shared| shared.signal.load(Ordering::Acquire));
    match u8::try_from(signal) {
        Ok(number @ 1..=127) => 128 + number,
        _ => INTERRUPTED_EXIT,
    }
}

/// The status of a command that ends with `code`: after a signal the
/// process ends by it, whatever the command reports, so the signal's.
pub(crate) fn exit_status(code: u8) -> u8 {
    let signalled = INTERRUPT
        .get()
        .is_some_and(|shared| shared.signal.load(Ordering::Acquire) != 0);
    if signalled { cancelled_exit() } else { code }
}

/// Tell a person at the terminal, `after` this long unless the command is
/// finishing by then, that it is stopping and how to end it at once. On a
/// thread of its own: standard error may be held, and the handler must
/// stay free for the second signal.
fn tell_the_terminal(after: Duration) {
    if !shared().tell.load(Ordering::Acquire) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("arcforge-stopping".into())
        .spawn(move || {
            std::thread::sleep(after);
            if shared().finishing.load(Ordering::Acquire) {
                return;
            }
            let mut stderr = std::io::stderr().lock();
            if stderr.is_terminal() {
                let _ = stderr
                    .write_all(b"\narcforge-cli: stopping; press Ctrl+C again to end at once.\n");
            }
        });
}

/// After the command has written its output, end the process the way the
/// signal that stopped it would have, if one came.
pub fn end_if_interrupted() {
    if let Some(shared) = INTERRUPT.get() {
        let signal = shared.signal.load(Ordering::Acquire);
        if signal != 0 {
            end_by(signal);
        }
    }
}

/// What puts back the terminal settings a password prompt changed, while
/// the prompt waits.
type Restore = Box<dyn Fn() + Send>;

static TERMINAL: Mutex<Option<Restore>> = Mutex::new(None);

/// Held while a prompt has turned the terminal's echo off: if the handler
/// ends the process meanwhile, it runs `restore` first, so the shell does
/// not get the terminal back without echo. Dropping it forgets `restore`;
/// the prompt puts the settings back itself.
pub(crate) struct TerminalHold(());

pub(crate) fn hold_terminal(restore: impl Fn() + Send + 'static) -> TerminalHold {
    *TERMINAL.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(restore));
    TerminalHold(())
}

impl Drop for TerminalHold {
    fn drop(&mut self) {
        TERMINAL
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
    }
}

/// Whether a password prompt waits for the person. Nothing has started
/// then that could stop by itself, and the prompt does not see the flag,
/// so a signal ends the process at once.
#[cfg(any(
    target_os = "linux",
    target_os = "macos",
    target_os = "freebsd",
    windows
))]
fn prompting() -> bool {
    TERMINAL
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .is_some()
}

/// Restore the terminal, end the programs of post-actions, and remove private
/// copies, the session, and on Unix listing stages before ending the process.
/// Hold the cleanup guards until exit.
fn end_now() -> ! {
    if let Some(restore) = TERMINAL
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
    {
        restore();
    }
    arcforge_core::archive::post_action::end_running_programs();
    #[cfg(unix)]
    let _listings = arcforge_core::archive::remove_active_listing_stages();
    let _held = remove_session();
    end_by(shared().signal.load(Ordering::Acquire))
}

/// End the process as `signal` would have: on Unix by the signal itself
/// where possible, otherwise with exit status 128 plus its number.
fn end_by(signal: usize) -> ! {
    let signal = i32::try_from(signal).unwrap_or(2);
    // Linux ignores the default terminating action for a namespace's init
    // process. Restoring it and raising the signal would fall through to abort.
    #[cfg(target_os = "linux")]
    if std::process::id() == 1 {
        std::process::exit(128 + signal);
    }
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "freebsd"))]
    let _ = signal_hook::low_level::emulate_default_handler(signal);
    std::process::exit(128 + signal)
}

/// Install the handler. Without it the process still ends on the signal;
/// it only cannot stop the operation or remove its copies first. `tell`:
/// whether a slow stop is explained at the terminal.
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "freebsd"))]
pub fn install(tell: bool) {
    use std::io::{ErrorKind, Read as _};
    use std::os::unix::net::UnixStream;

    use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};

    let Ok((mut wake, writer)) = UnixStream::pair() else {
        return;
    };
    let shared = shared();
    shared.tell.store(tell, Ordering::Release);
    // The thread is running before any handler replaces the default
    // action, so a signal always ends the process.
    let started = std::thread::Builder::new()
        .name("arcforge-interrupt".into())
        .spawn(move || {
            let mut byte = [0_u8];
            if !matches!(wake.read(&mut byte), Ok(1)) {
                return;
            }
            // The signal handler has set the flag, and the command ends the
            // process itself once the operation returns. After SIGHUP it
            // has GRACE to; after SIGINT or SIGTERM it takes what it needs.
            if prompting() {
                end_now();
            }
            let first = shared.signal.load(Ordering::Acquire);
            let hung_up = first == usize::try_from(SIGHUP).unwrap_or_default();
            let interrupted = first == usize::try_from(SIGINT).unwrap_or_default();
            let _ = wake.set_read_timeout(Some(if hung_up { GRACE } else { NOTE_AFTER }));
            loop {
                match wake.read(&mut byte) {
                    Err(error) if error.kind() == ErrorKind::Interrupted => {}
                    Err(error)
                        if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
                    {
                        if hung_up && !shared.finishing.load(Ordering::Acquire) {
                            end_now();
                        }
                        if interrupted && !shared.finishing.load(Ordering::Acquire) {
                            tell_the_terminal(Duration::ZERO);
                        }
                        // Another signal still ends the process at once.
                        let _ = wake.set_read_timeout(None);
                    }
                    // Another signal.
                    _ => end_now(),
                }
            }
        });
    if started.is_err() {
        return;
    }
    let mut registered = Vec::new();
    // A signal ignored at startup stays ignored, as for a command that a
    // shell without job control starts in the background with `&`, which
    // the terminal's Ctrl+C is not meant to stop, and for one under `nohup`.
    for signal in [SIGINT, SIGTERM, SIGHUP]
        .into_iter()
        .filter(|&signal| !ignored_at_start(signal))
    {
        // Actions run in the order they are registered: record which
        // signal came and set the flag before waking the thread.
        let actions = [
            signal_hook::flag::register_usize(
                signal,
                Arc::clone(&shared.signal),
                usize::try_from(signal).unwrap_or_default(),
            ),
            signal_hook::flag::register(signal, Arc::clone(&shared.cancel)),
            writer
                .try_clone()
                .and_then(|writer| signal_hook::low_level::pipe::register(signal, writer)),
        ];
        let failed = actions.iter().any(Result::is_err);
        registered.extend(actions.into_iter().flatten());
        if failed {
            // Keep the default action rather than a handler that does not
            // end the process.
            for id in registered {
                signal_hook::low_level::unregister(id);
            }
            return;
        }
    }
}

/// Whether `signal` was ignored when the process started. Linux lists the
/// ignored signals in `/proc/self/status`.
#[cfg(target_os = "linux")]
fn ignored_at_start(signal: i32) -> bool {
    let Ok(status) = std::fs::read_to_string("/proc/self/status") else {
        return false;
    };
    let Some(bit) = signal
        .checked_sub(1)
        .and_then(|bit| u32::try_from(bit).ok())
    else {
        return false;
    };
    status
        .lines()
        .find_map(|line| line.strip_prefix("SigIgn:"))
        .and_then(|mask| u64::from_str_radix(mask.trim(), 16).ok())
        .is_some_and(|mask| mask.checked_shr(bit).is_some_and(|mask| mask & 1 == 1))
}

#[cfg(any(target_os = "macos", target_os = "freebsd"))]
fn ignored_at_start(signal: i32) -> bool {
    arcforge_platform_fs::signal_is_ignored(signal)
}

#[cfg(windows)]
pub fn install(tell: bool) {
    shared().tell.store(tell, Ordering::Release);
    let _ = arcforge_platform_fs::on_console_interrupt(console_interrupt);
}

/// The console handler, which the system runs on a thread of its own. The
/// console delivers no other Ctrl+C or Ctrl+Break while the handler of one
/// runs, so the first returns at once: the command ends the process once
/// the operation has returned, and a second request ends it at once. When
/// the console closes, the user signs out or the system shuts down, the
/// system ends the process soon after the handler returns, so the
/// operation has GRACE and the handler then removes what it can.
#[cfg(windows)]
fn console_interrupt(request: arcforge_platform_fs::ConsoleRequest) {
    use std::time::Instant;

    const SIGINT: usize = 2;
    let shared = shared();
    shared.cancel.store(true, Ordering::Release);
    let first = shared.signal.swap(SIGINT, Ordering::AcqRel) == 0;
    let closing = request == arcforge_platform_fs::ConsoleRequest::Close;
    if prompting() || (!first && !closing) {
        end_now();
    }
    if !closing {
        tell_the_terminal(NOTE_AFTER);
        return;
    }
    let started = Instant::now();
    while started.elapsed() < GRACE || shared.finishing.load(Ordering::Acquire) {
        std::thread::sleep(Duration::from_millis(20));
    }
    end_now();
}

#[cfg(not(any(
    target_os = "linux",
    target_os = "macos",
    target_os = "freebsd",
    windows
)))]
pub fn install(_tell: bool) {}

#[cfg(all(
    test,
    any(target_os = "linux", target_os = "macos", target_os = "freebsd")
))]
mod tests {
    use std::ffi::OsString;
    use std::fs;
    use std::io::Read as _;
    use std::os::unix::process::ExitStatusExt as _;
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    use arcforge_core::archive::{
        ArchiveLimits, FilenamePolicy, ListingFormat, ListingLimits, ListingRequest, OpenRequest,
        TraversalBudget, TraversalLimits, WorkPhase, WorkProgressSink, builtin_registry,
        export_listing_with_progress,
    };
    use rustix::process::{Pid, Signal, kill_process};

    const CHILD_FIXTURE: &str = "ARCFORGE_TEST_INTERRUPTED_LISTING_FIXTURE";

    fn write_zip(input: &Path, output: &Path) {
        let result = crate::run(
            &[
                OsString::from("create"),
                input.as_os_str().to_owned(),
                OsString::from("--output"),
                output.as_os_str().to_owned(),
                OsString::from("--compression"),
                OsString::from("stored"),
            ],
            &mut Vec::new(),
        );
        assert_eq!(result.code, 0, "could not create the interrupt-test ZIP");
    }

    fn interrupt_nested_export(root: &Path, blocked: bool) {
        super::install(false);
        let cancel = super::cancellation();
        let budget = TraversalBudget::new(TraversalLimits::default(), &cancel);
        let policy = FilenamePolicy::default();
        let archive_limits = ArchiveLimits::default();
        let request = OpenRequest::new(&policy, &archive_limits, &budget);
        let registry = builtin_registry();
        let outer = registry
            .open_request(&root.join("outer.zip"), &request)
            .unwrap();
        let inner = registry
            .open_nested(&outer, outer.entries[0].id, &request)
            .unwrap();
        let ready = root.join("stage-ready");
        let progress_cancel = cancel.clone();
        let progress = WorkProgressSink::new(move |step| {
            if step.phase == WorkPhase::Entries {
                // At this point both the stage and the private inner ZIP exist.
                fs::write(&ready, []).unwrap();
                if blocked {
                    let mut byte = [0];
                    std::io::stdin().read_exact(&mut byte).unwrap();
                } else {
                    while !progress_cancel.is_cancelled() {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                }
            }
        });
        let result = export_listing_with_progress(
            &inner,
            &ListingRequest::all(&inner),
            ListingFormat::Csv,
            &root.join("out/listing.csv"),
            &ListingLimits::default(),
            &cancel,
            &progress,
        );
        assert!(!blocked, "the blocked export returned: {result:?}");
        drop(inner);
        drop(outer);
        let output = crate::archive_error(result.unwrap_err(), true);
        super::finish();
        eprint!("{}", output.text);
        super::end_if_interrupted();
        panic!("the export was not stopped by a signal");
    }

    #[test]
    fn blocked_listing_stops_by_a_second_sigint_without_leaving_its_stage() {
        check_interrupted_listing(
            "interrupt::tests::blocked_listing_stops_by_a_second_sigint_without_leaving_its_stage",
            true,
        );
    }

    #[test]
    fn cooperative_listing_reports_cancellation_and_removes_its_stage() {
        check_interrupted_listing(
            "interrupt::tests::cooperative_listing_reports_cancellation_and_removes_its_stage",
            false,
        );
    }

    fn check_interrupted_listing(test_name: &str, blocked: bool) {
        if let Some(root) = std::env::var_os(CHILD_FIXTURE) {
            interrupt_nested_export(Path::new(&root), blocked);
            return;
        }
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let content = root.join("notes.txt");
        fs::write(&content, b"Listing test").unwrap();
        let inner = root.join("inner.zip");
        let outer = root.join("outer.zip");
        write_zip(&content, &inner);
        write_zip(&inner, &outer);
        let original = fs::read(&outer).unwrap();
        let temporary = root.join("tmp");
        let destination = root.join("out");
        fs::create_dir(&temporary).unwrap();
        fs::create_dir(&destination).unwrap();
        let unrelated = destination.join(".arcforge-listing-unrelated");
        fs::create_dir(&unrelated).unwrap();
        fs::write(unrelated.join("listing"), b"Keep me").unwrap();

        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", test_name, "--nocapture"])
            .env(CHILD_FIXTURE, root)
            .env("TMPDIR", &temporary)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        let ready = root.join("stage-ready");
        let staged = loop {
            if ready.is_file() {
                break true;
            }
            if child.try_wait().unwrap().is_some() || Instant::now() >= deadline {
                break false;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        let stage_count = fs::read_dir(&destination).unwrap().count();
        let inner_copy = fs::read_dir(&temporary).unwrap().flatten().any(|holder| {
            fs::read_dir(holder.path())
                .unwrap()
                .flatten()
                .any(|session| {
                    fs::read_dir(session.path())
                        .unwrap()
                        .flatten()
                        .any(|folder| folder.path().join("inner.zip").is_file())
                })
        });
        let mut waited_for = None;
        if staged {
            kill_process(Pid::from_child(&child), Signal::INT).unwrap();
            if blocked {
                // A blocked operation never returns: the command waits
                // for it, past the grace a hang-up gives, until a second
                // Ctrl+C ends it at once.
                std::thread::sleep(super::GRACE + Duration::from_millis(500));
                waited_for = Some(child.try_wait().unwrap().is_none());
                kill_process(Pid::from_child(&child), Signal::INT).unwrap();
            }
        } else {
            let _ = child.kill();
        }
        let deadline = Instant::now() + Duration::from_secs(20);
        while child.try_wait().unwrap().is_none() {
            if Instant::now() >= deadline {
                child.kill().unwrap();
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let output = child.wait_with_output().unwrap();
        drop(input);
        assert!(staged, "{}", String::from_utf8_lossy(&output.stderr));
        assert_eq!(
            stage_count, 2,
            "the process did not create its listing stage"
        );
        assert!(inner_copy, "the process did not open a private inner ZIP");
        assert_eq!(output.status.signal(), Some(2), "{}", output.status);
        if blocked {
            assert_eq!(
                waited_for,
                Some(true),
                "one Ctrl+C ended a command whose operation had not returned"
            );
            assert!(
                output.stderr.is_empty(),
                "the blocked command must not report an outcome"
            );
        } else {
            let error: serde_json::Value =
                serde_json::from_slice(&output.stderr).unwrap_or_else(|error| {
                    panic!("{error}: {}", String::from_utf8_lossy(&output.stderr))
                });
            assert_eq!(error["data"]["error"]["kind"], "cancelled");
            assert_eq!(error["data"]["exit_code"], 130);
        }
        let sessions = fs::read_dir(&temporary)
            .unwrap()
            .flatten()
            .flat_map(|holder| fs::read_dir(holder.path()).unwrap().flatten());
        assert_eq!(sessions.count(), 0, "the private session remained");
        assert_eq!(fs::read(&outer).unwrap(), original);
        assert_eq!(fs::read(unrelated.join("listing")).unwrap(), b"Keep me");
        assert_eq!(
            fs::read_dir(&destination).unwrap().count(),
            1,
            "the interrupted listing left an output or stage"
        );
    }
}
