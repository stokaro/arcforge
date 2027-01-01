//! Free space on the volume that extraction or an archive write goes to.
//!
//! Work the user starts and can cancel, such as Extract, a RAR write, a
//! split or a ZIP save with No Limits, has no size limit. What keeps a decompression bomb or a very
//! large write from filling the disk is this check: a write stops while the
//! volume's reserve is still free.

use std::io::{self, Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::ArchiveError;

/// Free space that extraction leaves on the destination volume, so the system
/// and other programs can still write. A volume smaller than 5 GiB keeps a
/// twentieth of its size instead, so a small USB stick can still be filled
/// almost to the end.
pub const FREE_SPACE_RESERVE: u64 = 256 * 1024 * 1024;

/// Bytes written between two free-space queries. A write can go this far
/// below the reserve before the next query stops it.
pub(crate) const CHECK_INTERVAL: u64 = 32 * 1024 * 1024;

/// Free space on one volume, and what extraction leaves free there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Space {
    /// The bytes this user can still write.
    pub(crate) available: u64,
    /// The bytes extraction leaves free.
    pub(crate) reserve: u64,
}

impl Space {
    fn new(available: u64, total: u64) -> Self {
        Self {
            available,
            reserve: FREE_SPACE_RESERVE.min(total / 20),
        }
    }

    fn shortage(self, needed: Option<u64>) -> ArchiveError {
        ArchiveError::InsufficientSpace {
            available: self.available,
            needed,
            reserve: self.reserve,
        }
    }
}

/// Space on the volume that holds `handle`, or `None` where the system does
/// not say. A volume that reports no size, as ramfs and many FUSE file
/// systems do, says nothing about its free space. The query never blocks a
/// write.
#[cfg(unix)]
pub(crate) fn volume_space(handle: impl std::os::fd::AsFd) -> Option<Space> {
    #[cfg(test)]
    if let Some(space) = test_space::get() {
        return Some(space);
    }
    let stat = rustix::fs::fstatvfs(handle).ok()?;
    (stat.f_blocks > 0).then(|| {
        Space::new(
            stat.f_bavail.saturating_mul(stat.f_frsize),
            stat.f_blocks.saturating_mul(stat.f_frsize),
        )
    })
}

#[cfg(windows)]
pub(crate) fn volume_space(handle: impl std::os::windows::io::AsHandle) -> Option<Space> {
    #[cfg(test)]
    if let Some(space) = test_space::get() {
        return Some(space);
    }
    let space = arcforge_platform_fs::volume_space(&handle).ok()??;
    Some(Space::new(space.available, space.total))
}

/// The most bytes a file has on FAT, whose volumes are never larger.
const LARGEST_FAT_FILE: u64 = u32::MAX as u64;

/// The most bytes one file can have on the volume that holds `handle`, where
/// that is a limit people meet: 4 GiB less one byte on FAT.
#[cfg(unix)]
pub(crate) fn largest_file(handle: impl std::os::fd::AsFd) -> Option<u64> {
    #[cfg(test)]
    if let Some(limit) = test_space::LARGEST_FILE.get() {
        return Some(limit);
    }
    let volume = rustix::fs::fstatfs(handle).ok()?;
    #[cfg(target_os = "linux")]
    let fat = volume.f_type as u32 == 0x4d44;
    // macOS says "msdos" and FreeBSD "msdosfs".
    #[cfg(any(target_os = "macos", target_os = "freebsd"))]
    let fat = volume.f_fstypename[..5]
        .iter()
        .map(|&byte| byte as u8)
        .eq(b"msdos".iter().copied());
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "freebsd")))]
    let fat = {
        let _ = volume;
        false
    };
    fat.then_some(LARGEST_FAT_FILE)
}

#[cfg(windows)]
pub(crate) fn largest_file(handle: impl std::os::windows::io::AsHandle) -> Option<u64> {
    #[cfg(test)]
    if let Some(limit) = test_space::LARGEST_FILE.get() {
        return Some(limit);
    }
    let name = arcforge_platform_fs::file_system_name(&handle).ok()?;
    matches!(name.as_str(), "FAT" | "FAT32").then_some(LARGEST_FAT_FILE)
}

/// A point-in-time measurement for the Mac extraction sheet. The write
/// path still checks the open destination independently.
#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExtractionSpace {
    pub available: u64,
    pub reserve: u64,
}

/// Read only the chosen parent, even for an extraction into a new folder.
/// A missing folder or a volume that reports no size has no estimate.
#[cfg(target_os = "macos")]
pub fn extraction_space(folder: &std::path::Path) -> Option<ExtractionSpace> {
    let handle = cap_std::fs::Dir::open_ambient_dir(folder, cap_std::ambient_authority()).ok()?;
    let Space { available, reserve } = volume_space(handle)?;
    Some(ExtractionSpace { available, reserve })
}

/// Refuse up front when the recorded sizes already show that the output would
/// leave less than the reserve.
pub(crate) fn check_needed(space: Option<Space>, needed: u64) -> Result<(), ArchiveError> {
    match space {
        Some(space) if needed > 0 && needed.saturating_add(space.reserve) > space.available => {
            Err(space.shortage(Some(needed)))
        }
        _ => Ok(()),
    }
}

/// Refuse to put `needed` bytes on the volume of `folder` if less than the
/// reserve would stay free. This is for data that the system writes itself.
pub fn check_room_in(folder: &std::path::Path, needed: u64) -> Result<(), ArchiveError> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        const FILE_READ_ATTRIBUTES: u32 = 0x80;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        options
            .access_mode(FILE_READ_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
    }
    check_needed(volume_space(options.open(folder)?), needed)
}

/// A file sink that stops once the destination volume has less than the
/// reserve free. `volume` is a second handle to the file being written, or
/// to the folder it is in, so the query asks the volume the bytes actually
/// go to.
pub(crate) struct SpaceGuard<'a, V = cap_std::fs::File> {
    inner: &'a mut dyn io::Write,
    volume: V,
    unchecked: u64,
}

impl<'a, V: OnVolume> SpaceGuard<'a, V> {
    pub(crate) fn new(inner: &'a mut dyn io::Write, volume: V) -> Self {
        Self {
            inner,
            volume,
            // The first write queries.
            unchecked: CHECK_INTERVAL,
        }
    }
}

impl<V: OnVolume> io::Write for SpaceGuard<'_, V> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.unchecked >= CHECK_INTERVAL {
            self.unchecked = 0;
            if let Some(space) = volume_space(&self.volume)
                && space.available < space.reserve
            {
                return Err(io::Error::other(space.shortage(None)));
            }
        }
        let written = self.inner.write(bytes)?;
        self.unchecked = self.unchecked.saturating_add(written as u64);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// A handle whose volume [`volume_space`] can ask about.
#[cfg(unix)]
pub(crate) trait OnVolume: std::os::fd::AsFd {}
#[cfg(unix)]
impl<T: std::os::fd::AsFd> OnVolume for T {}
#[cfg(windows)]
pub(crate) trait OnVolume: std::os::windows::io::AsHandle {}
#[cfg(windows)]
impl<T: std::os::windows::io::AsHandle> OnVolume for T {}

/// A stage file that keeps the free-space reserve of its volume: every
/// [`CHECK_INTERVAL`] bytes it checks the space left before writing more.
/// A TAR or ZIP write, a RAR volume, a split's part or a joined file, none
/// of which has a size limit, stops there instead of filling the disk.
pub(crate) struct SpaceChecked<F = std::fs::File> {
    file: F,
    unchecked: u64,
}

impl<F> SpaceChecked<F> {
    pub(crate) fn new(file: F) -> Self {
        Self {
            file,
            // The first write queries.
            unchecked: CHECK_INTERVAL,
        }
    }

    pub(crate) fn get_mut(&mut self) -> &mut F {
        &mut self.file
    }

    pub(crate) fn finish(self) -> Result<F, ArchiveError> {
        Ok(self.file)
    }
}

impl<F: OnVolume> SpaceChecked<F> {
    /// Write `length` bytes with `write` when they leave the reserve free.
    pub(crate) fn write_with(
        &mut self,
        length: usize,
        write: impl FnOnce(&mut F) -> io::Result<usize>,
    ) -> io::Result<usize> {
        self.check(length)?;
        let written = write(&mut self.file)?;
        self.unchecked = self.unchecked.saturating_add(written as u64);
        Ok(written)
    }

    fn check(&mut self, length: usize) -> io::Result<()> {
        if self.unchecked >= CHECK_INTERVAL {
            self.unchecked = 0;
            if let Some(space) = volume_space(&self.file)
                && space.available < space.reserve.saturating_add(length as u64)
            {
                return Err(io::Error::other(space.shortage(None)));
            }
        }
        Ok(())
    }
}

impl<F: Write + OnVolume> Write for SpaceChecked<F> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.check(bytes.len())?;
        #[cfg(test)]
        let bytes = match test_space::WRITE_LEFT.get() {
            Some(0) if !bytes.is_empty() => {
                test_space::WRITE_LEFT.set(None);
                return Err(io::Error::other("test failure after a partial write"));
            }
            Some(left) => &bytes[..bytes.len().min(left)],
            None => bytes,
        };
        let written = self.file.write(bytes)?;
        #[cfg(test)]
        if let Some(left) = test_space::WRITE_LEFT.get() {
            test_space::WRITE_LEFT.set(Some(left - written));
        }
        self.unchecked = self.unchecked.saturating_add(written as u64);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

impl<F: Seek> Seek for SpaceChecked<F> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.file.seek(position)
    }
}

/// Most time between two free-space queries of a [`SpaceWatch`]. A writer
/// that keeps the disk busy writes about [`CHECK_INTERVAL`] in it.
const WATCH_INTERVAL: Duration = Duration::from_millis(10);

/// Keeps the free-space reserve for a writer that writes a plain file
/// itself and polls for cancellation as it works, as rars does: it takes
/// only a `std::fs::File` for an archive it seeks back in, so a
/// [`SpaceChecked`] cannot sit between them. The writer's poll asks
/// [`exhausted`](Self::exhausted) instead, from any of its threads, and
/// stops once the volume has no more than its reserve free. The query asks
/// the volume itself, so what the writer spools or stages beside the
/// output counts too.
///
/// The watch holds the folder the output goes in, never the output itself.
/// A duplicate of the handle the output is written through would keep the
/// file open for writing as long as the watch lives, and while it does
/// Windows refuses any open that denies others writing, such as the one
/// that seals a stage for review.
pub(crate) struct SpaceWatch {
    /// A second handle to the destination folder.
    volume: VolumeHandle,
    started: Instant,
    /// When the next query is due, in nanoseconds after `started`.
    due: AtomicU64,
    stopped: AtomicBool,
    failure: Mutex<Option<ArchiveError>>,
    /// The space a test set on the thread that made the watch, since the
    /// writer polls from threads of its own.
    #[cfg(test)]
    space: Option<Space>,
}

#[cfg(unix)]
type VolumeHandle = std::os::fd::OwnedFd;
#[cfg(windows)]
type VolumeHandle = std::os::windows::io::OwnedHandle;

impl SpaceWatch {
    /// Watch the volume of `folder`, the folder the output goes in.
    pub(crate) fn new(folder: &cap_std::fs::Dir) -> io::Result<Self> {
        Ok(Self {
            volume: folder.try_clone()?.into(),
            started: Instant::now(),
            // The first poll queries.
            due: AtomicU64::new(0),
            stopped: AtomicBool::new(false),
            failure: Mutex::new(None),
            #[cfg(test)]
            space: test_space::get(),
        })
    }

    /// Whether the writer must stop. Queries the volume at most every
    /// [`WATCH_INTERVAL`]; between two queries it answers at once.
    pub(crate) fn exhausted(&self) -> bool {
        if self.stopped.load(Ordering::Relaxed) {
            return true;
        }
        let now = u64::try_from(self.started.elapsed().as_nanos()).unwrap_or(u64::MAX);
        let due = self.due.load(Ordering::Relaxed);
        let next = now.saturating_add(WATCH_INTERVAL.as_nanos() as u64);
        // One poll queries; the others carry on meanwhile.
        if now < due
            || self
                .due
                .compare_exchange(due, next, Ordering::Relaxed, Ordering::Relaxed)
                .is_err()
        {
            return false;
        }
        #[cfg(test)]
        let space = self.space.or_else(|| volume_space(&self.volume));
        #[cfg(not(test))]
        let space = volume_space(&self.volume);
        match space {
            Some(space) if space.available <= space.reserve => {
                self.failure
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .get_or_insert(space.shortage(None));
                self.stopped.store(true, Ordering::Relaxed);
                true
            }
            _ => false,
        }
    }

    /// The shortage that stopped the writer, once it has stopped.
    pub(crate) fn take_failure(&self) -> Option<ArchiveError> {
        self.failure
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }
}

/// A byte count in binary units for messages, such as `256 MiB`.
pub(crate) fn size_label(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["KiB", "MiB", "GiB", "TiB", "PiB"];
    if bytes < 1024 {
        return format!("{bytes} bytes");
    }
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if value.fract() < 0.05 || value >= 100.0 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// A byte count for Info: `10.9 KiB (11,150 bytes)`, or `910 bytes` below
/// one KiB.
pub(crate) fn size_with_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} bytes");
    }
    format!(
        "{} ({} bytes)",
        size_label(bytes),
        super::source::group_digits(bytes)
    )
}

/// Tests set the free space that queries report on this thread, on a volume
/// large enough to keep the full reserve.
#[cfg(test)]
pub(crate) mod test_space {
    use std::cell::Cell;

    use super::{FREE_SPACE_RESERVE, Space};

    thread_local! {
        static SPACE: Cell<Option<u64>> = const { Cell::new(None) };
        pub(crate) static WRITE_LEFT: Cell<Option<usize>> = const { Cell::new(None) };
        /// The largest file of every volume this thread asks about.
        pub(crate) static LARGEST_FILE: Cell<Option<u64>> = const { Cell::new(None) };
    }

    pub(crate) fn get() -> Option<Space> {
        SPACE.with(Cell::get).map(|available| Space {
            available,
            reserve: FREE_SPACE_RESERVE,
        })
    }

    /// Report `space` free until the guard is dropped.
    pub(crate) fn set(space: u64) -> Reset {
        replace(space);
        Reset
    }

    /// Change the reported space while a guard from [`set`] is alive, such
    /// as from a hook in the middle of an extraction.
    pub(crate) fn replace(space: u64) {
        SPACE.with(|cell| cell.set(Some(space)));
    }

    pub(crate) struct Reset;

    impl Drop for Reset {
        fn drop(&mut self) {
            SPACE.with(|cell| cell.set(None));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_labels_use_binary_units() {
        assert_eq!(size_label(12), "12 bytes");
        assert_eq!(size_label(FREE_SPACE_RESERVE), "256 MiB");
        assert_eq!(size_label(1536 * 1024 * 1024), "1.5 GiB");
        assert_eq!(size_label(u64::MAX), "16384 PiB");
    }

    const MIB: u64 = 1024 * 1024;

    #[cfg(target_os = "macos")]
    #[test]
    fn the_limits_disclosure_reads_the_extraction_reserve_without_creating_a_folder() {
        let dir = std::env::temp_dir();
        let absent = dir.join(format!("arcforge-missing-volume-{}", std::process::id()));
        let _space = test_space::set(37 * MIB);
        assert_eq!(extraction_space(&absent), None);
        assert!(!absent.exists());
        let measured = extraction_space(&dir).unwrap();
        assert_eq!(measured.available, 37 * MIB);
        assert_eq!(measured.reserve, FREE_SPACE_RESERVE);
    }

    /// An extraction asks about the volume through the handle of the
    /// folder it writes a file in, which on Linux is an `O_PATH` handle:
    /// the system must answer for it as for the file.
    #[test]
    fn a_folder_handle_answers_for_its_volume_as_a_file_does() {
        let path =
            std::env::temp_dir().join(format!("arcforge-volume-handle-{}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        let dir = cap_std::fs::Dir::open_ambient_dir(&path, cap_std::ambient_authority()).unwrap();
        let file = dir.create("file").unwrap();
        let (by_folder, by_file) = (volume_space(&dir), volume_space(&file));
        drop((dir, file));
        std::fs::remove_dir_all(&path).unwrap();
        assert_eq!(by_folder.is_some(), by_file.is_some());
        assert_eq!(
            by_folder.map(|space| space.reserve),
            by_file.map(|space| space.reserve)
        );
    }

    #[test]
    fn a_small_volume_keeps_a_twentieth_of_its_size() {
        assert_eq!(Space::new(0, 1024 * 1024 * MIB).reserve, FREE_SPACE_RESERVE);
        assert_eq!(Space::new(0, 5 * 1024 * MIB).reserve, FREE_SPACE_RESERVE);
        assert_eq!(Space::new(0, 1024 * MIB).reserve, 1024 * MIB / 20);
        // A 128 MiB stick keeps 6.4 MiB: with 8 MiB free it still takes a
        // 1 MiB file, but not 2 MiB.
        let stick = Space::new(8 * MIB, 128 * MIB);
        assert!(check_needed(Some(stick), MIB).is_ok());
        assert!(check_needed(Some(stick), 2 * MIB).is_err());
    }

    #[test]
    fn recorded_sizes_are_refused_up_front_only_when_they_do_not_fit() {
        let space = |available| {
            Some(Space {
                available,
                reserve: FREE_SPACE_RESERVE,
            })
        };
        assert!(check_needed(None, u64::MAX).is_ok());
        // Nothing recorded: the write guard decides.
        assert!(check_needed(space(0), 0).is_ok());
        assert!(check_needed(space(FREE_SPACE_RESERVE + 10), 10).is_ok());
        let folder = std::env::temp_dir();
        assert!(super::check_room_in(&folder, 1).is_ok());
        assert!(matches!(
            super::check_room_in(&folder, u64::MAX),
            Err(ArchiveError::InsufficientSpace { .. })
        ));
        assert!(super::check_room_in(&folder.join("missing folder"), 1).is_err());
        assert_eq!(
            check_needed(space(FREE_SPACE_RESERVE + 10), 11),
            Err(ArchiveError::InsufficientSpace {
                available: FREE_SPACE_RESERVE + 10,
                needed: Some(11),
                reserve: FREE_SPACE_RESERVE,
            })
        );
    }

    #[test]
    fn a_watch_stops_a_writer_at_the_reserve_from_any_thread() {
        let folder = cap_std::fs::Dir::open_ambient_dir(
            env!("CARGO_MANIFEST_DIR"),
            cap_std::ambient_authority(),
        )
        .unwrap();
        let roomy = {
            let _space = test_space::set(FREE_SPACE_RESERVE + 1);
            SpaceWatch::new(&folder).unwrap()
        };
        assert!(!roomy.exhausted());
        assert_eq!(roomy.take_failure(), None);
        let full = {
            let _space = test_space::set(FREE_SPACE_RESERVE);
            SpaceWatch::new(&folder).unwrap()
        };
        // Polled from another thread, which sets no space of its own.
        assert!(std::thread::scope(|scope| scope
            .spawn(|| full.exhausted())
            .join()
            .unwrap()));
        assert!(full.exhausted());
        assert_eq!(
            full.take_failure(),
            Some(ArchiveError::InsufficientSpace {
                available: FREE_SPACE_RESERVE,
                needed: None,
                reserve: FREE_SPACE_RESERVE,
            })
        );
    }

    #[test]
    fn the_guard_asks_again_after_every_32_mib_of_one_file() {
        // Any open file stands for the volume; the test sets the space.
        let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
        let volume = cap_std::fs::File::from_std(std::fs::File::open(manifest).unwrap());
        let _space = test_space::set(FREE_SPACE_RESERVE + 1);
        let mut sink = io::sink();
        let mut guard = SpaceGuard::new(&mut sink, volume);
        let chunk = vec![0; MIB as usize];
        // The first write asks and finds room.
        io::Write::write_all(&mut guard, &chunk).unwrap();
        test_space::replace(FREE_SPACE_RESERVE - 1);
        // Within the interval nothing asks.
        for _ in 1..32 {
            io::Write::write_all(&mut guard, &chunk).unwrap();
        }
        // After 32 MiB the next write asks again and stops.
        let error = io::Write::write_all(&mut guard, &chunk).unwrap_err();
        assert_eq!(
            ArchiveError::from(error),
            ArchiveError::InsufficientSpace {
                available: FREE_SPACE_RESERVE - 1,
                needed: None,
                reserve: FREE_SPACE_RESERVE,
            }
        );
    }
}
