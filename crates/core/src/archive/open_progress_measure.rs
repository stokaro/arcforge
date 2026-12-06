//! Measurements of how opening an archive reports progress and how soon a
//! canceled open returns (#544), recorded in
//! `docs/decisions/open-progress.md`.
//!
//! The scenarios write large fixtures and take minutes, so they are
//! ignored by default. Run them in a release build, one at a time:
//!
//! ```text
//! cargo test -p arcforge-core --release --lib open_progress_measure -- \
//!     --ignored --nocapture --test-threads=1
//! ```
//!
//! `ARCFORGE_MEASURE_SCALE` multiplies the fixture sizes (default 1). Each
//! scenario prints Markdown table rows, which start with `MEASURE |` for an
//! open and `CANCEL |` for a canceled one. The TAR scenarios with a slow or
//! stalled source are in `tar/tests/progress.rs`, which can reach the TAR
//! reader's internals.

use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use super::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, CreateFormat, CreateOptions,
    FilenamePolicy, InputLimits, OpenPhase, OpenProgress, OpenProgressSink, StreamLimits,
    builtin_registry, create_archive, open_archive_with_progress, plan_new_archive_inputs,
    rar::{RarVersion, RarWriteOptions},
    sevenz::SevenZipWriteOptions,
    source::{OpenRequest, TraversalBudget, TraversalLimits},
};

use super::provider_tests::user_started::many_entries;

/// Reports of one open, with the time each passed the sink.
pub(crate) struct Probe {
    start: Instant,
    samples: Arc<Mutex<Vec<(Instant, OpenProgress)>>>,
}

impl Probe {
    pub(crate) fn start() -> Self {
        Self {
            start: Instant::now(),
            samples: Arc::default(),
        }
    }

    pub(crate) fn sink(&self) -> OpenProgressSink {
        let samples = Arc::clone(&self.samples);
        OpenProgressSink::new(move |sample| {
            samples
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push((Instant::now(), sample));
        })
    }

    /// The row of an open that ended now with `outcome`.
    pub(crate) fn row(&self, scenario: &str, outcome: &str) -> String {
        let end = Instant::now();
        let samples = self.samples.lock().unwrap_or_else(PoisonError::into_inner);
        let mut phases: Vec<OpenPhase> = Vec::new();
        for (_, sample) in samples.iter() {
            if phases.last() != Some(&sample.phase) {
                phases.push(sample.phase);
            }
        }
        // The longest time the user saw no new report: from the start to
        // the first, between two, and from the last to the end.
        let mut at = self.start;
        let mut gap = Duration::ZERO;
        let mut gap_before = None;
        for (time, sample) in samples.iter() {
            if *time - at > gap {
                gap = *time - at;
                gap_before = Some(sample.phase);
            }
            at = *time;
        }
        if end - at > gap {
            gap = end - at;
            gap_before = None;
        }
        let first = samples
            .first()
            .map_or("none".to_owned(), |(time, _)| millis(*time - self.start));
        let phases = phases
            .iter()
            .map(|phase| format!("{phase:?}"))
            .collect::<Vec<_>>()
            .join(" → ");
        let gap_end = gap_before.map_or("the end".to_owned(), |phase| format!("{phase:?}"));
        format!(
            "MEASURE | {scenario} | {phases} | {} | {first} | {} before {gap_end} | {} | {outcome} |",
            samples.len(),
            millis(gap),
            millis(end - self.start),
        )
    }
}

impl Probe {
    /// Every stretch of at least 100 ms without a report, with the reports
    /// on each side, for an open that ended now.
    pub(crate) fn gaps(&self, scenario: &str) -> String {
        let end = Instant::now();
        let samples = self.samples.lock().unwrap_or_else(PoisonError::into_inner);
        let describe = |sample: Option<&OpenProgress>| match sample {
            None => "the start".to_owned(),
            Some(sample) => format!(
                "{:?} {}e {}B {}s",
                sample.phase, sample.entries, sample.bytes, sample.steps
            ),
        };
        let mut found = Vec::new();
        let mut at = (self.start, None);
        for (time, sample) in samples.iter() {
            if *time - at.0 >= Duration::from_millis(100) {
                found.push(format!(
                    "{} from {} to {}",
                    millis(*time - at.0),
                    describe(at.1),
                    describe(Some(sample))
                ));
            }
            at = (*time, Some(sample));
        }
        if end - at.0 >= Duration::from_millis(100) {
            found.push(format!(
                "{} from {} to the end",
                millis(end - at.0),
                describe(at.1)
            ));
        }
        format!("GAPS | {scenario} | {} |", found.join("; "))
    }
}

pub(crate) fn millis(duration: Duration) -> String {
    let ms = duration.as_secs_f64() * 1000.0;
    if ms < 10.0 {
        format!("{ms:.1} ms")
    } else {
        format!("{ms:.0} ms")
    }
}

pub(crate) fn scale() -> u64 {
    std::env::var("ARCFORGE_MEASURE_SCALE")
        .ok()
        .and_then(|value| value.parse().ok())
        .filter(|&value| value > 0)
        .unwrap_or(1)
}

pub(crate) fn outcome<T>(result: &Result<T, ArchiveError>, count: impl Fn(&T) -> usize) -> String {
    match result {
        Ok(value) => format!("{} entries", count(value)),
        Err(error) => format!("error: {error}"),
    }
}

type Open<'a> = dyn Fn(&CancellationToken, &OpenProgressSink) -> Result<ArchiveSnapshot, ArchiveError>
    + Sync
    + 'a;

/// Open once to completion and print its row, then open twice more and
/// cancel half way and near the end, and print how soon each returned.
fn measure(scenario: &str, open: &Open<'_>) {
    let probe = Probe::start();
    let result = open(&CancellationToken::new(), &probe.sink());
    let total = probe.start.elapsed();
    println!(
        "{}",
        probe.row(scenario, &outcome(&result, |s| s.entries.len()))
    );
    println!("{}", probe.gaps(scenario));
    drop(result);
    for percent in [50, 95] {
        let at = total * percent / 100;
        let cancel = CancellationToken::new();
        let (canceled, returned, result) = thread::scope(|scope| {
            let timer = {
                let cancel = cancel.clone();
                scope.spawn(move || {
                    thread::sleep(at);
                    cancel.cancel();
                    Instant::now()
                })
            };
            let result = open(&cancel, &OpenProgressSink::default());
            let returned = Instant::now();
            (timer.join().unwrap(), returned, result)
        });
        let latency = match returned.checked_duration_since(canceled) {
            Some(latency) => millis(latency),
            None => "ended before the cancel".to_owned(),
        };
        println!(
            "CANCEL | {scenario} | {} ({percent}% of the open) | {latency} | {} |",
            millis(at),
            outcome(&result, |s| s.entries.len()),
        );
    }
}

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// A folder for one scenario's fixtures, removed afterwards.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "arcforge-measure-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn open_path(
    path: &Path,
) -> impl Fn(&CancellationToken, &OpenProgressSink) -> Result<ArchiveSnapshot, ArchiveError> + Sync + '_
{
    move |cancel, progress| {
        open_archive_with_progress(
            path,
            &FilenamePolicy::default(),
            &ArchiveLimits::user_started(),
            cancel,
            None,
            progress,
        )
    }
}

/// As [`open_path`], with the password of the RAR key derivation fixture.
fn open_path_with_password(
    path: &Path,
) -> impl Fn(&CancellationToken, &OpenProgressSink) -> Result<ArchiveSnapshot, ArchiveError> + Sync + '_
{
    move |cancel, progress| {
        open_archive_with_progress(
            path,
            &FilenamePolicy::default(),
            &ArchiveLimits::user_started(),
            cancel,
            Some(&super::rar::key_derivation_tests::password()),
            progress,
        )
    }
}

/// A ustar header block for a regular file.
fn ustar_header(name: &str, size: u64) -> [u8; 512] {
    let mut block = [0_u8; 512];
    block[..name.len()].copy_from_slice(name.as_bytes());
    let octal = |block: &mut [u8; 512], at: usize, length: usize, value: u64| {
        let text = format!("{value:0width$o}\0", width = length - 1);
        block[at..at + length].copy_from_slice(text.as_bytes());
    };
    octal(&mut block, 100, 8, 0o644);
    octal(&mut block, 108, 8, 0);
    octal(&mut block, 116, 8, 0);
    octal(&mut block, 124, 12, size);
    octal(&mut block, 136, 12, 1_700_000_000);
    block[156] = b'0';
    block[257..263].copy_from_slice(b"ustar\0");
    block[263..265].copy_from_slice(b"00");
    block[148..156].fill(b' ');
    let sum: u64 = block.iter().map(|&byte| u64::from(byte)).sum();
    let text = format!("{sum:06o}\0 ");
    block[148..156].copy_from_slice(text.as_bytes());
    block
}

/// Write one regular member of `size` bytes, which `data` writes, and its
/// padding.
fn write_member(sink: &mut dyn Write, name: &str, size: u64, data: impl FnOnce(&mut dyn Write)) {
    sink.write_all(&ustar_header(name, size)).unwrap();
    data(sink);
    let pad = (512 - size % 512) % 512;
    sink.write_all(&vec![0; pad as usize]).unwrap();
}

/// A TAR of `count` small members, without its end marker.
fn small_members(sink: &mut dyn Write, count: u64) {
    for index in 0..count {
        let text = format!("content of member {index}\n");
        let name = format!("d{:04}/f{index:07}.txt", index / 1000);
        write_member(sink, &name, text.len() as u64, |sink| {
            sink.write_all(text.as_bytes()).unwrap();
        });
    }
}

/// A TAR of one member of `size` bytes of noise.
fn huge_member(sink: &mut dyn Write, size: u64) {
    let noise = noise_block();
    write_member(sink, "huge.bin", size, |sink| {
        for _ in 0..size / noise.len() as u64 {
            sink.write_all(&noise).unwrap();
        }
    });
    sink.write_all(&[0; 1024]).unwrap();
}

/// Bytes that gzip hardly compresses: a 64 KiB block of noise repeated,
/// longer than gzip's 32 KiB window.
fn noise_block() -> Vec<u8> {
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    (0..64 * 1024)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 24) as u8
        })
        .collect()
}

fn gzip_file(path: &Path, write: impl FnOnce(&mut dyn Write)) {
    let file = BufWriter::with_capacity(1 << 20, File::create(path).unwrap());
    let mut encoder = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
    write(&mut encoder);
    encoder.finish().unwrap().flush().unwrap();
}

/// A folder of `count` small files in folders of a thousand, for the
/// archives ArcForge writes itself.
fn many_files(scratch: &Scratch, count: u64) -> PathBuf {
    let root = scratch.path("many");
    for index in 0..count {
        let folder = root.join(format!("d{:04}", index / 1000));
        if index % 1000 == 0 {
            fs::create_dir_all(&folder).unwrap();
        }
        fs::write(
            folder.join(format!("f{index:07}.txt")),
            format!("content of file {index}, {}\n", index * 7919),
        )
        .unwrap();
    }
    root
}

fn create(source: &Path, destination: &Path, format: CreateFormat) {
    let inputs = plan_new_archive_inputs(
        &[source.to_path_buf()],
        &InputLimits::from(&StreamLimits::user_started()),
        &CancellationToken::new(),
    )
    .unwrap();
    create_archive(
        &inputs,
        destination,
        &CreateOptions {
            format,
            ..CreateOptions::default()
        },
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
}

fn rar(level: u8, solid: bool, volume_size: Option<u64>) -> CreateFormat {
    CreateFormat::Rar(RarWriteOptions {
        version: RarVersion::Rar5,
        level,
        solid,
        volume_size,
        recovery_record: None,
        recovery_volumes: None,
    })
}

#[test]
#[ignore = "measurement: writes large fixtures; see the module documentation"]
fn measure_rar_key_derivation() {
    use super::rar::key_derivation_tests::{encrypted_files, with_kdf_count};
    let scratch = Scratch::new();
    // 2^22 iterations; RAR allows 2^24, WinRAR writes 2^15.
    let count = 22;
    let path = scratch.path("slow-password.rar");
    fs::write(&path, with_kdf_count(&encrypted_files(), count)).unwrap();
    measure(
        &format!("RAR 5 with a password, key derivation of 2^{count} iterations"),
        &open_path_with_password(&path),
    );
}

#[test]
#[ignore = "measurement: writes large fixtures; see the module documentation"]
fn measure_zip64_with_many_entries() {
    let scratch = Scratch::new();
    let path = scratch.path("many.zip");
    let count = 200_000 * scale();
    many_entries::write_many_entries(&path, count as u32, 300).unwrap();
    measure(
        &format!("ZIP64, {count} entries, 300-byte comments"),
        &open_path(&path),
    );
}

#[test]
#[ignore = "measurement: writes large fixtures; see the module documentation"]
fn measure_tar_with_many_members() {
    let scratch = Scratch::new();
    let count = 200_000 * scale();
    let raw = scratch.path("many.tar");
    let mut file = BufWriter::new(File::create(&raw).unwrap());
    small_members(&mut file, count);
    file.write_all(&[0; 1024]).unwrap();
    file.flush().unwrap();
    drop(file);
    measure(&format!("TAR, {count} small members"), &open_path(&raw));
    let gz = scratch.path("many.tar.gz");
    gzip_file(&gz, |sink| {
        small_members(sink, count);
        sink.write_all(&[0; 1024]).unwrap();
    });
    measure(&format!("tar.gz, {count} small members"), &open_path(&gz));
}

#[test]
#[ignore = "measurement: writes large fixtures; see the module documentation"]
fn measure_compressed_tar_with_one_huge_member() {
    let scratch = Scratch::new();
    let size = 512 * 1024 * 1024 * scale();
    let path = scratch.path("huge.tar.gz");
    gzip_file(&path, |sink| huge_member(sink, size));
    measure(
        &format!("tar.gz, one member of {} MiB", size >> 20),
        &open_path(&path),
    );
}

#[test]
#[ignore = "measurement: writes large fixtures; see the module documentation"]
fn measure_single_file_stream() {
    let scratch = Scratch::new();
    let size = 512 * 1024 * 1024 * scale();
    let noise = noise_block();
    let path = scratch.path("data.bin.gz");
    gzip_file(&path, |sink| {
        for _ in 0..size / noise.len() as u64 {
            sink.write_all(&noise).unwrap();
        }
    });
    measure(
        &format!("gzip stream of {} MiB", size >> 20),
        &open_path(&path),
    );
}

#[test]
#[ignore = "measurement: writes large fixtures; see the module documentation"]
fn measure_solid_archives_written_by_arcforge() {
    let scratch = Scratch::new();
    let count = 20_000 * scale();
    let root = many_files(&scratch, count);
    let sevenz = scratch.path("many.7z");
    create(
        &root,
        &sevenz,
        CreateFormat::SevenZip(SevenZipWriteOptions { level: 5 }),
    );
    measure(&format!("7z LZMA2, {count} files"), &open_path(&sevenz));
    let solid = scratch.path("solid.rar");
    create(&root, &solid, rar(3, true, None));
    measure(&format!("RAR 5 solid, {count} files"), &open_path(&solid));
}

#[test]
#[ignore = "measurement: writes large fixtures; see the module documentation"]
fn measure_rar_volume_set() {
    let scratch = Scratch::new();
    let root = scratch.path("volumes");
    fs::create_dir_all(&root).unwrap();
    // Stored files of 4 KiB, about 250 headers in each volume.
    let noise = noise_block();
    let files = 20_000 * scale();
    for index in 0..files {
        let folder = root.join(format!("d{:04}", index / 1000));
        if index % 1000 == 0 {
            fs::create_dir_all(&folder).unwrap();
        }
        let at = (index as usize * 4096) % (noise.len() - 4096);
        fs::write(
            folder.join(format!("f{index:07}.bin")),
            &noise[at..at + 4096],
        )
        .unwrap();
    }
    let path = scratch.path("set.rar");
    create(&root, &path, rar(0, false, Some(1024 * 1024)));
    let first = fs::read_dir(&scratch.0)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "rar"))
        .min()
        .unwrap();
    let volumes = fs::read_dir(&scratch.0).unwrap().count() - 1;
    measure(
        &format!("RAR 5 volume set, {volumes} volumes of 1 MiB, {files} files"),
        &open_path(&first),
    );
}

#[test]
#[ignore = "measurement: writes large fixtures; see the module documentation"]
fn measure_nested_compressed_tar_in_a_zip() {
    let scratch = Scratch::new();
    let size = 256 * 1024 * 1024 * scale();
    let inner = scratch.path("inner.tar.gz");
    gzip_file(&inner, |sink| huge_member(sink, size));
    let outer = scratch.path("outer.zip");
    {
        let file = File::create(&outer).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        writer
            .start_file(
                "inner.tar.gz",
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored),
            )
            .unwrap();
        std::io::copy(&mut File::open(&inner).unwrap(), &mut writer).unwrap();
        writer.finish().unwrap();
    }
    let parent = open_archive_with_progress(
        &outer,
        &FilenamePolicy::default(),
        &ArchiveLimits::user_started(),
        &CancellationToken::new(),
        None,
        &OpenProgressSink::default(),
    )
    .unwrap();
    let entry = parent.entries[0].id;
    let limits = ArchiveLimits::user_started();
    let policy = FilenamePolicy::default();
    measure(
        &format!(
            "tar.gz of {} MiB inside a stored ZIP, opened as an archive",
            size >> 20
        ),
        &|cancel, progress| {
            let budget = TraversalBudget::new(TraversalLimits::default(), cancel);
            let mut request = OpenRequest::new(&policy, &limits, &budget);
            request.progress = progress.clone();
            builtin_registry().open_nested(&parent, entry, &request)
        },
    );
}

/// Write a split ZIP of `count` one-byte stored entries in parts of about
/// `part` bytes, as Info-ZIP's `zip -s` lays one out: the spanning
/// signature starts the first part, no local record is cut between two
/// parts, and the last part, `name.zip`, holds the central directory.
/// Returns the path of `name.zip`.
fn write_split_zip(folder: &Path, name: &str, count: u32, part: usize) -> PathBuf {
    let mut parts: Vec<Vec<u8>> = vec![b"PK\x07\x08".to_vec()];
    let mut directory = Vec::new();
    for index in 0..count {
        let entry = many_entries::many_entries_name(index);
        let mut local = Vec::new();
        local.extend_from_slice(&0x0403_4b50_u32.to_le_bytes());
        local.extend_from_slice(&[10, 0, 0, 0, 0, 0, 0, 0x60, 0x21, 0x59]);
        local.extend_from_slice(&0x8cdc_1683_u32.to_le_bytes());
        local.extend_from_slice(&1_u32.to_le_bytes());
        local.extend_from_slice(&1_u32.to_le_bytes());
        local.extend_from_slice(&(entry.len() as u16).to_le_bytes());
        local.extend_from_slice(&0_u16.to_le_bytes());
        local.extend_from_slice(entry.as_bytes());
        local.push(b'x');
        if parts.last().unwrap().len() + local.len() > part {
            parts.push(Vec::new());
        }
        let disk = (parts.len() - 1) as u16;
        let offset = parts.last().unwrap().len() as u32;
        parts.last_mut().unwrap().extend_from_slice(&local);
        directory.extend_from_slice(&0x0201_4b50_u32.to_le_bytes());
        directory.extend_from_slice(&[0x1e, 3, 10, 0, 0, 0, 0, 0, 0, 0x60, 0x21, 0x59]);
        directory.extend_from_slice(&0x8cdc_1683_u32.to_le_bytes());
        directory.extend_from_slice(&1_u32.to_le_bytes());
        directory.extend_from_slice(&1_u32.to_le_bytes());
        directory.extend_from_slice(&(entry.len() as u16).to_le_bytes());
        directory.extend_from_slice(&[0, 0, 0, 0]);
        directory.extend_from_slice(&disk.to_le_bytes());
        directory.extend_from_slice(&0_u16.to_le_bytes());
        directory.extend_from_slice(&(0o100_644_u32 << 16).to_le_bytes());
        directory.extend_from_slice(&offset.to_le_bytes());
        directory.extend_from_slice(entry.as_bytes());
    }
    parts.push(Vec::new());
    let last = (parts.len() - 1) as u16;
    let tail = parts.last_mut().unwrap();
    tail.extend_from_slice(&directory);
    tail.extend_from_slice(&0x0605_4b50_u32.to_le_bytes());
    tail.extend_from_slice(&last.to_le_bytes());
    tail.extend_from_slice(&last.to_le_bytes());
    tail.extend_from_slice(&(count as u16).to_le_bytes());
    tail.extend_from_slice(&(count as u16).to_le_bytes());
    tail.extend_from_slice(&(directory.len() as u32).to_le_bytes());
    tail.extend_from_slice(&0_u32.to_le_bytes());
    tail.extend_from_slice(&0_u16.to_le_bytes());
    let total = parts.len();
    for (index, bytes) in parts.iter().enumerate() {
        let file = if index + 1 == total {
            format!("{name}.zip")
        } else {
            format!("{name}.z{:02}", index + 1)
        };
        fs::write(folder.join(file), bytes).unwrap();
    }
    folder.join(format!("{name}.zip"))
}

#[test]
#[ignore = "measurement: writes large fixtures; see the module documentation"]
fn measure_split_zip_and_byte_split() {
    let scratch = Scratch::new();
    // A classic directory: at most 65535 entries without ZIP64 records.
    let count = 65_000;
    let path = write_split_zip(&scratch.0, "split", count, 512 * 1024);
    let parts = fs::read_dir(&scratch.0).unwrap().count();
    measure(
        &format!("split ZIP, {count} entries in {parts} parts"),
        &open_path(&path),
    );

    // The same entries as one ZIP64 cut into numbered pieces, which open
    // through a private copy of the joined bytes.
    let joined = scratch.path("joined.zip");
    let total = 200_000 * scale();
    many_entries::write_many_entries(&joined, total as u32, 300).unwrap();
    let bytes = fs::read(&joined).unwrap();
    let pieces = 4;
    for (index, piece) in bytes.chunks(bytes.len().div_ceil(pieces)).enumerate() {
        fs::write(scratch.path(&format!("pieces.zip.{:03}", index + 1)), piece).unwrap();
    }
    measure(
        &format!(
            "ZIP64 of {total} entries cut into {pieces} numbered pieces ({} MiB)",
            bytes.len() >> 20
        ),
        &open_path(&scratch.path("pieces.zip.001")),
    );
}
