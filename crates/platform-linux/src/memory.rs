//! The physical memory a process can take on Linux, in its control group.

use std::fs;

/// `MemAvailable` from `/proc/meminfo`: what the kernel estimates can be
/// used without swapping, page cache it can drop included. A control
/// group with a memory limit, as a container has, lowers it to what the
/// group has left. `None` when `/proc` cannot be read.
pub fn available_memory() -> Option<u64> {
    let meminfo = fs::read_to_string("/proc/meminfo").ok()?;
    let available = meminfo_available(&meminfo)?;
    Some(match group_room() {
        Some(room) => available.min(room),
        None => available,
    })
}

fn meminfo_available(meminfo: &str) -> Option<u64> {
    let line = meminfo
        .lines()
        .find_map(|line| line.strip_prefix("MemAvailable:"))?;
    let kib = line.trim().strip_suffix("kB")?.trim().parse::<u64>().ok()?;
    kib.checked_mul(1024)
}

/// What the process's cgroup v2 group may still take: `memory.max` less
/// `memory.current`. `None` without a limit or a unified hierarchy.
fn group_room() -> Option<u64> {
    let groups = fs::read_to_string("/proc/self/cgroup").ok()?;
    let path = groups.lines().find_map(|line| line.strip_prefix("0::"))?;
    let folder = format!("/sys/fs/cgroup{}", path.trim_end());
    let read = |name: &str| fs::read_to_string(format!("{folder}/{name}")).ok();
    room(&read("memory.max")?, &read("memory.current")?)
}

fn room(max: &str, current: &str) -> Option<u64> {
    let max = max.trim().parse::<u64>().ok()?;
    let current = current.trim().parse::<u64>().ok()?;
    Some(max.saturating_sub(current))
}

#[cfg(test)]
mod tests {
    use super::{meminfo_available, room};

    #[test]
    fn available_memory_is_read_from_meminfo_and_the_group_limit() {
        let meminfo = "MemTotal:       16314336 kB\nMemFree:         1032200 kB\nMemAvailable:    9876544 kB\n";
        assert_eq!(meminfo_available(meminfo), Some(9_876_544 * 1024));
        assert_eq!(meminfo_available("MemFree: 1 kB\n"), None);
        assert_eq!(room("max\n", "1000\n"), None);
        assert_eq!(room("4096\n", "1000\n"), Some(3096));
        assert_eq!(room("1000\n", "4096\n"), Some(0));
    }
}
