//! The processes of this Mac, to end a program together with everything it
//! started, and what this process ignores. This module has no AppKit
//! dependencies.

use std::ffi::{c_int, c_void};

/// `PROC_PIDTBSDINFO` of `<sys/proc_info.h>`.
const PROC_PIDTBSDINFO: c_int = 3;

/// `struct proc_bsdinfo` of `<sys/proc_info.h>`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct BsdInfo {
    flags: u32,
    status: u32,
    exit_status: u32,
    id: u32,
    parent: u32,
    users_and_groups: [u32; 6],
    reserved: u32,
    command: [u8; 16],
    name: [[u8; 16]; 2],
    files: u32,
    group: u32,
    job_control: u32,
    terminal: u32,
    terminal_group: u32,
    nice: i32,
    started_seconds: u64,
    started_microseconds: u64,
}

const _: () = assert!(size_of::<BsdInfo>() == 136);

/// `SIG_IGN` of `<sys/signal.h>`.
const SIG_IGN: usize = 1;

/// `struct sigaction` of `<sys/signal.h>`.
#[repr(C)]
#[derive(Default)]
struct SignalAction {
    /// A function pointer, or one of the small numbers such as `SIG_IGN`.
    handler: usize,
    mask: u32,
    flags: c_int,
}

const _: () = assert!(size_of::<SignalAction>() == 16);

unsafe extern "C" {
    fn sigaction(signal: c_int, new: *const SignalAction, old: *mut SignalAction) -> c_int;
    fn proc_listallpids(buffer: *mut c_void, size: c_int) -> c_int;
    fn proc_pidinfo(
        id: c_int,
        flavor: c_int,
        argument: u64,
        buffer: *mut c_void,
        size: c_int,
    ) -> c_int;
}

/// A process that runs. An ID can belong to another process later; the ID
/// with the start time cannot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RunningProcess {
    pub id: i32,
    pub parent: i32,
    pub group: i32,
    /// Seconds and microseconds since the Unix epoch.
    pub started: (u64, u64),
}

/// Every process the system shows to this one. A process that ended and
/// waits for its parent is left out.
pub fn running_processes() -> Vec<RunningProcess> {
    ids().into_iter().filter_map(process).collect()
}

/// Whether this process ignores `signal`, as after `nohup` for `SIGHUP`.
pub fn signal_is_ignored(signal: i32) -> bool {
    let mut action = SignalAction::default();
    // SAFETY: Without a new action the call only reads the current one into
    // `action`, which is writable and has the layout it fills.
    let read = unsafe { sigaction(signal, std::ptr::null(), &raw mut action) };
    read == 0 && action.handler == SIG_IGN
}

fn ids() -> Vec<c_int> {
    // SAFETY: Without a buffer the call only returns how many there are.
    let count = unsafe { proc_listallpids(std::ptr::null_mut(), 0) };
    let Ok(count) = usize::try_from(count) else {
        return Vec::new();
    };
    // Room for the processes that start before the second call.
    let mut ids = vec![0 as c_int; count + 64];
    let size = c_int::try_from(size_of_val(ids.as_slice())).unwrap_or(0);
    // SAFETY: `ids` is writable for `size` bytes, and the call writes whole
    // process IDs into it, never past `size`.
    let count = unsafe { proc_listallpids(ids.as_mut_ptr().cast(), size) };
    ids.truncate(usize::try_from(count).unwrap_or(0));
    ids
}

fn process(id: c_int) -> Option<RunningProcess> {
    let mut info = BsdInfo::default();
    let size = size_of::<BsdInfo>() as c_int;
    // SAFETY: `info` is a writable structure of the size and layout this
    // flavor fills, live for the call. Every bit pattern is a valid value.
    let written = unsafe { proc_pidinfo(id, PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size) };
    if written != size {
        return None;
    }
    Some(RunningProcess {
        id,
        parent: i32::try_from(info.parent).ok()?,
        group: i32::try_from(info.group).ok()?,
        started: (info.started_seconds, info.started_microseconds),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Rust runtime ignores `SIGPIPE` and leaves `SIGUSR1` alone.
    #[test]
    fn an_ignored_signal_is_told_from_one_with_its_default() {
        const SIGPIPE: i32 = 13;
        const SIGUSR1: i32 = 30;
        assert!(signal_is_ignored(SIGPIPE));
        assert!(!signal_is_ignored(SIGUSR1));
        assert!(!signal_is_ignored(-1));
    }

    #[test]
    fn this_process_is_listed_with_its_parent_and_a_start_time() {
        let own = i32::try_from(std::process::id()).unwrap();
        let listed = running_processes()
            .into_iter()
            .find(|process| process.id == own)
            .unwrap();
        assert_eq!(
            listed.parent,
            i32::try_from(std::os::unix::process::parent_id()).unwrap()
        );
        assert!(listed.group > 0);
        // After 2020, so the fields are where they are read.
        assert!(listed.started.0 > 1_577_836_800);
        assert!(listed.started.1 < 1_000_000);
    }
}
