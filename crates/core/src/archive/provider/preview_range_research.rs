//! An opt-in #545 experiment using the ZIP adapter's own source checks.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use serde_json::json;

use super::super::temporary::{Sensitivity, Session};
use super::preview_range::StoredZipRange;
use super::{
    ArchiveError, ArchiveLimits, CancellationToken, EntryId, FilenamePolicy, OpenProgressSink,
    OpenedZip, ProviderSource, preview_zip_entry, read_zip,
};

const WINDOW: usize = super::super::PREVIEW_WINDOW_BYTES;
const MIB: u64 = 1024 * 1024;

fn sample(
    view: &StoredZipRange,
    offset: u64,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
) -> Result<(Vec<u8>, u64), ArchiveError> {
    let count = view.size().saturating_sub(offset).min(WINDOW as u64) as usize;
    let mut bytes = vec![0; count];
    let read = view.read_with_usage(offset, &mut bytes, limits, cancel)?;
    Ok((bytes, read))
}

fn generated_archive() -> PathBuf {
    std::env::var_os("ARCFORGE_PREVIEW_PROBE_ARCHIVE")
        .map(PathBuf::from)
        .expect("synthetic Stored ZIP")
}

fn open(path: &Path) -> OpenedZip {
    read_zip(
        ProviderSource::open(path).unwrap(),
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
        &OpenProgressSink::default(),
        None,
    )
    .unwrap()
}

fn entry_id(opened: &OpenedZip) -> EntryId {
    let member = opened
        .contents
        .entries
        .iter()
        .find(|entry| entry.name.display == "Preview.txt")
        .expect("synthetic Preview.txt entry");
    member.id
}

#[test]
#[ignore = "research replay with an external synthetic fixture larger than 64 MiB"]
fn stored_range_reads_only_requested_windows() {
    let started = Instant::now();
    let opened = open(&generated_archive());
    let open_time = started.elapsed();
    let entry = entry_id(&opened);
    let cancel = CancellationToken::new();
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits {
        max_preview_bytes: 64 * MIB,
        max_preview_compressed_bytes: 65 * MIB,
        ..ArchiveLimits::default()
    };
    assert!(matches!(
        preview_zip_entry(
            &opened.source,
            opened.source.record(entry).unwrap(),
            entry,
            &policy,
            &limits,
            &cancel
        ),
        Err(ArchiveError::LimitExceeded(_))
    ));

    let opened_read = opened.source.opened_read;
    let first_request = Instant::now();
    let (ranges, index_reads) =
        StoredZipRange::open(Arc::new(opened.source), entry, &policy, &limits, &cancel)
            .unwrap()
            .expect("direct Stored view");
    let (page, first_range_reads) = sample(&ranges, 0, &limits, &cancel).unwrap();
    let first_request_time = first_request.elapsed();
    assert_eq!(page.len(), WINDOW);
    assert!(page.starts_with(b"Block 0000\n"));
    assert_eq!(first_range_reads, WINDOW as u64);

    let seeks = Instant::now();
    let mut range_reads = first_range_reads;
    for (offset, start) in [
        (48 * MIB, b"Block 0048\n"),
        (95 * MIB, b"Block 0095\n"),
        (0, b"Block 0000\n"),
    ] {
        let (page, physically_read) = sample(&ranges, offset, &limits, &cancel).unwrap();
        assert_eq!(page.len(), WINDOW);
        assert!(page.starts_with(start));
        range_reads += physically_read;
    }
    let seek_time = seeks.elapsed();
    assert_eq!(range_reads, 4 * WINDOW as u64);
    assert_eq!(
        sample(&ranges, ranges.size() - 17, &limits, &cancel)
            .unwrap()
            .1,
        17
    );
    assert_eq!(
        sample(&ranges, ranges.size(), &limits, &cancel).unwrap().1,
        0
    );
    assert_eq!(sample(&ranges, u64::MAX, &limits, &cancel).unwrap().1, 0);

    let canceled = CancellationToken::new();
    canceled.cancel();
    assert!(matches!(
        sample(&ranges, 0, &limits, &canceled),
        Err(ArchiveError::Cancelled)
    ));

    println!(
        "{}",
        json!({
            "archive_open_us": open_time.as_micros(),
            "archive_open_bytes_read": opened_read,
            "range_setup_bytes_read": index_reads,
            "first_page_us": (open_time + first_request_time).as_micros(),
            "first_request_us": first_request_time.as_micros(),
            "first_page_state": "partial",
            "first_page_bytes_read": first_range_reads,
            "three_more_windows_us": seek_time.as_micros(),
            "four_windows_bytes_read": range_reads,
            "payload_length": ranges.size(),
        })
    );
}

#[test]
#[ignore = "research replay with external synthetic Stored and Deflated members"]
fn stored_range_rejects_replaced_sources_and_compressed_entries() {
    let archive = generated_archive();
    let scratch = PathBuf::from(
        std::env::var_os("ARCFORGE_PREVIEW_PROBE_ROOT").expect("isolated scratch directory"),
    );
    let deflated = PathBuf::from(
        std::env::var_os("ARCFORGE_PREVIEW_PROBE_DEFLATED").expect("synthetic Deflated ZIP"),
    );
    let session = Session::start(&scratch.join("sessions")).unwrap();
    let folder = session
        .private_folder("range-research", Sensitivity::Sensitive)
        .unwrap();
    let current = folder.path().join("current.zip");
    let replacement = folder.path().join("replacement.zip");
    std::fs::copy(&archive, &current).unwrap();
    std::fs::copy(&archive, &replacement).unwrap();

    let opened = open(&current);
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::default();
    let cancel = CancellationToken::new();
    let entry = entry_id(&opened);
    let no_entries = ArchiveLimits {
        max_entries: 0,
        ..limits.clone()
    };
    let source = Arc::new(opened.source);
    assert!(matches!(
        StoredZipRange::open(Arc::clone(&source), entry, &policy, &no_entries, &cancel),
        Err(ArchiveError::LimitExceeded(_))
    ));
    let (ranges, _) = StoredZipRange::open(source, entry, &policy, &limits, &cancel)
        .unwrap()
        .unwrap();
    assert_eq!(
        sample(&ranges, 0, &limits, &cancel).unwrap().0.len(),
        WINDOW
    );
    std::fs::rename(&current, folder.path().join("previous.zip")).unwrap();
    std::fs::rename(&replacement, &current).unwrap();
    assert!(matches!(
        sample(&ranges, 0, &limits, &cancel),
        Err(ArchiveError::SourceChanged)
    ));
    drop(ranges);
    drop(folder);
    assert!(session.end());

    let deflated_zip = open(&deflated);
    let compressed = entry_id(&deflated_zip);
    assert!(
        StoredZipRange::open(
            Arc::new(deflated_zip.source),
            compressed,
            &policy,
            &limits,
            &cancel
        )
        .unwrap()
        .is_none()
    );
    println!(
        "{}",
        json!({
            "replacement": "rejected",
            "deflate_route": "stream",
            "metadata_limit": "enforced",
            "cleanup": "removed",
        })
    );
}
