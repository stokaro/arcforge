//! A program together with everything it starts, so that a cancel or a time
//! limit ends all of it.
//!
//! On macOS and Linux the program leads a process group of its own. Its end
//! is a request first (`SIGTERM`), then `SIGKILL` after a short grace. A
//! process that left the group is found through its parent. One that also
//! lost its parent, a daemon that detached itself on purpose, is not found.
//! On Windows the program runs in a job object from its first instruction,
//! which holds every process it starts; they end at once, since Windows has
//! no request that every program gets.

use std::io;
use std::process::{Child, Command, ExitStatus};

pub(in crate::archive) struct Running {
    pub child: Child,
    #[cfg(windows)]
    job: arcforge_platform_fs::ProcessJob,
}

#[cfg(windows)]
impl Running {
    pub fn start(command: &mut Command) -> io::Result<Self> {
        let (child, job) = arcforge_platform_fs::ProcessJob::start(command)?;
        Ok(Self { child, job })
    }

    pub fn ended(&mut self) -> io::Result<Option<ExitStatus>> {
        let status = self.child.try_wait()?;
        if status.is_some() {
            // What the program left running on purpose goes on.
            self.job.release()?;
        }
        Ok(status)
    }

    pub fn end_all(&mut self) {
        if self.job.end().is_err() {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }

    /// Whether the program ended. What it left running stays in the job
    /// until [`Self::finish`] or [`Self::end_left`].
    pub fn exited(&mut self) -> io::Result<bool> {
        Ok(self.child.try_wait()?.is_some())
    }

    /// End what the program left running after it ended.
    pub fn end_left(&mut self) {
        let _ = self.job.end();
    }

    /// The exit status of a program that ended, after ending what it left
    /// running.
    pub fn finish(&mut self) -> io::Result<ExitStatus> {
        self.end_left();
        self.child.wait()
    }
}

/// The leaders of the programs that run now. A leader is in here only until
/// it is reaped, so its ID is never the ID of another process.
#[cfg(unix)]
static LEADERS: std::sync::Mutex<Vec<rustix::process::Pid>> = std::sync::Mutex::new(Vec::new());

/// End every program of a post-action and what it started, without the
/// polite request first, and start no other. For a process that ends at
/// once itself, without waiting for its actions: on Unix a program would go
/// on without it. Windows ends the job with the process that holds it.
pub fn end_running_programs() {
    #[cfg(unix)]
    {
        use rustix::process::Signal;
        let leaders = LEADERS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut trees: Vec<_> = leaders.iter().map(|&leader| Tree::of(leader)).collect();
        // As in `end_all`: until no new process comes, but not for long.
        for _ in 0..10 {
            for tree in &mut trees {
                tree.signal(Signal::KILL);
                tree.look();
            }
            if !trees.iter().any(Tree::any_alive) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        // The process ends now. Until then nothing starts and nothing is
        // reaped.
        std::mem::forget(leaders);
    }
}

#[cfg(unix)]
impl Running {
    pub fn start(command: &mut Command) -> io::Result<Self> {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
        // Held over the start, so that no program starts unseen while
        // `end_running_programs` looks.
        let mut leaders = LEADERS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let running = Self {
            child: command.spawn()?,
        };
        leaders.extend(running.leader());
        Ok(running)
    }

    /// Reap the program, which must have ended or been killed.
    fn reap(&mut self) -> io::Result<ExitStatus> {
        if let Ok(own) = self.leader() {
            LEADERS
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .retain(|&leader| leader != own);
        }
        self.child.wait()
    }

    /// The program's exit status once it ended. Until then its process ID,
    /// which is also the ID of its group, stays taken, so a signal to the
    /// group never reaches another one.
    pub fn ended(&mut self) -> io::Result<Option<ExitStatus>> {
        if self.leader_ended()? {
            self.reap().map(Some)
        } else {
            Ok(None)
        }
    }

    fn leader(&self) -> io::Result<rustix::process::Pid> {
        i32::try_from(self.child.id())
            .ok()
            .and_then(rustix::process::Pid::from_raw)
            .ok_or_else(|| io::Error::other("the program has no process ID"))
    }

    /// Whether the program ended, without reaping it: its ID, which is also
    /// its group's, stays taken until [`Self::finish`] or [`Self::end_all`],
    /// so [`Self::end_left`] signals no other process. What it left running
    /// in its group goes on until then.
    pub fn exited(&mut self) -> io::Result<bool> {
        self.leader_ended()
    }

    /// The exit status of a program that ended, after ending what it left
    /// running in its group.
    pub fn finish(&mut self) -> io::Result<ExitStatus> {
        self.end_left();
        self.reap()
    }

    /// End what the program left running after it ended: the processes
    /// still in its group, and their children. The program must not have
    /// been reaped.
    pub fn end_left(&mut self) {
        use rustix::process::Signal;
        let Ok(leader) = self.leader() else {
            return;
        };
        let mut tree = Tree::of(leader);
        for _ in 0..10 {
            tree.signal(Signal::KILL);
            tree.look();
            if !tree.any_alive() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    /// Whether the program ended, without reaping it.
    fn leader_ended(&self) -> io::Result<bool> {
        use rustix::process::{WaitId, WaitIdOptions, waitid};
        let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
        loop {
            match waitid(WaitId::Pid(self.leader()?), options) {
                Ok(status) => return Ok(status.is_some()),
                Err(rustix::io::Errno::INTR) => {}
                Err(error) => return Err(error.into()),
            }
        }
    }

    pub fn end_all(&mut self) {
        use rustix::process::Signal;
        use std::time::{Duration, Instant};

        // Under the two seconds the command line gives a cancelled
        // operation before it ends the process.
        const GRACE: Duration = Duration::from_millis(1_000);
        const POLL: Duration = Duration::from_millis(20);

        let Ok(leader) = self.leader() else {
            let _ = self.child.kill();
            let _ = self.child.wait();
            return;
        };
        let mut tree = Tree::of(leader);
        tree.signal(Signal::TERM);
        let deadline = Instant::now() + GRACE;
        loop {
            std::thread::sleep(POLL);
            let before = tree.members.len();
            tree.look();
            if tree.members.len() > before {
                tree.signal(Signal::TERM);
            }
            let alive = !self.leader_ended().unwrap_or(false) || tree.any_alive();
            if !alive || Instant::now() >= deadline {
                break;
            }
        }
        // A process can start another between the look and the signal, so
        // this repeats until none is left. `SIGKILL` cannot be refused.
        for _ in 0..50 {
            tree.signal(Signal::KILL);
            tree.look();
            if self.leader_ended().unwrap_or(true) && !tree.any_alive() {
                break;
            }
            std::thread::sleep(POLL);
        }
        let _ = self.reap();
    }
}

/// The processes of one program, by ID and start time: an ID alone can
/// belong to another process later.
#[cfg(unix)]
struct Tree {
    leader: rustix::process::Pid,
    members: std::collections::BTreeMap<i32, Started>,
    alive: usize,
}

#[cfg(unix)]
type Started = (u64, u64);

#[cfg(unix)]
impl Tree {
    fn of(leader: rustix::process::Pid) -> Self {
        let mut tree = Self {
            leader,
            members: std::collections::BTreeMap::new(),
            alive: 0,
        };
        tree.look();
        tree
    }

    /// Find the processes of the group and the children of known ones.
    fn look(&mut self) {
        let leader = self.leader.as_raw_nonzero().get();
        let running = running_processes();
        self.members
            .retain(|id, started| running.iter().any(|p| p.id == *id && p.started == *started));
        loop {
            let before = self.members.len();
            for process in &running {
                if process.id == leader
                    || process.group == leader
                    || process.parent == leader
                    || self.members.contains_key(&process.parent)
                {
                    self.members.insert(process.id, process.started);
                }
            }
            if self.members.len() == before {
                break;
            }
        }
        self.alive = self.members.len();
    }

    fn any_alive(&self) -> bool {
        self.alive > 0
    }

    fn signal(&self, signal: rustix::process::Signal) {
        use rustix::process::{Pid, Signal, kill_process, kill_process_group};
        // The leader is not reaped yet, so this is its group.
        let _ = kill_process_group(self.leader, signal);
        let outside: Vec<Pid> = self
            .members
            .keys()
            .filter_map(|&id| Pid::from_raw(id))
            .collect();
        for &process in &outside {
            let _ = kill_process(process, signal);
        }
        if signal == Signal::TERM {
            // A stopped process sees the request only when it goes on.
            let _ = kill_process_group(self.leader, Signal::CONT);
            for process in outside {
                let _ = kill_process(process, Signal::CONT);
            }
        }
    }
}

#[cfg(unix)]
struct Process {
    id: i32,
    parent: i32,
    group: i32,
    started: Started,
}

/// Every process that still runs. One that ended and waits for its parent
/// is not listed.
#[cfg(target_os = "linux")]
fn running_processes() -> Vec<Process> {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse::<i32>().ok())
        .filter_map(|id| parse_stat(id, &std::fs::read(format!("/proc/{id}/stat")).ok()?))
        .collect()
}

/// Read `/proc/ID/stat`. The program's name is in parentheses and can hold
/// anything, so the fields after it count from the last one.
#[cfg(target_os = "linux")]
fn parse_stat(id: i32, stat: &[u8]) -> Option<Process> {
    let end = stat.iter().rposition(|&byte| byte == b')')?;
    let rest = std::str::from_utf8(&stat[end + 1..]).ok()?;
    let fields: Vec<&str> = rest.split_ascii_whitespace().collect();
    let state = *fields.first()?;
    if matches!(state, "Z" | "X" | "x") {
        return None;
    }
    Some(Process {
        id,
        parent: fields.get(1)?.parse().ok()?,
        group: fields.get(2)?.parse().ok()?,
        started: (fields.get(19)?.parse().ok()?, 0),
    })
}

#[cfg(target_os = "macos")]
fn running_processes() -> Vec<Process> {
    arcforge_platform_fs::running_processes()
        .into_iter()
        .map(|process| Process {
            id: process.id,
            parent: process.parent,
            group: process.group,
            started: process.started,
        })
        .collect()
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
fn running_processes() -> Vec<Process> {
    Vec::new()
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn a_process_name_cannot_fake_the_fields_after_it() {
        let stat = b"77 (a) S 1 1 (b)) S 12 34 34 0 -1 4194560 1 2 3 4 5 6 7 8 20 0 1 0 9876 1 2";
        let process = parse_stat(77, stat).unwrap();
        assert_eq!((process.parent, process.group), (12, 34));
        assert_eq!(process.started, (9876, 0));
        assert!(parse_stat(77, b"77 (a) Z 12 34 34 0").is_none());
        assert!(parse_stat(77, b"77 (a").is_none());
    }
}
