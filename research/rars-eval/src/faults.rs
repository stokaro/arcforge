//! Failures a provider must report precisely: wrong or missing passwords,
//! missing volumes, truncation, corruption, resource limits, cancellation and
//! write errors.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rars::{
    ArchiveReadOptions, ArchiveReader, ArchiveVersion, Builder, ErrorKind, ReadCancellation,
};
use serde::Serialize;

use crate::corpus::root;
use crate::read::describe;
use crate::source;
use crate::util::{Result, fresh_dir, sha256_bytes, sha256_reader};

#[derive(Serialize)]
pub struct Row {
    pub id: &'static str,
    pub expectation: &'static str,
    pub observed: String,
    pub pass: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<f64>,
}

fn reference(name: &str) -> PathBuf {
    root().join("corpus/reference").join(name)
}

/// Read every member of a single archive; the first error, or the count of
/// members that came back with the source's bytes.
fn read_all(
    path: &Path,
    options: impl Fn() -> ArchiveReadOptions<'static>,
) -> std::result::Result<usize, rars::Error> {
    let archive = ArchiveReader::read_reader_with_options(fs::File::open(path)?, options())?;
    let expected: std::collections::BTreeMap<String, String> = source::files()
        .into_iter()
        .map(|file| (file.name, sha256_bytes(&file.bytes)))
        .collect();
    let members: Vec<rars::ArchiveMember> = archive.members().collect();
    let mut good = 0;
    for (index, member) in members.iter().enumerate() {
        if member.meta.is_directory || member.meta.is_redirection {
            continue;
        }
        let mut reader = archive.open_member(index, options())?;
        let (_, sha256) = sha256_reader(&mut reader)?;
        let name = crate::read::member_path(&member.decoded_name(None)?)?;
        if expected.get(&name) == Some(&sha256) {
            good += 1;
        } else {
            return Err(rars::Error::InvalidHeader(
                "member returned wrong bytes without an error",
            ));
        }
    }
    Ok(good)
}

fn kind_row(
    id: &'static str,
    expectation: &'static str,
    result: std::result::Result<usize, rars::Error>,
    accept: &[ErrorKind],
) -> Row {
    let (observed, pass) = match result {
        Ok(good) => (format!("read {good} members without an error"), false),
        Err(error) => (describe(&error), accept.contains(&error.kind())),
    };
    Row {
        id,
        expectation,
        observed,
        pass,
        latency_ms: None,
    }
}

fn flip(path: &Path, out: &Path, at: impl Fn(&[u8]) -> usize, len: usize) -> Result<PathBuf> {
    let mut bytes = fs::read(path)?;
    let start = at(&bytes);
    let end = (start + len).min(bytes.len());
    for byte in &mut bytes[start..end] {
        *byte ^= 0x55;
    }
    fs::write(out, &bytes)?;
    Ok(out.to_path_buf())
}

pub fn run(out: &Path) -> Result<Vec<Row>> {
    let work = fresh_dir(&out.join("faults"))?;
    let mut rows = Vec::new();
    let password = reference("ref-password.rar");
    let headers = reference("ref-header-encrypted.rar");
    let plain = reference("ref-m3.rar");

    rows.push(kind_row(
        "wrong-password-rar5-data",
        "BadPassword before any output (RAR 5 stores a password check value)",
        read_all(&password, || ArchiveReadOptions::with_password(b"wrong")),
        &[ErrorKind::BadPassword],
    ));
    rows.push(kind_row(
        "missing-password-rar5-data",
        "PasswordRequired",
        read_all(&password, ArchiveReadOptions::new),
        &[ErrorKind::PasswordRequired],
    ));
    rows.push(kind_row(
        "wrong-password-rar5-headers",
        "BadPassword when opening",
        read_all(&headers, || ArchiveReadOptions::with_password(b"wrong")),
        &[ErrorKind::BadPassword],
    ));
    rows.push(kind_row(
        "missing-password-rar5-headers",
        "PasswordRequired when opening",
        read_all(&headers, ArchiveReadOptions::new),
        &[ErrorKind::PasswordRequired],
    ));
    // RAR 2.9 to 4.x keep no password check value: a wrong password shows
    // as a checksum failure, never as wrong bytes.
    let legacy =
        crate::corpus::cache_dir().join("legacy/rar15_40/encrypted/per_file_rar300_password.rar");
    if legacy.exists() {
        let result = ArchiveReader::read_reader_with_options(
            fs::File::open(&legacy)?,
            ArchiveReadOptions::with_password(b"wrong"),
        )
        .and_then(|archive| {
            let count = archive.members().count();
            for index in 0..count {
                let mut reader =
                    archive.open_member(index, ArchiveReadOptions::with_password(b"wrong"))?;
                sha256_reader(&mut reader)?;
            }
            Ok(count)
        });
        rows.push(kind_row(
            "wrong-password-rar29-data",
            "BadPassword or ChecksumMismatch, never wrong bytes",
            result,
            &[ErrorKind::BadPassword, ErrorKind::ChecksumMismatch],
        ));
    }

    // A volume set with its middle part gone.
    let parts = [
        reference("ref-volumes.part1.rar"),
        reference("ref-volumes.part3.rar"),
    ];
    let missing = (|| -> std::result::Result<usize, rars::Error> {
        let archives = parts
            .iter()
            .map(ArchiveReader::read_path)
            .collect::<std::result::Result<Vec<_>, _>>()?;
        rars::extract_volumes_to(&archives, None, |_| Ok(Box::new(io::sink())))?;
        Ok(0)
    })();
    rows.push(kind_row(
        "missing-middle-volume",
        "an error naming the missing volume, not a silent partial set",
        missing,
        &[
            ErrorKind::InvalidArchive,
            ErrorKind::Io,
            ErrorKind::UnsupportedFeature,
            ErrorKind::InvalidArgument,
        ],
    ));
    let first_only = (|| -> std::result::Result<usize, rars::Error> {
        let archive = ArchiveReader::read_path(reference("ref-volumes.part1.rar"))?;
        rars::extract_volumes_to(&[archive], None, |_| Ok(Box::new(io::sink())))?;
        Ok(0)
    })();
    rows.push(kind_row(
        "only-first-volume",
        "an error for the member that continues into the next volume",
        first_only,
        &[
            ErrorKind::InvalidArchive,
            ErrorKind::Io,
            ErrorKind::UnsupportedFeature,
            ErrorKind::InvalidArgument,
        ],
    ));

    // Truncation, header and data corruption.
    let bytes = fs::read(&plain)?;
    let truncated = work.join("truncated.rar");
    fs::write(&truncated, &bytes[..bytes.len() * 6 / 10])?;
    rows.push(kind_row(
        "truncated-at-60-percent",
        "an error for the cut member; no wrong bytes",
        read_all(&truncated, ArchiveReadOptions::new),
        &[
            ErrorKind::InvalidArchive,
            ErrorKind::Io,
            ErrorKind::ChecksumMismatch,
        ],
    ));
    let header = flip(
        &plain,
        &work.join("corrupt-header.rar"),
        |bytes| find(bytes, b"bin").unwrap_or(40),
        1,
    )?;
    rows.push(kind_row(
        "corrupt-file-header",
        "the header checksum refuses it",
        read_all(&header, ArchiveReadOptions::new),
        &[ErrorKind::InvalidArchive, ErrorKind::ChecksumMismatch],
    ));
    let data = flip(
        &plain,
        &work.join("corrupt-data.rar"),
        |bytes| bytes.len() / 2,
        16,
    )?;
    rows.push(kind_row(
        "corrupt-packed-data",
        "ChecksumMismatch or a decode error for that member; no wrong bytes",
        read_all(&data, ArchiveReadOptions::new),
        &[ErrorKind::ChecksumMismatch, ErrorKind::InvalidArchive],
    ));

    // Resource limits.
    rows.push(kind_row(
        "dictionary-over-limit",
        "ResourceLimit before decoding (128 KiB dictionary, 64 KiB allowed)",
        read_all(&plain, || {
            ArchiveReadOptions::new().with_max_rar50_dictionary_bytes(64 * 1024)
        }),
        &[ErrorKind::ResourceLimit],
    ));
    rows.push(kind_row(
        "member-output-over-limit",
        "ResourceLimit once a member passes 1 KiB",
        read_all(&plain, || {
            ArchiveReadOptions::new().with_max_member_output_bytes(1024)
        }),
        &[ErrorKind::ResourceLimit],
    ));
    rows.push(kind_row(
        "header-count-over-limit",
        "ResourceLimit while opening (3 headers allowed)",
        read_all(&plain, || {
            ArchiveReadOptions::new().with_max_header_count(3)
        }),
        &[ErrorKind::ResourceLimit],
    ));

    rows.extend(cancellation(&work)?);
    rows.push(write_failure()?);
    Ok(rows)
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// A large member, so cancellation lands in the middle of work.
const LARGE: usize = 256 * 1024 * 1024;

fn cancellation(work: &Path) -> Result<Vec<Row>> {
    let mut rows = Vec::new();
    let input = work.join("large.txt");
    fs::write(&input, source::words(11, LARGE))?;
    let archive_path = work.join("large.rar");
    let mut builder = Builder::new(ArchiveVersion::Rar50).compression_level(Some(1));
    builder.add_path(&input, b"large.txt")?;
    builder.write_to_path(&archive_path, None)?;

    // Extraction through the callback API: the sink sets the token once
    // 16 MiB have arrived, so the request lands mid-member on any machine.
    struct Trigger {
        token: ReadCancellation,
        seen: usize,
        at: Arc<std::sync::Mutex<Option<Instant>>>,
    }
    impl Write for Trigger {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.seen += bytes.len();
            if self.seen >= 16 << 20 && !self.token.is_cancelled() {
                *self.at.lock().unwrap() = Some(Instant::now());
                self.token.cancel();
            }
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let token = ReadCancellation::new();
    let archive = ArchiveReader::read_path(&archive_path)?;
    let started = Instant::now();
    archive.extract_to(None, |_| Ok(Box::new(io::sink())))?;
    let full_ms = started.elapsed().as_secs_f64() * 1000.0;
    let canceled_at = Arc::new(std::sync::Mutex::new(None::<Instant>));
    let result = archive.extract_to_with_options(
        ArchiveReadOptions::new().with_cancellation(&token),
        |_| {
            Ok(Box::new(Trigger {
                token: token.clone(),
                seen: 0,
                at: canceled_at.clone(),
            }))
        },
    );
    let returned = Instant::now();
    let latency = canceled_at
        .lock()
        .unwrap()
        .map(|at| returned.duration_since(at).as_secs_f64() * 1000.0);
    rows.push(Row {
        id: "cancel-extraction",
        expectation: "Cancelled soon after the token is set, 16 MiB into a 256 MiB member",
        observed: format!(
            "{}; the whole member takes {full_ms:.0} ms",
            match &result {
                Ok(()) => "finished despite the cancellation".to_string(),
                Err(error) => describe(error),
            }
        ),
        pass: result
            .as_ref()
            .is_err_and(|error| error.kind() == ErrorKind::Cancelled),
        latency_ms: latency,
    });

    // The streaming reader: stop reading and drop it.
    let mut reader = archive.open_member(0, ArchiveReadOptions::new())?;
    let mut buffer = vec![0; 1024 * 1024];
    reader.read_exact(&mut buffer)?;
    let dropping = Instant::now();
    drop(reader);
    rows.push(Row {
        id: "cancel-stream-by-drop",
        expectation: "dropping a member reader after 1 MiB returns promptly",
        observed: "dropped".into(),
        pass: true,
        latency_ms: Some(dropping.elapsed().as_secs_f64() * 1000.0),
    });

    // Writing: the progress hook asks to stop after 200 ms.
    struct Stop {
        started: Instant,
        asked: AtomicBool,
        asked_at: std::sync::Mutex<Option<Instant>>,
    }
    impl rars::WriteProgress for Stop {
        fn report(&self, _: rars::WriteProgressEvent<'_>) {}
        fn is_cancelled(&self) -> bool {
            let stop = self.started.elapsed() > Duration::from_millis(200);
            if stop && !self.asked.swap(true, Ordering::SeqCst) {
                *self.asked_at.lock().unwrap() = Some(Instant::now());
            }
            stop
        }
    }
    let stop = Stop {
        started: Instant::now(),
        asked: AtomicBool::new(false),
        asked_at: std::sync::Mutex::new(None),
    };
    let output = work.join("canceled.rar");
    // 64 MiB keeps the uncanceled baseline short on slow runners.
    let write_input = work.join("write-input.txt");
    fs::write(&write_input, source::words(13, 64 << 20))?;
    // rars 0.13.2's level 3, the default when this was recorded: 32
    // candidates and two passes, never giving up a descent early. The level
    // 3 of rars and of ArcForge now are several times faster.
    let settings = rars::Rar50Settings::for_level(3)?
        .with_match_candidates(32)
        .with_nice_match_length(64)
        .with_parse_passes(2)
        .with_tree_impatience(0);
    let mut builder = Builder::new(ArchiveVersion::Rar50)
        .compression_level(Some(3))
        .rar50_settings(settings);
    builder.add_path(&write_input, b"large.txt")?;
    let started = Instant::now();
    builder.write_to_path(&work.join("uncanceled.rar"), None)?;
    let full_ms = started.elapsed().as_secs_f64() * 1000.0;
    fs::remove_file(work.join("uncanceled.rar"))?;
    let stop = Stop {
        started: Instant::now(),
        ..stop
    };
    let result = builder.write_to_path(&output, Some(&stop));
    let returned = Instant::now();
    let leftovers: Vec<String> = fs::read_dir(work)?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| {
            name.starts_with("canceled")
                || name.contains(".tmp")
                || name.starts_with('.')
                || name.starts_with("uncanceled")
        })
        .collect();
    let latency = stop
        .asked_at
        .lock()
        .unwrap()
        .map(|at| returned.duration_since(at).as_secs_f64() * 1000.0);
    rows.push(Row {
        id: "cancel-write",
        expectation: "Cancelled, and no archive or temporary file left behind (64 MiB, level 3)",
        observed: format!(
            "{}; left: {:?}; the whole write takes {full_ms:.0} ms",
            match &result {
                Ok(()) => "finished before the cancellation".into(),
                Err(error) => describe(error),
            },
            leftovers
        ),
        pass: result
            .as_ref()
            .is_err_and(|error| error.kind() == ErrorKind::Cancelled)
            && leftovers.is_empty(),
        latency_ms: latency,
    });
    fs::remove_file(&input)?;
    fs::remove_file(&write_input)?;
    fs::remove_file(&archive_path)?;
    Ok(rows)
}

/// A sink that fails like a full disk after 64 KiB.
struct FullDisk(usize);

impl Write for FullDisk {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.0 + bytes.len() > 64 * 1024 {
            return Err(io::Error::new(
                io::ErrorKind::StorageFull,
                "no space left on device",
            ));
        }
        self.0 += bytes.len();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn write_failure() -> Result<Row> {
    let mut builder = Builder::new(ArchiveVersion::Rar50);
    for file in source::files() {
        builder.add_bytes(file.name.into_bytes(), file.bytes, None, None)?;
    }
    let result = builder.write_to(&mut FullDisk(0), &rars::WriterResources::default(), None);
    Ok(Row {
        id: "write-to-full-disk",
        expectation: "the I/O error is returned, not swallowed or a panic",
        observed: match &result {
            Ok(()) => "reported success".into(),
            Err(error) => describe(error),
        },
        pass: result
            .as_ref()
            .is_err_and(|error| error.kind() == ErrorKind::Io),
        latency_ms: None,
    })
}
