//! Opening is user-started: no entry, metadata, read or time limit,
//! progress and Cancel, and a large member index in a temporary file.

use std::collections::BTreeSet;
use std::io::{Seek, SeekFrom, Write};
use std::sync::{Arc, Mutex};

use super::super::super::{
    ArchiveError, ArchiveLimits, CancellationToken, EntryId, ExtractionLimits, ExtractionSelection,
    ExtractionStatus, FilenamePolicy, IntegrityMode, OpenPhase, OpenProgress, OpenProgressSink,
    StreamLimits, TestOutcome, extract_archive, open_archive, open_archive_with_progress,
    preview_entry, test_archive,
};
use super::super::index::{MemberIndex, last_spill_folder_for_tests, spill_at_for_tests};
use super::super::parse::{self, WalkBudget};
use super::fixtures::{Folder, Header, Magic, Raw, open};

/// Spill every index this thread builds while the guard lives.
struct Spilling;

impl Spilling {
    fn at(bytes: u64) -> Self {
        spill_at_for_tests(Some(bytes));
        Self
    }
}

impl Drop for Spilling {
    fn drop(&mut self) {
        spill_at_for_tests(None);
    }
}

fn many_files(count: usize) -> Vec<u8> {
    let mut raw = Raw::default();
    raw.directory(Magic::Ustar, "folder/");
    for index in 0..count {
        raw.file(
            Magic::Ustar,
            &format!("folder/file-{index:05}.txt"),
            format!("content of file {index}\n").as_bytes(),
        );
    }
    raw.end()
}

fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

#[test]
fn a_user_started_open_has_no_entry_limit_and_a_script_can_set_one() {
    let bytes = many_files(40);
    let folder = Folder::new();
    let path = folder.write("many.tar", &bytes);
    let open = |limits: &ArchiveLimits| {
        open_archive(
            &path,
            &FilenamePolicy::default(),
            limits,
            &CancellationToken::new(),
        )
    };
    assert_eq!(
        open(&ArchiveLimits::user_started()).unwrap().entries.len(),
        41
    );
    // A stricter limit, as a script asks for, still applies.
    let strict = ArchiveLimits {
        max_entries: 10,
        ..ArchiveLimits::user_started()
    };
    let error = open(&strict).unwrap_err();
    assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
}

#[test]
fn a_member_index_reads_back_the_same_from_memory_and_from_a_file() {
    let bytes = many_files(40);
    let list = |spill: bool| {
        let _guard = spill.then(|| Spilling::at(1024));
        let folder = Folder::new();
        let path = folder.write("many.tar", &bytes);
        let file = std::fs::File::open(&path).unwrap();
        let length = file.metadata().unwrap().len();
        let mut input = super::super::input::FileInput::new(
            file,
            length,
            super::super::input::ReadBudget {
                max_read: u64::MAX,
                read_limit: "test".into(),
                deadline: None,
                time_limit: "test".into(),
                cancel: CancellationToken::new(),
                memory: crate::archive::DecoderMemory::Available,
                recorded_size: None,
            },
        )
        .unwrap();
        parse::list(
            &mut input,
            WalkBudget {
                max_metadata: u64::MAX,
                max_members: u64::MAX,
            },
            false,
            &mut |_| {},
        )
        .unwrap()
    };
    let memory = list(false);
    let spilled = list(true);
    assert!(!memory.members.spilled());
    assert!(spilled.members.spilled());
    assert_eq!(memory.members.len(), 41);
    assert_eq!(spilled.members.len(), 41);
    let collect = |index: &MemberIndex| {
        let mut found = Vec::new();
        index
            .for_each(|at, member| {
                assert_eq!(at, found.len(), "members come in order");
                found.push((member.name.clone(), member.header_offset, member.header_crc));
                Ok(())
            })
            .unwrap();
        found
    };
    let members = collect(&memory.members);
    assert_eq!(collect(&spilled.members), members);
    // The members held when the index reached its threshold stay in
    // memory and the later ones are read from the file (#563): each reads
    // back by its place, on either side.
    for (at, (name, offset, crc)) in members.iter().enumerate() {
        let member = spilled.members.get(at).unwrap();
        assert_eq!(
            (&member.name, member.header_offset, member.header_crc),
            (name, *offset, *crc),
            "member {at}"
        );
    }
    let last = spilled.members.get(40).unwrap();
    assert_eq!(last.name, b"folder/file-00039.txt");
    assert!(spilled.members.get(41).is_err());
}

/// The metadata revision and the global keys are taken in the listing's
/// pass (#563); a spilled index gives the same as one in memory, raw and
/// compressed.
#[test]
fn a_spilled_listing_has_the_revision_of_one_in_memory() {
    let bytes = many_files(300);
    let folder = Folder::new();
    for (name, data) in [("many.tar", bytes.clone()), ("many.tar.gz", gzip(&bytes))] {
        let path = folder.write(name, &data);
        let in_memory = open(&path).unwrap();
        let spilled = {
            let _guard = Spilling::at(4096);
            let spilled = open(&path).unwrap();
            assert!(last_spill_folder_for_tests().is_some(), "{name} spilled");
            spilled
        };
        assert_eq!(
            spilled.metadata_revision, in_memory.metadata_revision,
            "{name}"
        );
        assert_eq!(spilled.entries.len(), in_memory.entries.len(), "{name}");
        for (left, right) in spilled.entries.iter().zip(&in_memory.entries) {
            assert_eq!(left.name.display, right.name.display, "{name}");
        }
    }
}

#[test]
fn a_spilled_listing_previews_and_extracts_raw_and_compressed() {
    let _guard = Spilling::at(2048);
    let bytes = many_files(200);
    let folder = Folder::new();
    for (name, data) in [("many.tar", bytes.clone()), ("many.tar.gz", gzip(&bytes))] {
        let path = folder.write(name, &data);
        let snapshot = open(&path).unwrap();
        assert_eq!(snapshot.entries.len(), 201, "{name}");
        let last = snapshot
            .entries
            .iter()
            .find(|entry| entry.name.display == "folder/file-00199.txt")
            .unwrap();
        let preview = preview_entry(
            &snapshot,
            last.id,
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap();
        assert_eq!(preview.bytes, b"content of file 199\n", "{name}");
        // A TAR records no checksum of the data, so nothing was checked.
        assert!(!preview.crc32_verified, "{name}");
        let output = folder.path(&format!("{name}-out"));
        let report = extract_archive(
            &snapshot,
            &ExtractionSelection::Entries(vec![last.id]),
            &output,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(report.status, ExtractionStatus::Completed, "{name}");
        assert_eq!(
            std::fs::read(output.join("folder/file-00199.txt")).unwrap(),
            b"content of file 199\n"
        );
    }
}

/// A process ending on a signal removes the private copies it holds, and
/// with them a spilled index's folder, so the CLI can then remove its
/// session folder too.
#[test]
fn a_spilled_index_is_removed_with_the_private_copies() {
    let _guard = Spilling::at(2048);
    let folder = Folder::new();
    let path = folder.write("many.tar", &many_files(200));
    let snapshot = open(&path).unwrap();
    let spill = last_spill_folder_for_tests().expect("the index moved to a file");
    // A TAR inside an encrypted archive is read from a decrypted copy, so
    // its index folder is always marked sensitive (#458).
    let record: serde_json::Value =
        serde_json::from_slice(&std::fs::read(spill.join("work.json")).unwrap()).unwrap();
    assert_eq!(record["sensitive"], true, "{record}");
    assert!(
        super::super::super::source::remove_listed_at(&spill),
        "the index folder was not listed"
    );
    // Unix removes the folder at once, and the document reads its index
    // through the open handle. Windows keeps a folder whose file is open,
    // and offers it after the process ends.
    if cfg!(unix) {
        assert!(!spill.exists(), "the index folder was left");
        let last = snapshot.entries.last().unwrap();
        let preview = preview_entry(
            &snapshot,
            last.id,
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap();
        assert_eq!(preview.bytes, b"content of file 199\n");
    }
}

#[test]
fn opening_reports_progress_and_stops_when_canceled() {
    let bytes = gzip(&many_files(3000));
    let folder = Folder::new();
    let path = folder.write("many.tgz", &bytes);
    let samples: Arc<Mutex<Vec<OpenProgress>>> = Arc::default();
    let sink = {
        let samples = Arc::clone(&samples);
        OpenProgressSink::new(move |sample| samples.lock().unwrap().push(sample))
    };
    let snapshot = open_archive_with_progress(
        &path,
        &FilenamePolicy::default(),
        &ArchiveLimits::user_started(),
        &CancellationToken::new(),
        None,
        &sink,
    )
    .unwrap();
    assert_eq!(snapshot.entries.len(), 3001);
    let samples = samples.lock().unwrap();
    // The headers, by how far into the compressed file the reading is and
    // the members found, then the names.
    let reading: Vec<_> = samples
        .iter()
        .filter(|sample| sample.phase == OpenPhase::Reading)
        .collect();
    let last = reading.last().unwrap();
    assert_eq!(last.total_bytes, Some(bytes.len() as u64));
    assert_eq!(last.bytes, bytes.len() as u64);
    assert_eq!(last.entries, 3001);
    assert!(
        reading
            .windows(2)
            .all(|pair| pair[0].bytes <= pair[1].bytes)
    );
    assert_eq!(
        samples.last().copied(),
        Some(OpenProgress::entries(OpenPhase::Listing, 3001, Some(3001)))
    );
    drop(samples);

    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    let error = open_archive_with_progress(
        &path,
        &FilenamePolicy::default(),
        &ArchiveLimits::user_started(),
        &cancel,
        None,
        &OpenProgressSink::new(move |_| stop.cancel()),
    )
    .unwrap_err();
    assert!(
        matches!(error, ArchiveError::Cancelled),
        "the interrupted open must report cancellation"
    );
}

/// The zeros after the end marker are read to the end of the file (#543):
/// progress goes on through them, and Cancel stops the check there.
#[test]
fn checking_a_long_tail_of_zeros_reports_progress_and_stops_when_canceled() {
    use super::super::input::{FileInput, ReadBudget};

    let folder = Folder::new();
    let path = folder.write("tail.bin", b"");
    let (after, rest) = (512, 16 << 20);
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .unwrap();
    file.set_len(after + rest).unwrap();
    let input = |cancel: &CancellationToken| {
        FileInput::new(
            file.try_clone().unwrap(),
            after + rest,
            ReadBudget {
                max_read: u64::MAX,
                read_limit: "read".into(),
                deadline: None,
                time_limit: "time".into(),
                cancel: cancel.clone(),
                memory: crate::archive::DecoderMemory::Available,
                recorded_size: None,
            },
        )
        .unwrap()
    };

    let mut reports = Vec::new();
    let zeros = super::super::zeros_to_end(
        &mut input(&CancellationToken::new()),
        (after, rest),
        7,
        &mut |at| reports.push((at.source, at.members)),
    )
    .unwrap();
    assert!(zeros);
    let step = 4 << 20;
    assert_eq!(
        reports,
        (1..=4)
            .map(|piece| (after + piece * step, 7))
            .collect::<Vec<_>>()
    );

    let cancel = CancellationToken::new();
    let mut reads = input(&cancel);
    let error = super::super::zeros_to_end(&mut reads, (after, rest), 7, &mut |_| {
        cancel.cancel();
    })
    .unwrap_err();
    assert!(matches!(error, ArchiveError::Cancelled), "{error:?}");
    assert_eq!(reads.bytes_read(), step);
}

#[test]
fn a_spilled_index_lives_in_a_session_folder_and_goes_with_the_document() {
    let _guard = Spilling::at(2048);
    let bytes = many_files(200);
    let folder = Folder::new();
    for (name, data) in [("many.tar", bytes.clone()), ("many.tar.gz", gzip(&bytes))] {
        let path = folder.write(name, &data);
        let snapshot = open(&path).unwrap();
        let spill = last_spill_folder_for_tests().expect("the index moved to a file");
        let session = super::super::super::temporary::process_session().unwrap();
        assert!(spill.starts_with(session.path()), "{name}: {spill:?}");
        drop(session);
        let record = std::fs::read_to_string(spill.join("work.json")).unwrap();
        assert!(record.contains("tar-index"), "{name}: {record}");
        // Unix keeps the file only through its open handle; Windows deletes
        // it when the handle closes.
        assert_eq!(spill.join("data").exists(), cfg!(windows), "{name}");
        drop(snapshot);
        assert!(!spill.exists(), "{name}: the folder outlived the document");
        let opened = spill;

        // A canceled open removes it too.
        let cancel = CancellationToken::new();
        let stop = cancel.clone();
        let error = open_archive_with_progress(
            &path,
            &FilenamePolicy::default(),
            &ArchiveLimits::user_started(),
            &cancel,
            None,
            &OpenProgressSink::new(move |sample| {
                // The headers are read, so the index is in its file.
                if sample.entries >= 200 {
                    stop.cancel();
                }
            }),
        )
        .unwrap_err();
        assert!(
            matches!(error, ArchiveError::Cancelled),
            "{name}: the canceled open must report cancellation"
        );
        let spill = last_spill_folder_for_tests().expect("the index moved to a file");
        assert_ne!(spill, opened, "{name}: the canceled open spilled too");
        assert!(
            !spill.exists(),
            "{name}: the folder outlived a canceled open"
        );
    }
}

/// A test has no read allowance of its own (#543). A hard link reads the
/// data of the file it names, so a test of the links alone, without the
/// file, reads the file once for each link. Under the former allowance,
/// four times the archive's length plus 8 GiB, a test of 14 links to a
/// 1 GiB file stopped incomplete before the last links; it now reads them
/// all. The 1 GiB is a hole in a sparse file, so the archive takes almost
/// no disk, and reading the hole back takes a few seconds; on macOS the
/// test held 19 MB.
#[test]
#[cfg_attr(
    windows,
    ignore = "NTFS writes the 1 GiB hole of a file without the sparse flag"
)]
fn a_test_of_many_hard_links_to_one_large_file_has_no_read_limit() {
    const FILE: u64 = 1 << 30;
    const LINKS: usize = 14;
    let folder = Folder::new();
    let path = folder.path("links.tar");
    {
        let mut file = std::fs::File::create(&path).unwrap();
        file.write_all(&Header::new(Magic::Ustar, b"large.bin", b'0', FILE).block)
            .unwrap();
        file.seek(SeekFrom::Current(FILE as i64)).unwrap();
        let mut raw = Raw::default();
        for index in 0..LINKS {
            raw.link(b'1', &format!("link-{index:02}"), "large.bin");
        }
        file.write_all(&raw.end()).unwrap();
    }
    let length = std::fs::metadata(&path).unwrap().len();
    let snapshot = open(&path).unwrap();
    let links: BTreeSet<EntryId> = snapshot
        .entries
        .iter()
        .filter(|entry| entry.name.display.starts_with("link-"))
        .map(|entry| entry.id)
        .collect();
    assert_eq!(links.len(), LINKS);
    let test = |limits: &StreamLimits| {
        test_archive(
            &snapshot,
            &links,
            IntegrityMode::Test,
            limits,
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap()
    };

    let former = StreamLimits {
        max_read_bytes: length * 4 + (8 << 30),
        ..StreamLimits::user_started()
    };
    let stopped = test(&former);
    assert_eq!(stopped.outcome, TestOutcome::Incomplete, "{stopped:?}");
    assert!(stopped.not_tested > 0);

    let report = test(&StreamLimits::user_started());
    assert_eq!(report.stopped, None);
    assert_eq!(report.not_tested, 0);
    assert_eq!(
        report.outcome,
        TestOutcome::Unverified,
        "TAR records no checksum"
    );
    assert!(
        report.bytes_read >= LINKS as u64 * FILE,
        "{}",
        report.bytes_read
    );
}

/// A raw TAR read through to an offset takes more than each read asks
/// for, but gives the same bytes, never reads past that offset or the read
/// budget, reads the file again after a seek, and still sees a file cut
/// short.
#[test]
fn reading_through_gives_the_same_bytes_within_the_budget() {
    use super::super::input::{FileInput, ReadBudget, TarInput};
    use super::read::noise;

    let bytes = noise(700 * 1024, 5);
    let folder = Folder::new();
    let path = folder.write("run.bin", &bytes);
    let input = |max_read: u64| {
        FileInput::new(
            std::fs::File::open(&path).unwrap(),
            bytes.len() as u64,
            ReadBudget {
                max_read,
                read_limit: "read".into(),
                deadline: None,
                time_limit: "time".into(),
                cancel: CancellationToken::new(),
                memory: crate::archive::DecoderMemory::Available,
                recorded_size: None,
            },
        )
        .unwrap()
    };
    let read = |input: &mut FileInput, length: usize| {
        let mut out = vec![0; length];
        assert_eq!(input.read_full(&mut out).unwrap(), length);
        out
    };

    // Small and large reads from 100 to 600 KiB, in order.
    let (start, end) = (100_usize, 600 * 1024);
    let mut reader = input(u64::MAX);
    reader.seek_to(start as u64).unwrap();
    reader.read_through(end as u64);
    let mut got = Vec::new();
    for length in [512, 3, 70_000, 1, 300_000, 512].into_iter().cycle() {
        let length = length.min(end - start - got.len());
        if length == 0 {
            break;
        }
        got.extend(read(&mut reader, length));
    }
    assert_eq!(got, bytes[start..end]);
    // Nothing after the run was read ahead.
    assert!(reader.bytes_read() <= (end - start) as u64);
    // Back into what was read, and on past the end, the bytes still match.
    reader.seek_to(start as u64 + 10).unwrap();
    assert_eq!(read(&mut reader, 20), bytes[start + 10..start + 30]);
    // A seek drops what was read ahead: the file is read again.
    let before = reader.bytes_read();
    reader.seek_to(start as u64 + 40).unwrap();
    assert_eq!(read(&mut reader, 20), bytes[start + 40..start + 60]);
    assert_eq!(reader.bytes_read(), before + 20);
    reader.seek_to(650 * 1024).unwrap();
    assert_eq!(
        read(&mut reader, 1000),
        bytes[650 * 1024..650 * 1024 + 1000]
    );

    // A budget of exactly the bytes asked for is enough, although the run
    // goes on.
    let mut reader = input(4096);
    reader.read_through(bytes.len() as u64);
    assert_eq!(read(&mut reader, 4096), bytes[..4096]);
    assert_eq!(reader.bytes_read(), 4096);
    let mut more = [0; 1];
    let error = reader.read(&mut more).unwrap_err();
    assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");

    // A file cut short after the open fails the read that reaches its end.
    let mut reader = input(u64::MAX);
    reader.read_through(bytes.len() as u64);
    std::fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(1000)
        .unwrap();
    assert_eq!(read(&mut reader, 1000), bytes[..1000]);
    let error = reader.read(&mut more).unwrap_err();
    assert_eq!(error, ArchiveError::SourceChanged);
}

#[test]
fn positioned_reads_charge_only_the_selected_header_and_bytes_of_raw_tar() {
    let folder = Folder::new();
    let raw = many_files(200);
    let path = folder.write("plain.tar", &raw);
    let cancel = CancellationToken::new();
    let normal = ArchiveLimits::default();
    let snapshot = open(&path).unwrap();
    let session = snapshot.positioned_reads(&normal, &cancel).unwrap();
    let small = ArchiveLimits {
        max_read_bytes: 512,
        ..normal.clone()
    };
    assert!(session.open(0, &small, &cancel).unwrap().is_none());
    let reader = session.open(200, &small, &cancel).unwrap().unwrap();
    drop(session);
    drop(snapshot);
    let tiny = ArchiveLimits {
        max_read_bytes: 4,
        ..normal.clone()
    };
    assert_eq!(reader.read_at(16, 8, &tiny, &cancel).unwrap(), b"199\n");
    assert_eq!(reader.read_at(1, 4, &tiny, &cancel).unwrap(), b"onte");
    assert!(matches!(
        reader.read_at(0, 5, &tiny, &cancel),
        Err(ArchiveError::LimitExceeded(_))
    ));
    std::fs::rename(&path, folder.path("previous.tar")).unwrap();
    std::fs::write(&path, &raw).unwrap();
    assert_eq!(
        reader.read_at(1, 4, &tiny, &cancel),
        Err(ArchiveError::SourceChanged)
    );
    assert_eq!(
        reader.read_at(u64::MAX, 1, &tiny, &cancel),
        Err(ArchiveError::SourceChanged)
    );
    let compressed = open(&folder.write("archive.tar.gz", &gzip(&raw))).unwrap();
    assert!(
        compressed
            .positioned_reads(&normal, &cancel)
            .unwrap()
            .open(200, &normal, &cancel)
            .unwrap()
            .is_none()
    );
}

#[test]
#[cfg(unix)]
fn positioned_reads_seek_past_four_gibibytes_in_a_raw_tar_without_decoding_a_prefix() {
    const LENGTH: u64 = (1 << 32) + 512;
    let folder = Folder::new();
    let path = folder.path("long.tar");
    {
        let mut file = std::fs::File::create(&path).unwrap();
        file.write_all(&Header::new(Magic::Ustar, b"large.bin", b'0', LENGTH).block)
            .unwrap();
        file.seek(SeekFrom::Start(512 + LENGTH - 4)).unwrap();
        file.write_all(b"tail").unwrap();
        let mut raw = Raw::default();
        raw.link(b'1', "link", "large.bin");
        raw.file(Magic::Ustar, "after", b"data");
        file.write_all(&raw.end()).unwrap();
    }
    let snapshot = open(&path).unwrap();
    let cancel = CancellationToken::new();
    let limits = ArchiveLimits {
        max_read_bytes: 4096,
        ..ArchiveLimits::default()
    };
    let session = snapshot.positioned_reads(&limits, &cancel).unwrap();
    for entry in [0, 1] {
        let reader = session.open(entry, &limits, &cancel).unwrap().unwrap();
        assert_eq!(reader.entry_id(), entry);
        assert_eq!(reader.size(), LENGTH);
        assert_eq!(
            reader.read_at(LENGTH - 4, 9, &limits, &cancel).unwrap(),
            b"tail"
        );
    }
    let after = session.open(2, &limits, &cancel).unwrap().unwrap();
    assert_eq!(after.read_at(0, 4, &limits, &cancel).unwrap(), b"data");
}

#[test]
fn positioned_reads_reject_a_rewritten_tar_even_with_its_modification_time_restored() {
    let folder = Folder::new();
    let mut raw = many_files(1);
    let path = folder.write("plain.tar", &raw);
    let original = std::fs::metadata(&path).unwrap().modified().unwrap();
    let cancel = CancellationToken::new();
    let limits = ArchiveLimits::default();
    let snapshot = open(&path).unwrap();
    let reads = snapshot.positioned_reads(&limits, &cancel).unwrap();
    let reader = reads.open(1, &limits, &cancel).unwrap().unwrap();
    assert_eq!(reader.read_at(0, 7, &limits, &cancel).unwrap(), b"content");
    // Directory and member header occupy one 512-byte block each.
    raw[1024..1031].copy_from_slice(b"changed");
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(&path, raw).unwrap();
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_times(std::fs::FileTimes::new().set_modified(original))
        .unwrap();
    assert_eq!(
        reader.read_at(0, 7, &limits, &cancel),
        Err(ArchiveError::SourceChanged)
    );
    assert_eq!(
        reads.open(0, &limits, &cancel).unwrap_err(),
        ArchiveError::SourceChanged
    );
    assert_eq!(
        snapshot.positioned_reads(&limits, &cancel).unwrap_err(),
        ArchiveError::SourceChanged
    );
}

#[test]
fn decoded_cache_reuses_compressed_tar_members_without_claiming_a_payload_crc() {
    use crate::archive::{CacheLimits, DecodedCache, PreviewRangeIntegrity, StreamTotals};
    let folder = Folder::new();
    let path = folder.write("group.tar.gz", &gzip(&many_files(10)));
    let cancel = CancellationToken::new();
    let normal = ArchiveLimits::default();
    let snapshot = std::sync::Arc::new(open(&path).unwrap());
    let mut cache = DecodedCache::new(
        snapshot,
        CacheLimits {
            max_files: 2,
            max_bytes: 48,
        },
        &normal,
        &cancel,
    )
    .unwrap();
    let limits = crate::archive::StreamLimits::default();
    assert_eq!(
        cache
            .prepare(&[10, 9], &limits, &cancel, &mut |_| {})
            .unwrap()
            .entries,
        2
    );
    let no_read = crate::archive::StreamLimits {
        max_read_bytes: 0,
        ..limits
    };
    assert_eq!(
        cache
            .prepare(&[9, 10], &no_read, &cancel, &mut |_| panic!(
                "unexpected decode"
            ))
            .unwrap(),
        StreamTotals::default()
    );
    let reader = cache.member(10, &cancel).unwrap().unwrap();
    assert_eq!(
        reader.integrity(),
        PreviewRangeIntegrity::CompleteUnverified
    );
    assert_eq!(
        reader.read_at(0, 128, &normal, &cancel).unwrap(),
        b"content of file 9\n"
    );
}

fn mounted_group(
    path: &std::path::Path,
    files: usize,
) -> (
    crate::archive::folder_index::FolderIndex,
    crate::archive::DecodedCache,
) {
    use crate::archive::folder_index::{FolderIndex, FolderPlatform};
    use crate::archive::{CacheLimits, DecodedCache};

    let cancel = CancellationToken::new();
    let snapshot = open(path).unwrap();
    let index = FolderIndex::build(
        &snapshot,
        FolderPlatform::Linux,
        &ExtractionLimits::default(),
        &cancel,
    )
    .unwrap();
    let cache = DecodedCache::for_folder(
        snapshot,
        CacheLimits {
            max_files: files,
            max_bytes: 4096,
        },
        &ArchiveLimits::default(),
        &cancel,
    )
    .unwrap();
    (index, cache)
}

#[test]
fn a_full_temporary_volume_can_still_fit_the_requested_file_alone() {
    use crate::archive::free_space::{FREE_SPACE_RESERVE, test_space};

    let folder = Folder::new();
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "a", b"first")
        .file(Magic::Ustar, "b", &[b'b'; 64])
        .file(Magic::Ustar, "c", b"third");
    let path = folder.write("bounded.tar.gz", &gzip(&raw.end()));
    let (index, mut cache) = mounted_group(&path, 3);
    let cancel = CancellationToken::new();
    let space = test_space::set(FREE_SPACE_RESERVE + 10);
    assert!(matches!(
        cache.prepare(&[0, 1, 2], &StreamLimits::default(), &cancel, &mut |_| {}),
        Err(ArchiveError::SpoolSpace { .. })
    ));
    assert_eq!((cache.files(), cache.bytes()), (0, 0));
    cache
        .prepare_folder_read(&index, index.for_entry(0).unwrap(), &cancel)
        .unwrap();
    assert_eq!((cache.files(), cache.bytes()), (1, 5));
    assert_eq!(
        cache
            .read_at(0, 0, 5, &ArchiveLimits::default(), &cancel)
            .unwrap()
            .unwrap(),
        b"first"
    );
    // Stop reading ahead on this mount, even after space becomes available.
    drop(space);
    cache
        .prepare_folder_read(&index, index.for_entry(1).unwrap(), &cancel)
        .unwrap();
    assert_eq!((cache.files(), cache.bytes()), (2, 69));
    assert!(cache.member(2, &cancel).unwrap().is_none());
}

#[test]
fn progress_counts_the_compressed_tar_before_the_file_but_not_a_seek() {
    let folder = Folder::new();
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "first/large", &[b'a'; 3000]).file(
        Magic::Ustar,
        "second/late",
        b"requested",
    );
    let raw = raw.end();
    let whole = folder.write("plain.tar", &raw);
    let packed = folder.write("packed.tar.gz", &gzip(&raw));
    // The second file's data follows two headers and 3,000 padded bytes.
    let start = 512 + 3072 + 512;
    for (path, total) in [(whole, 9), (packed, start + 9)] {
        let (index, mut cache) = mounted_group(&path, 2);
        let mut last = 0;
        cache
            .prepare_folder_read_with(
                &index,
                index.for_entry(1).unwrap(),
                &StreamLimits::user_started(),
                &CancellationToken::new(),
                &mut |at| {
                    assert_eq!(at.total, total);
                    assert!(at.decoded >= last);
                    last = at.decoded;
                },
            )
            .unwrap();
        assert_eq!(last, total, "{}", path.display());
    }
}

#[test]
fn an_early_file_does_not_wait_for_a_group_that_reaches_a_late_one() {
    use crate::archive::FolderReaders;

    let folder = Folder::new();
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "early", b"first")
        .file(Magic::Ustar, "large", &vec![0; 6 << 20])
        .file(Magic::Ustar, "late", b"third");
    let path = folder.write("group.tar.gz", &gzip(&raw.end()));
    let (index, cache) = mounted_group(&path, 3);
    let readers = FolderReaders::new(cache, 2);
    let read = |entry, progress: &mut dyn FnMut(&[EntryId])| {
        let cancel = CancellationToken::new();
        let item = index.for_entry(entry).unwrap();
        let limits = StreamLimits::user_started();
        let mut progress = |at: crate::archive::FolderReadProgress<'_>| progress(at.entries);
        readers
            .read(&index, item, &limits, &cancel, &mut progress, |cache| {
                cache.read_at(entry, 0, 5, &ArchiveLimits::default(), &cancel)
            })
            .unwrap()
            .unwrap()
            .unwrap()
    };
    let mut early = None;
    let late = read(2, &mut |entries| {
        assert_eq!(entries, [0, 2]);
        early.get_or_insert_with(|| read(0, &mut |_| {}));
    });
    assert_eq!(late, b"third");
    assert_eq!(early.as_deref(), Some(&b"first"[..]));
}

#[test]
fn an_unread_neighbor_is_evicted_before_a_file_the_client_requested() {
    let folder = Folder::new();
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "first/file", b"keep")
        .file(Magic::Ustar, "second/a", b"requested")
        .file(Magic::Ustar, "second/b", b"speculative")
        .file(Magic::Ustar, "third/file", b"next");
    let path = folder.write("groups.tar.gz", &gzip(&raw.end()));
    let (index, mut cache) = mounted_group(&path, 3);
    let cancel = CancellationToken::new();
    cache
        .prepare_folder_read(&index, index.for_entry(0).unwrap(), &cancel)
        .unwrap();
    cache
        .prepare_folder_read(&index, index.for_entry(1).unwrap(), &cancel)
        .unwrap();
    assert_eq!(cache.files(), 3);
    assert!(cache.member(2, &cancel).unwrap().is_some());
    cache
        .prepare_folder_read(&index, index.for_entry(3).unwrap(), &cancel)
        .unwrap();
    assert_eq!(cache.files(), 3);
    assert!(cache.member(2, &cancel).unwrap().is_none());
    for id in [0, 1, 3] {
        assert!(cache.member(id, &cancel).unwrap().is_some());
    }
}

#[test]
fn a_link_an_unrelated_index_or_cancellation_cannot_expand_a_mounted_read() {
    let folder = Folder::new();
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "a", b"one")
        .link(b'1', "link", "a")
        .file(Magic::Ustar, "b", b"two")
        .file(Magic::Ustar, "c", b"three");
    let path = folder.write("links.tar.gz", &gzip(&raw.end()));
    let other = folder.write("unrelated.tar.gz", &gzip(&many_files(10)));
    let (index, mut cache) = mounted_group(&path, 4);
    let (elsewhere, _) = mounted_group(&other, 4);
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert!(matches!(
        cache.prepare_folder_read(&index, index.for_entry(2).unwrap(), &cancel),
        Err(ArchiveError::Cancelled)
    ));
    assert_eq!(cache.files(), 0);
    let cancel = CancellationToken::new();
    cache
        .prepare_folder_read(&index, index.for_entry(0).unwrap(), &cancel)
        .unwrap();
    assert_eq!(cache.files(), 1);
    assert!(matches!(
        cache.prepare_folder_read(&elsewhere, elsewhere.for_entry(2).unwrap(), &cancel),
        Err(ArchiveError::SourceChanged)
    ));
    assert_eq!(cache.files(), 1);
    assert!(cache.member(3, &cancel).unwrap().is_none());
}

#[test]
fn a_mounted_read_cannot_displace_extra_requested_files_to_make_room_for_neighbors() {
    // Constrain the cache by slot count, then by payload bytes alone.
    for (slots, previous) in [(3, 5), (8, 1536)] {
        let folder = Folder::new();
        let mut raw = Raw::default();
        raw.file(Magic::Ustar, "first/file", &vec![1; previous])
            .file(Magic::Ustar, "second/file", &vec![2; previous])
            .file(Magic::Ustar, "third/a", &[3; 1024])
            .file(Magic::Ustar, "third/b", &[4; 512])
            .file(Magic::Ustar, "third/c", &[5; 512]);
        let path = folder.write("busy.tar.gz", &gzip(&raw.end()));
        let (index, mut cache) = mounted_group(&path, slots);
        let cancel = CancellationToken::new();
        for id in 0..3 {
            cache
                .prepare_folder_read(&index, index.for_entry(id).unwrap(), &cancel)
                .unwrap();
        }
        assert_eq!(cache.files(), 3);
        for id in 0..3 {
            assert!(
                cache.member(id, &cancel).unwrap().is_some(),
                "missing {id} with {slots} slots"
            );
        }
        for id in [3, 4] {
            assert!(cache.member(id, &cancel).unwrap().is_none());
        }
    }
}

#[test]
fn reading_a_hard_link_does_not_read_ahead_in_its_targets_directory() {
    let folder = Folder::new();
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "Pictures/a", b"first")
        .file(Magic::Ustar, "Pictures/b", b"second")
        .link(b'1', "Other/shortcut", "Pictures/a");
    let path = folder.write("alias.tar.gz", &gzip(&raw.end()));
    let (index, mut cache) = mounted_group(&path, 4);
    let cancel = CancellationToken::new();
    let alias = index.for_entry(2).unwrap();
    let target = index.item(alias).unwrap().data_entry.unwrap();
    assert_eq!(target, 0);
    cache.prepare_folder_read(&index, alias, &cancel).unwrap();
    assert_eq!(cache.files(), 1);
    assert!(cache.member(1, &cancel).unwrap().is_none());
    assert_eq!(
        cache
            .read_at(target, 0, 5, &ArchiveLimits::default(), &cancel)
            .unwrap()
            .unwrap(),
        b"first"
    );
    cache.clear();
    cache
        .prepare_folder_read(&index, index.for_entry(target).unwrap(), &cancel)
        .unwrap();
    assert_eq!(cache.files(), 2);
    assert!(cache.member(1, &cancel).unwrap().is_some());
}
