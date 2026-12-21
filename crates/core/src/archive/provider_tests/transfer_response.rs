//! Optional release probe for scripts/measure_archive_transfers.py.
//! Each child runs one operation so the driver can measure its peak RSS.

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

#[test]
#[ignore = "release measurement driven by scripts/measure_archive_transfers.py"]
fn measure_transfer_response() {
    let root = PathBuf::from(std::env::var_os("ARCFORGE_TRANSFER_ROOT").unwrap());
    let job = std::env::var("ARCFORGE_TRANSFER_JOB").unwrap();
    let kind = match job.as_str() {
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
