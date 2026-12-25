//! Built-in LHA tests use unmodified archives from libarchive's suite, and
//! from lhasa's for the older methods and MacLHA.

mod libarchive;
mod mac;
mod methods;

use crate::archive::members::test_support::leaves_out;
use crate::archive::registry::builtin_registry;
use crate::archive::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, EntryId, FilenamePolicy,
    StreamLimits,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// A temporary folder of its own, removed afterwards.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "arcforge-lha-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/libarchive-lha")
        .join(name)
}

fn preview(snapshot: &ArchiveSnapshot, name: &str) -> Vec<u8> {
    let entry = snapshot
        .entries
        .iter()
        .find(|entry| entry.name.shown() == name)
        .unwrap_or_else(|| panic!("{name} is listed"));
    crate::archive::registry::preview_entry(
        snapshot,
        entry.id,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap()
    .bytes
}

/// The no-spool preview path is shared with the system preview hosts.
#[test]
fn direct_lha_preview_uses_the_archive_code_page_without_a_private_copy() {
    let snapshot = crate::archive::registry::open_archive_for_preview(
        &fixture("test_read_format_lha_filename_cp932.lzh"),
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(snapshot.capabilities.provider, "lha-rs");
    let names: Vec<_> = snapshot.entries.iter().map(|e| e.name.shown()).collect();
    assert_eq!(names, ["漢字.txt", "表.txt"]);
    let record = crate::archive::support::format_record("lha").unwrap();
    assert!(crate::archive::support::read_by_preview_hosts(record));
    let zip = crate::archive::support::format_record("zip").unwrap();
    assert!(crate::archive::support::read_by_preview_hosts(zip));
}

#[test]
fn direct_lha_test_checks_the_member_streams_again() {
    use crate::archive::{ArchiveCapability, IntegrityMode, TestOutcome, test_archive};
    let snapshot = direct("test_read_format_lha_lh6.lzh");
    assert!(snapshot.capabilities.supports(ArchiveCapability::Test));
    let report = test_archive(
        &snapshot,
        &Default::default(),
        IntegrityMode::Test,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert!(
        matches!(report.outcome, TestOutcome::Verified),
        "{report:?}"
    );
    assert_eq!(report.bytes_verified, 138);
    assert_eq!(report.damaged, 0);
    assert_eq!(report.unverified, 0);
}

// No external program participates in these checks.
fn direct(name: &str) -> ArchiveSnapshot {
    builtin_registry()
        .open(
            &fixture(name),
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

#[test]
fn direct_lha_independent_header_and_method_fixtures() {
    for name in [
        "test_read_format_lha_header0.lzh",
        "test_read_format_lha_header1.lzh",
        "test_read_format_lha_header2.lzh",
        "test_read_format_lha_header3.lzh",
        "test_read_format_lha_lh6.lzh",
        "test_read_format_lha_lh7.lzh",
    ] {
        let snapshot = direct(name);
        let listed: Vec<_> = snapshot
            .entries
            .iter()
            .map(|e| (e.name.shown(), e.size))
            .collect();
        assert_eq!(snapshot.capabilities.provider, "lha-rs");
        assert_eq!(
            snapshot.compressed_size,
            std::fs::metadata(fixture(name)).unwrap().len(),
            "{name}"
        );
        if name.contains("header3") {
            assert_eq!(
                listed,
                [
                    ("dir/".into(), 0),
                    ("dir2/".into(), 0),
                    ("file1".into(), 60),
                    ("file2".into(), 78)
                ]
            );
        } else {
            assert_eq!(
                listed,
                [
                    ("dir/".to_owned(), 0),
                    ("dir2/".to_owned(), 0),
                    ("dir2/symlink1".to_owned(), 0),
                    ("dir2/symlink2".to_owned(), 0),
                    ("file1".to_owned(), 60),
                    ("file2".to_owned(), 78)
                ],
                "{name}"
            );
            for (idx, target) in [(2, "../file1"), (3, "../file2")] {
                assert!(
                    matches!(&snapshot.entries[idx].link,
                    Some(crate::archive::EntryLink::Symbolic{target:Some(actual),..}) if actual==target),
                    "{name}: {:?}",
                    snapshot.entries[idx].link
                );
            }
        }
        assert_eq!(
            preview(&snapshot, "file1"),
            b"                          file 1 contents\nhello\nhello\nhello\n"
        );
        assert_eq!(preview(&snapshot, "file2").len(), 78);
        let details = snapshot.session.metadata_properties(None).format_details;
        assert!(details.iter().any(|d| d.label == "Methods"), "{name}");
        assert!(details.iter().any(|d| d.label == "Header levels"), "{name}");
        assert!(
            details
                .iter()
                .any(|d| d.label == "Checks" && d.value.contains("CRC-16")),
            "{name}"
        );
    }
}

/// Read all entries in one pass, as Test does.
fn read_all(snapshot: &ArchiveSnapshot) -> Vec<Result<Vec<u8>, ArchiveError>> {
    let policy = FilenamePolicy::default();
    let mut stream = snapshot
        .session
        .begin_stream(
            &policy,
            &StreamLimits::user_started(),
            &CancellationToken::new(),
        )
        .unwrap();
    let read = snapshot.entries.iter().map(|entry| {
        let mut bytes = Vec::new();
        let result = stream.copy_entry(entry.id, &mut bytes, &mut |_| {});
        if result.is_err() {
            assert!(stream.resume_after_entry_error(), "{result:?}");
        }
        result.map(|_| bytes)
    });
    let read = read.collect();
    stream.finish().unwrap();
    read
}

fn is_damage<T: std::fmt::Debug>(result: &Result<T, ArchiveError>, text: &str) {
    assert!(
        matches!(result, Err(ArchiveError::InvalidArchive(found)) if found.contains(text)),
        "{result:?}"
    );
}

#[test]
fn a_damaged_file_does_not_keep_the_others_from_being_read() {
    use crate::archive::{EntryVerdict, IntegrityMode, TestOutcome, test_archive};
    let mut bytes = std::fs::read(fixture("test_read_format_lha_lh6.lzh")).unwrap();
    // In the packed data of the last file.
    let at = bytes.len() - 6;
    bytes[at] ^= 0x10;
    let folder = Folder::new();
    let snapshot = open_bytes(&folder, &bytes).unwrap();
    assert_eq!(snapshot.entries.len(), 6);
    assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
    let read = read_all(&snapshot);
    assert_eq!(read[4].as_ref().unwrap().len(), 60);
    is_damage(&read[5], "");
    is_damage(&copied(&snapshot, 5), "");
    assert!(copied(&snapshot, 4).is_ok());

    let report = test_archive(
        &snapshot,
        &Default::default(),
        IntegrityMode::Test,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.outcome, TestOutcome::Damaged);
    assert_eq!((report.damaged, report.verified), (1, 5));
    assert!(matches!(
        report.entries[5].verdict,
        EntryVerdict::Damaged { .. }
    ));
    leaves_out(&snapshot, &[5]);
}

#[test]
fn a_damaged_header_ends_the_list_there() {
    use crate::archive::{IntegrityMode, TestOutcome, test_archive};
    let folder = Folder::new();
    let good = |name: &[u8]| named(b"-lh0-", name, &[], b"123456789");
    let first = good(b"a.txt");
    let at = first.len();
    let mut checksum = good(b"b.txt");
    checksum[1] ^= 1;
    let mut method = good(b"b.txt");
    method[4] = b'?';
    method[1] = method[1].wrapping_add(b'?').wrapping_sub(b'h');
    let mut level = good(b"b.txt");
    level[20] = 7;
    let mut data = good(b"b.txt");
    data.pop();
    let cut = good(b"b.txt")[..12].to_vec();
    for (what, second, text) in [
        ("checksum", checksum, "does not match its checksum"),
        ("method", method, "names no method"),
        ("level", level, "has a level that is not known"),
        ("cut data", data, "the data of “b.txt”"),
        ("cut header", cut, "goes on past the end of the archive"),
        ("no header", b"This is text.".to_vec(), "at byte"),
    ] {
        assert!(open_bytes(&folder, &second).is_err(), "{what}");
        let snapshot = open_bytes(&folder, &[first.clone(), second].concat()).unwrap();
        assert_eq!(snapshot.entries.len(), 1, "{what}");
        let [warning] = snapshot.warnings.as_slice() else {
            panic!("{what}: {:?}", snapshot.warnings);
        };
        assert!(warning.contains(text), "{what}: {warning}");
        assert!(warning.contains("nothing from there on is listed"));
        assert!(warning.contains(&at.to_string()) || what == "cut data");
        assert_eq!(copied(&snapshot, 0).unwrap(), b"123456789");
        let report = test_archive(
            &snapshot,
            &Default::default(),
            IntegrityMode::Test,
            &StreamLimits::user_started(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(report.outcome, TestOutcome::Damaged, "{what}");
        assert_eq!((report.damaged, report.verified), (0, 1), "{what}");
        assert!(report.archive_damage.is_some(), "{what}");
    }
}

/// A zero byte ends an archive. Files after it are not listed, but they are
/// there (#1071).
#[test]
fn files_after_a_zero_byte_are_missed() {
    use crate::archive::members::test_support::misses_the_rest;
    let folder = Folder::new();
    let good = |name: &[u8], size: usize| named(b"-lh0-", name, &[], &vec![b'x'; size]);
    let first = [good(b"a.txt", 9), good(b"b.txt", 20)].concat();
    let rest = [good(b"c.txt", 9), good(b"d.txt", 9)].concat();
    let at = first.len();
    let between = [&first[..], &[0], &rest, &[0]].concat();
    let mut size = [&first[..], &rest, &[0]].concat();
    size[at] = 0;
    // The next file is further away than the search goes.
    let mut large = [first.clone(), good(b"c.bin", 2 << 20), rest.clone()].concat();
    large[at] = 0;
    let next = at + good(b"c.bin", 2 << 20).len();
    for (bytes, found) in [
        (between, at + 1),
        (size, at + good(b"c.txt", 9).len()),
        (large, next),
    ] {
        let snapshot = open_bytes(&folder, &bytes).unwrap();
        assert_eq!(snapshot.entries.len(), 2);
        let expected = format!(
            "The archive is damaged: the header at byte {at} has a size of zero, which ends an \
             archive, but more files follow from byte {found} on, and they are not listed."
        );
        assert_eq!(snapshot.warnings, [expected]);
        misses_the_rest(&snapshot, 0);
    }
    // Nothing that looks like a file, and a file with a wrong checksum.
    let mut wrong = rest[..rest.len() / 2].to_vec();
    wrong[1] ^= 1;
    for tail in [&b"\0text -lh5- and more text to read"[..], &wrong] {
        let bytes = [&first[..], &[0], tail].concat();
        let snapshot = open_bytes(&folder, &bytes).unwrap();
        assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
    }
}

/// Entries whose header cannot be true, between two good files.
#[test]
fn an_entry_with_a_header_that_contradicts_itself_is_damaged_alone() {
    // The extended header 0x50 has the mode of Unix: a link.
    let link = [0x50, 0xff, 0xa1, 0, 0];
    let folder = Folder::new();
    let made = |method, name, extra, packed: &[u8], size, crc| {
        Packed {
            method,
            level: 1,
            os: b'U',
            name,
            extra,
            packed,
            size,
            crc,
        }
        .member()
    };
    for (what, member, text) in [
        (
            "a folder with data",
            made(b"-lhd-", b"dir", &[], b"abc", 0, 0),
            "folder",
        ),
        (
            "a folder with a size",
            made(b"-lhd-", b"dir", &[], b"", 9, 0),
            "folder",
        ),
        (
            "a folder with a CRC-16",
            made(b"-lhd-", b"dir", &[], b"", 0, 7),
            "folder",
        ),
        (
            "stored with two sizes",
            made(b"-lh0-", b"b", &[], b"123456789", 8, 0xbb3d),
            "stored",
        ),
        (
            "a link without a target",
            made(b"-lhd-", b"link", &link, b"", 0, 0),
            "target",
        ),
        (
            "a link to nothing",
            made(b"-lhd-", b"link|", &link, b"", 0, 0),
            "target",
        ),
    ] {
        let good = named(b"-lh0-", b"good", &[], b"123456789");
        let last = named(b"-lh0-", b"last", &[], b"123456789");
        let snapshot = open_bytes(&folder, &archive(&[good, member, last])).unwrap();
        assert_eq!(snapshot.entries.len(), 3, "{what}");
        assert!(snapshot.warnings.is_empty(), "{what}");
        let [warning] = snapshot.entries[1].warnings.as_slice() else {
            panic!("{what}: {:?}", snapshot.entries[1].warnings);
        };
        assert!(warning.contains(text), "{what}: {warning}");
        let read = read_all(&snapshot);
        is_damage(&read[1], text);
        for id in [0, 2] {
            assert_eq!(read[id].as_ref().unwrap(), b"123456789", "{what}");
        }
        leaves_out(&snapshot, &[1]);
    }

    // A link that has data is the file that it is packed as.
    let member = made(b"-lh0-", b"link", &link, b"123456789", 9, 0xbb3d);
    let snapshot = open_bytes(&folder, &archive(&[member])).unwrap();
    assert_eq!(snapshot.entries[0].kind, crate::archive::EntryKind::File);
    assert_eq!(snapshot.entries[0].warnings.len(), 1);
    assert_eq!(copied(&snapshot, 0).unwrap(), b"123456789");
}

/// Only the headers are read, and 128 bytes of a file that MacLHA may have
/// packed.
#[test]
fn opening_does_not_read_the_files() {
    let folder = Folder::new();
    let data = vec![7; 4 << 20];
    let member = |level, os| {
        Packed {
            method: b"-lh0-",
            level,
            os,
            name: b"large",
            extra: &[],
            packed: &data,
            size: data.len(),
            crc: crc16(&data),
        }
        .member()
    };
    for (level, os) in [(0, 0), (1, b'U'), (1, b'm')] {
        let bytes = archive(&[member(level, os), member(level, os)]);
        let snapshot = open_bytes(&folder, &bytes).unwrap();
        assert_eq!(snapshot.entries.len(), 2);
        let read = snapshot.session.bytes_read_opening().unwrap();
        assert!(read < 100_000, "{level}: {read}");
        let checked = detail(&snapshot, None, "Checks").unwrap();
        assert!(checked.contains("CRC-16"), "{checked}");
    }
}

#[test]
fn direct_lha_limits_and_cancellation_stop_reads_and_poison_the_stream() {
    let path = fixture("test_read_format_lha_header1.lzh");
    let policy = FilenamePolicy::default();
    let stop = CancellationToken::new();
    for limits in [
        ArchiveLimits {
            max_entries: 1,
            ..Default::default()
        },
        ArchiveLimits {
            max_read_bytes: 24,
            ..Default::default()
        },
        ArchiveLimits {
            max_metadata_bytes: 30,
            ..Default::default()
        },
    ] {
        let error = builtin_registry()
            .open(&path, &policy, &limits, &stop)
            .unwrap_err();
        assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
    }
    let snapshot = direct("test_read_format_lha_header1.lzh");
    let id = snapshot
        .entries
        .iter()
        .find(|e| e.name.shown() == "file1")
        .unwrap()
        .id;
    let limits = StreamLimits {
        max_total_bytes: 59,
        ..StreamLimits::user_started()
    };
    let mut stream = snapshot
        .session
        .begin_stream(&policy, &limits, &stop)
        .unwrap();
    assert!(matches!(
        stream.preflight_entries(&mut [id].into_iter()),
        Err(ArchiveError::LimitExceeded(_))
    ));
    assert!(stream.finish().is_err());
    let mut stream = snapshot
        .session
        .begin_stream(&policy, &StreamLimits::default(), &stop)
        .unwrap();
    let mut out = Vec::new();
    assert!(
        stream
            .copy_entry(id, &mut out, &mut |_| stop.cancel())
            .is_err()
    );
    assert!(stream.finish().is_err());
}

#[test]
fn direct_lha_cancellation_between_short_writes_stops_the_sink() {
    use std::io::{self, Write};

    struct Interrupt<'a> {
        token: &'a CancellationToken,
        calls: usize,
        first: io::Result<usize>,
    }
    impl Write for Interrupt<'_> {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.calls += 1;
            if self.calls == 1 {
                self.token.cancel();
                std::mem::replace(&mut self.first, Ok(0))
            } else {
                Ok(data.len())
            }
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let snapshot = direct("test_read_format_lha_header1.lzh");
    let id = snapshot
        .entries
        .iter()
        .find(|e| e.name.shown() == "file1")
        .unwrap()
        .id;
    let policy = FilenamePolicy::default();
    for first in [Ok(1), Err(io::Error::from(io::ErrorKind::Interrupted))] {
        let stop = CancellationToken::new();
        let mut stream = snapshot
            .session
            .begin_stream(&policy, &StreamLimits::default(), &stop)
            .unwrap();
        let mut out = Interrupt {
            token: &stop,
            calls: 0,
            first,
        };
        assert!(stream.copy_entry(id, &mut out, &mut |_| {}).is_err());
        assert_eq!(out.calls, 1, "the sink was called again after cancellation");
        assert_eq!(stream.totals().entries, 0);
        assert!(stream.finish().is_err());
    }
}

#[test]
fn direct_lha_memory_accounts_for_the_decoder_actually_used_for_lh6() {
    use crate::archive::DecoderMemory;
    const RING: u64 = 64 * 1024;
    let policy = FilenamePolicy::default();
    let stop = CancellationToken::new();
    let memory = DecoderMemory::Background(32 * 1024);
    let limits = ArchiveLimits {
        decoder_memory: memory,
        ..ArchiveLimits::default()
    };
    let name = "test_read_format_lha_lh6.lzh";
    let snapshot = direct(name);
    let item = snapshot
        .entries
        .iter()
        .find(|e| e.container.codec.as_deref() == Some("lh6"))
        .unwrap();
    // The list needs no decoder.
    assert!(
        builtin_registry()
            .open(&fixture(name), &policy, &limits, &stop)
            .is_ok()
    );
    assert!(matches!(
        snapshot.session.preview(item.id, &policy, &limits, &stop),
        Err(ArchiveError::MemoryNeeded { needed: RING, .. })
    ));
    let mut stream = snapshot
        .session
        .begin_stream(
            &policy,
            &StreamLimits {
                decoder_memory: memory,
                ..Default::default()
            },
            &stop,
        )
        .unwrap();
    assert!(matches!(
        stream.preflight_entries(&mut [item.id].into_iter()),
        Err(ArchiveError::MemoryNeeded { needed: RING, .. })
    ));
    assert!(snapshot.session.copy_workspace(item.id).unwrap() >= RING + 64 * 1024 + 8192);
}

#[test]
fn direct_lha_preserves_directory_separator_bytes_for_inspection() {
    let snapshot = direct("test_read_format_lha_header2.lzh");
    let dir = &snapshot.entries[0];
    assert_eq!(dir.name.shown(), "dir/");
    assert_eq!(dir.raw_name_hex, "646972ff");
    assert_eq!(dir.raw_local_name_hex, "646972ff");
    let names = direct("test_read_format_lha_filename_cp932.lzh");
    assert_eq!(names.entries[1].raw_name_hex, "955c2e747874");
    assert_eq!(names.entries[1].name.shown(), "表.txt");
}

/// A member to build. `extra` is the chain of extended headers at level 1
/// and the area after the CRC-16 at level 0.
struct Packed<'a> {
    method: &'a [u8; 5],
    level: u8,
    os: u8,
    name: &'a [u8],
    extra: &'a [u8],
    packed: &'a [u8],
    size: usize,
    crc: u16,
}

impl Packed<'_> {
    fn member(&self) -> Vec<u8> {
        let mut header = self.method.to_vec();
        let extra_len = u16::try_from(self.extra.len()).unwrap();
        let mut packed_len = u32::try_from(self.packed.len()).unwrap();
        if self.level == 1 {
            // Level 1 includes the extended header chain in the packed length.
            packed_len += u32::from(extra_len);
        }
        header.extend_from_slice(&packed_len.to_le_bytes());
        header.extend_from_slice(&u32::try_from(self.size).unwrap().to_le_bytes());
        header.extend_from_slice(&[0, 0, 33, 40, 0x20, self.level]);
        header.push(u8::try_from(self.name.len()).unwrap());
        header.extend_from_slice(self.name);
        header.extend_from_slice(&self.crc.to_le_bytes());
        if self.level == 1 {
            header.push(self.os);
            header.extend_from_slice(&extra_len.to_le_bytes());
        } else {
            header.extend_from_slice(self.extra);
        }
        let sum = header.iter().fold(0u8, |sum, &byte| sum.wrapping_add(byte));
        let mut bytes = vec![u8::try_from(header.len()).unwrap(), sum];
        bytes.extend(header);
        if self.level == 1 {
            bytes.extend_from_slice(self.extra);
        }
        bytes.extend_from_slice(self.packed);
        bytes
    }
}

fn crc16(data: &[u8]) -> u16 {
    let mut crc = delharc::crc::Crc16::default();
    crc.digest(data);
    crc.sum16()
}

/// Members one after another, and the zero that ends an archive.
fn archive(members: &[Vec<u8>]) -> Vec<u8> {
    let mut bytes = members.concat();
    bytes.push(0);
    bytes
}

fn open_bytes(folder: &Folder, bytes: &[u8]) -> Result<ArchiveSnapshot, ArchiveError> {
    let path = folder
        .path()
        .join(format!("{}.lzh", SEQUENCE.fetch_add(1, Ordering::Relaxed)));
    std::fs::write(&path, bytes).unwrap();
    builtin_registry().open(
        &path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
}

fn detail(snapshot: &ArchiveSnapshot, entry: Option<EntryId>, label: &str) -> Option<String> {
    snapshot
        .session
        .metadata_properties(entry)
        .format_details
        .into_iter()
        .find(|detail| detail.label == label)
        .map(|detail| detail.value)
}

/// What the stream that extraction and Test use gives for an entry.
fn copied(snapshot: &ArchiveSnapshot, id: EntryId) -> Result<Vec<u8>, ArchiveError> {
    let policy = FilenamePolicy::default();
    let mut stream = snapshot.session.begin_stream(
        &policy,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
    )?;
    let mut bytes = Vec::new();
    stream.copy_entry(id, &mut bytes, &mut |_| {})?;
    stream.finish()?;
    Ok(bytes)
}

// Stored data "123456789" has the standard CRC-16/ARC check value 0xbb3d.
fn stored(level: u8, os: u8, name: &[u8], extra: &[u8]) -> Vec<u8> {
    archive(&[Packed {
        method: b"-lh0-",
        level,
        os,
        name,
        extra,
        packed: b"123456789",
        size: 9,
        crc: 0xbb3d,
    }
    .member()])
}

#[test]
fn direct_lha_inline_comments_stay_out_of_names() {
    for bytes in [
        stored(0, 0, b"notes.txt\0draft", &[]),
        stored(1, b'A', b"notes.txt\0draft", &[]),
        stored(
            1,
            b'A',
            b"old",
            &[b"\x01notes.txt\0draft".as_slice(), &[0, 0]].concat(),
        ),
    ] {
        let file = Folder::new();
        let path = file.path().join("comment.lzh");
        std::fs::write(&path, &bytes).unwrap();
        let snapshot = builtin_registry()
            .open(
                &path,
                &FilenamePolicy::default(),
                &ArchiveLimits::default(),
                &CancellationToken::new(),
            )
            .unwrap();
        assert_eq!(snapshot.entries[0].name.shown(), "notes.txt");
        assert_eq!(snapshot.entries[0].raw_comment_hex, "6472616674");
        let shown = snapshot.session.metadata_properties(Some(0));
        assert_eq!(shown.decoded_comment.as_deref(), Some("draft"));
        assert_eq!(shown.comment_encoding, Some("ascii"));
        assert_eq!(preview(&snapshot, "notes.txt"), b"123456789");
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }
}

#[test]
fn direct_lha_empty_name_extension_keeps_the_base_name() {
    let file = Folder::new();
    let path = file.path().join("empty-name.lzh");
    std::fs::write(&path, stored(1, b'U', b"notes.txt", &[1, 0, 0])).unwrap();
    let snapshot = builtin_registry()
        .open(
            &path,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap();
    assert_eq!(snapshot.entries[0].name.shown(), "notes.txt");
    assert_eq!(preview(&snapshot, "notes.txt"), b"123456789");
}

fn named(method: &[u8; 5], name: &[u8], extra: &[u8], data: &[u8]) -> Vec<u8> {
    Packed {
        method,
        level: 1,
        os: b'U',
        name,
        extra,
        packed: data,
        size: data.len(),
        crc: crc16(data),
    }
    .member()
}

#[test]
fn direct_lha_entries_without_a_name_keep_the_others_usable() {
    // The extended header 2 is the folder, and 0xff separates its names.
    let folder = [2, b'd', b'i', 0xff, 0, 0];
    let bytes = archive(&[
        named(b"-lhd-", b"", &[], b""),
        named(b"-lh0-", b"", &[], b"first"),
        named(b"-lh0-", b"a.txt", &[], b"second"),
        named(b"-lh0-", b"", &folder, b"third"),
    ]);
    let file = Folder::new();
    let snapshot = open_bytes(&file, &bytes).unwrap();
    let names: Vec<_> = snapshot.entries.iter().map(|e| e.name.shown()).collect();
    assert_eq!(names, ["Unnamed file", "a.txt", "di/Unnamed file 2"]);
    assert_eq!(
        snapshot.warnings,
        ["One folder has no name in the archive and is not listed."]
    );
    assert_eq!(
        snapshot.entries[0].warnings,
        ["The archive has no name for this file. ArcForge shows it as “Unnamed file”."]
    );
    assert!(snapshot.entries[1].warnings.is_empty());
    assert_eq!(snapshot.entries[0].raw_name_hex, "");
    for (id, data) in [(0, "first"), (1, "second"), (2, "third")] {
        assert_eq!(copied(&snapshot, id).unwrap(), data.as_bytes());
    }
}

#[test]
fn direct_lha_archive_of_nameless_folders_is_empty() {
    let member = named(b"-lhd-", b"", &[], b"");
    let file = Folder::new();
    let snapshot = open_bytes(&file, &archive(&[member.clone(), member])).unwrap();
    assert!(snapshot.entries.is_empty());
    assert_eq!(
        snapshot.warnings,
        ["2 folders have no name in the archive and are not listed."]
    );
}

#[test]
fn direct_lha_paths_from_the_root_of_a_disk_can_be_extracted() {
    let folder = [2, 0xff, b't', b'm', 0xff, 0, 0];
    let bytes = archive(&[
        named(b"-lhd-", b"", &folder, b""),
        named(b"-lh0-", b"a.txt", &folder, b"data"),
        named(b"-lh0-", b"\\b.txt", &[], b"more"),
    ]);
    let file = Folder::new();
    let snapshot = open_bytes(&file, &bytes).unwrap();
    let names: Vec<_> = snapshot.entries.iter().map(|e| e.name.shown()).collect();
    assert_eq!(names, ["tm/", "tm/a.txt", "b.txt"]);
    assert_eq!(snapshot.entries[1].raw_name_hex, "ff746dff612e747874");
    for entry in &snapshot.entries {
        assert_eq!(
            entry.warnings,
            ["The stored path starts at the root of a disk. ArcForge shows it without that."]
        );
    }
    assert_eq!(copied(&snapshot, 1).unwrap(), b"data");
}

#[test]
fn direct_lha_test_detects_replacement_before_it_reports_verified_bytes() {
    use crate::archive::{IntegrityMode, test_archive};
    let folder = Folder::new();
    let path = folder.path().join("notes.lzh");
    std::fs::copy(fixture("test_read_format_lha_lh6.lzh"), &path).unwrap();
    let snapshot = builtin_registry()
        .open(
            &path,
            &Default::default(),
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap();
    let replacement = folder.path().join("replacement.lzh");
    std::fs::copy(fixture("test_read_format_lha_header3.lzh"), &replacement).unwrap();
    std::fs::rename(replacement, &path).unwrap();
    let changed = test_archive(
        &snapshot,
        &Default::default(),
        IntegrityMode::Test,
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    );
    assert!(
        matches!(changed, Err(ArchiveError::SourceChanged)),
        "{changed:?}"
    );
}
