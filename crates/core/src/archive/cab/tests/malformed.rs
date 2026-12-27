//! Damaged and hostile cabinets: every count, offset and size is checked, a
//! failure names what is wrong, and nothing panics, hangs or takes memory
//! for data that is not there.

use std::collections::BTreeSet;
use std::sync::Arc;

use super::super::super::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, EntryVerdict, IntegrityMode,
    StreamLimits, TestOutcome, TestReport, preview_entry, test_archive,
};
#[cfg(windows)]
use super::super::super::{ExtractionLimits, ExtractionSelection, extract_archive};
use super::super::bytes::{CabinetFile, MemoryBytes};
use super::super::format::Cabinet;
use super::build::{FileSpec, build, build_folders, file, spec};
use super::fixtures::{Folder, fixture, fixtures, open};
use crate::archive::members::test_support::{
    extract_refusal, leaves_out, leaves_out_what_a_test_finds, leaves_unread, reads_damage_once,
};

/// Why a test failed the entry, if it did.
fn failure(verdict: &EntryVerdict) -> Option<&str> {
    match verdict {
        EntryVerdict::Damaged { reason } | EntryVerdict::Unreadable { reason } => Some(reason),
        _ => None,
    }
}

fn test(snapshot: &ArchiveSnapshot) -> Result<TestReport, ArchiveError> {
    test_archive(
        snapshot,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
}

fn open_bytes(folder: &Folder, bytes: &[u8]) -> Result<ArchiveSnapshot, ArchiveError> {
    open(&folder.write("case.cab", bytes))
}

/// The reason the file is refused.
fn refused(folder: &Folder, bytes: &[u8]) -> String {
    match open_bytes(folder, bytes) {
        Err(ArchiveError::InvalidArchive(reason) | ArchiveError::Unsupported(reason)) => reason,
        other => panic!("not refused: {other:?}"),
    }
}

/// Read all of it; only a panic, a hang or memory is a failure here.
fn exercise(folder: &Folder, bytes: &[u8]) {
    let Ok(snapshot) = open_bytes(folder, bytes) else {
        return;
    };
    let _ = test(&snapshot);
    for entry in snapshot.entries.iter().take(4) {
        let _ = preview_entry(
            &snapshot,
            entry.id,
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        );
        let _ = snapshot.session.metadata_properties(Some(entry.id));
    }
}

/// Each folder has a method (#1070).
#[test]
fn a_folder_with_a_method_that_is_not_known_is_left_out_alone() {
    let folder = Folder::new();
    let cabinet = |method| {
        build_folders(&[
            (file("a.txt", b"first"), 0),
            (file("b.txt", b"second"), method),
            (file("c.txt", b"third"), 0),
        ])
    };
    leaves_out(&open_bytes(&folder, &cabinet(0)).unwrap(), &[]);
    let snapshot = open_bytes(&folder, &cabinet(7)).unwrap();
    leaves_unread(&snapshot, 1, "method");
}

/// A small generator, so that a failure repeats.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit.max(1) as u64) as usize
    }
}

#[test]
fn cabinets_cut_anywhere_fail_or_list_what_is_there() {
    let folder = Folder::new();
    for (_, bytes) in fixtures() {
        let length = bytes.len();
        let step = (length / 48).max(1);
        for cut in (0..length)
            .step_by(step)
            .chain(length.saturating_sub(8)..length)
        {
            exercise(&folder, &bytes[..cut]);
        }
    }
}

#[test]
fn changed_bytes_never_panic() {
    let folder = Folder::new();
    let mut random = Random(0x5eed_0086);
    for (_, original) in fixtures() {
        for _ in 0..40 {
            let mut bytes = original.clone();
            // Half of the changes are in the records.
            let range = if random.below(2) == 0 {
                bytes.len().min(256)
            } else {
                bytes.len()
            };
            for _ in 0..=random.below(4) {
                let at = random.below(range);
                bytes[at] = match random.below(4) {
                    0 => 0xff,
                    1 => 0,
                    2 => bytes[at] ^ (1 << random.below(8)),
                    _ => random.next() as u8,
                };
            }
            exercise(&folder, &bytes);
        }
    }
}

/// The data blocks of a cabinet: where each header is and how many bytes
/// it stores.
fn pieces(bytes: &[u8]) -> Vec<(usize, usize)> {
    let file = CabinetFile::new(Arc::new(MemoryBytes(bytes.to_vec())), "case.cab");
    let cabinet = Cabinet::read(file, &|| Ok(())).unwrap();
    let reserve = usize::from(cabinet.header.data_reserve);
    cabinet
        .folders
        .iter()
        .flat_map(|folder| folder.pieces.clone())
        .map(|piece| (piece.at as usize, 8 + reserve + usize::from(piece.packed)))
        .collect()
}

/// A block checksum stops changed data before a decoder sees it, so take
/// the checksums away and change the data the decoders read.
#[test]
fn changed_compressed_data_never_panics() {
    let folder = Folder::new();
    let mut random = Random(0x5eed_1a2b);
    for name in ["lzx15.cab", "lzx21.cab", "mszip.cab", "gcab-mszip.cab"] {
        let mut original = fixture(name);
        let blocks = pieces(&original);
        for &(at, _) in &blocks {
            original[at..at + 4].fill(0);
        }
        for _ in 0..150 {
            let mut bytes = original.clone();
            let (at, length) = blocks[random.below(blocks.len())];
            for _ in 0..=random.below(6) {
                let offset = at + 8 + random.below(length - 8);
                bytes[offset] = random.next() as u8;
            }
            exercise(&folder, &bytes);
        }
    }
}

/// A changed byte in a block fails the files of that block, and the files
/// after it in a compressed folder, by the checksum and with the cabinet's
/// name; the files before it still read.
#[test]
fn a_wrong_checksum_fails_the_block_and_names_the_cabinet() {
    let folder = Folder::new();
    let stored = build(&spec(vec![
        file("a.bin", &[1; 30_000]),
        file("b.bin", &[2; 5_000]),
        file("c.bin", &[3; 100]),
    ]));
    // The second block of the second folder holds the end of zeros.bin and
    // random.bin; in the cabinet made here, the second block holds the end
    // of b.bin and c.bin.
    for (name, original, block, first_damaged) in [
        ("mszip.cab", fixture("mszip.cab"), 2, 3),
        ("lzx15.cab", fixture("lzx15.cab"), 2, 3),
        ("lzx21.cab", fixture("lzx21.cab"), 2, 3),
        ("stored", stored, 1, 1),
    ] {
        let mut bytes = original;
        let (at, _) = pieces(&bytes)[block];
        bytes[at + 10] ^= 0x55;
        let snapshot = open_bytes(&folder, &bytes).unwrap();
        let report = test(&snapshot).unwrap();
        assert_eq!(report.outcome, TestOutcome::Damaged, "{name}");
        let failed: Vec<usize> = report
            .entries
            .iter()
            .filter(|entry| failure(&entry.verdict).is_some())
            .map(|entry| entry.entry_id as usize)
            .collect();
        assert_eq!(failed.first(), Some(&first_damaged), "{name}: {report:?}");
        let error = failure(&report.entries[first_damaged].verdict).unwrap();
        assert!(error.contains("checksum"), "{name}: {error}");
        assert!(error.contains("case.cab"), "{name}: {error}");
        for entry in &report.entries[..first_damaged] {
            assert!(failure(&entry.verdict).is_none(), "{name}: {entry:?}");
        }
        leaves_out_what_a_test_finds(&snapshot);
    }
}

/// Files after the damage in a folder fail without decoding it again.
#[test]
fn a_damaged_folder_is_read_once() {
    let folder = Folder::new();
    let names: Vec<String> = (0..400).map(|n| format!("{n}.bin")).collect();
    let files = names.iter().map(|name| file(name, &[7; 1_000])).collect();
    // The data is stored, whatever the method says, so nothing decodes.
    let mut cabinet = spec(files);
    cabinet.method = 1;
    let bytes = build(&cabinet);
    let snapshot = open_bytes(&folder, &bytes).unwrap();
    assert_eq!(reads_damage_once(&snapshot, bytes.len()), 400);
}

/// Blocks without a checksum read, and their files are reported
/// unverified, with the report saying why.
#[test]
fn files_without_checksums_are_unverified() {
    let folder = Folder::new();
    let mut cabinet = spec(vec![file("a.txt", b"alpha"), file("b.txt", b"beta")]);
    cabinet.checksums = false;
    let snapshot = open_bytes(&folder, &build(&cabinet)).unwrap();
    let report = test(&snapshot).unwrap();
    assert_eq!(report.unverified, 2, "{report:?}");
    assert!(
        report
            .checks
            .iter()
            .any(|check| check.contains("None of the 1 data blocks records a checksum")),
        "{:?}",
        report.checks
    );
}

/// Methods and windows MS-CAB does not define are named; the files are
/// listed and refused, and a test reports them as not read.
#[test]
fn methods_arcforge_does_not_decode_are_named() {
    let folder = Folder::new();
    for (method, named) in [
        (0x0972, "Quantum and a window of 2^9 bytes"),
        (0x1672, "Quantum and a window of 2^22 bytes"),
        (0x0005, "method 0x0005"),
        (0x1a03, "LZX and a window of 2^26 bytes"),
    ] {
        let mut cabinet = spec(vec![file("a.txt", b"alpha")]);
        cabinet.method = method;
        let snapshot = open_bytes(&folder, &build(&cabinet)).unwrap();
        assert_eq!(snapshot.entries.len(), 1);
        let warning = &snapshot.entries[0].warnings[0];
        assert!(warning.contains(named), "{method:#x}: {warning}");
        let result = preview_entry(
            &snapshot,
            0,
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        );
        assert!(
            matches!(&result, Err(ArchiveError::Unsupported(reason)) if reason.contains(named)),
            "{method:#x}: {result:?}"
        );
        let report = test(&snapshot).unwrap();
        assert_ne!(report.outcome, TestOutcome::Verified, "{method:#x}");
    }
}

/// A Quantum frame that decodes reads; one cut short, or one of noise,
/// is reported damaged and never read past, and nothing panics.
#[test]
fn damaged_quantum_frames_are_reported() {
    // "abcabcabc": three literals and a match, in a 1 KiB window.
    const FRAME: [u8; 7] = [0xc8, 0x53, 0xec, 0x9e, 0xd0, 0x00, 0x00];
    const QUANTUM_1_KIB: u16 = 0x0a22;
    let folder = Folder::new();
    let cabinet = |data: Vec<u8>, checksums: bool| {
        let mut cabinet = spec(vec![file("a.txt", b"abcabcabc")]);
        cabinet.method = QUANTUM_1_KIB;
        cabinet.checksums = checksums;
        cabinet.blocks = Some(vec![(data, 9)]);
        build(&cabinet)
    };
    let read = |bytes: &[u8]| {
        let snapshot = open_bytes(&folder, bytes).unwrap();
        preview_entry(
            &snapshot,
            0,
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
        .map(|preview| preview.bytes)
    };
    assert_eq!(read(&cabinet(FRAME.to_vec(), true)).unwrap(), b"abcabcabc");
    let cut = read(&cabinet(FRAME[..3].to_vec(), true));
    assert!(
        matches!(&cut, Err(ArchiveError::InvalidArchive(reason))
            if reason.contains("damaged Quantum data") && reason.contains("ends before")),
        "{cut:?}"
    );
    let snapshot = open_bytes(&folder, &cabinet(FRAME[..3].to_vec(), true)).unwrap();
    let report = test(&snapshot).unwrap();
    assert!(
        report
            .entries
            .iter()
            .any(|entry| failure(&entry.verdict).is_some_and(|reason| reason.contains("Quantum"))),
        "{report:?}"
    );
    // Noise of every length up to a few blocks' worth: any result but a
    // panic, and no file read as more or less than its size.
    let mut state = 0x828_u64;
    for length in [2, 5, 64, 700, 4096] {
        for _ in 0..16 {
            let noise: Vec<u8> = (0..length)
                .map(|_| {
                    state = state
                        .wrapping_mul(6_364_136_223_846_793_005)
                        .wrapping_add(1_442_695_040_888_963_407);
                    (state >> 56) as u8
                })
                .collect();
            if let Ok(bytes) = read(&cabinet(noise, false)) {
                assert_eq!(bytes.len(), 9);
            }
        }
    }
}

/// The records are checked against the cabinet before anything is listed.
#[test]
fn record_counts_and_offsets_are_checked() {
    let folder = Folder::new();
    let good = build(&spec(vec![file("a.txt", b"alpha")]));
    let set = |at: usize, bytes: &[u8]| {
        let mut changed = good.clone();
        changed[at..at + bytes.len()].copy_from_slice(bytes);
        changed
    };
    for (bytes, reason) in [
        (set(8, &20_u32.to_le_bytes()), "less than the header"),
        (
            set(16, &9_000_u32.to_le_bytes()),
            "file records are said to start",
        ),
        (set(28, &500_u16.to_le_bytes()), "records go past its end"),
        (set(26, &0_u16.to_le_bytes()), "the cabinet has 0"),
        (good[..20].to_vec(), "shorter than a cabinet header"),
    ] {
        let found = refused(&folder, &bytes);
        assert!(found.contains(reason), "{reason}: {found}");
    }
    // A file whose record continues from a cabinet the header does not
    // name.
    let mut orphan = file("a.txt", b"alpha");
    orphan.folder = Some(0xfffd);
    let found = refused(&folder, &build(&spec(vec![orphan])));
    assert!(found.contains("header names none"), "{found}");
    // A name of 256 bytes and no end.
    let long = FileSpec {
        name: vec![b'a'; 300],
        ..file("x", b"x")
    };
    let found = refused(&folder, &build(&spec(vec![long])));
    assert!(found.contains("longer than the 255 bytes"), "{found}");
}

/// Sizes and offsets that reach past the folder's data list the file and
/// refuse to read it; a size of 4 GiB takes no memory.
#[test]
fn files_past_their_folder_are_listed_and_refused() {
    let folder = Folder::new();
    let mut huge = file("huge.bin", b"tiny");
    huge.size = Some(u32::MAX);
    let mut far = file("far.bin", b"");
    far.offset = Some(u32::MAX - 1);
    far.size = Some(1);
    let snapshot = open_bytes(&folder, &build(&spec(vec![huge, far]))).unwrap();
    assert_eq!(snapshot.entries.len(), 2);
    for entry in &snapshot.entries {
        assert!(
            entry
                .warnings
                .iter()
                .any(|warning| warning.contains("holds 4 bytes")),
            "{:?}",
            entry.warnings
        );
    }
    let report = test(&snapshot).unwrap();
    assert_eq!(report.outcome, TestOutcome::Damaged);
}

/// Names that leave the destination and drive names are listed with `/` for
/// `\` and never written. Windows device names get another name on Windows.
#[test]
fn names_that_leave_the_destination_are_listed_and_never_written() {
    let folder = Folder::new();
    for name in [
        "..\\escape",
        "\\absolute",
        "a\\..\\..\\escape",
        "C:\\escape",
    ] {
        let snapshot = open_bytes(&folder, &build(&spec(vec![file(name, b"x")]))).unwrap();
        assert_eq!(snapshot.entries[0].name.display, name.replace('\\', "/"));
        let error = extract_refusal(&snapshot);
        assert!(
            matches!(error, ArchiveError::UnsafeEntryPath { .. }),
            "{name}: {error:?}"
        );
    }
    #[cfg(windows)]
    for (name, written) in [
        ("con.txt", "con_.txt"),
        ("docs\\NUL", "docs/NUL_"),
        ("aux\\x.txt", "aux_/x.txt"),
    ] {
        let snapshot = open_bytes(&folder, &build(&spec(vec![file(name, b"x")]))).unwrap();
        let output = folder.0.join("out");
        let report = extract_archive(
            &snapshot,
            &ExtractionSelection::All,
            &output,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(report.changed_names.len(), 1, "{name}: {report:?}");
        assert_eq!(std::fs::read(output.join(written)).unwrap(), b"x");
        std::fs::remove_dir_all(&output).unwrap();
    }
}

/// Data after a cabinet that is not a signature is reported as no part of
/// it; a cabinet cut short lists its files and fails the ones cut off.
#[test]
fn trailing_data_and_cut_cabinets_are_reported() {
    let folder = Folder::new();
    let mut bytes = fixture("none.cab");
    bytes.extend_from_slice(b"trailing bytes");
    let snapshot = open_bytes(&folder, &bytes).unwrap();
    assert!(
        snapshot
            .warnings
            .iter()
            .any(|warning| warning.contains("14 bytes after the cabinet")),
        "{:?}",
        snapshot.warnings
    );
    assert!(snapshot.session.unlisted_part().is_some());

    // The second folder of mszip.cab, zeros.bin and random.bin, is cut.
    let whole = fixture("mszip.cab");
    let snapshot = open_bytes(&folder, &whole[..whole.len() - 100]).unwrap();
    assert_eq!(snapshot.entries.len(), 5);
    let report = test(&snapshot).unwrap();
    assert_eq!(report.outcome, TestOutcome::Damaged);
    assert!(report.archive_damage.unwrap().contains("cut short"));
    let failed: Vec<bool> = report
        .entries
        .iter()
        .map(|entry| failure(&entry.verdict).is_some())
        .collect();
    assert_eq!(failed, [false, false, false, true, true]);
}

/// Cancel stops a read between blocks, of LZX and of Quantum folders.
#[test]
fn cancel_stops_a_read() {
    for name in ["lzx21.cab", "quantum-folders.cab"] {
        cancel_stops_reading(name);
    }
}

fn cancel_stops_reading(name: &str) {
    let folder = Folder::new();
    let snapshot = open_bytes(&folder, &fixture(name)).unwrap();
    let cancel = CancellationToken::new();
    cancel.cancel();
    let result = test_archive(
        &snapshot,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &StreamLimits::default(),
        &cancel,
        &mut |_| {},
    );
    assert!(matches!(result, Err(ArchiveError::Cancelled)), "{result:?}");
    // A cancel that comes while a file is decoded stops it at the next
    // block.
    let cancel = CancellationToken::new();
    let mut calls = 0;
    let result = test_archive(
        &snapshot,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &StreamLimits::default(),
        &cancel,
        &mut |_| {
            calls += 1;
            if calls == 2 {
                cancel.cancel();
            }
        },
    );
    assert!(
        matches!(&result, Err(ArchiveError::Cancelled))
            || result.as_ref().is_ok_and(|report| report.stopped.is_some()),
        "{result:?}"
    );
}

/// The read limit and the decoder memory limit apply to the work a file
/// takes.
#[test]
fn limits_apply_to_what_reading_takes() {
    for name in ["lzx21.cab", "quantum-folders.cab"] {
        limits_apply(name);
    }
    // A Quantum folder with a 2 MiB window takes the window and two blocks.
    let folder = Folder::new();
    let snapshot = open_bytes(&folder, &fixture("quantum-far.cab")).unwrap();
    let limits = ArchiveLimits {
        decoder_memory: crate::archive::DecoderMemory::Allowed(2 * 1024 * 1024),
        ..ArchiveLimits::default()
    };
    let result = preview_entry(&snapshot, 0, &limits, &CancellationToken::new());
    assert!(
        matches!(&result, Err(ArchiveError::LimitExceeded(_))),
        "{result:?}"
    );
}

fn limits_apply(name: &str) {
    let folder = Folder::new();
    let snapshot = open_bytes(&folder, &fixture(name)).unwrap();
    let limits = ArchiveLimits {
        max_read_bytes: 1_000,
        ..ArchiveLimits::default()
    };
    let last = snapshot.entries.len() as u64 - 1;
    let result = preview_entry(&snapshot, last, &limits, &CancellationToken::new());
    assert!(
        matches!(&result, Err(ArchiveError::LimitExceeded(_))),
        "{result:?}"
    );
    assert!(!snapshot.session.preview_within(last, &limits));
}

/// A cabinet in memory whose reads fail after the first `left`.
#[derive(Debug)]
struct Failing {
    bytes: MemoryBytes,
    left: std::sync::atomic::AtomicUsize,
}

impl super::super::bytes::CabinetBytes for Failing {
    fn len(&self) -> u64 {
        self.bytes.len()
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        use std::sync::atomic::Ordering::Relaxed;
        self.left
            .try_update(Relaxed, Relaxed, |left| left.checked_sub(1))
            .map_err(|_| ArchiveError::Io("the disk failed".into()))?;
        self.bytes.read_at(offset, buffer)
    }

    fn check_unchanged(&self) -> Result<(), ArchiveError> {
        Ok(())
    }
}

/// A cabinet that cannot be read is neither short nor damaged.
#[test]
fn a_disk_that_fails_does_not_make_a_cabinet_damaged() {
    let bytes = build_folders(&[(file("a.txt", b"text"), 0), (file("b.txt", b"more"), 0)]);
    for left in 0.. {
        let failing = Arc::new(Failing {
            bytes: MemoryBytes(bytes.clone()),
            left: left.into(),
        });
        match Cabinet::read(CabinetFile::new(failing, "a.cab"), &|| Ok(())) {
            Err(ArchiveError::Io(reason)) => assert_eq!(reason, "the disk failed"),
            Ok(cabinet) => {
                assert!(cabinet.damage.is_empty(), "{:?}", cabinet.damage);
                assert!(left > 2);
                break;
            }
            Err(other) => panic!("{left}: {other:?}"),
        }
    }
}
