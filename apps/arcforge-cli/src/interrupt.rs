//! Ending on Ctrl+C, SIGTERM or a closed console window without leaving a
//! private copy behind (#53).
//!
//! An `--inner` entry, or an archive read from a window of a larger file,
//! is decoded into a private temporary copy that the command removes when
//! it ends. A signal would end the process before that, so the handler
//! installed here removes every copy first, holds back new ones, and then
//! ends the process the way the signal would have: on Unix by the signal
//! itself, which a shell reports as 130 for Ctrl+C and 143 for SIGTERM, and
//! on Windows with exit code 130. A copy left by a process killed outright
//! is removed by the next start, by its `arcforge-spool-` folder prefix.

/// Install the handler. Without it the process still ends on the signal;
/// it only cannot remove its copies first.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn install() {
    use std::io::Read as _;
    use std::os::unix::net::UnixStream;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use signal_hook::consts::{SIGINT, SIGTERM};

    let Ok((mut wake, writer)) = UnixStream::pair() else {
        return;
    };
    let received = Arc::new(AtomicUsize::new(0));
    let signal = Arc::clone(&received);
    // The thread is running before any handler replaces the default
    // action, so a signal always ends the process.
    let started = std::thread::Builder::new()
        .name("arcforge-interrupt".into())
        .spawn(move || {
            let mut byte = [0_u8];
            if !matches!(wake.read(&mut byte), Ok(1)) {
                return;
            }
            let signal = i32::try_from(signal.load(Ordering::Acquire)).unwrap_or(SIGTERM);
            let _held = arcforge_core::archive::source::remove_private_copies();
            let _ = signal_hook::low_level::emulate_default_handler(signal);
            std::process::exit(128 + signal);
        });
    if started.is_err() {
        return;
    }
    let mut registered = Vec::new();
    for signal in [SIGINT, SIGTERM] {
        // Record which signal came before waking the thread.
        let recorded = signal_hook::flag::register_usize(
            signal,
            Arc::clone(&received),
            usize::try_from(signal).unwrap_or_default(),
        );
        let woken = writer
            .try_clone()
            .and_then(|writer| signal_hook::low_level::pipe::register(signal, writer));
        match (recorded, woken) {
            (Ok(recorded), Ok(woken)) => registered.extend([recorded, woken]),
            (recorded, woken) => {
                // Keep the default action rather than a handler that does
                // not end the process.
                registered.extend(recorded.into_iter().chain(woken));
                for id in registered {
                    signal_hook::low_level::unregister(id);
                }
                return;
            }
        }
    }
}

#[cfg(windows)]
pub fn install() {
    let _ = arcforge_platform_fs::on_console_interrupt(|| {
        let _held = arcforge_core::archive::source::remove_private_copies();
        std::process::exit(130);
    });
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub fn install() {}
