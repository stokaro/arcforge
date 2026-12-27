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
    /// The file behind the program's path.
    program: Pin,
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
        let file = regular_file(&path);
        Self { path, file }
    }

    fn unchanged(&self) -> bool {
        let now = Self::new(self.path.clone());
        match (&self.file, &now.file) {
            (None, None) => true,
            (Some((path, stamp)), Some((path_now, stamp_now))) => {
                path == path_now && stamp == stamp_now && stamp.same_file(*stamp_now)
            }
            _ => false,
        }
    }
}

/// The real path and the stamp of the regular file at `path`.
fn regular_file(path: &Path) -> Option<(PathBuf, InputStamp)> {
    let real = path.canonicalize().ok()?;
    match look(&real) {
        Ok(Seen::File(stamp)) => Some((real, stamp)),
        _ => None,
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
            && leads_into(&action.program, folder)
        {
            return Err(PlanError::invalid(format!(
                "“{name}” is in the folder the archive is extracted to, where the archive could replace it"
            )));
        }
        let folder = working_folder(&action.program, written.as_deref());
        let pinned = Self {
            action: action.clone(),
            program,
            folder,
        };
        pinned
            .check_arguments(written.as_deref())
            .and_then(|()| {
                super::interpreter::check(&action.program, &action.arguments, &|path| {
                    regular_file(&pinned.folder.join(path)).map(|(real, _)| real)
                })
            })
            .map_err(PlanError::invalid)?;
        Ok(pinned)
    }

    /// Refuse to run anything that changed since [`Self::new`].
    fn check(&self, written: Option<&Path>) -> Result<(), String> {
        if !self.program.unchanged() {
            return Err(format!(
                "“{}” is not the program it was before the archive work, so it was not run",
                shown(&self.action.program)
            ));
        }
        // A path can lead into the folder only now, through a link that was
        // not there before.
        self.check_arguments(written.map(real_path).as_deref())
    }

    /// Refuse a text that names something in `written`, the folder an
    /// extraction writes to: the program would take it for the user's own
    /// file, such as a script, a module or its settings.
    fn check_arguments(&self, written: Option<&Path>) -> Result<(), String> {
        let Some(written) = written else {
            return Ok(());
        };
        for argument in &self.action.arguments {
            if let ProgramArgument::Text(text) = argument
                && let Some(path) = paths_in(text)
                    .into_iter()
                    .find(|path| leads_into(&self.folder.join(path), written))
            {
                return Err(format!(
                    "“{}” is in the folder the archive is extracted to, where the archive could put a file of its own. Use {} to give “{}” what was extracted",
                    shown(&path),
                    Placeholder::Result.text(),
                    shown(&self.action.program)
                ));
            }
        }
        Ok(())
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

/// The paths that an argument can hold: all of it, what follows the first
/// `=`, and what follows the letter of an option or stands in the middle, as
/// in `--require=FILE`, `-IFOLDER` and `-javaagent:FILE`. Each can be a list,
/// as of a class path.
fn paths_in(text: &str) -> Vec<PathBuf> {
    let absolute = text
        .char_indices()
        .map(|(at, _)| &text[at..])
        .find(|rest| rest.starts_with('/') || Path::new(rest).is_absolute());
    let glued = text
        .strip_prefix('-')
        .and_then(|option| option.split_at_checked(option.chars().next()?.len_utf8()))
        .map(|(_, rest)| rest);
    let value = text.split_once('=').map(|(_, value)| value);
    let mut paths = Vec::new();
    for part in [Some(text), value, glued, absolute].into_iter().flatten() {
        paths.push(part.into());
        paths.extend(std::env::split_paths(part));
    }
    paths.retain(|path: &PathBuf| !path.as_os_str().is_empty());
    paths
}

/// Every place that a look at `path` comes through, with its links resolved
/// as far as they exist. The last one is where it leads.
fn places(path: &Path) -> Vec<PathBuf> {
    use std::path::Component;
    let mut places = Vec::new();
    let mut at = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => continue,
            Component::ParentDir => {
                at.pop();
            }
            Component::Prefix(_) | Component::RootDir | Component::Normal(_) => at.push(component),
        }
        places.push(at.clone());
        // A drive alone is the current folder of that drive.
        if !matches!(component, Component::Prefix(_))
            && let Ok(real) = at.canonicalize()
            && real != at
        {
            at = real;
            places.push(at.clone());
        }
    }
    places
}

/// `path` with its links resolved as far as it exists.
fn real_path(path: &Path) -> PathBuf {
    places(path).pop().unwrap_or_else(|| path.to_owned())
}

/// Whether `path` is the real folder `folder`, or goes through it.
fn leads_into(path: &Path, folder: &Path) -> bool {
    let same_name = |place: &Path| {
        if cfg!(any(windows, target_os = "macos")) {
            place.to_string_lossy().to_lowercase() == folder.to_string_lossy().to_lowercase()
        } else {
            place == folder
        }
    };
    // Two paths can be one folder also without a link, as below
    // `/System/Volumes/Data`.
    places(path).iter().any(|place| {
        same_name(place)
            || place.is_dir() && same_file::is_same_file(place, folder).unwrap_or(false)
    })
}

/// A folder to start in that holds nothing an archive wrote, since some
/// programs read settings from the folder they start in.
fn working_folder(program: &Path, written: Option<&Path>) -> PathBuf {
    let home = std::env::home_dir().filter(|home| home.is_dir());
    let own = program.parent().map(Path::to_owned);
    home.into_iter()
        .chain(own)
        .find(|folder| written.is_none_or(|written| !leads_into(folder, written)))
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
