//! The physical memory a process can take on Linux, in its control group.

use std::fs;
use std::path::{Component, Path};

/// `MemAvailable` from `/proc/meminfo`: what the kernel estimates can be
/// used without swapping, page cache it can drop included. A control
/// group with a memory limit, as a container has, lowers it to what the
/// group, or a group above it, has left. `None` when `/proc` cannot be
/// read.
pub fn available_memory() -> Option<u64> {
    let meminfo = fs::read_to_string("/proc/meminfo").ok()?;
    let available = meminfo_available(&meminfo)?;
    let groups = fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
    Some(match group_room(Path::new("/sys/fs/cgroup"), &groups) {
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

/// What the process's control groups may still take, as `groups`
/// (`/proc/self/cgroup`) names them under `root`: the least room of the
/// cgroup v2 group and every group above it, and of the cgroup v1 memory
/// group, whose hierarchical limit covers the groups above it. `None`
/// where no group sets a limit. Systems that mount the controllers
/// elsewhere are not measured here; `MemAvailable` then stands alone.
fn group_room(root: &Path, groups: &str) -> Option<u64> {
    let mut least = None;
    for line in groups.lines() {
        let mut fields = line.splitn(3, ':');
        let (Some(_), Some(controllers), Some(path)) =
            (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        // A group path is absolute; one that leaves the mount, as from
        // another namespace, is not followed.
        let relative = Path::new(path.trim_end().trim_start_matches('/'));
        if relative
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
        {
            continue;
        }
        let room = if controllers.is_empty() {
            let mut folder = root.join(relative);
            let mut least = None;
            loop {
                least = smaller(least, v2_room(&folder));
                if folder == root || !folder.pop() {
                    break least;
                }
            }
        } else if controllers.split(',').any(|name| name == "memory") {
            v1_room(&root.join("memory").join(relative))
        } else {
            continue;
        };
        least = smaller(least, room);
    }
    least
}

fn smaller(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// What a cgroup v2 group may still take: `memory.max` less
/// `memory.current`. The group's inactive file pages, which the kernel
/// drops before it reclaims anything else, are counted as room.
fn v2_room(folder: &Path) -> Option<u64> {
    let read = |name: &str| fs::read_to_string(folder.join(name)).ok();
    let max = read("memory.max")?.trim().parse::<u64>().ok()?;
    let current = read("memory.current")?.trim().parse::<u64>().ok()?;
    let inactive = read("memory.stat")
        .and_then(|stat| stat_value(&stat, "inactive_file"))
        .unwrap_or(0);
    Some(room(max, current, inactive))
}

/// What a cgroup v1 memory group may still take: its limit, or the
/// hierarchical one where that is lower, less its usage, its inactive
/// file pages counted as room. A limit of 2^62 or more is the kernel's
/// way of saying none.
fn v1_room(folder: &Path) -> Option<u64> {
    let read = |name: &str| fs::read_to_string(folder.join(name)).ok();
    let stat = read("memory.stat").unwrap_or_default();
    let limit = read("memory.limit_in_bytes")
        .and_then(|limit| limit.trim().parse::<u64>().ok())
        .into_iter()
        .chain(stat_value(&stat, "hierarchical_memory_limit"))
        .min()
        .filter(|&limit| limit < 1 << 62)?;
    let usage = read("memory.usage_in_bytes")?.trim().parse::<u64>().ok()?;
    let inactive = stat_value(&stat, "total_inactive_file").unwrap_or(0);
    Some(room(limit, usage, inactive))
}

fn room(limit: u64, used: u64, inactive: u64) -> u64 {
    limit.saturating_sub(used.saturating_sub(inactive))
}

/// The value of `key` in a `memory.stat` file.
fn stat_value(stat: &str, key: &str) -> Option<u64> {
    stat.lines()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix(' '))
        .and_then(|value| value.trim().parse().ok())
}

#[cfg(test)]
mod tests {
    use super::{group_room, meminfo_available};
    use std::fs;
    use std::path::{Path, PathBuf};

    #[test]
    fn available_memory_is_read_from_meminfo() {
        let meminfo = "MemTotal:       16314336 kB\nMemFree:         1032200 kB\nMemAvailable:    9876544 kB\n";
        assert_eq!(meminfo_available(meminfo), Some(9_876_544 * 1024));
        assert_eq!(meminfo_available("MemFree: 1 kB\n"), None);
    }

    /// A folder of cgroup files that is removed when the test ends.
    struct Groups(PathBuf);

    impl Groups {
        fn new(name: &str) -> Self {
            let root =
                std::env::temp_dir().join(format!("arcforge-cgroup-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).unwrap();
            Self(root)
        }

        fn write(&self, folder: &str, files: &[(&str, &str)]) {
            let folder = self.0.join(folder);
            fs::create_dir_all(&folder).unwrap();
            for (name, text) in files {
                fs::write(folder.join(name), text).unwrap();
            }
        }

        fn root(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Groups {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_least_room_of_the_group_and_the_groups_above_it_counts() {
        let groups = Groups::new("v2");
        // The leaf sets no limit; its parent has 1,000 bytes left, 200 of
        // them inactive file pages; the slice above has 5,000 left.
        groups.write(
            "user.slice",
            &[("memory.max", "10000\n"), ("memory.current", "5000\n")],
        );
        groups.write(
            "user.slice/app",
            &[
                ("memory.max", "4000\n"),
                ("memory.current", "3200\n"),
                (
                    "memory.stat",
                    "anon 3000\ninactive_file 200\nactive_file 0\n",
                ),
            ],
        );
        groups.write(
            "user.slice/app/leaf",
            &[("memory.max", "max\n"), ("memory.current", "10\n")],
        );
        assert_eq!(
            group_room(groups.root(), "0::/user.slice/app/leaf\n"),
            Some(1000)
        );
        // In a container the namespace's root is the group.
        groups.write(
            "",
            &[("memory.max", "2048\n"), ("memory.current", "1024\n")],
        );
        assert_eq!(group_room(groups.root(), "0::/\n"), Some(1024));
        // No limit anywhere, and a path that leaves the mount.
        assert_eq!(group_room(groups.root(), "0::/absent\n"), Some(1024));
        assert_eq!(group_room(groups.root(), "0::/../other\n"), None);
    }

    #[test]
    fn a_cgroup_v1_memory_group_counts_its_hierarchical_limit() {
        let groups = Groups::new("v1");
        groups.write(
            "memory/docker/abc",
            &[
                ("memory.limit_in_bytes", "9223372036854771712\n"),
                ("memory.usage_in_bytes", "6000\n"),
                (
                    "memory.stat",
                    "cache 100\nhierarchical_memory_limit 8000\ntotal_inactive_file 500\n",
                ),
            ],
        );
        assert_eq!(
            group_room(
                groups.root(),
                "12:cpu,cpuacct:/docker/abc\n4:memory:/docker/abc\n0::/\n"
            ),
            Some(2500)
        );
        groups.write(
            "memory/unlimited",
            &[
                ("memory.limit_in_bytes", "9223372036854771712\n"),
                ("memory.usage_in_bytes", "6000\n"),
                (
                    "memory.stat",
                    "hierarchical_memory_limit 9223372036854771712\n",
                ),
            ],
        );
        assert_eq!(group_room(groups.root(), "4:memory:/unlimited\n"), None);
    }
}
