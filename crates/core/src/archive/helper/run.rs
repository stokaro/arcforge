//! One run of a helper program: an argument array and no shell, a clean
//! environment, the input written to its standard input and its output read
//! under limits, the end of its error output kept, and an end for it and
//! for everything it started at a cancel, a time limit or a limit.
//!
//! The threads that write to and read from the program own their pipe ends
//! and nothing else. The caller's input and output stay on the caller's
//! thread, which never waits on a pipe: it gives up on the threads once the
//! program and what it started have ended, so a program that leaves a
//! process holding its output cannot hold the caller.

use std::ffi::OsStr;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use super::super::post_action::process_tree::Running;
use super::super::{ArchiveError, CancellationToken};

/// The most one read or write moves.
const CHUNK: usize = 64 * 1024;
/// Chunks waiting between the caller and the program, each way.
const DEPTH: usize = 16;
/// How often the caller looks at cancellation, the deadline and the program
/// while nothing arrives.
const STEP: Duration = Duration::from_millis(20);
/// How long the output may stay open, with nothing on it, after the program
/// ended. A process it left behind can hold it open forever.
const OUTPUT_GRACE: Duration = Duration::from_millis(500);
/// The locale the program runs in. Names an archive keeps in a legacy code
/// page reach the PAX copy as UTF-8; libarchive on Linux converts them only
/// when the locale's character set is UTF-8, and refuses the archive under
/// `C`. macOS's converts them under `C`, which every Mac has, and Windows
/// takes the code page from the system, not from the environment.
#[cfg(any(target_vendor = "apple", windows))]
const LOCALE: &str = "C";
#[cfg(not(any(target_vendor = "apple", windows)))]
const LOCALE: &str = "C.UTF-8";
/// The most output that may still arrive after the program ended: what the
/// reading thread and the pipe can hold. More comes from a process it left.
const LATE_OUTPUT: u64 = 2 * (DEPTH * CHUNK) as u64;
/// The end of the error output that is kept, where the reason is.
pub(super) const ERRORS_KEPT: usize = 16 * 1024;

/// The limits of one run, with the names its errors give them.
pub(super) struct Budget<'a> {
    pub cancel: &'a CancellationToken,
    pub deadline: Option<Instant>,
    pub time_limit: &'a str,
    pub max_input: u64,
    pub input_limit: &'a str,
    pub max_output: u64,
    pub output_limit: &'a str,
}

impl Budget<'_> {
    fn check(&self) -> Result<(), ArchiveError> {
        self.cancel.check()?;
        if self
            .deadline
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            return Err(ArchiveError::LimitExceeded(self.time_limit.to_owned()));
        }
        Ok(())
    }
}

/// How a run ended. Whether that is a success is the caller's decision.
#[derive(Debug)]
pub(super) struct Ended {
    pub status: ExitStatus,
    /// The end of what the program wrote to its error output, as text.
    pub errors: String,
}

/// What the program reads on its standard input.
///
/// Windows needs the file. While libarchive tells formats apart, its ZIP
/// reader seeks to the end of the input; on a Windows pipe that seek
/// succeeds and drops what was read, so `tar.exe` takes an LHA archive that
/// comes through a pipe for an empty one, with exit status 0.
pub(crate) enum Input<R> {
    /// Written to the program as it takes it.
    #[cfg_attr(windows, allow(dead_code))]
    Stream(R),
    /// Read by the program itself, from where the file is positioned.
    #[cfg(any(windows, test))]
    File(std::fs::File),
}

/// Run `program` with `arguments`, give it `input` and pass what it
/// writes to `output`. Fails without waiting for the program, after ending
/// it and what it started, when the work is canceled, a limit is passed,
/// `input` or `output` fails, or the program leaves its output open after
/// it ended.
pub(super) fn run<R: Read>(
    program: &Path,
    arguments: &[&OsStr],
    input: Input<R>,
    output: &mut dyn Write,
    budget: &Budget<'_>,
) -> Result<Ended, ArchiveError> {
    budget.check()?;
    let mut command = Command::new(program);
    command
        .args(arguments)
        .env_clear()
        // Messages in English and no conversion of names through a locale.
        .env("LC_ALL", LOCALE)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // The program's own folder exists, and the program reads nothing there.
    if let Some(folder) = program.parent().filter(|folder| folder.is_dir()) {
        command.current_dir(folder);
    }
    // Windows programs need these to find the system and its libraries.
    #[cfg(windows)]
    for name in ["SystemRoot", "windir"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    let (mut stream, ours) = match input {
        Input::Stream(stream) => {
            let (stdin, ours) = input_channel().map_err(ArchiveError::from)?;
            command.stdin(stdin);
            (Some(stream), ours)
        }
        #[cfg(any(windows, test))]
        Input::File(file) => {
            command.stdin(file);
            (None, None)
        }
    };
    let started = Running::start(&mut command);
    // The command keeps the program's end of the input until it is
    // replaced; the program alone must hold it, or its end would not end
    // the writes.
    command.stdin(Stdio::null());
    let mut running = started.map_err(|error| start_error(program, &error))?;
    let to_program = match ours {
        Some(ours) => Some(feed(ours)),
        None => running.child.stdin.take().map(feed),
    };
    let from_program = running.child.stdout.take().map(drain);
    let errors = running.child.stderr.take().map(keep_end);
    let result = supervise(
        &mut running,
        to_program,
        from_program,
        stream
            .as_mut()
            .map_or(&mut io::empty() as &mut dyn Read, |stream| stream),
        output,
        budget,
    );
    let status = match result.and_then(|()| running.finish().map_err(ArchiveError::from)) {
        Ok(status) => status,
        Err(error) => {
            running.end_all();
            return Err(error);
        }
    };
    let errors = errors.map(ErrorEnd::finish).unwrap_or_default();
    Ok(Ended { status, errors })
}

/// Why the program did not start, in words a user can act on.
fn start_error(program: &Path, error: &io::Error) -> ArchiveError {
    let shown = program.display();
    let reason = match (error.kind(), error.raw_os_error()) {
        (io::ErrorKind::NotFound, _) => format!("{shown} was not found"),
        (io::ErrorKind::PermissionDenied, _) => format!("{shown} may not be run: {error}"),
        // ENOEXEC on Unix; ERROR_BAD_EXE_FORMAT and
        // ERROR_EXE_MACHINE_TYPE_MISMATCH on Windows.
        (_, Some(8)) if cfg!(unix) => {
            format!("{shown} is not a program for this kind of computer")
        }
        (_, Some(193 | 216)) if cfg!(windows) => {
            format!("{shown} is not a program for this kind of computer")
        }
        _ => format!("{shown} could not be started: {error}"),
    };
    super::program::unavailable(reason)
}

/// The caller's side of the program's standard input: chunks to write, and
/// `None` once the program stopped reading. Dropping it closes the input.
type Feed = SyncSender<Vec<u8>>;

/// The program's standard input, and the caller's end of it when it is not
/// the child's own pipe.
///
/// On Unix it is a socket pair. A write to a pipe whose reader ended raises
/// SIGPIPE, which Rust programs ignore but a C program that loads
/// libarcforge does not: its default action ends that program when a
/// cancel or a limit ends the helper while a write waits (#397). A stream
/// socket fails such a write with EPIPE instead: std writes with
/// MSG_NOSIGNAL where the system has it, and Apple systems take
/// SO_NOSIGPIPE on the socket.
#[cfg(unix)]
pub(super) fn input_channel() -> io::Result<(Stdio, Option<std::os::unix::net::UnixStream>)> {
    use std::net::Shutdown;
    use std::os::fd::OwnedFd;
    let (ours, theirs) = std::os::unix::net::UnixStream::pair()?;
    #[cfg(target_vendor = "apple")]
    rustix::net::sockopt::set_socket_nosigpipe(&ours, true)?;
    // A socket's default buffer is smaller than a pipe's; a larger one
    // keeps the program fed. The system may give less.
    let _ = rustix::net::sockopt::set_socket_send_buffer_size(&ours, 4 * CHUNK);
    ours.shutdown(Shutdown::Read)?;
    Ok((Stdio::from(OwnedFd::from(theirs)), Some(ours)))
}

#[cfg(not(unix))]
fn input_channel() -> io::Result<(Stdio, Option<std::process::ChildStdin>)> {
    Ok((Stdio::piped(), None))
}

fn feed(mut stdin: impl Write + Send + 'static) -> Feed {
    let (sender, chunks) = mpsc::sync_channel::<Vec<u8>>(DEPTH);
    // A thread that cannot start leaves the channel without a receiver,
    // which the caller sees as a program that stopped reading.
    let _ = thread::Builder::new()
        .name("helper-input".into())
        .spawn(move || {
            for chunk in chunks {
                if stdin.write_all(&chunk).is_err() {
                    return;
                }
            }
            // Dropping `stdin` here tells the program its input ended.
        });
    sender
}

type Drained = Receiver<io::Result<Vec<u8>>>;

fn drain(mut pipe: impl Read + Send + 'static) -> Drained {
    let (sender, chunks) = mpsc::sync_channel(DEPTH);
    let _ = thread::Builder::new()
        .name("helper-output".into())
        .spawn(move || {
            loop {
                let mut chunk = vec![0; CHUNK];
                match pipe.read(&mut chunk) {
                    Ok(0) => return,
                    Ok(count) => {
                        chunk.truncate(count);
                        if sender.send(Ok(chunk)).is_err() {
                            return;
                        }
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    Err(error) => {
                        let _ = sender.send(Err(error));
                        return;
                    }
                }
            }
        });
    chunks
}

/// The end of the error output, collected on a thread of its own.
struct ErrorEnd {
    kept: Arc<Mutex<Vec<u8>>>,
    done: Receiver<()>,
}

impl ErrorEnd {
    /// The text kept once the program closed its error output, or what
    /// arrived within the grace when something it left holds it open.
    fn finish(self) -> String {
        let _ = self.done.recv_timeout(OUTPUT_GRACE);
        let kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&kept).trim().to_owned()
    }
}

fn keep_end(mut pipe: std::process::ChildStderr) -> ErrorEnd {
    let kept = Arc::new(Mutex::new(Vec::new()));
    let (done, finished) = mpsc::sync_channel(1);
    let shared = Arc::clone(&kept);
    let _ = thread::Builder::new()
        .name("helper-errors".into())
        .spawn(move || {
            let mut chunk = vec![0; 4096];
            loop {
                match pipe.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(count) => {
                        let mut kept = shared.lock().unwrap_or_else(PoisonError::into_inner);
                        kept.extend_from_slice(&chunk[..count]);
                        if kept.len() > ERRORS_KEPT {
                            let extra = kept.len() - ERRORS_KEPT;
                            kept.drain(..extra);
                        }
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
            let _ = done.send(());
        });
    ErrorEnd {
        kept,
        done: finished,
    }
}

/// Move input to the program and its output to `output` until it ended
/// and closed its output. Returns its status.
fn supervise(
    running: &mut Running,
    mut to_program: Option<Feed>,
    from_program: Option<Drained>,
    input: &mut dyn Read,
    output: &mut dyn Write,
    budget: &Budget<'_>,
) -> Result<(), ArchiveError> {
    let mut pending: Option<Vec<u8>> = None;
    let (mut fed, mut written) = (0u64, 0u64);
    let mut output_open = from_program.is_some();
    // When the program ended, or when output last came after that, and how
    // much came after it ended.
    let mut quiet_since: Option<Instant> = None;
    let mut late = 0u64;
    loop {
        budget.check()?;
        // Give the program what it can take now, without waiting for it.
        while let Some(sender) = &to_program {
            let chunk = match pending.take() {
                Some(chunk) => chunk,
                None => {
                    let mut chunk = vec![0; CHUNK];
                    let count = read_retrying(input, &mut chunk)?;
                    if count == 0 {
                        to_program = None;
                        break;
                    }
                    fed += count as u64;
                    if fed > budget.max_input {
                        return Err(ArchiveError::LimitExceeded(budget.input_limit.to_owned()));
                    }
                    chunk.truncate(count);
                    chunk
                }
            };
            match sender.try_send(chunk) {
                Ok(()) => {}
                Err(TrySendError::Full(chunk)) => {
                    pending = Some(chunk);
                    break;
                }
                // The program stopped reading: it has what it needs, or it
                // ended, which its status says.
                Err(TrySendError::Disconnected(_)) => {
                    to_program = None;
                    pending = None;
                }
            }
        }
        match (&from_program, output_open) {
            (Some(chunks), true) => match chunks.recv_timeout(STEP) {
                Ok(Ok(chunk)) => {
                    written += chunk.len() as u64;
                    if written > budget.max_output {
                        return Err(ArchiveError::LimitExceeded(budget.output_limit.to_owned()));
                    }
                    output.write_all(&chunk)?;
                    // What it wrote before it ended may still be on its
                    // way; the grace counts from the last of it. More than
                    // that comes from a process it left behind.
                    if let Some(since) = &mut quiet_since {
                        *since = Instant::now();
                        late += chunk.len() as u64;
                        if late > LATE_OUTPUT {
                            running.end_left();
                            return Err(ArchiveError::Io(
                                "the helper program ended and left a process that keeps writing to its output".into(),
                            ));
                        }
                    }
                }
                Ok(Err(error)) => return Err(error.into()),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => output_open = false,
            },
            _ => thread::sleep(STEP),
        }
        if quiet_since.is_none() && running.exited()? {
            quiet_since = Some(Instant::now());
        }
        if let Some(since) = quiet_since {
            if !output_open {
                return Ok(());
            }
            if since.elapsed() >= OUTPUT_GRACE {
                running.end_left();
                return Err(ArchiveError::Io(
                    "the helper program ended and left a process that keeps its output open".into(),
                ));
            }
        }
    }
}

fn read_retrying(input: &mut dyn Read, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
    loop {
        match input.read(buffer) {
            Ok(count) => return Ok(count),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error.into()),
        }
    }
}
