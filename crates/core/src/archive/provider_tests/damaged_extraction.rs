//! Extractions of ZIP and 7z archives and of single streams with damaged
//! files (#1062). Files are left out, and a password that could be wrong
//! stops the extraction.

use super::super::members::test_support::{
    Folder, leaves_out, leaves_out_what_a_test_finds, misses_the_rest,
};
use super::methods::{PASSWORD, corpus, data_range, id, open_with, read};
use super::*;

fn extract(snapshot: &ArchiveSnapshot, folder: &TempArchive) -> ExtractionReport {
    extract_archive(
        snapshot,
        &ExtractionSelection::All,
        &folder.directory.join("out"),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap()
}

/// The report of an extraction that a password stopped. Nothing is left out.
fn stopped_by_the_password(report: &ExtractionReport) {
    assert_eq!(report.status, ExtractionStatus::Failed, "{report:?}");
    assert!(
        matches!(
            report.error,
            Some(ArchiveError::WrongPassword {
                evidence: PasswordEvidence::Checksum,
                ..
            })
        ),
        "{report:?}"
    );
    assert_eq!((report.unread(), report.damage.is_none()), (0, true));
}

#[test]
fn a_damaged_file_of_a_zip_is_left_out_with_every_method() {
    let mut checked = 0;
    for name in ["7zip-plain.zip", "cpython-plain.zip", "libarchive-zstd.zip"] {
        let bytes = corpus(name);
        let listing = TempArchive::new(&bytes).open();
        for entry in listing.entries.iter().filter(|entry| entry.size > 0) {
            let range = data_range(&bytes, &listing, entry.id);
            let mut changed = bytes.clone();
            changed[range.start + range.len() / 2] ^= 0x55;
            let file = TempArchive::new(&changed);
            let snapshot = file.open();
            if matches!(
                read(&snapshot, entry.id),
                Err(ArchiveError::InvalidArchive(_))
            ) {
                leaves_out(&snapshot, &[entry.id]);
                checked += 1;
            }
        }
    }
    assert!(checked > 8, "{checked}");
}

/// The verifier accepts the password, so a wrong authentication code is
/// damage.
#[test]
fn a_damaged_file_with_aes_is_left_out() {
    let bytes = corpus("7zip-aes256.zip");
    let listing = TempArchive::new(&bytes).open();
    let mut changed = bytes.clone();
    let damaged: Vec<EntryId> = [0, 2]
        .into_iter()
        .map(|index| listing.entries[index].id)
        .collect();
    for &entry in &damaged {
        changed[data_range(&bytes, &listing, entry).end - 1] ^= 0x40;
    }
    let file = TempArchive::new(&changed);
    let snapshot = open_with(&file.path, PASSWORD).unwrap();
    leaves_out(&snapshot, &damaged);
}

/// With ZipCrypto a damaged file looks like a wrong password, until the
/// password has opened another file.
#[test]
fn a_file_with_zipcrypto_stops_until_the_password_is_proven() {
    let bytes = corpus("7zip-zipcrypto.zip");
    let listing = TempArchive::new(&bytes).open();
    let encrypted: Vec<_> = (listing.entries.iter())
        .filter(|entry| entry.encrypted && entry.size > 0)
        .collect();
    let damaged = |entry: EntryId| {
        let mut changed = bytes.clone();
        changed[data_range(&bytes, &listing, entry).end - 5] ^= 0x10;
        let file = TempArchive::new(&changed);
        let snapshot = open_with(&file.path, PASSWORD).unwrap();
        (file, snapshot)
    };
    let (file, snapshot) = damaged(encrypted[0].id);
    let report = extract(&snapshot, &file);
    stopped_by_the_password(&report);
    assert_eq!(report.incomplete.unwrap().entry_id, encrypted[0].id);

    let (_file, snapshot) = damaged(encrypted[1].id);
    leaves_out(&snapshot, &[encrypted[1].id]);
}

/// Two solid blocks of a 7z, of three files and of two.
fn two_blocks() -> Vec<u8> {
    let mut writer = sevenz_rust2::ArchiveWriter::new(std::io::Cursor::new(Vec::new())).unwrap();
    for names in [&["a.txt", "b.txt", "c.txt"][..], &["d.txt", "e.txt"]] {
        let files = names
            .iter()
            .map(|name| sevenz_rust2::ArchiveEntry::new_file(name))
            .collect();
        let readers = names
            .iter()
            .map(|name| sevenz_rust2::SourceReader::new(name.as_bytes()))
            .collect();
        writer.push_archive_entries(files, readers).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

/// `two_blocks` with a wrong byte in the data of each file of `damaged` of
/// the first block.
fn damaged_block(damaged: &[usize]) -> Vec<u8> {
    let mut bytes = two_blocks();
    // LZMA2 keeps so few bytes as they are.
    let data = b"a.txtb.txtc.txt";
    let at = bytes.windows(15).position(|part| part == data).unwrap();
    for file in damaged {
        bytes[at + 5 * file] ^= 1;
    }
    bytes
}

/// The decoder goes on after a wrong checksum, and the checksum of each later
/// file says whether it is right (#1067).
#[test]
fn the_files_after_a_damaged_one_in_a_block_are_judged_by_their_checksums() {
    for (changed, damaged) in [
        (&[1][..], &["b.txt"][..]),
        (&[0, 1], &["a.txt", "b.txt"]),
        (&[0, 2], &["a.txt", "c.txt"]),
        (&[2], &["c.txt"]),
    ] {
        let file = TempArchive::new(&damaged_block(changed));
        let snapshot = file.open();
        let damaged: Vec<EntryId> = damaged.iter().map(|name| id(&snapshot, name)).collect();
        let report = leaves_out(&snapshot, &damaged);
        assert_eq!(report.warnings.len(), 1, "{:?}", report.warnings);
        assert_eq!(
            leaves_out_what_a_test_finds(&snapshot).skipped.len(),
            damaged.len()
        );
        // One file alone, after the damaged ones that it needs.
        for entry in &snapshot.entries {
            let read = read(&snapshot, entry.id);
            assert_eq!(read.is_err(), damaged.contains(&entry.id), "{read:?}");
        }
    }
}

/// A block of three files, without a checksum for the file `unchecked` and
/// with a wrong byte in the data of the file `damaged`.
fn unchecked_block(unchecked: usize, damaged: Option<usize>) -> TempArchive {
    let mut writer = sevenz_rust2::ArchiveWriter::new(std::io::Cursor::new(Vec::new())).unwrap();
    let data = [&b"first"[..], b"other", b"third"];
    let files = ["a", "b", "c"].map(sevenz_rust2::ArchiveEntry::new_file);
    let readers = data.map(sevenz_rust2::SourceReader::new);
    writer
        .push_archive_entries(files.into(), readers.into())
        .unwrap();
    let mut bytes = writer.finish().unwrap().into_inner();
    let sums: Vec<u8> = data
        .iter()
        .flat_map(|data| crc32fast::hash(data).to_le_bytes())
        .collect();
    // The writer does not pack so short a header.
    let at = (bytes.windows(12).position(|part| part == sums)).expect("the checksums");
    // A bit for each file instead of "all are there".
    assert_eq!(bytes[at - 1], 1);
    let sum = at + 4 * unchecked;
    bytes.drain(sum..sum + 4);
    bytes.splice(at - 1..at, [0, 0b1110_0000 ^ (0b1000_0000 >> unchecked)]);
    let size = u64::from_le_bytes(bytes[20..28].try_into().unwrap()) + 1 - 4;
    bytes[20..28].copy_from_slice(&size.to_le_bytes());
    if let Some(damaged) = damaged {
        let data = data.concat();
        let at = (bytes.windows(15).position(|part| part == data)).unwrap();
        bytes[at + 5 * damaged] ^= 1;
    }
    TempArchive::new(&super::sevenz::with_start_header_crcs(bytes))
}

/// Nothing says that such a file is right after damage in its block.
#[test]
fn a_file_without_a_checksum_after_a_damaged_one_is_left_out() {
    let file = unchecked_block(2, None);
    let whole = extract(&file.open(), &file);
    assert_eq!((whole.files_written, whole.is_whole()), (3, true));

    let file = unchecked_block(2, Some(1));
    let snapshot = file.open();
    let report = leaves_out(&snapshot, &[id(&snapshot, "b"), id(&snapshot, "c")]);
    assert_eq!(report.warnings.len(), 2, "{:?}", report.warnings);
    assert!(
        report.warnings[1].contains(
            "comes after damaged data in its solid block, and it has no checksum of its own"
        ),
        "{:?}",
        report.warnings
    );
}

/// A later file that is right does not confirm an earlier one that has no
/// checksum. The caller that needs the whole block is told.
#[test]
fn a_good_file_at_the_end_of_a_damaged_block_does_not_confirm_the_block() {
    for damaged in [None, Some(1)] {
        let file = unchecked_block(0, damaged);
        let snapshot = file.open();
        let policy = FilenamePolicy::default();
        let limits = StreamLimits::user_started();
        let mut stream = snapshot
            .session
            .begin_stream(&policy, &limits, &CancellationToken::new())
            .unwrap();
        let mut copy = |name: &str| {
            let entry = id(&snapshot, name);
            let copied = stream.copy_entry(entry, &mut std::io::sink(), &mut |_| {});
            (copied.unwrap().crc32_verified, stream.block_is_damaged())
        };
        assert_eq!(copy("a"), (false, false));
        assert_eq!(copy("c"), (true, damaged.is_some()));
    }
}

/// Data that does not decode ends the block: the files after it cannot be
/// read, and the other block can.
#[test]
fn the_files_after_data_that_does_not_decode_in_a_block_are_left_out() {
    let mut writer = sevenz_rust2::ArchiveWriter::new(std::io::Cursor::new(Vec::new())).unwrap();
    let mut state = 1_u32;
    let mut noise = |length: usize| -> Vec<u8> {
        std::iter::repeat_with(|| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 24) as u8
        })
        .take(length)
        .collect()
    };
    let block = [
        ("a.bin", noise(50_000)),
        ("b.bin", noise(70_000)),
        ("c.bin", noise(10)),
        ("d.bin", noise(10)),
    ];
    for files in [&block[..], &[("e.bin", noise(10))]] {
        let entries = files
            .iter()
            .map(|(name, _)| sevenz_rust2::ArchiveEntry::new_file(name))
            .collect();
        let readers = files
            .iter()
            .map(|(_, data)| sevenz_rust2::SourceReader::new(&data[..]))
            .collect();
        writer.push_archive_entries(entries, readers).unwrap();
    }
    let mut bytes = writer.finish().unwrap().into_inner();
    // The LZMA2 chunks keep the noise as it is. The second one starts in the
    // second file.
    let length = usize::from(u16::from_be_bytes([bytes[33], bytes[34]])) + 1;
    assert_eq!(bytes[32], 1);
    assert!((50_000..120_000).contains(&length), "{length}");
    let next = 32 + 3 + length;
    assert_eq!(bytes[next], 2);
    bytes[next] = 0x40;
    let file = TempArchive::new(&bytes);
    let snapshot = file.open();
    let damaged = ["b.bin", "c.bin", "d.bin"].map(|name| id(&snapshot, name));
    let report = leaves_out(&snapshot, &damaged);
    assert_eq!(report.warnings.len(), 2, "{:?}", report.warnings);
    let after = &report.warnings[1];
    assert!(
        after.contains("the entry comes after damaged data in its solid block.")
            && after.ends_with("The same is true of 1 more file."),
        "{after}"
    );
}

/// 7z has nothing to check a password with but the data.
#[test]
fn a_damaged_7z_with_a_password_stops_with_the_password() {
    let bytes = super::sevenz::protected_block(PASSWORD, None);
    let snapshot = open_with(&bytes.path, PASSWORD).unwrap();
    assert_eq!(
        extract(&snapshot, &bytes).status,
        ExtractionStatus::Completed
    );
    let wrong = super::sevenz::protected_block(PASSWORD, Some(1));
    let snapshot = open_with(&wrong.path, PASSWORD).unwrap();
    stopped_by_the_password(&extract(&snapshot, &wrong));
}

/// A stream is one file, so nothing is written, and the error is still in
/// the report.
#[test]
fn a_damaged_stream_leaves_no_file() {
    use std::io::Write as _;
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(&vec![b'x'; 200_000]).unwrap();
    let mut bytes = encoder.finish().unwrap();
    // Its CRC-32.
    let at = bytes.len() - 6;
    bytes[at] ^= 1;
    let file = TempArchive::new(&bytes);
    let snapshot = file.open();
    let report = leaves_out(&snapshot, &[0]);
    assert_eq!((report.files_written, report.bytes_written), (0, 0));
}

/// The files of a solid setup program are read through one stream, which says
/// at its end again that it is damaged. A test names the files all the same.
#[test]
fn the_files_of_a_damaged_setup_program_are_left_out() {
    let mut bytes = include_bytes!("../../../../../tests/fixtures/inno/solid-zip.bin").to_vec();
    // In the packed data of the first of its three files.
    bytes[1_043] ^= 1;
    let file = TempArchive::new(&bytes);
    let report = leaves_out_what_a_test_finds(&file.open());
    assert_eq!((report.unread(), report.files_written), (3, 0));
}

/// An archive that ends too early, or has a damaged header before its end,
/// can hold more than its list shows (#1066).
#[test]
fn an_extraction_says_that_the_archive_was_not_read_to_its_end() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let read = |name: &str| fs::read(fixtures.join(name)).unwrap();
    let rar = include_str!("../../../../../tests/fixtures/rar-v50-compat.hex")
        .split_whitespace()
        .collect::<String>();
    let rar = (0..rar.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&rar[at..at + 2], 16).unwrap())
        .collect();
    for (name, bytes) in [
        (
            "cut.lzh",
            read("libarchive-lha/test_read_format_lha_lh6.lzh"),
        ),
        ("cut.arj", read("arj/method1.arj")),
        ("cut.arc", read("arc/method5.arc")),
        ("cut.ace", read("ace/solid.ace")),
        ("cut.rar", rar),
    ] {
        let folder = Folder::new();
        let open = |bytes: &[u8]| {
            open_archive(
                &folder.write(name, bytes),
                &FilenamePolicy::default(),
                &ArchiveLimits::default(),
                &CancellationToken::new(),
            )
        };
        let whole = open(&bytes).unwrap();
        assert!(extract_all(&whole, &folder).is_whole(), "{name}");
        // The shortest cut that takes a file away.
        let (snapshot, good) = (1..bytes.len())
            .find_map(|cut| {
                let snapshot = open(&bytes[..bytes.len() - cut]).ok()?;
                let fewer = snapshot.entries.len() < whole.entries.len();
                let good = snapshot
                    .entries
                    .iter()
                    .find(|entry| entry.kind == EntryKind::File)?
                    .id;
                fewer.then_some((snapshot, good))
            })
            .unwrap_or_else(|| panic!("{name}"));
        misses_the_rest(&snapshot, good);
    }
}

fn extract_all(snapshot: &ArchiveSnapshot, folder: &Folder) -> ExtractionReport {
    extract_archive(
        snapshot,
        &ExtractionSelection::All,
        &folder.path().join("whole"),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap()
}
