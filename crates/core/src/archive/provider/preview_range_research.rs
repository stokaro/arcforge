//! An opt-in #545 experiment using the ZIP adapter's own source checks.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde_json::json;

use super::super::temporary::{Sensitivity, Session};
use super::{
    ArchiveError, ArchiveLimits, BudgetReader, CancellationToken, EntryId, EntryKind,
    FilenamePolicy, OpenProgressSink, OpenedZip, ProviderSource, SourceState, check_session_source,
    encrypted, entry_kind, open_source_reader, pin_data_start, preview_zip_entry, read_zip,
    representation::UTF8_FLAG, validate_descriptor, validate_local, verify_source,
};

const WINDOW: usize = 4096;
const MIB: u64 = 1024 * 1024;
const DESCRIPTOR_FLAG: u16 = 1 << 3;

struct StoredRanges<'a> {
    source: &'a SourceState,
    reader: BudgetReader,
    start: u64,
    length: u64,
}

impl<'a> StoredRanges<'a> {
    fn open(
        source: &'a SourceState,
        entry: EntryId,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<Self, ArchiveError> {
        let record = source.record(entry)?;
        if entry_kind(record) != EntryKind::File
            || encrypted(record)
            || record.method() != 0
            || record.raw.flags() & !(UTF8_FLAG | DESCRIPTOR_FLAG) != 0
        {
            return Err(ArchiveError::Unsupported(
                "positional preview requires a plain Stored ZIP file entry".into(),
            ));
        }
        if !source.recheck_within(limits) {
            return Err(ArchiveError::LimitExceeded(
                "snapshot exceeds operation metadata limits".into(),
            ));
        }
        let mut reader = open_source_reader(source, limits, cancel)?;
        verify_source(&mut reader, source)?;
        let local = validate_local(
            &mut reader,
            record,
            source.footer.directory_offset,
            Some(policy.choice_for(entry)),
        )?;
        let length = local
            .data_end
            .checked_sub(local.data_start)
            .filter(|&length| length == record.raw.size)
            .ok_or_else(|| {
                ArchiveError::InvalidArchive("Stored payload length disagrees".into())
            })?;
        if record.raw.flags() & DESCRIPTOR_FLAG != 0 {
            validate_descriptor(
                &mut reader,
                record,
                local.data_end,
                source.footer.directory_offset,
            )?;
        }
        pin_data_start(record, local.data_start)?;
        check_session_source(&mut reader, source)?;
        Ok(Self {
            source,
            reader,
            start: local.data_start,
            length,
        })
    }

    /// The caller gets a page only after the backing snapshot is checked
    /// again. A successful page carries no whole-entry checksum result.
    fn read(&mut self, offset: u64) -> Result<([u8; WINDOW], usize), ArchiveError> {
        check_session_source(&mut self.reader, self.source)?;
        let mut bytes = [0; WINDOW];
        let count = self.length.saturating_sub(offset).min(WINDOW as u64) as usize;
        if count == 0 {
            return Ok((bytes, 0));
        }
        let start = self
            .start
            .checked_add(offset)
            .ok_or_else(|| ArchiveError::InvalidArchive("Stored range offset overflow".into()))?;
        self.reader.seek(SeekFrom::Start(start))?;
        self.reader.read_exact(&mut bytes[..count])?;
        check_session_source(&mut self.reader, self.source)?;
        Ok((bytes, count))
    }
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

    let first_request = Instant::now();
    let mut ranges = StoredRanges::open(&opened.source, entry, &policy, &limits, &cancel).unwrap();
    let index_reads = ranges.reader.bytes_read();
    let (page, count) = ranges.read(0).unwrap();
    let first_request_time = first_request.elapsed();
    assert_eq!(count, WINDOW);
    assert!(page.starts_with(b"Block 0000\n"));
    let first_range_reads = ranges.reader.bytes_read() - index_reads;
    assert_eq!(first_range_reads, WINDOW as u64);

    let seeks = Instant::now();
    for (offset, start) in [
        (48 * MIB, b"Block 0048\n"),
        (95 * MIB, b"Block 0095\n"),
        (0, b"Block 0000\n"),
    ] {
        let (page, count) = ranges.read(offset).unwrap();
        assert_eq!(count, WINDOW);
        assert!(page.starts_with(start));
    }
    let seek_time = seeks.elapsed();
    let range_reads = ranges.reader.bytes_read() - index_reads;
    assert_eq!(range_reads, 4 * WINDOW as u64);
    assert_eq!(ranges.read(ranges.length - 17).unwrap().1, 17);
    assert_eq!(ranges.read(ranges.length).unwrap().1, 0);
    assert_eq!(ranges.read(u64::MAX).unwrap().1, 0);
    let at_end = ranges.reader.bytes_read();
    assert_eq!(at_end - index_reads, range_reads + 17);

    cancel.cancel();
    assert!(matches!(ranges.read(0), Err(ArchiveError::Cancelled)));
    assert_eq!(ranges.reader.bytes_read(), at_end);

    println!(
        "{}",
        json!({
            "archive_open_us": open_time.as_micros(),
            "archive_open_bytes_read": opened.source.opened_read,
            "range_setup_bytes_read": index_reads,
            "first_page_us": (open_time + first_request_time).as_micros(),
            "first_request_us": first_request_time.as_micros(),
            "first_page_state": "partial",
            "first_page_bytes_read": first_range_reads,
            "three_more_windows_us": seek_time.as_micros(),
            "four_windows_bytes_read": range_reads,
            "payload_length": ranges.length,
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
    assert!(matches!(
        StoredRanges::open(&opened.source, entry, &policy, &no_entries, &cancel),
        Err(ArchiveError::LimitExceeded(_))
    ));
    let mut ranges = StoredRanges::open(&opened.source, entry, &policy, &limits, &cancel).unwrap();
    assert_eq!(ranges.read(0).unwrap().1, WINDOW);
    std::fs::rename(&current, folder.path().join("previous.zip")).unwrap();
    std::fs::rename(&replacement, &current).unwrap();
    assert!(matches!(ranges.read(0), Err(ArchiveError::SourceChanged)));
    drop(ranges);
    drop(opened);
    drop(folder);
    assert!(session.end());

    let deflated_zip = open(&deflated);
    assert!(matches!(
        StoredRanges::open(
            &deflated_zip.source,
            entry_id(&deflated_zip),
            &policy,
            &limits,
            &cancel
        ),
        Err(ArchiveError::Unsupported(_))
    ));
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
