//! A genuine split ZIP stays unavailable (#84, #491): each of its files is
//! refused with that reason, and neither ZIP64 nor concatenation is taken
//! for one.

use super::*;

fn diagnose(path: &Path) -> OpenFailure {
    let error = open_with_limits(path, &ArchiveLimits::default()).expect_err("does not open");
    diagnose_open(path, &error).failure
}

fn scan(path: &Path) -> Result<ArchiveSnapshot, ArchiveError> {
    scan_entries(
        path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
}

/// A local header for a stored, unencrypted `name` holding `data`.
fn local_header(name: &[u8], data: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    push32(&mut bytes, 0x0403_4b50);
    push16(&mut bytes, 20);
    push16(&mut bytes, 0);
    push16(&mut bytes, 0);
    push16(&mut bytes, 0);
    push16(&mut bytes, 0x5821);
    push32(&mut bytes, crc32fast::hash(data));
    push32(&mut bytes, u32_len(data));
    push32(&mut bytes, u32_len(data));
    push16(&mut bytes, u16_len(name));
    push16(&mut bytes, 0);
    bytes.extend_from_slice(name);
    bytes
}

/// A central-directory record for a stored `name` whose local header is
/// at `offset` of disk `disk`.
fn central_record(name: &[u8], data: &[u8], disk: u16, offset: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    push32(&mut bytes, 0x0201_4b50);
    push16(&mut bytes, 0x0314);
    push16(&mut bytes, 20);
    push16(&mut bytes, 0);
    push16(&mut bytes, 0);
    push16(&mut bytes, 0);
    push16(&mut bytes, 0x5821);
    push32(&mut bytes, crc32fast::hash(data));
    push32(&mut bytes, u32_len(data));
    push32(&mut bytes, u32_len(data));
    push16(&mut bytes, u16_len(name));
    push16(&mut bytes, 0);
    push16(&mut bytes, 0);
    push16(&mut bytes, disk);
    push16(&mut bytes, 0);
    push32(&mut bytes, 0);
    push32(&mut bytes, offset);
    bytes.extend_from_slice(name);
    bytes
}

/// A split ZIP of two stored files in three parts, `Notes.z01`,
/// `Notes.z02` and `Notes.zip`, laid out as Info-ZIP's `zip -s` writes
/// one: the spanning signature starts the first part, the first file's
/// data runs on into the second, which holds the second file, and the
/// last part holds the central directory, whose end record names its own
/// disk, the third, as the one the directory starts on.
fn split_zip_set(folder: &Path) -> [PathBuf; 3] {
    let first = (
        b"Field Notes/readings.csv".as_slice(),
        b"time,depth\n".repeat(30),
    );
    let second = (
        b"Field Notes/notes.txt".as_slice(),
        b"calm water\n".repeat(5),
    );
    let mut stream = b"PK\x07\x08".to_vec();
    let first_offset = stream.len();
    stream.extend(local_header(first.0, &first.1));
    stream.extend_from_slice(&first.1);
    let second_offset = stream.len();
    stream.extend(local_header(second.0, &second.1));
    stream.extend_from_slice(&second.1);
    // The first part ends inside the first file's data.
    let cut = 160;
    assert!(first_offset < cut && cut < second_offset);
    let mut directory = central_record(first.0, &first.1, 0, u32::try_from(first_offset).unwrap());
    directory.extend(central_record(
        second.0,
        &second.1,
        1,
        u32::try_from(second_offset - cut).unwrap(),
    ));
    let mut last = directory.clone();
    push32(&mut last, 0x0605_4b50);
    push16(&mut last, 2);
    push16(&mut last, 2);
    push16(&mut last, 2);
    push16(&mut last, 2);
    push32(&mut last, u32_len(&directory));
    push32(&mut last, 0);
    push16(&mut last, 0);
    let parts = [
        folder.join("Notes.z01"),
        folder.join("Notes.z02"),
        folder.join("Notes.zip"),
    ];
    fs::write(&parts[0], &stream[..cut]).unwrap();
    fs::write(&parts[1], &stream[cut..]).unwrap();
    fs::write(&parts[2], last).unwrap();
    parts
}

fn refused_as_split_zip(path: &Path) {
    let name = path.file_name().unwrap().to_string_lossy();
    match open_with_limits(path, &ArchiveLimits::default()) {
        Err(ArchiveError::UnsupportedLayout(UnsupportedLayout::SplitZip)) => {}
        other => panic!("{name}: {:?}", other.map(|snapshot| snapshot.entries.len())),
    }
    let failure = diagnose(path);
    assert_eq!(
        failure,
        OpenFailure::UnsupportedLayout {
            layout: UnsupportedLayout::SplitZip
        },
        "{name}"
    );
    // Nothing offers to read one file of the set as a damaged ZIP.
    assert!(!failure.can_scan(), "{name}");
    assert_eq!(failure.exit_code(), 7, "{name}");
    assert_eq!(
        failure.summary(&name),
        format!("“{name}” is part of a split ZIP archive, which ArcForge cannot open yet.")
    );
    assert!(failure.explanation().contains("(#491)"), "{name}");
}

/// Each file of a split ZIP is refused as one, whichever is opened, and
/// so are its files joined: no part, and not the parts end to end, is
/// read as a ZIP of its own, and the scan does not take the first part
/// for a damaged one.
#[test]
fn every_file_of_a_split_zip_and_its_files_joined_are_refused_as_one() {
    let file = TempArchive::new(b"");
    let parts = split_zip_set(&file.directory);
    for part in &parts {
        refused_as_split_zip(part);
    }
    assert!(matches!(
        scan(&parts[0]),
        Err(ArchiveError::UnsupportedLayout(UnsupportedLayout::SplitZip))
    ));
    for later in &parts[1..] {
        assert!(scan(later).is_err(), "{}", later.display());
    }
    let joined = file.directory.join("Joined.zip");
    let bytes: Vec<u8> = parts
        .iter()
        .flat_map(|part| fs::read(part).unwrap())
        .collect();
    fs::write(&joined, bytes).unwrap();
    refused_as_split_zip(&joined);
    // A copy without the spanning signature still names its other disks.
    let unmarked = file.directory.join("Unmarked.zip");
    fs::write(&unmarked, &fs::read(&joined).unwrap()[4..]).unwrap();
    refused_as_split_zip(&unmarked);
}

/// A ZIP whose end record or ZIP64 locator names a disk other than the
/// first is a split ZIP's last file, refused as such rather than read as a
/// damaged ZIP or as one with its directory where it says.
#[test]
fn an_end_record_or_zip64_locator_naming_another_disk_is_refused_as_a_split_zip() {
    let plain = zip_fixture(&[EntryFixture::stored(b"notes.txt", b"calm water")], b"");
    assert_eq!(TempArchive::new(&plain.bytes).open().entries.len(), 1);
    // This disk, then the disk the directory starts on.
    for field in [4, 6] {
        let mut bytes = plain.bytes.clone();
        bytes[plain.eocd_offset + field..plain.eocd_offset + field + 2]
            .copy_from_slice(&1_u16.to_le_bytes());
        refused_as_split_zip(&TempArchive::new(&bytes).path);
    }
    let zip64 = zip64_fixture();
    assert_eq!(TempArchive::new(&zip64.bytes).open().entries.len(), 1);
    let locator = zip64.eocd_offset - 20;
    // The disk with the ZIP64 end record, then the number of disks.
    for (field, value) in [(4, 1_u32), (16, 2)] {
        let mut bytes = zip64.bytes.clone();
        bytes[locator + field..locator + field + 4].copy_from_slice(&value.to_le_bytes());
        refused_as_split_zip(&TempArchive::new(&bytes).path);
    }
}

fn not_an_archive(path: &Path) {
    let name = path.file_name().unwrap().to_string_lossy();
    let failure = diagnose(path);
    assert!(
        matches!(failure, OpenFailure::NotArchive { .. }),
        "{name}: {failure:?}"
    );
    assert_eq!(failure.exit_code(), 6, "{name}");
}

/// A `.zNN` name shows a split ZIP only beside another file of the set:
/// another `.zNN` of the same name, or a `.zip` whose end record names
/// another disk. A lone `game.z64` or `snapshot.z80`, or a `game.z64`
/// beside a ZIP of one disk of the same name, is not an archive; so is the
/// middle file of a split ZIP alone, which neither starts nor ends as one.
#[test]
fn a_z_number_name_shows_a_split_zip_only_beside_another_file_of_the_set() {
    let file = TempArchive::new(b"");
    let rom = file.directory.join("game.z64");
    fs::write(&rom, b"\x80\x37\x12\x40 a cartridge image").unwrap();
    let snapshot = file.directory.join("snapshot.z80");
    fs::write(&snapshot, b"a ZX Spectrum snapshot").unwrap();
    not_an_archive(&rom);
    not_an_archive(&snapshot);
    let one_disk = zip_fixture(&[EntryFixture::stored(b"game.z64", b"cartridge")], b"");
    fs::write(file.directory.join("game.zip"), &one_disk.bytes).unwrap();
    not_an_archive(&rom);

    let set = file.directory.join("set");
    fs::create_dir(&set).unwrap();
    let [first, middle, last] = split_zip_set(&set);
    let (first_bytes, last_bytes) = (fs::read(&first).unwrap(), fs::read(&last).unwrap());
    fs::remove_file(&first).unwrap();
    refused_as_split_zip(&middle);
    fs::remove_file(&last).unwrap();
    fs::write(&first, &first_bytes).unwrap();
    refused_as_split_zip(&middle);
    fs::remove_file(&first).unwrap();
    not_an_archive(&middle);
    // The last file is found by its name in any case.
    fs::write(set.join("NOTES.ZIP"), &last_bytes).unwrap();
    refused_as_split_zip(&middle);
}

/// A ZIP64 archive whose locator counts no disks, as some writers store
/// it, is one file, and it opens as in Python's zipfile and 7-Zip.
#[test]
fn a_zip64_locator_that_counts_no_disks_is_one_file() {
    let zip64 = zip64_fixture();
    let locator = zip64.eocd_offset - 20;
    let mut bytes = zip64.bytes;
    bytes[locator + 16..locator + 20].copy_from_slice(&0_u32.to_le_bytes());
    let archive = TempArchive::new(&bytes);
    let snapshot = archive.open();
    assert_eq!(snapshot.entries.len(), 1);
    assert_eq!(preview(&snapshot, 0).bytes, b"small ZIP64 payload");
}

/// In the end records of a ZIP of one file, a placeholder or damage where
/// a disk number belongs, and an entry count on this disk that differs
/// from the total, are damage: the open says the ZIP is damaged and offers
/// Scan for Entries, which lists the entry. Only a number that names
/// another disk makes a file part of a split ZIP.
#[test]
fn damaged_disk_fields_or_entry_counts_are_damage_that_the_scan_reads_past() {
    let plain = zip_fixture(&[EntryFixture::stored(b"notes.txt", b"calm water")], b"");
    let zip64 = zip64_fixture();
    let locator = zip64.eocd_offset - 20;
    let record = locator - 56;
    let patched = |fixture: &ZipFixture, at: usize, value: &[u8]| {
        let mut bytes = fixture.bytes.clone();
        bytes[at..at + value.len()].copy_from_slice(value);
        bytes
    };
    let cases = [
        (
            "this disk is a placeholder without ZIP64",
            patched(&plain, plain.eocd_offset + 4, &u16::MAX.to_le_bytes()),
        ),
        (
            "the directory's disk is a placeholder without ZIP64",
            patched(&plain, plain.eocd_offset + 6, &u16::MAX.to_le_bytes()),
        ),
        (
            "the entries on this disk differ from the total",
            patched(&plain, plain.eocd_offset + 8, &2_u16.to_le_bytes()),
        ),
        (
            "the ZIP64 locator's disk is damaged",
            patched(&zip64, locator + 4, &u32::MAX.to_le_bytes()),
        ),
        (
            "the ZIP64 locator's count of disks is damaged",
            patched(&zip64, locator + 16, &u32::MAX.to_le_bytes()),
        ),
        (
            "the ZIP64 record's disk is damaged",
            patched(&zip64, record + 16, &u32::MAX.to_le_bytes()),
        ),
        (
            "the ZIP64 record's directory disk is damaged",
            patched(&zip64, record + 20, &0xFFFF_u32.to_le_bytes()),
        ),
        (
            "the ZIP64 entries on this disk differ from the total",
            patched(&zip64, record + 24, &2_u64.to_le_bytes()),
        ),
    ];
    for (case, bytes) in cases {
        let archive = TempArchive::new(&bytes);
        match open_with_limits(&archive.path, &ArchiveLimits::default()) {
            Err(ArchiveError::InvalidArchive(_)) => {}
            other => panic!("{case}: {:?}", other.map(|snapshot| snapshot.entries.len())),
        }
        let failure = diagnose(&archive.path);
        assert!(
            matches!(failure, OpenFailure::Damaged { .. }),
            "{case}: {failure:?}"
        );
        assert!(failure.can_scan(), "{case}");
        assert_eq!(failure.exit_code(), 9, "{case}");
        let scanned = scan(&archive.path).unwrap_or_else(|error| panic!("{case}: {error}"));
        assert_eq!(scanned.entries.len(), 1, "{case}");
    }
}

/// A ZIP of one file that starts with the spanning signature and whose end
/// record names only its own disk is not a split ZIP. As any ZIP with
/// bytes before its first entry, it is reported damaged with Scan for
/// Entries offered, and the scan reads its entry after the signature;
/// 7-Zip reads the four bytes as a stub. Without an end record, a file that starts so is a
/// split ZIP's first file.
#[test]
fn a_zip_that_starts_with_the_spanning_signature_and_names_one_disk_is_not_split() {
    let (name, data) = (b"notes.txt".as_slice(), b"calm water".as_slice());
    let mut bytes = b"PK\x07\x08".to_vec();
    let offset = u32_len(&bytes);
    bytes.extend(local_header(name, data));
    bytes.extend_from_slice(data);
    let directory = central_record(name, data, 0, offset);
    let directory_offset = u32_len(&bytes);
    bytes.extend_from_slice(&directory);
    push32(&mut bytes, 0x0605_4b50);
    push16(&mut bytes, 0);
    push16(&mut bytes, 0);
    push16(&mut bytes, 1);
    push16(&mut bytes, 1);
    push32(&mut bytes, u32_len(&directory));
    push32(&mut bytes, directory_offset);
    push16(&mut bytes, 0);
    let archive = TempArchive::new(&bytes);
    let failure = diagnose(&archive.path);
    assert_eq!(
        failure,
        OpenFailure::Damaged {
            problem: "self-extracting or prefixed ZIP archives".into()
        }
    );
    assert!(failure.can_scan());
    assert_eq!(failure.exit_code(), 9);
    let scanned = scan(&archive.path).unwrap();
    assert_eq!(scanned.entries.len(), 1);
    assert_eq!(scanned.entries[0].name.display, "notes.txt");
    assert_eq!(preview(&scanned, 0).bytes, data);

    let first = TempArchive::new(&bytes[..bytes.len() - 22]);
    refused_as_split_zip(&first.path);
    assert!(matches!(
        scan(&first.path),
        Err(ArchiveError::UnsupportedLayout(UnsupportedLayout::SplitZip))
    ));
}

/// Two ZIPs end to end are not a split ZIP: the end record of the second
/// names the first disk, and its directory is not where it says. The file
/// is refused as damaged, with that reason, and the entries of neither are
/// listed. A ZIP64 archive end to end with another is refused the same way.
#[test]
fn concatenated_zips_are_refused_as_damaged_and_never_as_a_split_zip() {
    let one = zip_fixture(&[EntryFixture::stored(b"one.txt", b"first archive")], b"");
    let two = zip_fixture(&[EntryFixture::stored(b"two.txt", b"second archive")], b"");
    let file = TempArchive::new(&[one.bytes.clone(), two.bytes].concat());
    match open_with_limits(&file.path, &ArchiveLimits::default()) {
        Err(ArchiveError::Unsupported(reason)) => {
            assert_eq!(
                reason,
                "central directory must end immediately at the ZIP footer"
            );
        }
        other => panic!("{:?}", other.map(|snapshot| snapshot.entries.len())),
    }
    assert_eq!(
        diagnose(&file.path),
        OpenFailure::Damaged {
            problem: "central directory must end immediately at the ZIP footer".into()
        }
    );
    let file = TempArchive::new(&[one.bytes, zip64_fixture().bytes].concat());
    let failure = diagnose(&file.path);
    assert!(
        matches!(failure, OpenFailure::Damaged { .. }),
        "{failure:?}"
    );
}
