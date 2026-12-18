//! A worker process behind a [`Link`]: it waits in short steps that look at
//! the cancellation, the time limit, what the process wrote and whether it
//! still runs. Any of them ends the process and everything it started.

use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::frame;
use crate::host::{Fault, Link};

const CHUNK: usize = 64 * 1024;
const DEPTH: usize = 8;
const STEP: Duration = Duration::from_millis(20);
/// How long the output may stay open once the process ended, and how long
/// the process may take to end once its output did.
const END_GRACE: Duration = Duration::from_millis(500);
/// The end of the worker's standard error that is kept.
pub const DIAGNOSTICS: usize = 16 * 1024;

pub trait Process: Send {
    /// The exit code once the process ended.
    fn exited(&mut self) -> io::Result<Option<u32>>;
    /// End the process and everything it started, and wait for it.
    fn end_all(&mut self);
    /// Bytes the process and its children wrote, where the system counts.
    fn written(&mut self) -> Option<u64> {
        None
    }
}

pub struct Pipes {
    pub input: Box<dyn Write + Send>,
    pub output: Box<dyn Read + Send>,
    pub errors: Box<dyn Read + Send>,
}

#[derive(Clone)]
pub struct Rules {
    pub cancel: Arc<AtomicBool>,
    /// For work the user does not wait for. `None` for work they can stop.
    pub time: Option<Duration>,
    /// How long a worker may take to answer a cancel before it is ended.
    pub grace: Duration,
    /// Bytes the worker may write, its answers included.
    pub written: Option<u64>,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            cancel: Arc::default(),
            time: None,
            grace: Duration::from_secs(1),
            written: None,
        }
    }
}

pub struct ProcessLink {
    process: Box<dyn Process>,
    input: Option<SyncSender<Vec<u8>>>,
    output: Receiver<io::Result<Vec<u8>>>,
    errors: Arc<Mutex<Vec<u8>>>,
    errors_done: Receiver<()>,
    rules: Rules,
    started: Instant,
    looked: Instant,
    told: Option<Instant>,
    quiet: Option<Instant>,
}

impl ProcessLink {
    pub fn new(process: Box<dyn Process>, pipes: Pipes, rules: Rules) -> Self {
        let (input, chunks) = mpsc::sync_channel::<Vec<u8>>(DEPTH);
        let mut to_worker = pipes.input;
        thread::spawn(move || {
            for chunk in chunks {
                if to_worker.write_all(&chunk).is_err() {
                    return;
                }
            }
        });
        let (sender, output) = mpsc::sync_channel(DEPTH);
        let mut from_worker = pipes.output;
        thread::spawn(move || {
            let mut chunk = vec![0; CHUNK];
            loop {
                let read = match from_worker.read(&mut chunk) {
                    Ok(0) => return,
                    Ok(count) => Ok(chunk[..count].to_vec()),
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) => Err(error),
                };
                let failed = read.is_err();
                if sender.send(read).is_err() || failed {
                    return;
                }
            }
        });
        let errors = Arc::new(Mutex::new(Vec::new()));
        let (done, errors_done) = mpsc::sync_channel(1);
        let (kept, mut stderr) = (Arc::clone(&errors), pipes.errors);
        thread::spawn(move || {
            let mut chunk = [0; 4096];
            while let Ok(count @ 1..) = stderr.read(&mut chunk) {
                let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
                kept.extend_from_slice(&chunk[..count]);
                let extra = kept.len().saturating_sub(DIAGNOSTICS);
                kept.drain(..extra);
            }
            let _ = done.send(());
        });
        let now = Instant::now();
        Self {
            process,
            input: Some(input),
            output,
            errors,
            errors_done,
            rules,
            started: now,
            looked: now,
            told: None,
            quiet: None,
        }
    }

    /// The end of the worker's standard error so far.
    pub fn diagnostics(&self) -> String {
        let kept = self.errors.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&kept).trim().to_owned()
    }

    pub fn written(&mut self) -> Option<u64> {
        self.process.written()
    }

    /// Let a worker that was told to close end by itself.
    pub fn finish(mut self) -> Option<u32> {
        self.input = None;
        self.wait_for_end()
    }

    fn wait_for_end(&mut self) -> Option<u32> {
        let since = Instant::now();
        let mut status = None;
        while status.is_none() && since.elapsed() < END_GRACE {
            status = self.process.exited().ok().flatten();
            if status.is_none() {
                thread::sleep(STEP);
            }
        }
        self.process.end_all();
        let _ = self.errors_done.recv_timeout(END_GRACE);
        status
    }

    fn watch(&mut self) -> Result<(), Fault> {
        if self
            .rules
            .time
            .is_some_and(|time| self.started.elapsed() > time)
        {
            self.process.end_all();
            return Err(Fault::LimitExceeded("time".into()));
        }
        match self.told {
            None if self.rules.cancel.load(Ordering::Relaxed) => {
                self.told = Some(Instant::now());
                // A worker that reads nothing does not get it, and is ended.
                if let Some(input) = &self.input {
                    let _ = input.try_send(frame::control(br#"{"type":"cancel"}"#));
                }
            }
            Some(told) if told.elapsed() > self.rules.grace => {
                self.process.end_all();
                return Err(Fault::Cancelled { forced: true });
            }
            _ => {}
        }
        if let Some(limit) = self.rules.written
            && self.looked.elapsed() >= STEP
        {
            self.looked = Instant::now();
            if self
                .process
                .written()
                .is_some_and(|written| written > limit)
            {
                self.process.end_all();
                return Err(Fault::LimitExceeded("bytes written by the worker".into()));
            }
        }
        Ok(())
    }
}

impl Link for ProcessLink {
    fn receive(&mut self, bytes: &mut Vec<u8>) -> Result<bool, Fault> {
        loop {
            self.watch()?;
            match self.output.recv_timeout(STEP) {
                Ok(Ok(chunk)) => {
                    bytes.extend(chunk);
                    return Ok(true);
                }
                Ok(Err(error)) => return Err(Fault::Io(error.to_string())),
                Err(RecvTimeoutError::Disconnected) => return Ok(false),
                Err(RecvTimeoutError::Timeout) => {}
            }
            // A process it left behind can hold the output open for ever.
            if self.quiet.is_none() && self.process.exited().ok().flatten().is_some() {
                self.quiet = Some(Instant::now());
            }
            if self.quiet.is_some_and(|since| since.elapsed() > END_GRACE) {
                return Ok(false);
            }
        }
    }

    fn send(&mut self, mut bytes: Vec<u8>) -> Result<(), Fault> {
        loop {
            self.watch()?;
            let Some(input) = &self.input else {
                return Ok(());
            };
            match input.try_send(bytes) {
                Ok(()) => return Ok(()),
                // Its end, with the reason, comes with the next receive.
                Err(TrySendError::Disconnected(_)) => return Ok(()),
                Err(TrySendError::Full(back)) => bytes = back,
            }
            thread::sleep(STEP);
        }
    }

    fn cancelled(&self) -> bool {
        self.told.is_some()
    }

    fn ended(&mut self) -> Fault {
        let status = self.wait_for_end();
        Fault::Ended {
            status,
            diagnostics: self.diagnostics(),
        }
    }
}

impl Drop for ProcessLink {
    fn drop(&mut self) {
        self.process.end_all();
    }
}

#[cfg(unix)]
pub use unix::start;

/// A process group of its own, as the helper of #76 has. It is not a
/// sandbox: the worker can do what the user can.
#[cfg(unix)]
mod unix {
    use std::ffi::OsStr;
    use std::io;
    use std::os::unix::process::CommandExt;
    use std::path::Path;
    use std::process::{Child, Command, Stdio};

    use rustix::process::{Pid, Signal, WaitId, WaitIdOptions, kill_process_group, waitid};

    use super::{Pipes, Process, ProcessLink, Rules};
    use crate::host::Fault;

    struct Group {
        child: Child,
        status: Option<u32>,
    }

    pub fn start(program: &Path, arguments: &[&OsStr], rules: Rules) -> Result<ProcessLink, Fault> {
        let mut child = Command::new(program)
            .args(arguments)
            .env_clear()
            .env("LC_ALL", "C")
            .current_dir("/")
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| Fault::NotStarted(error.to_string()))?;
        let pipes = Pipes {
            input: Box::new(child.stdin.take().expect("piped")),
            output: Box::new(child.stdout.take().expect("piped")),
            errors: Box::new(child.stderr.take().expect("piped")),
        };
        let group = Group {
            child,
            status: None,
        };
        Ok(ProcessLink::new(Box::new(group), pipes, rules))
    }

    impl Group {
        fn leader(&self) -> io::Result<Pid> {
            i32::try_from(self.child.id())
                .ok()
                .and_then(Pid::from_raw)
                .ok_or_else(|| io::Error::other("no process ID"))
        }
    }

    impl Process for Group {
        /// Looks without reaping, so that the group's number stays taken
        /// until the group was ended.
        fn exited(&mut self) -> io::Result<Option<u32>> {
            if self.status.is_some() {
                return Ok(self.status);
            }
            let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
            let status = waitid(WaitId::Pid(self.leader()?), options)?;
            Ok(status.map(|status| {
                let code = status.exit_status();
                let signal = status.terminating_signal().map(|signal| 128 + signal);
                code.or(signal).unwrap_or(0) as u32
            }))
        }

        fn end_all(&mut self) {
            if self.status.is_some() {
                return;
            }
            if let Ok(leader) = self.leader() {
                let _ = kill_process_group(leader, Signal::KILL);
            }
            let ended = self.child.wait().ok();
            self.status = Some(ended.and_then(|status| status.code()).unwrap_or(137) as u32);
        }
    }
}
