//! Stopping a command on Ctrl+C, SIGTERM or a console request to end,
//! without leaving a stage or a private copy behind (#53, #458).
//!
//! A command the user runs has no time limit, so a signal is how it is
//! stopped. The first Ctrl+C or SIGTERM (on Windows: Ctrl+C, Ctrl+Break,
//! closing the console window, signing out or shutting down) sets the flag
//! that every token from [`cancellation`] shares. The running operation
//! stops at its next check, removes its private stage, publishes nothing
//! and returns Cancelled. The command then writes its message, [`finish`]
//! removes the private copies that an `--inner` entry or a window of a
//! larger file needed and the process's temporary session (#39), and
//! [`end_if_interrupted`] ends the process the way the signal would have:
//! on Unix by the signal itself, which a shell reports as 130 for Ctrl+C
//! and 143 for SIGTERM, and on Windows with exit code 130.
//!
//! A second signal, or an operation that has not returned within
//! [`GRACE`] (one blocked in a system call, or one that does not check
//! the flag), makes the handler remove the copies and the session itself
//! and end the process at once. What a process killed outright leaves is
//! offered for deletion by the desktop's next start.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use arcforge_core::archive::CancellationToken;
use arcforge_core::archive::source::{PrivateCopiesRemoved, remove_private_copies};
use arcforge_core::archive::temporary::end_process_session;

/// The exit status of a command that Ctrl+C stopped, as a shell reports a
/// process that SIGINT ended.
const INTERRUPTED_EXIT: u8 = 130;

/// How long the running operation has, after the first signal, to stop by
/// itself before the handler ends the process.
const GRACE: Duration = Duration::from_secs(2);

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
}

static INTERRUPT: OnceLock<Interrupt> = OnceLock::new();

fn shared() -> &'static Interrupt {
    INTERRUPT.get_or_init(|| Interrupt {
        cancel: Arc::default(),
        signal: Arc::default(),
        finishing: AtomicBool::new(false),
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
/// number, so 130 for Ctrl+C and 143 for SIGTERM on Unix, and 130 on
/// Windows. 130 when no signal came.
pub(crate) fn cancelled_exit() -> u8 {
    let signal = INTERRUPT
        .get()
        .map_or(0, |shared| shared.signal.load(Ordering::Acquire));
    match u8::try_from(signal) {
        Ok(number @ 1..=127) => 128 + number,
        _ => INTERRUPTED_EXIT,
    }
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

/// Put the terminal back, restore the copies and the session from the
/// handler and end the process at once. The guard is held until the
/// process ends, so no new copy is made in between.
fn end_now() -> ! {
    if let Some(restore) = TERMINAL
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
    {
        restore();
    }
    let _held = remove_session();
    end_by(shared().signal.load(Ordering::Acquire))
}

/// End the process as `signal` would have: on Unix by the signal itself,
/// else with exit status 128 plus its number.
fn end_by(signal: usize) -> ! {
    let signal = i32::try_from(signal).unwrap_or(2);
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    let _ = signal_hook::low_level::emulate_default_handler(signal);
    std::process::exit(128 + signal)
}

/// Install the handler. Without it the process still ends on the signal;
/// it only cannot stop the operation or remove its copies first.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn install() {
    use std::io::{ErrorKind, Read as _};
    use std::os::unix::net::UnixStream;

    use signal_hook::consts::{SIGINT, SIGTERM};

    let Ok((mut wake, writer)) = UnixStream::pair() else {
        return;
    };
    let shared = shared();
    // The thread is running before any handler replaces the default
    // action, so a signal always ends the process.
    let started = std::thread::Builder::new()
        .name("arcforge-interrupt".into())
        .spawn(move || {
            let mut byte = [0_u8];
            if !matches!(wake.read(&mut byte), Ok(1)) {
                return;
            }
            // The signal handler has set the flag. The operation has GRACE
            // to return, and the command then ends the process itself.
            let _ = wake.set_read_timeout(Some(GRACE));
            loop {
                match wake.read(&mut byte) {
                    Err(error) if error.kind() == ErrorKind::Interrupted => {}
                    Err(error)
                        if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
                            && shared.finishing.load(Ordering::Acquire) =>
                    {
                        // The command is ending; another signal still
                        // ends the process at once.
                        let _ = wake.set_read_timeout(None);
                    }
                    // Another signal, or the grace period is over.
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
    // the terminal's Ctrl+C is not meant to stop.
    for signal in [SIGINT, SIGTERM]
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
/// ignored signals in `/proc/self/status`. macOS has no way to ask without
/// unsafe code, which the command line does not use, so there the handler
/// takes the signal even when it was ignored, a known limitation.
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

#[cfg(target_os = "macos")]
fn ignored_at_start(_signal: i32) -> bool {
    false
}

#[cfg(windows)]
pub fn install() {
    shared();
    let _ = arcforge_platform_fs::on_console_interrupt(console_interrupt);
}

/// The console handler. The system runs it on a new thread for each
/// request to end, so a second Ctrl+C finds the first one waiting.
#[cfg(windows)]
fn console_interrupt() {
    use std::time::Instant;

    const SIGINT: usize = 2;
    let shared = shared();
    shared.cancel.store(true, Ordering::Release);
    if shared.signal.swap(SIGINT, Ordering::AcqRel) == 0 {
        let deadline = Instant::now() + GRACE;
        while Instant::now() < deadline || shared.finishing.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    end_now();
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub fn install() {}
