//! Optional release probe for scripts/measure_archive_transfers.py.
//! Each child runs one job so the driver can measure its peak RSS.

use super::*;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

const SIZE: u64 = 128 << 20;
const STOP_AT: u64 = (SIZE / 4) + (64 << 10);
const TAIL: &[u8] = b"end of the solid block\n";

struct Sample {
    bytes: u64,
    elapsed: Duration,
    stop: Option<Duration>,
}

fn extract(snapshot: &ArchiveSnapshot, output: &Path, stop: bool) -> Sample {
    let token = CancellationToken::new();
    let mut request = None;
    let start = Instant::now();
    let report = extract_archive(
        snapshot,
        &ExtractionSelection::All,
        output,
        &ExtractionLimits::default(),
        &token,
        &mut |progress| {
            if stop && request.is_none() && progress.bytes_written >= STOP_AT {
                request = Some(Instant::now());
                token.cancel();
            }
        },
    )
    .unwrap();
    let end = Instant::now();
    if stop {
        assert_eq!(report.status, ExtractionStatus::Cancelled);
        assert_eq!(report.error, Some(ArchiveError::Cancelled));
        assert!(request.is_some());
        assert!((STOP_AT..SIZE).contains(&report.bytes_written));
    } else {
        assert_eq!(report.status, ExtractionStatus::Completed);
        assert!(report.crc32_verified);
        assert_eq!(report.bytes_written, SIZE);
    }
    Sample {
        bytes: report.bytes_written,
        elapsed: end - start,
        stop: request.map(|t| end - t),
    }
}

fn preview(snapshot: &ArchiveSnapshot, limits: &ArchiveLimits, stop: bool) -> Sample {
    let token = CancellationToken::new();
    let request = Arc::new(OnceLock::new());
    let prefix = Arc::new(AtomicU64::new(0));
    let progress = {
        let request = request.clone();
        let token = token.clone();
        let prefix = prefix.clone();
        OpenProgressSink::every_report(move |sample| {
            if sample.phase == OpenPhase::Copying {
                prefix.fetch_max(sample.decoded_bytes, Ordering::Relaxed);
                if stop && sample.decoded_bytes >= STOP_AT && request.set(Instant::now()).is_ok() {
                    token.cancel();
                }
            }
        })
    };
    let start = Instant::now();
    let result = preview_entry_payload_with_progress(snapshot, 1, limits, &token, &progress);
    let end = Instant::now();
    let bytes = prefix.load(Ordering::Relaxed);
    if stop {
        assert!(matches!(result, Err(ArchiveError::Cancelled)));
        assert!(request.get().is_some());
        assert!((STOP_AT..SIZE).contains(&bytes));
    } else {
        let payload = result.unwrap();
        assert_eq!(payload.bytes.as_slice(), TAIL);
        assert_eq!(bytes, SIZE);
    }
    Sample {
        bytes,
        elapsed: end - start,
        stop: request.get().map(|t| end - *t),
    }
}

/// Time one complete list, a payload preview and a separate streaming read.
/// The driver checks the output and all source files after the process exits.
fn profile(root: &Path, job: &str, name: &str, preview: &str, stream: &str) -> serde_json::Value {
    use sha2::{Digest, Sha256};

    let cancel = CancellationToken::new();
    let budget = TraversalBudget::new(TraversalLimits::default(), &cancel);
    let limits = ArchiveLimits {
        max_preview_bytes: SIZE * 2,
        ..ArchiveLimits::user_started()
    };
    let names = FilenamePolicy::default();
    let request = OpenRequest::new(&names, &limits, &budget);
    let registry = builtin_registry();
    let path = root.join(name);
    let start = Instant::now();
    let outer = registry.open_request(&path, &request).unwrap();
    let snapshot = if job == "nested" {
        assert_eq!(outer.entries.len(), 1);
        assert_eq!(outer.entries[0].name.display, "payload.zip");
        registry
            .open_nested(&outer, outer.entries[0].id, &request)
            .unwrap()
    } else {
        outer
    };
    let list = start.elapsed();
    let find = |name: &str| {
        snapshot
            .entries
            .iter()
            .find(|e| e.name.display == name)
            .unwrap()
            .id
    };
    let preview_id = find(preview);
    let stream_id = find(stream);
    let start = Instant::now();
    let payload = preview_entry_payload(&snapshot, preview_id, &limits, &cancel).unwrap();
    let preview_time = start.elapsed();
    let preview_bytes = payload.bytes.len();
    let digest = format!("{:x}", Sha256::digest(payload.bytes.as_slice()));
    drop(payload);

    let mut output = File::create_new(root.join(format!("{job}.output"))).unwrap();
    let limits = StreamLimits::user_started();
    let start = Instant::now();
    let mut reader = begin_stream(&snapshot, &limits, &cancel).unwrap();
    reader
        .preflight_entries(&mut std::iter::once(stream_id))
        .unwrap();
    let copied = reader
        .copy_entry(stream_id, &mut output, &mut |_| {})
        .unwrap();
    let totals = reader.finish().unwrap();
    let stream_time = start.elapsed();
    assert_eq!(copied.bytes_written, totals.bytes_written);
    let format = snapshot.capabilities().format.id.clone();
    let entries = snapshot.entries.len();
    // A released reservation alone cannot show whether the file survived.
    // Do not keep a handle to it while dropping its last owner on Windows.
    let spool = (job == "nested").then(|| {
        let origin = snapshot.origin.as_ref().unwrap();
        let host = origin.source.host_window().unwrap().unwrap();
        assert_ne!(host.path, path);
        (host.path, host.file.metadata().unwrap().len())
    });
    drop(snapshot);
    let usage = budget.usage();
    let mut report = serde_json::json!({
        "job": job, "format": format, "entries": entries,
        "list_ns": list.as_nanos(), "preview_ns": preview_time.as_nanos(),
        "stream_ns": stream_time.as_nanos(), "stream_bytes": totals.bytes_written,
        "preview_bytes": preview_bytes, "preview_sha256": digest,
        "peak_temp_bytes": usage.peak_temp_bytes, "temp_after_bytes": usage.temp_bytes,
    });
    if let Some((path, bytes)) = spool {
        assert!(
            !path.try_exists().unwrap(),
            "the nested source was retained"
        );
        report["spool_file_bytes"] = bytes.into();
        report["spool_removed"] = true.into();
    }
    report
}

#[test]
fn the_nested_measurement_streams_the_member_and_releases_the_copy() {
    let member = "notes.txt";
    let inner = zip_fixture(
        &[EntryFixture::stored(member.as_bytes(), b"Blue notes.\n")],
        b"",
    )
    .bytes;
    let outer = zip_fixture(&[EntryFixture::stored(b"payload.zip", &inner)], b"").bytes;
    let file = TempArchive::new(&outer);
    let sample = profile(
        &file.directory,
        "nested",
        file.path.file_name().unwrap().to_str().unwrap(),
        member,
        member,
    );
    assert_eq!(sample["format"], "zip");
    assert_eq!(sample["entries"], 1);
    assert_eq!(sample["stream_bytes"], 12);
    assert_eq!(sample["preview_bytes"], 12);
    assert_eq!(sample["peak_temp_bytes"], inner.len());
    assert_eq!(sample["temp_after_bytes"], 0);
    assert_eq!(sample["spool_file_bytes"], inner.len());
    assert_eq!(sample["spool_removed"], true);
    assert_eq!(
        fs::read(file.directory.join("nested.output")).unwrap(),
        b"Blue notes.\n"
    );
    assert_eq!(fs::read(&file.path).unwrap(), outer);
}

#[test]
#[ignore = "release measurement driven by scripts/measure_archive_transfers.py"]
fn measure_transfer_response() {
    let root = PathBuf::from(std::env::var_os("ARCFORGE_TRANSFER_ROOT").unwrap());
    let job = std::env::var("ARCFORGE_TRANSFER_JOB").unwrap();
    let workload = match job.as_str() {
        "small" => Some(("small.zip", "notes.txt", "notes.txt")),
        "zip" => Some(("payload.zip", "part-00.bin", "part-00.bin")),
        "solid" => Some(("solid.7z", "late.txt", "padding.bin")),
        "nested" => Some(("nested.zip", "part-00.bin", "part-00.bin")),
        "installer" => Some(("installer.bin", "Guides/Second.txt", "Guides/Second.txt")),
        _ => None,
    };
    if let Some((file, preview, stream)) = workload {
        println!("PROFILE | {}", profile(&root, &job, file, preview, stream));
    } else {
        measure_operation(&root, &job);
    }

    // On Windows, ask about this process after the timed work, while its
    // peak working set is still available. The observer has its own PID.
    #[cfg(windows)]
    {
        let query = format!(
            "(Get-Process -Id {} -ErrorAction Stop).PeakWorkingSet64",
            std::process::id()
        );
        let output = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &query])
            .output()
            .expect("start the Windows working set observer");
        assert!(output.status.success(), "{output:?}");
        let bytes: u64 = std::str::from_utf8(&output.stdout)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        println!("PEAK-WORKING-SET | {bytes}");
    }
}

fn measure_operation(root: &Path, job: &str) {
    let kind = match job {
        "prepare" => {
            let prefix = vec![b'p'; SIZE as usize];
            let encoded = sevenz::sevenz_of(&[("padding.bin", &prefix), ("late.txt", TAIL)]);
            File::create_new(root.join("solid.7z"))
                .unwrap()
                .write_all(&encoded)
                .unwrap();
            return;
        }
        "extract" | "stop-extract" => "payload.zip",
        "preview" | "stop-preview" => "solid.7z",
        _ => panic!("unknown measurement"),
    };
    let limits = ArchiveLimits {
        max_preview_bytes: SIZE * 2,
        ..ArchiveLimits::user_started()
    };
    let snapshot = open_archive(
        &root.join(kind),
        &FilenamePolicy::default(),
        &limits,
        &CancellationToken::new(),
    )
    .unwrap();
    let stop = job.starts_with("stop-");
    for pass in if stop {
        &["stop"][..]
    } else {
        &["first", "repeat"][..]
    } {
        let sample = if kind == "payload.zip" {
            extract(&snapshot, &root.join(pass), stop)
        } else {
            preview(&snapshot, &limits, stop)
        };
        println!(
            "TRANSFER | {}",
            serde_json::json!({
                "job": job, "pass": pass, "bytes": sample.bytes,
                "elapsed_us": sample.elapsed.as_micros(), "stop_us": sample.stop.map(|time| time.as_micros()),
            })
        );
    }
}
