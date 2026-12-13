//! An opt-in #545 experiment. See docs/decisions/large-preview-acquisition.md.

use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use cap_std::fs::OpenOptions;
use serde_json::json;

use super::free_space::SpaceChecked;
use super::temporary::{Sensitivity, Session};
use super::{
    ArchiveError, ArchiveLimits, CancellationToken, EntryKind, FilenamePolicy, StreamLimits,
    begin_stream, open_archive,
};

const WINDOW: usize = 4096;
const CANCEL_AT: u64 = 8 * 1024 * 1024;

#[test]
#[ignore = "research replay with an external synthetic fixture larger than 64 MiB"]
fn preview_spool_yields_a_pending_page_and_cleans_up() {
    let source = PathBuf::from(
        std::env::var_os("ARCFORGE_PREVIEW_PROBE_ARCHIVE").expect("synthetic archive path"),
    );
    let scratch = PathBuf::from(
        std::env::var_os("ARCFORGE_PREVIEW_PROBE_ROOT").expect("isolated scratch directory"),
    );
    let should_cancel = std::env::var_os("ARCFORGE_PREVIEW_PROBE_CANCEL").is_some();
    let cancel = CancellationToken::new();
    let started = Instant::now();
    let snapshot = open_archive(
        &source,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &cancel,
    )
    .unwrap();
    let member = snapshot
        .entries
        .iter()
        .find(|entry| entry.kind == EntryKind::File && entry.name.display == "Preview.txt")
        .expect("synthetic Preview.txt entry");
    let unknown_size = source
        .file_name()
        .is_some_and(|name| name == "Preview.txt.gz");
    if unknown_size {
        assert_eq!(member.recorded_size(), None);
    }
    let session = Session::start(&scratch.join("sessions")).unwrap();
    let folder = session
        .private_folder("preview-research", Sensitivity::Sensitive)
        .unwrap();
    let folder_path = folder.path().to_owned();
    let mut sink = SpaceChecked::new(
        folder
            .dir()
            .open_with(
                "page-source",
                OpenOptions::new().write(true).create_new(true),
            )
            .unwrap(),
    );
    let mut reader = folder.dir().open("page-source").unwrap();

    let open_time = started.elapsed();
    let limits = StreamLimits {
        max_entry_bytes: 128 * 1024 * 1024,
        operation_timeout: Duration::from_secs(30),
        ..StreamLimits::default()
    };
    let mut stream = begin_stream(&snapshot, &limits, &cancel).unwrap();
    stream
        .preflight_entries(&mut std::iter::once(member.id))
        .unwrap();

    let mut first_page = None;
    let mut cancel_at = None;
    let mut materialized_bytes = 0;
    let mut discarded_bytes = 0;
    let mut sample = [0; WINDOW];
    let result = stream.copy_entry(member.id, &mut sink, &mut |progress| {
        let written = progress.entry_bytes_written;
        if unknown_size {
            assert_eq!(
                progress.entry_size, 0,
                "unknown total stays unknown during decode"
            );
        }
        materialized_bytes = written;
        discarded_bytes = progress.bytes_discarded;
        if written >= WINDOW as u64 && first_page.is_none() {
            reader.read_exact(&mut sample).unwrap();
            assert!(sample.starts_with(b"Block 0000\n"));
            first_page = Some((started.elapsed(), written, discarded_bytes));
        }
        if should_cancel && written >= CANCEL_AT && cancel_at.is_none() {
            cancel_at = Some(Instant::now());
            cancel.cancel();
        }
    });
    let (first_time, first_output, first_discarded) = first_page.expect("one pending preview page");
    assert!(first_output < materialized_bytes);
    if source.extension().is_some_and(|ext| ext == "7z") {
        assert!(snapshot.in_solid_stream(member.id));
        assert!(first_discarded >= 64 * 1024 * 1024);
    }

    let terminal = if should_cancel {
        assert!(matches!(result, Err(ArchiveError::Cancelled)));
        assert!(materialized_bytes < 64 * 1024 * 1024);
        let acknowledged = cancel_at.unwrap().elapsed();
        let totals = stream.totals();
        drop(stream);
        json!({
            "state": "canceled",
            "acknowledged_us": acknowledged.as_micros(),
            "acquisition_bytes_read": totals.bytes_read,
        })
    } else {
        let entry = result.unwrap();
        assert_eq!(entry.bytes_written, 96 * 1024 * 1024);
        let totals = stream.finish().unwrap();
        let finished = started.elapsed();
        let seeks = Instant::now();
        for (offset, start) in [
            (0, "Block 0000\n"),
            (48 << 20, "Block 0048\n"),
            (95 << 20, "Block 0095\n"),
            (0, "Block 0000\n"),
        ] {
            reader.seek(SeekFrom::Start(offset)).unwrap();
            reader.read_exact(&mut sample).unwrap();
            assert!(sample.starts_with(start.as_bytes()));
        }
        json!({
            "state": "completed",
            "checksum_verified": entry.crc32_verified,
            "completed_ms": finished.as_millis(),
            "acquisition_bytes_read": totals.bytes_read,
            "seek_window_bytes": 4 * WINDOW,
            "seek_window_us": seeks.elapsed().as_micros(),
        })
    };

    drop(reader);
    drop(sink);
    drop(folder);
    assert!(
        !folder_path.exists(),
        "private preview spool survived the replay"
    );
    assert!(session.end());
    println!(
        "{}",
        json!({
            "open_ms": open_time.as_millis(),
            "archive_open_bytes_read": snapshot.bytes_read_opening(),
            "recorded_payload_bytes": member.recorded_size(),
            "first_page_us": first_time.as_micros(),
            "first_page_state": "pending",
            "first_page_decoded_bytes": first_output,
            "first_page_predecessor_bytes": first_discarded,
            "spool_payload_high_water_bytes": materialized_bytes,
            "stream_predecessor_bytes": discarded_bytes,
            "cleanup": "removed",
            "terminal": terminal,
        }),
    );
}
