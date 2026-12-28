use super::*;
use crate::archive::folder_index::FolderIndex;
use crate::archive::{FolderReadProgress, FolderReaders};

fn solid_fixture() -> TempArchive {
    fixture(include_str!(
        "../../../../../tests/fixtures/7zip-26.06-solid.hex"
    ))
}

fn fixture(source: &str) -> TempArchive {
    TempArchive::new(&fixture_bytes(source))
}

pub(super) fn fixture_bytes(source: &str) -> Vec<u8> {
    let hex: String = source.split_whitespace().collect();
    (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect()
}

#[test]
fn bcj_preview_charges_filter_lookahead_and_caps_the_solid_prefix() {
    let source = fixture(include_str!(
        "../../../../../tests/fixtures/7zip-26.06-bcj-x86.hex"
    ));
    let snapshot = source.open();
    let cancel = CancellationToken::new();
    let exact_member = ArchiveLimits {
        max_preview_bytes: 4093,
        ..ArchiveLimits::default()
    };
    assert!(matches!(
        preview_entry_payload(&snapshot, 0, &exact_member, &cancel),
        Err(ArchiveError::LimitExceeded(ref limit)) if limit.contains("filter lookahead")
    ));
    let lookahead = ArchiveLimits {
        max_preview_bytes: 4097,
        ..exact_member
    };
    let first = preview_entry_payload(&snapshot, 0, &lookahead, &cancel).unwrap();
    assert_eq!(first.bytes.len(), 4093);
    assert!(first.crc32_verified);

    let exact_block = ArchiveLimits {
        max_preview_bytes: 4093 + 5009,
        ..lookahead
    };
    let second = preview_entry_payload(&snapshot, 1, &exact_block, &cancel).unwrap();
    assert_eq!(second.bytes.len(), 5009);
    assert!(second.crc32_verified);

    let stream_budget = StreamLimits {
        max_total_bytes: exact_block.max_preview_bytes,
        ..StreamLimits::default()
    };
    let mut stream = begin_stream(&snapshot, &stream_budget, &cancel).unwrap();
    stream
        .copy_entry(0, &mut std::io::sink(), &mut |_| {})
        .unwrap();
    stream
        .copy_entry(1, &mut std::io::sink(), &mut |_| {})
        .unwrap();
    assert_eq!(stream.finish().unwrap().bytes_written, 4093 + 5009);
}

#[test]
fn malformed_coder_input_counts_cannot_be_read_as_a_linear_chain() {
    let mut bytes = fixture_bytes(include_str!(
        "../../../../../tests/fixtures/7zip-26.06-bcj-x86.hex"
    ));
    let offset = 32 + u64::from_le_bytes(bytes[12..20].try_into().unwrap()) as usize;
    let header = &bytes[offset..];
    let original = [0x21, 0x21, 1, 3, 4, 3, 3, 1, 3];
    let start = header
        .windows(original.len())
        .position(|window| window == original)
        .unwrap();
    // Same methods, bind indices, and total number of input streams.
    // The codec declares zero inputs and the filter declares two.
    let changed = [0x31, 0x21, 0, 1, 1, 3, 0x14, 3, 3, 1, 3, 2, 1];
    bytes.splice(offset + start..offset + start + original.len(), changed);
    let header = &bytes[offset..];
    let header_size = header.len() as u64;
    let header_crc = crc32fast::hash(header);
    bytes[20..28].copy_from_slice(&header_size.to_le_bytes());
    bytes[28..32].copy_from_slice(&header_crc.to_le_bytes());
    let start_crc = crc32fast::hash(&bytes[12..32]);
    bytes[8..12].copy_from_slice(&start_crc.to_le_bytes());

    let source = TempArchive::new(&bytes);
    let snapshot = source.open();
    assert!(matches!(
        snapshot.check_entry(EntryAccess::Preview, 0),
        Err(ArchiveError::InvalidArchive(ref reason)) if reason.contains("one input stream")
    ));
}

#[test]
fn solid_preview_budgets_the_prefix_it_reads() {
    let source = solid_fixture();
    let snapshot = source.open();
    let limits = ArchiveLimits {
        max_preview_compressed_bytes: 40,
        ..ArchiveLimits::default()
    };
    let cancel = CancellationToken::new();
    let guide = preview_entry_payload(&snapshot, 3, &limits, &cancel).unwrap();
    assert_eq!(guide.text(), Some("ArcForge 7z reference fixture\n"));
    assert!(matches!(
        preview_entry_payload(&snapshot, 4, &limits, &cancel),
        Err(ArchiveError::LimitExceeded(_))
    ));

    let limits = ArchiveLimits {
        max_preview_bytes: 45,
        ..ArchiveLimits::default()
    };
    assert!(matches!(
        preview_entry_payload(&snapshot, 4, &limits, &cancel),
        Err(ArchiveError::LimitExceeded(_))
    ));
}

#[test]
fn consecutive_solid_members_share_one_decoded_prefix() {
    let source = solid_fixture();
    let snapshot = source.open();
    let limits = StreamLimits {
        max_total_bytes: 60,
        ..StreamLimits::default()
    };
    let cancel = CancellationToken::new();
    let mut stream = begin_stream(&snapshot, &limits, &cancel).unwrap();
    stream
        .copy_entry(3, &mut std::io::sink(), &mut |_| {})
        .unwrap();
    stream
        .copy_entry(4, &mut std::io::sink(), &mut |_| {})
        .unwrap();
    let total = stream.finish().unwrap();
    assert_eq!(total.bytes_written, 60);
    assert_eq!(total.entries, 2);
}

/// The entries of [`many_entries`].
const MANY: u32 = 6_000;

/// A 7z of [`MANY`] empty files with long names, whose decoded header is
/// over the 2 MiB a background open allows. Made once for the tests.
fn many_entries() -> &'static [u8] {
    static BYTES: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    BYTES.get_or_init(|| {
        let mut writer =
            sevenz_rust2::ArchiveWriter::new(std::io::Cursor::new(Vec::new())).unwrap();
        for index in 0..MANY {
            let name = format!("{}/{index:05}-{}.txt", "a".repeat(100), "b".repeat(120));
            writer
                .push_archive_entry::<std::io::Empty>(
                    sevenz_rust2::ArchiveEntry::new_file(&name),
                    None,
                )
                .unwrap();
        }
        writer.finish().unwrap().into_inner()
    })
}

/// The open progress a sink passed on, in order.
fn recording() -> (
    OpenProgressSink,
    std::sync::Arc<std::sync::Mutex<Vec<OpenProgress>>>,
) {
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = {
        let seen = std::sync::Arc::clone(&seen);
        OpenProgressSink::new(move |sample| seen.lock().unwrap().push(sample))
    };
    (sink, seen)
}

/// An open the user started has no metadata budget, so a 7z whose header
/// is over the background allowance opens, with progress (#454). A
/// background open says what the header needs and why it stops.
#[test]
fn a_header_over_the_background_budget_opens_when_the_user_starts_it() {
    let file = TempArchive::new(many_entries());
    let count = MANY;
    assert!(matches!(
        open_with_limits(&file.path, &ArchiveLimits::default()),
        Err(ArchiveError::MemoryNeeded {
            needed,
            limit: MemoryLimit::Background { bytes },
        }) if needed > bytes && bytes == 2 * 1024 * 1024
    ));

    let (sink, seen) = recording();
    let snapshot = open_archive_with_progress(
        &file.path,
        &FilenamePolicy::default(),
        &ArchiveLimits::user_started(),
        &CancellationToken::new(),
        None,
        &sink,
    )
    .unwrap();
    assert_eq!(snapshot.capabilities().format.id, "7z");
    assert_eq!(snapshot.entries.len(), count as usize);
    let seen = seen.lock().unwrap();
    assert!(seen.iter().any(|sample| sample.phase == OpenPhase::Reading));
    assert_eq!(
        seen.last(),
        Some(&OpenProgress::entries(
            OpenPhase::Listing,
            u64::from(count),
            Some(u64::from(count))
        ))
    );
}

#[test]
fn canceling_an_open_stops_it_in_every_phase_and_leaves_nothing() {
    let file = TempArchive::new(many_entries());
    for phase in [OpenPhase::Reading, OpenPhase::Listing] {
        let cancel = CancellationToken::new();
        let sink = {
            let cancel = cancel.clone();
            OpenProgressSink::new(move |sample| {
                if sample.phase == phase {
                    cancel.cancel();
                }
            })
        };
        let opened = open_archive_with_progress(
            &file.path,
            &FilenamePolicy::default(),
            &ArchiveLimits::user_started(),
            &cancel,
            None,
            &sink,
        );
        assert!(
            matches!(opened, Err(ArchiveError::Cancelled)),
            "{phase:?}: {opened:?}"
        );
    }
    let left: Vec<_> = fs::read_dir(&file.directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(left, [std::ffi::OsString::from("fixture.zip")]);
}

/// An automatic preview asks `preview_within` first. It answers with the
/// budgets the preview reads under: the earlier members a solid entry
/// decodes, and the header it reads again, which a background open could
/// not hold for an archive the user opened without limits.
#[test]
fn an_automatic_preview_is_held_back_when_its_prefix_or_header_is_over_budget() {
    let source = solid_fixture();
    let snapshot = source.open();
    let cancel = CancellationToken::new();
    let defaults = ArchiveLimits::default();
    assert!(snapshot.preview_within(3, &defaults));
    assert!(snapshot.preview_within(4, &defaults));
    // README.txt decodes Docs/Guide.txt first: 60 bytes in all.
    let small = ArchiveLimits {
        max_preview_bytes: 45,
        ..defaults.clone()
    };
    assert!(snapshot.preview_within(3, &small));
    assert!(!snapshot.preview_within(4, &small));
    assert!(matches!(
        preview_entry_payload(&snapshot, 4, &small, &cancel),
        Err(ArchiveError::LimitExceeded(_))
    ));
    let few = ArchiveLimits {
        max_entries: 1,
        ..defaults
    };
    assert!(!snapshot.preview_within(3, &few));
    assert!(matches!(
        preview_entry_payload(&snapshot, 3, &few, &cancel),
        Err(ArchiveError::LimitExceeded(_))
    ));

    let file = TempArchive::new(many_entries());
    let large = open_with_limits(&file.path, &ArchiveLimits::user_started()).unwrap();
    assert!(!large.preview_within(0, &ArchiveLimits::default()));
    assert!(large.preview_within(0, &ArchiveLimits::user_started()));
}

/// What the parser makes of a header takes several times its size. An
/// automatic preview must not fail on that after it was promised.
#[test]
fn an_automatic_preview_reads_an_archive_of_many_files() {
    let mut writer = sevenz_rust2::ArchiveWriter::new(std::io::Cursor::new(Vec::new())).unwrap();
    writer.set_content_methods(vec![sevenz_rust2::EncoderMethod::COPY.into()]);
    for index in 0..12_000 {
        let name = format!("Photos/Image {index:05}.txt");
        let entry = sevenz_rust2::ArchiveEntry::new_file(&name);
        writer.push_archive_entry(entry, Some(&b"x"[..])).unwrap();
    }
    let source = TempArchive::new(&writer.finish().unwrap().into_inner());
    let defaults = ArchiveLimits::default();
    let snapshot = open_with_limits(&source.path, &ArchiveLimits::user_started()).unwrap();
    assert!(snapshot.preview_within(11_999, &defaults));
    preview_entry_payload(&snapshot, 11_999, &defaults, &CancellationToken::new()).unwrap();
}

/// A script's read limit is one budget for the open and the work after it,
/// so a 7z open says how many bytes of the file it read.
#[test]
fn an_open_says_how_many_bytes_it_read() {
    let source = solid_fixture();
    let snapshot = source.open();
    let opened = snapshot.bytes_read_opening().unwrap();
    // The open reads the start header and the header after the packed
    // data, never the packed data itself. An open through detection also
    // counts what detection read.
    let length = fs::metadata(&source.path).unwrap().len();
    let headers = length - snapshot.compressed_size;
    assert!(opened >= headers, "{opened} of {length}");
    let limited = open_with_limits(
        &source.path,
        &ArchiveLimits {
            max_read_bytes: headers - 1,
            ..ArchiveLimits::user_started()
        },
    );
    assert!(
        matches!(limited, Err(ArchiveError::LimitExceeded(_))),
        "{limited:?}"
    );
}

/// The members before an entry in its solid block are decoded and thrown
/// away. A nested open charges them, so the stream reports them as they
/// go and counts them once for consecutive entries.
#[test]
fn the_solid_prefix_is_reported_and_counted_as_discarded() {
    let source = solid_fixture();
    let snapshot = source.open();
    let limits = StreamLimits::user_started();
    let cancel = CancellationToken::new();
    let alone = |id| {
        let mut reports = Vec::new();
        let mut stream = begin_stream(&snapshot, &limits, &cancel).unwrap();
        let copied = stream
            .copy_entry(id, &mut std::io::sink(), &mut |report| reports.push(report))
            .unwrap();
        (copied.bytes_written, reports, stream.finish().unwrap())
    };
    let (third_size, _, third) = alone(3);
    let (_, reports, fourth) = alone(4);
    assert!(fourth.bytes_discarded > 0);
    assert_eq!(fourth.bytes_discarded, third.bytes_discarded + third_size);
    let first_written = reports
        .iter()
        .position(|report| report.entry_bytes_written > 0)
        .unwrap();
    assert!(first_written > 0, "the prefix is reported first");
    assert!(
        reports[..first_written]
            .iter()
            .all(|report| report.bytes_discarded > 0)
    );
    assert_eq!(
        reports.last().unwrap().bytes_discarded,
        fourth.bytes_discarded
    );

    let mut stream = begin_stream(&snapshot, &limits, &cancel).unwrap();
    for id in [3, 4] {
        stream
            .copy_entry(id, &mut std::io::sink(), &mut |_| {})
            .unwrap();
    }
    assert_eq!(
        stream.finish().unwrap().bytes_discarded,
        third.bytes_discarded
    );
}

/// A 7z of `entries`, solid with LZMA2, as the bundled writer makes it.
pub(super) fn sevenz_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = sevenz_rust2::ArchiveWriter::new(std::io::Cursor::new(Vec::new())).unwrap();
    let files = entries
        .iter()
        .map(|(name, _)| sevenz_rust2::ArchiveEntry::new_file(name))
        .collect();
    let readers = entries
        .iter()
        .map(|(_, bytes)| sevenz_rust2::SourceReader::new(*bytes))
        .collect();
    writer.push_archive_entries(files, readers).unwrap();
    writer.finish().unwrap().into_inner()
}

/// A nested open of `entry` of `parent` with `choice`, as `--inner` does.
fn nested(
    parent: &ArchiveSnapshot,
    entry: EntryId,
    budget: &TraversalBudget,
    choice: Option<&str>,
) -> Result<ArchiveSnapshot, ArchiveError> {
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::user_started();
    let mut request = OpenRequest::new(&policy, &limits, budget);
    request.open_as = choice;
    builtin_registry().open_nested(parent, entry, &request)
}

/// A 7z opens from an entry of a ZIP through a private copy, named by its
/// format or not at all, and a ZIP opens from a member of a solid 7z: the
/// members before it in the block are decoded, discarded and charged to
/// the traversal.
#[test]
fn a_7z_opens_inside_a_zip_and_a_zip_inside_a_solid_7z() {
    let inner = sevenz_of(&[("Docs/Guide.txt", b"nested 7z\n")]);
    let outer = zip_fixture(&[EntryFixture::stored(b"inner.7z", &inner)], b"");
    let file = TempArchive::new(&outer.bytes);
    let parent = file.open();
    for choice in [None, Some("7z"), Some("7Z")] {
        let budget = TraversalBudget::new(TraversalLimits::default(), &CancellationToken::new());
        let child = nested(&parent, 0, &budget, choice).unwrap();
        assert_eq!(child.capabilities().format.id, "7z", "{choice:?}");
        assert!(child.location.as_ref().unwrap().is_nested());
        assert_eq!(child.entries[0].name.display, "Docs/Guide.txt");
        assert_eq!(preview(&child, 0).bytes, b"nested 7z\n");
    }

    let padding = vec![b'p'; 100_000];
    let zip = zip_fixture(&[EntryFixture::stored(b"a.txt", b"alpha\n")], b"");
    let outer = sevenz_of(&[("padding.bin", &padding), ("inner.zip", &zip.bytes)]);
    let file = TempArchive::new(&outer);
    let parent = file.open();
    let decoded = (padding.len() + zip.bytes.len()) as u64;
    let limits = TraversalLimits {
        max_decoded_bytes: decoded,
        max_temp_bytes: zip.bytes.len() as u64,
        ..TraversalLimits::default()
    };
    let denied = TraversalBudget::new(
        TraversalLimits {
            max_decoded_bytes: decoded - 1,
            ..limits.clone()
        },
        &CancellationToken::new(),
    );
    assert!(matches!(
        nested(&parent, 1, &denied, None),
        Err(ArchiveError::LimitExceeded(_))
    ));
    assert_eq!(denied.usage().temp_bytes, 0);
    let budget = TraversalBudget::new(limits, &CancellationToken::new());
    let child = nested(&parent, 1, &budget, None).unwrap();
    assert_eq!(child.capabilities().format.id, "zip");
    assert_eq!(child.entries[0].name.display, "a.txt");
    assert_eq!(budget.usage().decoded_bytes, decoded);
    assert_eq!(budget.usage().peak_temp_bytes, zip.bytes.len() as u64);
}

/// Opening an entry of a solid 7z as an archive, as `--inner` does,
/// reports the members decoded before it in its block apart from the
/// entry's bytes, and before them; a preview of it does too, of the sizes
/// the header records for those members (#564).
#[test]
fn an_entry_of_a_solid_block_reports_the_members_decoded_before_it() {
    use std::sync::{Arc, Mutex};
    let padding = vec![b'p'; 4 << 20];
    let prefix = padding.len() as u64;
    let zip = zip_fixture(&[EntryFixture::stored(b"a.txt", b"alpha\n")], b"");
    let size = zip.bytes.len() as u64;
    let outer = sevenz_of(&[("padding.bin", &padding), ("inner.zip", &zip.bytes)]);
    let file = TempArchive::new(&outer);
    let parent = file.open();
    let samples: Arc<Mutex<Vec<OpenProgress>>> = Arc::default();
    let sink = {
        let samples = Arc::clone(&samples);
        OpenProgressSink::every_report(move |sample| samples.lock().unwrap().push(sample))
    };
    let copying = || -> Vec<OpenProgress> {
        std::mem::take(&mut *samples.lock().unwrap())
            .into_iter()
            .filter(|sample| sample.phase == OpenPhase::Copying)
            .collect()
    };
    let before_the_entry = |reports: &[OpenProgress]| -> usize {
        let first_written = reports
            .iter()
            .position(|sample| sample.bytes > 0)
            .unwrap_or_else(|| panic!("nothing of the entry: {reports:?}"));
        let before = &reports[..first_written];
        assert!(
            before
                .windows(2)
                .all(|pair| pair[0].decoded_bytes <= pair[1].decoded_bytes),
            "{before:?}"
        );
        assert_eq!(
            before.last().map(|sample| sample.decoded_bytes),
            Some(prefix)
        );
        let last = reports.last().unwrap();
        assert_eq!((last.bytes, last.decoded_bytes), (size, prefix), "{last:?}");
        assert!(
            reports
                .iter()
                .all(|sample| sample.total_bytes == Some(size))
        );
        first_written
    };

    let budget = TraversalBudget::new(TraversalLimits::default(), &CancellationToken::new());
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::user_started();
    let mut request = OpenRequest::new(&policy, &limits, &budget);
    request.progress = sink.clone();
    let child = builtin_registry()
        .open_nested(&parent, 1, &request)
        .unwrap();
    assert_eq!(child.entries[0].name.display, "a.txt");
    let reports = copying();
    // The block decodes in 64 KiB chunks, each reported.
    assert!(before_the_entry(&reports) >= 16, "{reports:?}");
    assert!(
        reports
            .iter()
            .all(|sample| sample.total_decoded_bytes.is_none())
    );

    // A preview's size limit holds the prefix too.
    let preview_limits = ArchiveLimits {
        max_preview_bytes: 2 * prefix,
        ..ArchiveLimits::user_started()
    };
    let payload = preview_entry_payload_with_progress(
        &parent,
        1,
        &preview_limits,
        &CancellationToken::new(),
        &sink,
    )
    .unwrap();
    assert_eq!(payload.bytes.as_slice(), zip.bytes.as_slice());
    let reports = copying();
    assert!(before_the_entry(&reports) >= 16, "{reports:?}");
    assert!(
        reports
            .iter()
            .all(|sample| sample.total_decoded_bytes == Some(prefix))
    );
}

/// A failed 7z attempt is charged what it read, not one pass of its file,
/// so under a script's read limit the rest of the budget is left (#458):
/// a stored 7z of 2 MiB whose header is damaged reads its start header
/// and its header at the end, and nothing between them.
#[test]
fn a_failed_7z_attempt_is_charged_what_it_read() {
    let payload: Vec<u8> = (0..2_u32 << 20)
        .map(|index| (index.wrapping_mul(2_654_435_761) >> 24) as u8)
        .collect();
    let mut writer = sevenz_rust2::ArchiveWriter::new(std::io::Cursor::new(Vec::new())).unwrap();
    writer.set_content_methods(vec![sevenz_rust2::EncoderConfiguration::new(
        sevenz_rust2::EncoderMethod::COPY,
    )]);
    writer
        .push_archive_entry(
            sevenz_rust2::ArchiveEntry::new_file("payload.bin"),
            Some(payload.as_slice()),
        )
        .unwrap();
    let mut bytes = writer.finish().unwrap().into_inner();
    let last = bytes.len() - 1;
    bytes[last] ^= 0xff;
    let file = TempArchive::new(&bytes);
    let budget = TraversalBudget::new(
        TraversalLimits {
            max_read_bytes: 10_000_000,
            ..TraversalLimits::default()
        },
        &CancellationToken::new(),
    );
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::user_started();
    let request = OpenRequest::new(&policy, &limits, &budget);
    assert!(
        builtin_registry()
            .open_request(&file.path, &request)
            .is_err()
    );
    let read = budget.usage().read_bytes;
    assert!(read < 256 * 1024, "{read}");
}

/// 7-Zip writes a volume set as numbered byte splits of one archive,
/// name.7z.001 on, so such a split opens from any part as the 7z its parts
/// make, and its members read as they do from the joined archive (#84).
#[test]
fn a_7z_split_into_numbered_parts_opens_from_any_part() {
    let padding = vec![b'p'; 40_000];
    let bytes = sevenz_of(&[("padding.bin", &padding), ("Docs/Guide.txt", b"split 7z\n")]);
    let source = TempArchive::new(&bytes);
    let folder = source.directory.join("parts");
    std::fs::create_dir(&folder).unwrap();
    let cancel = CancellationToken::new();
    let report = split_file(
        &source.path,
        &folder.join("Notes.7z"),
        (bytes.len() as u64).div_ceil(3),
        &cancel,
        &crate::archive::WorkProgressSink::default(),
    )
    .unwrap();
    let parts: Vec<std::path::PathBuf> = report.written.iter().map(Into::into).collect();
    let names: Vec<_> = parts
        .iter()
        .map(|part| part.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["Notes.7z.001", "Notes.7z.002", "Notes.7z.003"]);
    for part in &parts {
        let joined = open_archive(
            part,
            &FilenamePolicy::default(),
            &ArchiveLimits::user_started(),
            &cancel,
        )
        .unwrap();
        assert_eq!(joined.capabilities().format.id, "7z", "{}", part.display());
        let listed: Vec<_> = joined
            .entries
            .iter()
            .map(|entry| entry.name.display.as_str())
            .collect();
        assert_eq!(
            listed,
            ["padding.bin", "Docs/Guide.txt"],
            "{}",
            part.display()
        );
        assert_eq!(preview(&joined, 1).bytes, b"split 7z\n");
    }
}

/// A 7z session reopens its archive for a preview without waiting on a
/// FIFO put at its path: the preview is refused as a changed source at
/// once (#84).
#[cfg(unix)]
#[test]
fn a_fifo_put_at_the_archive_path_is_never_waited_on() {
    let file = solid_fixture();
    let snapshot = file.open();
    std::fs::remove_file(&file.path).unwrap();
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&file.path)
            .status()
            .unwrap()
            .success()
    );
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let preview = preview_entry_payload(
            &snapshot,
            3,
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        );
        let _ = sender.send(preview.map(|_| ()));
    });
    let preview = receiver
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("the preview waited on the FIFO");
    assert!(
        matches!(preview, Err(ArchiveError::SourceChanged)),
        "{preview:?}"
    );
}

/// `bytes` with the start header's CRC-32s written again after a change to
/// the next header.
pub(super) fn with_start_header_crcs(mut bytes: Vec<u8>) -> Vec<u8> {
    let offset =
        32 + usize::try_from(u64::from_le_bytes(bytes[12..20].try_into().unwrap())).unwrap();
    let size = usize::try_from(u64::from_le_bytes(bytes[20..28].try_into().unwrap())).unwrap();
    let crc = crc32fast::hash(&bytes[offset..offset + size]);
    bytes[28..32].copy_from_slice(&crc.to_le_bytes());
    let start = crc32fast::hash(&bytes[12..32]);
    bytes[8..12].copy_from_slice(&start.to_le_bytes());
    bytes
}

pub(super) fn next_header(bytes: &[u8]) -> usize {
    32 + usize::try_from(u64::from_le_bytes(bytes[12..20].try_into().unwrap())).unwrap()
}

/// A 7z block's window never holds more than the block decodes, so a
/// dictionary declared far past its data, as `7z -md=1536m` writes for a
/// small file, takes only the data's memory: the block decodes with
/// 256 KiB allowed, where its 1536 MiB dictionary would be refused.
#[test]
fn a_7z_dictionary_larger_than_its_data_takes_only_the_data() {
    let text = "a 7z block whose dictionary is far larger than its data\n".repeat(64);
    let mut bytes = sevenz_of(&[("notes.txt", text.as_bytes())]);
    let offset = next_header(&bytes);
    // The bundled writer stores a header this small as it is.
    assert_eq!(bytes[offset], 0x01);
    // The LZMA2 coder: flags with its ID's length and properties, the ID,
    // one byte of properties, and the dictionary's code; 37 is 1536 MiB.
    let at = bytes[offset..]
        .windows(3)
        .position(|window| window == [0x21, 0x21, 0x01])
        .unwrap()
        + offset
        + 3;
    bytes[at] = 37;
    let file = TempArchive::new(&with_start_header_crcs(bytes));
    let limits = ArchiveLimits {
        decoder_memory: DecoderMemory::Allowed(256 * 1024),
        ..ArchiveLimits::user_started()
    };
    let snapshot = open_with_limits(&file.path, &limits).unwrap();
    let cancel = CancellationToken::new();
    let preview = preview_entry_payload(&snapshot, 0, &limits, &cancel).unwrap();
    assert_eq!(preview.text(), Some(text.as_str()));
    // The bound still holds for a block that needs more. It needs a
    // window of 4 KiB for its 3,648 bytes, the decoder's literal tables
    // and its state.
    let limits = ArchiveLimits {
        decoder_memory: DecoderMemory::Allowed(1024),
        ..ArchiveLimits::user_started()
    };
    assert_eq!(
        preview_entry_payload(&snapshot, 0, &limits, &cancel).unwrap_err(),
        ArchiveError::MemoryNeeded {
            needed: 4096 + 24 * 1024 + 40 * 1024,
            limit: MemoryLimit::Allowed { bytes: 1024 },
        }
    );
}

/// Checking a selection's memory measures the memory available once, not
/// once for each entry: the entries of one block share one figure. The
/// block's size is written as 1 GiB and its dictionary as 1536 MiB, so its
/// need is past what is taken without measuring.
#[test]
fn a_7z_selection_measures_the_memory_available_once() {
    let mut bytes = sevenz_of(&[
        ("a.txt", &[b'a'; 100]),
        ("b.txt", &[b'b'; 100]),
        ("c.txt", &[b'c'; 100]),
    ]);
    let offset = next_header(&bytes);
    assert_eq!(bytes[offset], 0x01);
    let at = bytes[offset..]
        .windows(3)
        .position(|window| window == [0x21, 0x21, 0x01])
        .unwrap()
        + offset
        + 3;
    bytes[at] = 37;
    // kCodersUnpackSize, then 300 in two bytes; 1 GiB takes five.
    let at = bytes[offset..]
        .windows(3)
        .position(|window| window == [0x0c, 0x81, 0x2c])
        .unwrap()
        + offset
        + 1;
    bytes.splice(at..at + 2, [0xf0, 0, 0, 0, 0x40]);
    let size = u64::from_le_bytes(bytes[20..28].try_into().unwrap()) + 3;
    bytes[20..28].copy_from_slice(&size.to_le_bytes());
    let file = TempArchive::new(&with_start_header_crcs(bytes));
    let snapshot = open_with_limits(&file.path, &ArchiveLimits::user_started()).unwrap();
    let _available = super::super::memory::test_memory::set(4 << 30);
    let limits = StreamLimits {
        decoder_memory: DecoderMemory::Available,
        ..StreamLimits::user_started()
    };
    let cancel = CancellationToken::new();
    // Reading the header again takes the allowance for its parser.
    let mut stream = begin_stream(&snapshot, &limits, &cancel).unwrap();
    let before = super::super::memory::test_memory::measured();
    stream.preflight_entries(&mut (0..3)).unwrap();
    assert_eq!(super::super::memory::test_memory::measured() - before, 1);
}

/// Keep the former 128 MiB boundary covered with a real encoded header.
#[test]
#[ignore = "generates a 7z archive with over 128 MiB of decoded names"]
fn a_7z_header_over_128_mib_opens_without_a_fixed_limit() {
    use crate::archive::memory::DecoderMemory;

    const OLD_LIMIT: u64 = 128 * 1024 * 1024;
    const FILES: usize = 70_000;
    let prefix = format!("{}/", "archive".repeat(17)).repeat(8);
    let name = |index| format!("{prefix}entry-{index:05}.txt");
    assert!((FILES * name(0).encode_utf16().count() * 2) as u64 > OLD_LIMIT);

    let mut archive = TempArchive::new(&[]);
    archive.path.set_extension("7z");
    let mut writer =
        sevenz_rust2::ArchiveWriter::new(fs::File::create(&archive.path).unwrap()).unwrap();
    for index in 0..FILES {
        writer
            .push_archive_entry::<std::io::Empty>(
                sevenz_rust2::ArchiveEntry::new_file(&name(index)),
                None,
            )
            .unwrap();
    }
    drop(writer.finish().unwrap());

    let limits = ArchiveLimits {
        decoder_memory: DecoderMemory::Allowed(OLD_LIMIT),
        ..ArchiveLimits::user_started()
    };
    let refused = open_with_limits(&archive.path, &limits).unwrap_err();
    assert!(
        matches!(
            refused,
            ArchiveError::MemoryNeeded {
                needed,
                limit: MemoryLimit::Allowed { bytes: OLD_LIMIT },
            } if needed > OLD_LIMIT
        ),
        "{refused:?}"
    );

    let snapshot = open_with_limits(&archive.path, &ArchiveLimits::user_started()).unwrap();
    assert_eq!(snapshot.entries.len(), FILES);
    assert_eq!(snapshot.entries[0].name.display, name(0));
    assert_eq!(snapshot.entries[FILES - 1].name.display, name(FILES - 1));
}

#[test]
fn a_7z_header_keeps_the_stricter_of_metadata_and_decoder_limits() {
    use crate::archive::memory::DecoderMemory;

    const DECODER_BYTES: u64 = 64 * 1024;
    for decoder_memory in [
        DecoderMemory::Allowed(DECODER_BYTES),
        DecoderMemory::Background(DECODER_BYTES),
    ] {
        let limits = ArchiveLimits {
            decoder_memory,
            ..ArchiveLimits::default()
        };
        assert_eq!(super::super::sevenz::header_memory(&limits), decoder_memory);
    }

    const METADATA_BYTES: u64 = 32 * 1024;
    let limits = ArchiveLimits {
        max_metadata_bytes: METADATA_BYTES,
        decoder_memory: DecoderMemory::Allowed(DECODER_BYTES),
        ..ArchiveLimits::default()
    };
    assert_eq!(
        super::super::sevenz::header_memory(&limits),
        DecoderMemory::Allowed(METADATA_BYTES)
    );
}

/// What the packed header of the solid fixture takes: its 170 bytes, and an
/// LZMA decoder's 4 KiB window, 12 KiB of literal tables and 40 KiB of state.
const SOLID_HEADER_MEMORY: u64 = 170 + (4 + 12 + 40) * 1024;

/// A packed header is decoded with a dictionary cut to the header's size: a
/// header 7-Zip compressed, declaring a 1536 MiB dictionary, opens within the
/// 2 MiB of a background open.
#[test]
fn a_7z_header_with_a_large_dictionary_opens_within_its_size() {
    let mut bytes = fixture_bytes(include_str!(
        "../../../../../tests/fixtures/7zip-26.06-solid.hex"
    ));
    let count = TempArchive::new(&bytes).open().entries.len();
    let offset = next_header(&bytes);
    // kEncodedHeader, and its LZMA coder: flags, the three-byte ID, five
    // bytes of properties, of which the last four are the dictionary.
    assert_eq!(bytes[offset], 0x17);
    let at = bytes[offset..]
        .windows(5)
        .position(|window| window == [0x23, 0x03, 0x01, 0x01, 0x05])
        .unwrap()
        + offset
        + 6;
    bytes[at..at + 4].copy_from_slice(&(1536_u32 << 20).to_le_bytes());
    let file = TempArchive::new(&with_start_header_crcs(bytes));
    let snapshot = open_with_limits(&file.path, &ArchiveLimits::default()).unwrap();
    assert_eq!(snapshot.entries.len(), count);
    // The decoded header and its decoder are held together, so a bound
    // under their sum names the sum.
    let limits = ArchiveLimits {
        max_central_directory_bytes: 16 * 1024,
        ..ArchiveLimits::default()
    };
    assert_eq!(
        open_with_limits(&file.path, &limits).unwrap_err(),
        ArchiveError::MemoryNeeded {
            needed: SOLID_HEADER_MEMORY,
            limit: MemoryLimit::Background { bytes: 16 * 1024 },
        }
    );
}

// Read the two files from a single cursor even when the file manager
// supplied their ordinals in the opposite order.
#[test]
fn decoded_cache_reads_adjacent_solid_files_once_and_keeps_both() {
    let source = solid_fixture();
    let snapshot = std::sync::Arc::new(source.open());
    let limits = StreamLimits {
        max_total_bytes: 60,
        ..StreamLimits::default()
    };
    let cancel = CancellationToken::new();
    let normal = ArchiveLimits::default();
    let mut store = DecodedCache::new(
        std::sync::Arc::clone(&snapshot),
        CacheLimits {
            max_files: 2,
            max_bytes: 60,
        },
        &normal,
        &cancel,
    )
    .unwrap();
    let copied = store
        .prepare(&[4, 3], &limits, &cancel, &mut |_| {})
        .unwrap();
    assert_eq!((copied.bytes_written, copied.entries), (60, 2));
    assert_eq!(copied.bytes_discarded, 0);
    for id in [4, 3, 4] {
        let expected = preview_entry(&snapshot, id, &normal, &cancel).unwrap();
        let data = store
            .member(id, &cancel)
            .unwrap()
            .unwrap()
            .read_at(0, 200, &normal, &cancel)
            .unwrap();
        assert_eq!(data, expected.bytes);
    }
    let no_read = StreamLimits {
        max_read_bytes: 0,
        ..limits
    };
    assert_eq!(
        store
            .prepare(&[3, 4], &no_read, &cancel, &mut |_| panic!(
                "unexpected decode"
            ))
            .unwrap(),
        StreamTotals::default()
    );
}

#[test]
fn decoded_cache_obeys_a_smaller_decoder_budget_at_start() {
    let source = solid_fixture();
    let snapshot = std::sync::Arc::new(source.open());
    let limits = ArchiveLimits {
        decoder_memory: DecoderMemory::Allowed(16 * 1024),
        ..ArchiveLimits::default()
    };
    let result = DecodedCache::new(
        snapshot,
        CacheLimits {
            max_files: 2,
            max_bytes: 60,
        },
        &limits,
        &CancellationToken::new(),
    );
    assert!(
        matches!(result, Err(ArchiveError::MemoryNeeded {needed, ..}) if needed == SOLID_HEADER_MEMORY)
    );
}

#[test]
fn decoded_cache_obeys_a_smaller_header_budget_during_preparation() {
    let source = solid_fixture();
    let snapshot = std::sync::Arc::new(source.open());
    let cancel = CancellationToken::new();
    let mut store = DecodedCache::new(
        snapshot,
        CacheLimits {
            max_files: 2,
            max_bytes: 60,
        },
        &ArchiveLimits::default(),
        &cancel,
    )
    .unwrap();
    let limits = StreamLimits {
        decoder_memory: DecoderMemory::Allowed(16 * 1024),
        ..StreamLimits::default()
    };
    let result = store.prepare(&[3], &limits, &cancel, &mut |_| {});
    assert!(
        matches!(result, Err(ArchiveError::MemoryNeeded {needed, ..}) if needed == SOLID_HEADER_MEMORY),
        "{result:?}"
    );
    assert_eq!(store.files(), 0);
}

// 7-Zip 26.06, files a ("first") and b ("second"):
// 7zz a -mx=1 -mhc=off -mtm=off -mta=off -mtc=off -mqs=off -mf=off -ms=on -mmt=1 sample.7z a b
fn neighboring_files() -> Vec<u8> {
    fixture_bytes(
        "377abcaf271c00040d345ae90f000000000000004600000000000000e436
         3f1901000a66697273747365636f6e64000104060001090f00070b010001
         212101000c0b00080d0209050a0157ee719269111fb60000050219040000
         00001109006100000062000000150a01002080a4812080a4810000",
    )
}

fn mounted_pair(source: &TempArchive) -> (FolderIndex, DecodedCache) {
    mounted(source, 2)
}

fn mounted(source: &TempArchive, max_files: usize) -> (FolderIndex, DecodedCache) {
    mounted_within(source, max_files, 11)
}

fn mounted_within(
    source: &TempArchive,
    max_files: usize,
    max_bytes: u64,
) -> (FolderIndex, DecodedCache) {
    use crate::archive::folder_index::FolderPlatform;
    let snapshot = source.open();
    let cancel = CancellationToken::new();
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
            max_files,
            max_bytes,
        },
        &ArchiveLimits::default(),
        &cancel,
    )
    .unwrap();
    (index, cache)
}

#[test]
fn a_bad_later_solid_crc_does_not_hide_the_requested_member() {
    let input = damaged_second_file();
    let (index, mut cache) = mounted_pair(&input);
    let cancel = CancellationToken::new();
    let limits = ArchiveLimits::default();
    let mut attempted = Vec::new();
    cache
        .prepare_folder_read_with(
            &index,
            index.for_entry(0).unwrap(),
            &StreamLimits::default(),
            &cancel,
            &mut |at| {
                if attempted.last().map(Vec::as_slice) != Some(at.entries) {
                    attempted.push(at.entries.to_vec());
                }
            },
        )
        .unwrap();
    assert_eq!(attempted, [vec![1, 0], vec![0]]);
    assert_eq!((cache.files(), cache.bytes()), (1, 5));
    assert_eq!(
        cache.read_at(0, 0, 5, &limits, &cancel).unwrap().unwrap(),
        b"first"
    );
    assert!(cache.member(1, &cancel).unwrap().is_none());
    assert!(matches!(
        cache.prepare_folder_read(&index, index.for_entry(1).unwrap(), &cancel),
        Err(ArchiveError::InvalidArchive(_))
    ));
    assert!(cache.member(1, &cancel).unwrap().is_none());
}

#[test]
fn progress_of_a_mounted_read_counts_the_block_before_the_file_and_repeated_work() {
    let limits = StreamLimits::user_started();
    let cancel = CancellationToken::new();
    let input = TempArchive::new(&neighboring_files());
    let (index, mut cache) = mounted_pair(&input);
    let mut seen = Vec::new();
    let second = index.for_entry(1).unwrap();
    cache
        .prepare_folder_read_with(&index, second, &limits, &cancel, &mut |at| {
            seen.push((at.decoded, at.total));
        })
        .unwrap();
    // "first" has to be decoded to reach "second".
    assert!(seen.iter().all(|at| at.1 == 11), "{seen:?}");
    assert!(seen.is_sorted(), "{seen:?}");
    assert_eq!(seen[0].0, 0);
    assert_eq!(seen.last(), Some(&(11, 11)));
    // A copy that is already there takes no work.
    cache
        .prepare_folder_read_with(&index, second, &limits, &cancel, &mut |at| panic!("{at:?}"))
        .unwrap();

    // The damaged neighbor ends the first attempt after 11 bytes. The
    // second one decodes the requested five bytes again.
    let input = damaged_second_file();
    let (index, mut cache) = mounted_pair(&input);
    let mut last = (0, 0);
    cache
        .prepare_folder_read_with(
            &index,
            index.for_entry(0).unwrap(),
            &limits,
            &cancel,
            &mut |at| {
                assert!(at.decoded >= last.0, "{at:?} after {last:?}");
                last = (at.decoded, at.total);
            },
        )
        .unwrap();
    assert_eq!(last, (16, 16));
}

/// The bytes of a small file through a set of folder readers.
fn folder_file(
    readers: &FolderReaders,
    index: &FolderIndex,
    entry: EntryId,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(FolderReadProgress<'_>),
) -> Result<Vec<u8>, ArchiveError> {
    let item = index.for_entry(entry).unwrap();
    let limits = StreamLimits::user_started();
    readers.read_at(index, item, 0, 100, &limits, cancel, progress)
}

#[test]
fn a_file_opens_while_another_reader_decodes_and_after_that_one_gives_up() {
    let input = TempArchive::new(&neighboring_files());
    // Room for a single file leaves no room to read ahead.
    let (index, cache) = mounted(&input, 1);
    let readers = FolderReaders::new(cache, 2);
    let cancel = CancellationToken::new();
    let mut other = None;
    let outcome = folder_file(&readers, &index, 1, &cancel, &mut |at| {
        assert_eq!(at.entries, [1]);
        if other.is_none() {
            let own = CancellationToken::new();
            other = Some(folder_file(&readers, &index, 0, &own, &mut |_| {}));
            cancel.cancel();
        }
    });
    assert_eq!(outcome, Err(ArchiveError::Cancelled));
    assert_eq!(other, Some(Ok(b"first".to_vec())));
    // Nothing of the canceled read stays behind, and both workers are back.
    let mut decoded = 0;
    let again = folder_file(&readers, &index, 1, &CancellationToken::new(), &mut |at| {
        decoded = at.decoded;
    });
    assert_eq!((again, decoded), (Ok(b"second".to_vec()), 11));
}

#[test]
fn a_file_without_room_beside_those_in_use_opens_at_once() {
    let input = TempArchive::new(&neighboring_files());
    // Neither file fits beside the other one, and "second" not even alone.
    let (index, cache) = mounted_within(&input, 1, 5);
    let readers = FolderReaders::new(cache, 2);
    let cancel = CancellationToken::new();
    let mut other = None;
    let second = folder_file(&readers, &index, 1, &cancel, &mut |_| {
        other.get_or_insert_with(|| {
            let cancel = CancellationToken::new();
            folder_file(&readers, &index, 0, &cancel, &mut |_| {})
        });
    });
    assert_eq!(second, Ok(b"second".to_vec()));
    assert_eq!(other, Some(Ok(b"first".to_vec())));
    // There is a place for one file. The later one took it.
    assert_eq!((readers.files(), readers.bytes()), (1, 6));
    assert!(readers.holds(1));
}

fn streamed(
    readers: &FolderReaders,
    index: &FolderIndex,
    entry: EntryId,
    sink: &mut dyn std::io::Write,
) -> Result<(), ArchiveError> {
    let limits = StreamLimits::user_started();
    let cancel = CancellationToken::new();
    let item = index.for_entry(entry).unwrap();
    readers.stream(index, item, &limits, &cancel, &mut |_| {}, sink)
}

/// The two files with a wrong checksum for the second one.
fn damaged_second_file() -> TempArchive {
    let mut bytes = neighboring_files();
    let offset = next_header(&bytes);
    let at = bytes[offset..]
        .windows(4)
        .position(|part| part == crc32fast::hash(b"second").to_le_bytes())
        .unwrap();
    bytes[offset + at] ^= 1;
    TempArchive::new(&with_start_header_crcs(bytes))
}

#[test]
fn a_streamed_file_needs_no_room_and_uses_an_existing_copy_once() {
    let input = TempArchive::new(&neighboring_files());
    // "second" has six bytes and would never fit as a copy.
    let (index, cache) = mounted_within(&input, 2, 5);
    let readers = FolderReaders::new(cache, 1);
    for _ in 0..2 {
        let mut data = Vec::new();
        streamed(&readers, &index, 1, &mut data).unwrap();
        assert_eq!(data, b"second");
    }
    let cancel = CancellationToken::new();
    folder_file(&readers, &index, 0, &cancel, &mut |_| {}).unwrap();
    assert_eq!((readers.files(), readers.bytes()), (1, 5));
    let mut data = Vec::new();
    streamed(&readers, &index, 0, &mut data).unwrap();
    assert_eq!((data.as_slice(), readers.files()), (&b"first"[..], 0));
}

#[test]
fn a_damaged_neighbor_does_not_repeat_or_lose_streamed_bytes() {
    let input = damaged_second_file();
    let (index, cache) = mounted_pair(&input);
    let readers = FolderReaders::new(cache, 1);
    let mut data = Vec::new();
    streamed(&readers, &index, 0, &mut data).unwrap();
    assert_eq!(data, b"first");
    let mut data = Vec::new();
    let result = streamed(&readers, &index, 1, &mut data);
    // The bytes are out, and the result says not to trust them.
    assert!(matches!(result, Err(ArchiveError::InvalidArchive(_))));
    assert_eq!(data, b"second");
}

#[test]
fn a_receiver_that_refuses_bytes_ends_the_decode() {
    struct Closed(usize);
    impl std::io::Write for Closed {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            self.0 += 1;
            Err(std::io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let input = TempArchive::new(&neighboring_files());
    let (index, cache) = mounted_pair(&input);
    let readers = FolderReaders::new(cache, 1);
    let mut sink = Closed(0);
    assert!(streamed(&readers, &index, 0, &mut sink).is_err());
    assert_eq!(sink.0, 1);
    let mut data = Vec::new();
    streamed(&readers, &index, 0, &mut data).unwrap();
    assert_eq!(data, b"first");
}

#[test]
fn a_reader_waits_for_a_file_that_another_one_is_already_decoding() {
    let input = TempArchive::new(&neighboring_files());
    let (index, cache) = mounted_pair(&input);
    let readers = FolderReaders::new(cache, 2);
    let (index, readers) = (&index, &readers);
    std::thread::scope(|scope| {
        let mut waiting = None;
        let cancel = CancellationToken::new();
        let first = folder_file(readers, index, 0, &cancel, &mut |at| {
            assert_eq!(at.entries, [1, 0]);
            waiting.get_or_insert_with(|| {
                // This reader can be canceled while it waits.
                let gone = CancellationToken::new();
                gone.cancel();
                let gone = folder_file(readers, index, 1, &gone, &mut |_| {});
                assert_eq!(gone, Err(ArchiveError::Cancelled));
                scope.spawn(move || {
                    let cancel = CancellationToken::new();
                    folder_file(readers, index, 1, &cancel, &mut |at| {
                        panic!("decoded again: {at:?}")
                    })
                })
            });
        });
        assert_eq!(first, Ok(b"first".to_vec()));
        assert_eq!(waiting.unwrap().join().unwrap(), Ok(b"second".to_vec()));
    });
}

#[test]
fn a_paused_program_holds_up_neither_ready_copies_nor_new_ones() {
    /// Takes nothing until the test has read the other files.
    struct Paused<F>(Option<F>);
    impl<F: FnOnce()> std::io::Write for Paused<F> {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if let Some(run) = self.0.take() {
                run();
            }
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let input = TempArchive::new(&neighboring_files());
    let (index, cache) = mounted(&input, 1);
    let readers = FolderReaders::new(cache, 2);
    let cancel = CancellationToken::new();
    let read = |entry, decoded: &mut bool| {
        folder_file(&readers, &index, entry, &cancel, &mut |_| *decoded = true)
    };
    assert_eq!(read(0, &mut false), Ok(b"first".to_vec()));
    let mut results = Vec::new();
    let mut sink = Paused(Some(|| {
        for entry in [0, 0, 1, 1] {
            let mut decoded = false;
            results.push((read(entry, &mut decoded), decoded));
        }
    }));
    streamed(&readers, &index, 1, &mut sink).unwrap();
    let [first, second] = [b"first".to_vec(), b"second".to_vec()].map(Ok);
    let expected = [
        (first.clone(), false),
        (first, false),
        (second.clone(), true),
        (second, false),
    ];
    assert_eq!(results, expected);
}

#[test]
fn a_private_copy_that_a_cleaner_removed_is_made_again() {
    let input = TempArchive::new(&neighboring_files());
    let (index, cache) = mounted(&input, 1);
    let readers = FolderReaders::new(cache, 1);
    let cancel = CancellationToken::new();
    let read = || folder_file(&readers, &index, 0, &cancel, &mut |_| {});
    assert_eq!(read(), Ok(b"first".to_vec()));
    let path = readers.copy_path(0).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(read(), Ok(b"first".to_vec()));
    assert_ne!(readers.copy_path(0).unwrap(), path);
}

#[test]
fn a_full_disk_costs_the_copies_that_no_program_reads() {
    use crate::archive::free_space::{FREE_SPACE_RESERVE, test_space};
    let input = TempArchive::new(&neighboring_files());
    let (index, cache) = mounted(&input, 1);
    let readers = FolderReaders::new(cache, 1);
    let cancel = CancellationToken::new();
    let read = |entry| folder_file(&readers, &index, entry, &cancel, &mut |_| {});
    assert_eq!(read(0), Ok(b"first".to_vec()));
    let _free = test_space::set(FREE_SPACE_RESERVE + 5);
    let full = |result| matches!(result, Err(ArchiveError::SpoolSpace { .. }));
    assert!(full(read(1)));
    assert!(readers.holds(0));
    std::thread::sleep(std::time::Duration::from_millis(1100));
    assert!(full(read(1)));
    assert!(!readers.holds(0));
}

#[test]
fn folder_reads_without_a_time_limit_keep_none_for_their_steps() {
    let hour = std::time::Duration::from_secs(3600);
    let start = std::time::Instant::now().checked_sub(hour).unwrap();
    let mut limits = StreamLimits::for_folders();
    assert_eq!(
        limits.remaining(start).operation_timeout,
        std::time::Duration::MAX
    );
    limits.operation_timeout = hour * 2;
    let left = limits.remaining(start).operation_timeout;
    assert!(left <= hour && left > hour / 2, "{left:?}");
}

#[test]
fn a_waiting_reader_takes_over_when_the_shared_decode_is_canceled() {
    let input = TempArchive::new(&neighboring_files());
    let (index, cache) = mounted_pair(&input);
    let readers = FolderReaders::new(cache, 1);
    let (index, readers) = (&index, &readers);
    std::thread::scope(|scope| {
        let mut waiting = None;
        let cancel = CancellationToken::new();
        let first = folder_file(readers, index, 0, &cancel, &mut |_| {
            waiting.get_or_insert_with(|| {
                scope.spawn(move || {
                    let cancel = CancellationToken::new();
                    folder_file(readers, index, 1, &cancel, &mut |_| {})
                })
            });
            cancel.cancel();
        });
        assert_eq!(first, Err(ArchiveError::Cancelled));
        assert_eq!(waiting.unwrap().join().unwrap(), Ok(b"second".to_vec()));
    });
}

#[test]
fn canceling_during_a_solid_neighbor_discards_the_whole_unpublished_group() {
    let input = TempArchive::new(&neighboring_files());
    let (index, mut cache) = mounted_pair(&input);
    let cancel = CancellationToken::new();
    let first = index.for_entry(0).unwrap();
    let outcome = cache.prepare_folder_read_with(
        &index,
        first,
        &StreamLimits::default(),
        &cancel,
        &mut |at| {
            if at.decoded > 5 {
                cancel.cancel();
            }
        },
    );
    assert_eq!(outcome, Err(ArchiveError::Cancelled));
    assert!(cancel.is_cancelled());
    assert_eq!((cache.files(), cache.bytes()), (0, 0));
    // A canceled batch must not take the retry path that disables read-ahead.
    cache
        .prepare_folder_read(&index, first, &CancellationToken::new())
        .unwrap();
    assert_eq!((cache.files(), cache.bytes()), (2, 11));
}

#[test]
fn a_mounted_read_leaves_room_for_the_volume_reserve_before_a_speculative_copy() {
    use crate::archive::free_space::{FREE_SPACE_RESERVE, test_space};
    let input = TempArchive::new(&neighboring_files());
    let (index, mut cache) = mounted_pair(&input);
    let cancel = CancellationToken::new();
    let first = index.for_entry(0).unwrap();
    let second = index.for_entry(1).unwrap();
    let _free = test_space::set(FREE_SPACE_RESERVE + 5);
    // Only the requested file fits. A failed batch must not displace
    // the successful retry or waive the guard for the next request.
    cache.prepare_folder_read(&index, first, &cancel).unwrap();
    assert_eq!((cache.files(), cache.bytes()), (1, 5));
    assert!(matches!(
        cache.prepare_folder_read(&index, second, &cancel),
        Err(ArchiveError::SpoolSpace { .. })
    ));
    assert!(cache.member(1, &cancel).unwrap().is_none());
    assert_eq!(
        cache
            .read_at(0, 0, 5, &ArchiveLimits::default(), &cancel)
            .unwrap()
            .unwrap(),
        b"first"
    );
}

// Exercise a common solid layout. The folder has a checksum over both
// substreams and the individual substreams have no checksums of their own.
pub(super) fn protected_block(password: &str, checksum: Option<u32>) -> TempArchive {
    use sevenz_rust2::{
        ArchiveEntry, ArchiveWriter, EncoderConfiguration, EncoderMethod, SourceReader,
        encoder_options::AesEncoderOptions,
    };
    let mut writer = ArchiveWriter::new(std::io::Cursor::new(Vec::new())).unwrap();
    writer.set_encrypt_header(false);
    writer.set_content_methods(vec![
        AesEncoderOptions::new(password.into()).into(),
        EncoderConfiguration::new(EncoderMethod::COPY),
    ]);
    writer
        .push_archive_entries(
            vec![ArchiveEntry::new_file("a"), ArchiveEntry::new_file("b")],
            vec![SourceReader::new(&b"A"[..]), SourceReader::new(&b"BC"[..])],
        )
        .unwrap();
    let mut bytes = writer.finish().unwrap().into_inner();
    let offset = next_header(&bytes);
    // Replace two member CRCs in SubStreamsInfo with one in UnpackInfo.
    // Leave the size table and the encrypted stream unchanged.
    let streams = [0x00, 0x08, 0x0d, 2, 0x09, 1];
    let at = offset
        + bytes[offset..]
            .windows(streams.len())
            .position(|part| part == streams)
            .expect("two substreams");
    let mut old = streams.to_vec();
    old.extend([0x0a, 1]);
    for file in [b"A".as_slice(), b"BC"] {
        old.extend(crc32fast::hash(file).to_le_bytes());
    }
    assert_eq!(&bytes[at..at + old.len()], &old);
    let mut replacement = Vec::new();
    if let Some(crc) = checksum {
        replacement.extend([0x0a, 1]);
        replacement.extend(crc.to_le_bytes());
    }
    replacement.extend(streams);
    bytes.splice(at..at + old.len(), replacement);
    let size = (bytes.len() - offset) as u64;
    bytes[20..28].copy_from_slice(&size.to_le_bytes());
    TempArchive::new(&with_start_header_crcs(bytes))
}

#[test]
fn protected_folder_checks_the_whole_block_before_returning_its_first_file() {
    let crc = crc32fast::hash(b"ABC");
    let phrase = crate::archive::passphrase::suggest().unwrap();
    let password = phrase.as_str();
    let archive = protected_block(password, Some(crc));
    let limits = ArchiveLimits::default();
    let cancel = CancellationToken::new();
    let mount = |input: &TempArchive, pass: &str| {
        let snapshot = super::methods::open_with(&input.path, pass)?;
        snapshot.protected_folder_reads(&limits, &cancel)
    };
    let folder = mount(&archive, password).unwrap();
    assert_eq!(folder.read_at(0, 1, 0, 1, &cancel).unwrap(), b"A");
    assert_eq!(folder.read_at(1, 2, 1, 1, &cancel).unwrap(), b"C");
    assert!(matches!(
        mount(&archive, &format!("{password}!")),
        Err(ArchiveError::WrongPassword { .. })
    ));
    assert!(matches!(
        mount(&protected_block(password, Some(crc ^ 1)), password),
        Err(ArchiveError::WrongPassword { .. })
    ));
    assert!(matches!(
        mount(&protected_block(password, None), password),
        Err(ArchiveError::Unsupported(_))
    ));
}
