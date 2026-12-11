//! Run one program of a plan: an argument array, the context on standard
//! input, a bounded part of its output, a time limit, and an end for
//! everything it started when the time is over or the user stops it.

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::files::{Seen, look};
use super::plan::{Placeholder, PlanError, ProgramAction, ProgramArgument, shown};
use super::process_tree::Running;
use super::report::{ProgramReport, StepOutcome};
use super::work::{PostActionWork, Work};
use crate::archive::inputs::InputStamp;

/// How much of each output stream is kept: its end, where errors are.
const OUTPUT_KEPT: usize = 64 * 1024;
const POLL: Duration = Duration::from_millis(25);
/// How long to wait for the rest of the output after the program ended.
/// A process it left behind can hold its output open forever.
const OUTPUT_GRACE: Duration = Duration::from_millis(500);

/// A program as it was before the archive work. What an extraction writes
/// must not change which program runs or what it reads as its script.
#[derive(Clone, Debug)]
pub(super) struct PinnedProgram {
    pub action: ProgramAction,
    /// The file behind the program's path, and behind each argument that is
    /// the plan's own text, if there was one.
    program: Pin,
    arguments: Vec<Pin>,
    folder: PathBuf,
}

#[derive(Clone, Debug)]
struct Pin {
    path: PathBuf,
    /// The real path and the stamp of the regular file there.
    file: Option<(PathBuf, InputStamp)>,
}

impl Pin {
    fn new(path: PathBuf) -> Self {
        let file = path.canonicalize().ok().and_then(|real| match look(&real) {
            Ok(Seen::File(stamp)) => Some((real, stamp)),
            _ => None,
        });
        Self { path, file }
    }

    fn unchanged(&self) -> bool {
        let now = Self::new(self.path.clone());
        match (&self.file, &now.file) {
            (None, None) => true,
            (Some((path, stamp)), Some((path_now, stamp_now))) => {
                path == path_now && stamp == stamp_now
            }
            _ => false,
        }
    }

    fn is_inside(&self, folder: &Path) -> bool {
        let real = self
            .path
            .canonicalize()
            .unwrap_or_else(|_| self.path.clone());
        real.starts_with(folder)
    }
}

/// The values the placeholders stand for.
pub(super) struct Values<'a> {
    pub archive: &'a Path,
    pub result: &'a Path,
    pub operation: &'static str,
}

impl PinnedProgram {
    /// Check that the program exists and can run. `written` is the folder an
    /// extraction writes to: a program in it could be one the archive
    /// brought, so it is refused.
    pub fn new(action: &ProgramAction, written: Option<&Path>) -> Result<Self, PlanError> {
        let name = shown(&action.program);
        let program = Pin::new(action.program.clone());
        if program.file.is_none() {
            return Err(PlanError::invalid(if action.program.is_dir() {
                format!(
                    "“{name}” is a folder, not a program. The program of a macOS app is in its Contents/MacOS folder"
                )
            } else {
                format!("the program “{name}” is not there")
            }));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let executable = std::fs::metadata(&action.program)
                .is_ok_and(|metadata| metadata.permissions().mode() & 0o111 != 0);
            if !executable {
                return Err(PlanError::invalid(format!(
                    "“{name}” is not a program: it has no permission to run"
                )));
            }
        }
        // The folder may not exist yet; its parent does.
        let written = written.map(real_path);
        if let Some(folder) = &written
            && program.is_inside(folder)
        {
            return Err(PlanError::invalid(format!(
                "“{name}” is in the folder the archive is extracted to, where the archive could replace it"
            )));
        }
        let folder = working_folder(&action.program, written.as_deref());
        let arguments = action
            .arguments
            .iter()
            .filter_map(|argument| match argument {
                ProgramArgument::Text(text) => Some(Pin::new(folder.join(text))),
                ProgramArgument::Placeholder(_) => None,
            })
            .collect();
        Ok(Self {
            action: action.clone(),
            program,
            arguments,
            folder,
        })
    }

    /// Refuse to run anything that changed since [`Self::new`].
    fn check(&self, written: Option<&Path>) -> Result<(), String> {
        if !self.program.unchanged() {
            return Err(format!(
                "“{}” is not the program it was before the archive work, so it was not run",
                shown(&self.action.program)
            ));
        }
        // An argument can be a log the program itself writes. Only a file
        // that an extraction can have written is suspect.
        let Some(written) = written.map(real_path) else {
            return Ok(());
        };
        match self
            .arguments
            .iter()
            .find(|pin| pin.is_inside(&written) && !pin.unchanged())
        {
            Some(pin) => Err(format!(
                "“{}” was written by the extraction, so “{}” was not run with it",
                shown(&pin.path),
                shown(&self.action.program)
            )),
            None => Ok(()),
        }
    }

    fn arguments(&self, values: &Values<'_>) -> Vec<OsString> {
        self.action
            .arguments
            .iter()
            .map(|argument| match argument {
                ProgramArgument::Text(text) => text.into(),
                ProgramArgument::Placeholder(Placeholder::Archive) => values.archive.into(),
                ProgramArgument::Placeholder(Placeholder::Result) => values.result.into(),
                ProgramArgument::Placeholder(Placeholder::Operation) => values.operation.into(),
            })
            .collect()
    }

    /// Run the program with `context` on its standard input.
    pub fn run(
        &self,
        values: &Values<'_>,
        context: String,
        written: Option<&Path>,
        work: &mut Work<'_>,
    ) -> (StepOutcome, Option<ProgramReport>) {
        let failed = |reason: String| (StepOutcome::Failed { reason }, None);
        if work.cancel().is_cancelled() {
            return (StepOutcome::Cancelled, None);
        }
        if let Err(reason) = self.check(written) {
            return failed(reason);
        }
        let mut command = Command::new(&self.action.program);
        command
            .args(self.arguments(values))
            .current_dir(&self.folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut running = match Running::start(&mut command) {
            Ok(running) => running,
            Err(error) => {
                return failed(format!(
                    "“{}” could not be started: {error}",
                    shown(&self.action.program)
                ));
            }
        };
        // The program need not read it, so a closed pipe is not an error,
        // and a program that never reads must not hold up the time limit.
        if let Some(mut input) = running.child.stdin.take() {
            std::thread::spawn(move || {
                let _ = input.write_all(context.as_bytes());
            });
        }
        let stdout = Output::collect(running.child.stdout.take());
        let stderr = Output::collect(running.child.stderr.take());
        let ended = self.wait(&mut running, work);
        let deadline = Instant::now() + OUTPUT_GRACE;
        let (stdout, stdout_cut) = stdout.finish(deadline);
        let (stderr, stderr_cut) = stderr.finish(deadline);
        let report = ProgramReport {
            exit_code: match &ended {
                Ended::Itself(status) => status.code(),
                _ => None,
            },
            stdout,
            stderr,
            output_truncated: stdout_cut || stderr_cut,
        };
        let outcome = match ended {
            Ended::Itself(status) if status.success() => StepOutcome::Succeeded,
            Ended::Itself(status) => StepOutcome::Failed {
                reason: describe_exit(status),
            },
            Ended::TimeLimit => StepOutcome::Failed {
                reason: format!(
                    "it was still running after {} seconds, its time limit, and was ended",
                    self.action.time_limit_seconds
                ),
            },
            Ended::Cancelled => StepOutcome::Cancelled,
            Ended::Lost(error) => StepOutcome::Failed {
                reason: format!("it was ended, because its state could not be read: {error}"),
            },
        };
        (outcome, Some(report))
    }

    fn wait(&self, running: &mut Running, work: &mut Work<'_>) -> Ended {
        let started = Instant::now();
        let limit = Duration::from_secs(self.action.time_limit_seconds.into());
        let mut shown = None;
        loop {
            match running.ended() {
                Ok(Some(status)) => return Ended::Itself(status),
                Ok(None) => {}
                Err(error) => {
                    running.end_all();
                    return Ended::Lost(error);
                }
            }
            if work.cancel().is_cancelled() {
                running.end_all();
                return Ended::Cancelled;
            }
            let elapsed = started.elapsed();
            if elapsed >= limit {
                running.end_all();
                return Ended::TimeLimit;
            }
            if shown != Some(elapsed.as_secs()) {
                shown = Some(elapsed.as_secs());
                work.report(PostActionWork::Running {
                    program: self.action.program.clone(),
                    seconds: elapsed.as_secs(),
                });
            }
            std::thread::sleep(POLL.min(limit - elapsed));
        }
    }
}

enum Ended {
    Itself(ExitStatus),
    TimeLimit,
    Cancelled,
    Lost(io::Error),
}

fn describe_exit(status: ExitStatus) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return format!("it was ended by signal {signal}");
        }
    }
    match status.code() {
        Some(code) => format!("it ended with exit code {code}"),
        None => "it did not end normally".into(),
    }
}

/// `path` with its links resolved as far as it exists.
fn real_path(path: &Path) -> PathBuf {
    let mut missing = Vec::new();
    let mut at = path;
    loop {
        if let Ok(real) = at.canonicalize() {
            return missing
                .iter()
                .rev()
                .fold(real, |path, name| path.join(name));
        }
        let (Some(parent), Some(name)) = (at.parent(), at.file_name()) else {
            return path.to_owned();
        };
        missing.push(name);
        at = parent;
    }
}

/// A folder to start in that holds nothing an archive wrote, since some
/// programs read settings from the folder they start in.
fn working_folder(program: &Path, written: Option<&Path>) -> PathBuf {
    let home = std::env::home_dir().filter(|home| home.is_dir());
    let own = program.parent().map(Path::to_owned);
    home.into_iter()
        .chain(own)
        .find(|folder| written.is_none_or(|written| !real_path(folder).starts_with(written)))
        .unwrap_or_else(std::env::temp_dir)
}

/// One output stream, read to its end all the time so that the program
/// never waits for ArcForge, with only the last part kept.
struct Output {
    kept: Arc<Mutex<Tail>>,
    ended: Receiver<()>,
}

#[derive(Default)]
struct Tail {
    bytes: Vec<u8>,
    cut: bool,
}

impl Output {
    fn collect(stream: Option<impl Read + Send + 'static>) -> Self {
        let kept = Arc::new(Mutex::new(Tail::default()));
        let (sender, ended) = channel();
        if let Some(mut stream) = stream {
            let kept = Arc::clone(&kept);
            std::thread::spawn(move || {
                let mut buffer = [0; 8 * 1024];
                loop {
                    match stream.read(&mut buffer) {
                        Ok(0) => break,
                        Ok(count) => kept
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .add(&buffer[..count]),
                        Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                        Err(_) => break,
                    }
                }
                drop(sender);
            });
        }
        Self { kept, ended }
    }

    /// The text so far, once the stream ended or at `deadline`.
    fn finish(self, deadline: Instant) -> (String, bool) {
        // The reader drops its sender at the end of the stream.
        let _: Result<(), RecvTimeoutError> = self
            .ended
            .recv_timeout(deadline.saturating_duration_since(Instant::now()));
        let mut tail =
            std::mem::take(&mut *self.kept.lock().unwrap_or_else(PoisonError::into_inner));
        tail.cut_to_size();
        (String::from_utf8_lossy(&tail.bytes).into_owned(), tail.cut)
    }
}

impl Tail {
    fn add(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
        // Cut in larger steps, so that a program that prints much does not
        // move the kept part for every read.
        if self.bytes.len() > 2 * OUTPUT_KEPT {
            self.cut_to_size();
        }
    }

    fn cut_to_size(&mut self) {
        if let Some(extra) = self.bytes.len().checked_sub(OUTPUT_KEPT)
            && extra > 0
        {
            // Not inside a character.
            let start = (extra..self.bytes.len().min(extra + 4))
                .find(|&at| self.bytes[at] & 0xc0 != 0x80)
                .unwrap_or(extra);
            self.bytes.drain(..start);
            self.cut = true;
        }
    }
}
