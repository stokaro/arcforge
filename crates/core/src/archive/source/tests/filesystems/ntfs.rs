use super::ext::{detail, extremes, fact, mutate};
use super::*;
use crate::archive::{EntryKind, EntryLink};
use sha2::Digest as _;

const IMAGE: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/ntfs.img.gz");
const MFT: usize = 4 * 4096;
const SMALL: usize = MFT + 64 * 1024;
const LARGE: usize = MFT + 65 * 1024;
const FILE_DATA: usize = LARGE + 344;
const INDEX: usize = 261 * 4096;
const BITMAP: usize = 263 * 4096;

fn palette() -> Vec<u8> {
    (0u8..=255).cycle().take(12544).collect()
}

#[test]
fn reads_resident_and_nonresident_ntfs_files_by_live_index_reference() {
    let dir = Folder::new();
    let file = dir.write("volume", &image(IMAGE));
    let doc = open(&file, &budget(), None).unwrap();
    assert_eq!(doc.capabilities().format.id, "ntfs");
    assert_eq!(doc.entries.len(), 2);
    let note = entry(&doc, "Field notes.txt");
    assert_eq!(
        doc.entry(note).unwrap().modified_time.utc_seconds,
        Some(1768566600)
    );
    assert_eq!(read_entry(&doc, note).unwrap(), b"Blue notes.\n");
    assert_eq!(
        read_entry(&doc, entry(&doc, "Palette.bin")).unwrap(),
        palette()
    );
    assert!(!doc.capabilities().format.write);
    let mut disk = image(IMAGE);
    disk[SMALL + 376] = b'G';
    replace(&file, &disk);
    assert!(matches!(
        read_entry(&doc, note),
        Err(ArchiveError::SourceChanged)
    ));
}

#[test]
fn empty_nonresident_ntfs_data_has_no_last_cluster() {
    let mut b = image(IMAGE);
    let a = &mut b[FILE_DATA..FILE_DATA + 72];
    a[24..32].fill(0xff);
    a[40..].fill(0);
    for id in 361..365 {
        b[BITMAP + id / 8] &= !(1 << (id % 8));
    }
    let dir = Folder::new();
    let doc = open(&dir.write("empty", &b), &budget(), None).unwrap();
    assert!(
        read_entry(&doc, entry(&doc, "Palette.bin"))
            .unwrap()
            .is_empty()
    );
    b[FILE_DATA + 24] = 0;
    assert!(problem(&b, "Palette.bin").contains("number of clusters"));
}

#[test]
fn ntfs_counts_sparse_ranges_and_uninitialized_tail_as_output_not_input() {
    let f = Folder::new();
    let mut b = image(IMAGE);
    let a = &mut b[FILE_DATA..FILE_DATA + 96];
    a[4] = 88;
    a[13] = 0x80;
    a[32] = 72;
    a[34] = 4;
    a[56..64].copy_from_slice(&12400u64.to_le_bytes());
    a[64..72].copy_from_slice(&12288u64.to_le_bytes());
    a[72..88].fill(0);
    a[72..82].copy_from_slice(&[0x21, 2, 0x69, 1, 1, 1, 0x11, 1, 3, 0]);
    a[88..92].fill(0xff);
    b[LARGE + 24..LARGE + 28].copy_from_slice(&440u32.to_le_bytes());
    b[LARGE + 113] = 2;
    b[BITMAP + 363 / 8] &= !(1 << 3);
    let file = f.write("volume", &b);
    let doc = open(&file, &budget(), None).unwrap();
    let id = entry(&doc, "Palette.bin");
    let mut expected = palette();
    expected[8192..12288].fill(0);
    expected[12400..].fill(0);
    assert_eq!(read_entry(&doc, id).unwrap(), expected);
    let cancel = CancellationToken::new();
    let limits = StreamLimits {
        max_read_bytes: 8304,
        ..Default::default()
    };
    let mut reader = begin_stream(&doc, &limits, &cancel).unwrap();
    let mut data = Vec::new();
    reader.copy_entry(id, &mut data, &mut |_| {}).unwrap();
    let totals = reader.finish().unwrap();
    assert_eq!(totals.bytes_written, 12544);
    assert_eq!(totals.bytes_read, 8304);
    let limits = StreamLimits {
        max_total_bytes: 12543,
        ..Default::default()
    };
    let mut reader = begin_stream(&doc, &limits, &cancel).unwrap();
    data.clear();
    assert!(matches!(
        reader.copy_entry(id, &mut data, &mut |_| {}),
        Err(ArchiveError::LimitExceeded(_))
    ));
    assert!(data.is_empty());
}

/// The volumes of research/disk-fixtures/ntfs_features.py.
const FEATURES: &[u8] =
    include_bytes!("../../../../../../../tests/fixtures/disk/ntfs-features.img.gz");
const SECTORS: &[u8] =
    include_bytes!("../../../../../../../tests/fixtures/disk/ntfs-sector-4096.img.gz");
const CLUSTERS: &[u8] =
    include_bytes!("../../../../../../../tests/fixtures/disk/ntfs-cluster-128k.img.gz");

fn open_bytes(data: &[u8]) -> Result<(Folder, ArchiveSnapshot), ArchiveError> {
    let folder = Folder::new();
    let path = folder.write("volume", data);
    let doc = open(&path, &budget(), None)?;
    Ok((folder, doc))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Check a volume against what its generator put there and two other readers
/// found.
fn verify(sample: &[u8], volume: &str) -> (Folder, ArchiveSnapshot) {
    let all: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../../tests/fixtures/disk/ntfs-features.json"
    ))
    .unwrap();
    let want = all[volume].as_object().unwrap();
    let (folder, doc) = open_bytes(&image(sample)).unwrap();
    assert_eq!(doc.capabilities().format.id, "ntfs");
    assert_eq!(doc.session.damage(), None);
    assert_eq!(fact(&doc, "State").as_deref(), Some("Clean"));
    let many = |e: &&crate::archive::ArchiveEntry| e.name.display.starts_with("Many/");
    let listed = doc.entries.iter().filter(|e| !many(e)).count();
    assert_eq!(listed, want.len(), "{volume}");
    // An index gives its names in their order.
    for (n, row) in doc.entries.iter().filter(many).enumerate() {
        let name = format!("Many/A file with a rather long name, number {n:04}.txt");
        assert_eq!(row.name.display, name);
        assert_eq!(
            read_entry(&doc, row.id).unwrap(),
            format!("{n}\n").as_bytes()
        );
    }
    let mut links = std::collections::HashMap::new();
    for (name, item) in want {
        let context = format!("{volume}: {name}");
        let row = doc.entry(entry(&doc, name)).unwrap();
        let text = |key: &str| item.get(key).and_then(|v| v.as_str());
        assert_eq!(row.modified_time.utc_seconds, Some(1768566600), "{context}");
        let kind = match text("kind").unwrap() {
            "directory" => EntryKind::Directory,
            "file" => EntryKind::File,
            "symlink" => EntryKind::Symlink,
            _ => EntryKind::Special,
        };
        assert_eq!(row.kind, kind, "{context}");
        assert_eq!(detail(&doc, name, "Short name").as_deref(), text("short"));
        if let Some(streams) = item.get("streams") {
            let streams: Vec<String> = streams
                .as_array()
                .unwrap()
                .iter()
                .map(|s| format!("{}, {} bytes", s[0].as_str().unwrap(), s[1]))
                .collect();
            assert_eq!(
                detail(&doc, name, "Alternate data streams"),
                Some(streams.join("; "))
            );
            assert!(row.warnings[0].contains("alternate data stream"));
        }
        if let Some(target) = text("target") {
            let Some(EntryLink::Symbolic { target: shown, .. }) = &row.link else {
                panic!("{context}: {:?}", row.link);
            };
            assert_eq!(shown.as_deref(), Some(target), "{context}");
            assert_eq!(read_entry(&doc, row.id).unwrap(), target.as_bytes());
        }
        if let Some(why) = text("unread") {
            let reason = detail(&doc, name, "Not read").unwrap();
            assert!(reason.contains(why), "{context}: {reason}");
            assert!(matches!(
                read_entry(&doc, row.id),
                Err(ArchiveError::Unsupported(_))
            ));
            assert_eq!(row.container.size, item["size"].as_u64());
            continue;
        }
        if kind != EntryKind::File {
            continue;
        }
        let data = read_entry(&doc, row.id).unwrap();
        assert_eq!(Some(data.len() as u64), item["size"].as_u64(), "{context}");
        assert_eq!(row.size, data.len() as u64, "{context}");
        assert_eq!(
            hex(&sha2::Sha256::digest(&data)),
            text("sha256").unwrap(),
            "{context}"
        );
        if let Some(EntryLink::HardLink { source }) = row.link {
            links.insert(source, row.id);
            assert!(detail(&doc, name, "Hard links").is_some());
        }
    }
    let shared = want.values().any(|item| item.get("link").is_some());
    assert_eq!(!links.is_empty(), shared, "{volume}");
    (folder, doc)
}

#[test]
fn every_item_of_an_ntfs_volume_is_read_or_marked() {
    let (_folder, doc) = verify(FEATURES, "ntfs-features.img");
    assert_eq!(fact(&doc, "Volume name").as_deref(), Some("Fotos ä"));
    assert_eq!(fact(&doc, "File system").as_deref(), Some("NTFS 3.1"));
    let row = |name| doc.entry(entry(&doc, name)).unwrap();
    let link = |name| match &row(name).link {
        Some(EntryLink::Symbolic {
            directory,
            junction,
            ..
        }) => (*directory, *junction),
        other => panic!("{name}: {other:?}"),
    };
    assert_eq!(link("Links/Relative"), (Some(false), false));
    assert_eq!(link("Links/Absolute"), (Some(true), false));
    assert_eq!(link("Links/Junction"), (Some(true), true));
    assert_eq!(
        detail(&doc, "Links/null", "Device").as_deref(),
        Some("1, 3")
    );
    for (name, codec) in [
        ("Packed/Words.txt", "lznt1"),
        ("System/XPRESS8K.txt", "xpress"),
        ("System/LZX.txt", "lzx"),
        ("Palette.bin", "stored"),
    ] {
        let facts = &row(name).container;
        assert_eq!(facts.codec.as_deref(), Some(codec), "{name}");
        assert_eq!(facts.packed_size < facts.size, codec != "stored", "{name}");
    }
    // The stream that holds the compressed data is not an extra one.
    assert_eq!(row("System/LZX.txt").warnings, [""; 0]);
}

#[test]
fn ntfs_sectors_of_4_kib_and_clusters_over_64_kib_are_read() {
    let (_folder, doc) = verify(SECTORS, "ntfs-sector-4096.img");
    assert_eq!(fact(&doc, "File record size").as_deref(), Some("4096"));
    let (_folder, doc) = verify(CLUSTERS, "ntfs-cluster-128k.img");
    assert_eq!(fact(&doc, "Cluster size").as_deref(), Some("131072"));
}

/// A part of a volume that Windows Server 2025 wrote, with files that
/// `compact /exe` and `Dism /Compact` compressed. The rest of it is zeros;
/// research/disk-fixtures/ntfs_windows.py describes the ranges.
const WINDOWS: &[u8] =
    include_bytes!("../../../../../../../tests/fixtures/disk/ntfs-windows.ranges.gz");

#[test]
fn files_that_windows_itself_compressed_are_read() {
    use std::io::{Seek as _, Write as _};
    let folder = Folder::new();
    let path = folder.0.join("windows.img");
    let mut volume = fs::File::create(&path).unwrap();
    volume.set_len(407_424 * 512).unwrap();
    let ranges = image(WINDOWS);
    let mut rest = &ranges[..];
    while !rest.is_empty() {
        let at = u64::from_le_bytes(rest[..8].try_into().unwrap());
        let len = u32::from_le_bytes(rest[8..12].try_into().unwrap()) as usize;
        volume.seek(std::io::SeekFrom::Start(at)).unwrap();
        volume.write_all(&rest[12..12 + len]).unwrap();
        rest = &rest[12 + len..];
    }
    drop(volume);
    let doc = open(&path, &budget(), None).unwrap();
    assert_eq!(doc.session.damage(), None);
    assert_eq!(fact(&doc, "File system").as_deref(), Some("NTFS 3.1"));
    // Windows closed the log when the disk was detached.
    assert_eq!(fact(&doc, "State").as_deref(), Some("Clean"));
    const PROGRAM: &str = "53b6ff16b7e8fe903c82b613e82470e6e2c0799b57d9a2ee03c1966bab7e0a6e";
    const TEXT: &str = "164e51ae30f174af00a1e5e22126d61d992f7013f2509a7d113ac8c9fe9983bf";
    for (method, codec, files) in [
        ("xpress4k", "xpress", 2),
        ("xpress8k", "xpress", 2),
        ("xpress16k", "xpress", 2),
        ("lzx", "lzx", 2),
        ("dism-compact", "xpress", 1),
    ] {
        let expected = [("text.txt", 450_000, TEXT), ("small.exe", 100_000, PROGRAM)];
        for (name, size, digest) in &expected[..files] {
            let name = format!("{method}/{name}");
            let row = doc.entry(entry(&doc, &name)).unwrap();
            assert_eq!(row.container.codec.as_deref(), Some(codec), "{name}");
            assert_eq!(row.warnings, [""; 0], "{name}");
            let data = read_entry(&doc, row.id).unwrap();
            assert_eq!(data.len(), *size, "{name}");
            assert_eq!(hex(&sha2::Sha256::digest(&data)), *digest, "{name}");
        }
        // The data of this file is not in the fixture.
        let large = entry(&doc, &format!("{method}/Docs/large.dll"));
        assert!(matches!(
            read_entry(&doc, large),
            Err(ArchiveError::InvalidArchive(_))
        ));
    }
}

/// Open a changed volume, and return why the item `name` is not read. The
/// other file still has its contents.
fn problem(data: &[u8], name: &str) -> String {
    let (_folder, doc) = open_bytes(data).unwrap();
    if name == "Palette.bin" {
        let other = entry(&doc, "Field notes.txt");
        assert_eq!(read_entry(&doc, other).unwrap(), b"Blue notes.\n");
    } else {
        let other = entry(&doc, "Palette.bin");
        assert_eq!(read_entry(&doc, other).unwrap(), palette());
    }
    let reason = detail(&doc, name, "Not read").unwrap();
    match read_entry(&doc, entry(&doc, name)) {
        Err(ArchiveError::InvalidArchive(text)) => assert_eq!(text, reason),
        other => panic!("{name}: {other:?}"),
    }
    reason
}

#[test]
fn a_damaged_ntfs_item_is_marked_and_the_other_is_read() {
    let original = image(IMAGE);
    for (offset, change, name, message) in [
        (SMALL + 510, 1, "Field notes.txt", "update sequence"),
        (SMALL, 1, "Field notes.txt", "signature"),
        (SMALL + 22, 1, "Field notes.txt", "deleted"),
        (SMALL + 356, 40, "Field notes.txt", "wrong length"),
        (SMALL + 20, 48, "Field notes.txt", "wrong"),
        (LARGE + 44, 1, "Palette.bin", "number of another"),
        (FILE_DATA + 65, 1, "Palette.bin", "run list"),
        (FILE_DATA + 64, 0xd1, "Palette.bin", "run list"),
        (FILE_DATA + 49, 0x40, "Palette.bin", "map ends"),
        (FILE_DATA + 55, 0xff, "Palette.bin", "size"),
        (INDEX + 1240 + 6, 1, "Field notes.txt", "another file"),
    ] {
        let mut b = original.clone();
        b[offset] ^= change;
        let found = std::panic::catch_unwind(|| problem(&b, name));
        let found = found.unwrap_or_else(|_| panic!("{name} at {offset}: expected {message}"));
        assert!(found.contains(message), "{found}: wanted {message}");
    }
    let mut b = original.clone();
    b[FILE_DATA + 66..FILE_DATA + 68].copy_from_slice(&4u16.to_le_bytes());
    assert!(problem(&b, "Palette.bin").contains("another item"));
    let mut b = original.clone();
    b[FILE_DATA + 66..FILE_DATA + 68].copy_from_slice(&0x7000u16.to_le_bytes());
    assert!(problem(&b, "Palette.bin").contains("outside the volume"));
    // The bitmaps say what is free, which a reader does not need.
    let mut b = original;
    b[BITMAP + 361 / 8] ^= 2;
    let (_folder, doc) = open_bytes(&b).unwrap();
    assert_eq!(
        read_entry(&doc, entry(&doc, "Palette.bin")).unwrap(),
        palette()
    );
}

#[test]
fn an_ntfs_name_that_differs_from_the_file_record_is_noted() {
    for offset in [INDEX + 1240 + 82, SMALL + 128 + 24] {
        let mut b = image(IMAGE);
        b[offset] ^= 1;
        let (_folder, doc) = open_bytes(&b).unwrap();
        let noted = doc
            .entries
            .iter()
            .filter(|row| {
                row.warnings
                    .iter()
                    .any(|w| w.contains("does not have this name"))
            })
            .count();
        assert_eq!(noted, 1, "{offset}");
    }
}

#[test]
fn damage_in_an_ntfs_index_is_damage_of_its_folder() {
    let original = image(IMAGE);
    for (offset, change) in [(INDEX + 1022, 1), (INDEX + 1240 + 8, 112), (INDEX + 16, 1)] {
        let mut b = original.clone();
        b[offset] ^= change;
        let (_folder, doc) = open_bytes(&b).unwrap();
        let damage = doc.session.damage().unwrap();
        assert!(damage.contains("top folder"), "{damage}");
    }
}

#[test]
fn ntfs_reads_the_copy_of_the_first_record_and_refuses_without_a_table() {
    let mut b = image(IMAGE);
    b[MFT] = 0;
    let (_folder, doc) = open_bytes(&b).unwrap();
    assert!(doc.warnings.iter().any(|w| w.contains("copy")));
    assert_eq!(
        read_entry(&doc, entry(&doc, "Palette.bin")).unwrap(),
        palette()
    );
    let mut b = image(IMAGE);
    b[13] = 3;
    invalid(&b, "wrong sizes");
    let mut b = image(IMAGE);
    b[MFT + 5 * 1024] = 0;
    invalid(&b, "signature");
}

#[test]
fn a_cut_ntfs_volume_opens_and_marks_what_is_past_the_end() {
    let data = image(IMAGE);
    // The sectors after the last whole cluster have a copy of the boot record,
    // and no data.
    for whole in [data.len() - 512, data.len() / 4096 * 4096 - 4096] {
        let (_folder, doc) = open_bytes(&data[..whole]).unwrap();
        assert_eq!(doc.session.damage(), None);
        assert_eq!(doc.entries.len(), 2);
    }
    let (_folder, doc) = open_bytes(&data[..data.len() - 8192]).unwrap();
    assert!(doc.session.damage().unwrap().contains("image ends"));
    let data = image(FEATURES);
    let mut reached = 0;
    for part in 1..8 {
        let Ok((_folder, doc)) = open_bytes(&data[..data.len() * part / 8]) else {
            continue;
        };
        reached += 1;
        assert!(doc.session.damage().unwrap().contains("image ends"));
        for row in doc.entries.iter().filter(|e| e.kind == EntryKind::File) {
            match read_entry(&doc, row.id) {
                Ok(_) => {}
                Err(ArchiveError::InvalidArchive(_) | ArchiveError::Unsupported(_)) => {
                    assert!(!row.warnings.is_empty(), "{}", row.name.display)
                }
                Err(error) => panic!("{}: {error}", row.name.display),
            }
        }
    }
    assert!(reached >= 4);
}

#[test]
fn an_ntfs_volume_says_that_it_is_dirty_and_which_version_it_has() {
    let info = {
        // The value of $VOLUME_INFORMATION: version 3.1 and no flags.
        let b = image(IMAGE);
        let record = &b[MFT + 3 * 1024..MFT + 4 * 1024];
        let at = record.windows(4).position(|w| w == [3, 1, 0, 0]).unwrap();
        MFT + 3 * 1024 + at
    };
    let mut b = image(IMAGE);
    b[info + 2] = 1;
    let (_folder, doc) = open_bytes(&b).unwrap();
    assert!(fact(&doc, "State").unwrap().contains("dirty"));
    assert!(fact(&doc, "State").unwrap().contains("another file"));
    assert!(doc.warnings.iter().any(|w| w.contains("not replay")));
    assert_eq!(doc.entries.len(), 2);
    let mut b = image(IMAGE);
    b[info] = 4;
    match open_bytes(&b) {
        Err(ArchiveError::Unsupported(text)) => assert!(text.contains("version 4.1"), "{text}"),
        other => panic!("{:?}", other.map(|(_, doc)| doc.entries.len())),
    }
}

#[test]
fn a_file_that_windows_encrypted_is_marked() {
    let mut b = image(IMAGE);
    b[FILE_DATA + 13] = 0x40;
    let (_folder, doc) = open_bytes(&b).unwrap();
    let id = entry(&doc, "Palette.bin");
    match read_entry(&doc, id) {
        Err(ArchiveError::Unsupported(text)) => assert!(text.contains("EFS"), "{text}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(doc.entry(id).unwrap().container.size, Some(12544));
    let note = entry(&doc, "Field notes.txt");
    assert_eq!(read_entry(&doc, note).unwrap(), b"Blue notes.\n");
}

#[test]
fn every_name_of_a_damaged_ntfs_file_is_marked() {
    let mut b = image(FEATURES);
    let (_folder, doc) = open_bytes(&b).unwrap();
    let at = doc
        .entry(entry(&doc, "Palette.bin"))
        .unwrap()
        .local_header_offset as usize;
    // Its data starts at cluster 4, where the master file table is.
    let run = (at..at + 1000)
        .find(|&i| b[i..i + 8] == [0x80, 0, 0, 0, 0x48, 0, 0, 0])
        .unwrap()
        + 64;
    let (width, delta) = (usize::from(b[run] & 15), usize::from(b[run] >> 4));
    b[run + 1 + width..run + 1 + width + delta].fill(0);
    b[run + 1 + width] = 4;
    let (_folder, doc) = open_bytes(&b).unwrap();
    for name in [
        "Palette.bin",
        "Documents/Second name.bin",
        "Documents/Third name.bin",
    ] {
        let reason = detail(&doc, name, "Not read").unwrap();
        assert!(reason.contains("another item"), "{name}: {reason}");
    }
    let words = entry(&doc, "Packed/Words.txt");
    assert_eq!(read_entry(&doc, words).unwrap().len(), 300001);
}

/// Where the attribute `kind` without a name is in the file record at `at`.
fn attribute(b: &[u8], at: usize, kind: u8) -> usize {
    let mut place = at + usize::from(b[at + 20]);
    while b[place] != kind || b[place + 9] != 0 {
        assert_ne!(b[place], 0xff, "no attribute {kind:#x}");
        place += usize::from(b[place + 4]) + 256 * usize::from(b[place + 5]);
    }
    place
}

fn record_at(doc: &ArchiveSnapshot, name: &str) -> usize {
    doc.entry(entry(doc, name)).unwrap().local_header_offset as usize
}

/// Where the first cluster of the first run of an attribute is written.
fn first_cluster(b: &[u8], attribute: usize) -> std::ops::Range<usize> {
    let run = attribute + usize::from(b[attribute + 32]);
    let start = run + 1 + usize::from(b[run] & 15);
    start..start + usize::from(b[run] >> 4)
}

/// The first cluster of a run, as a number.
fn cluster(b: &[u8], place: std::ops::Range<usize>) -> usize {
    b[place]
        .iter()
        .rev()
        .fold(0, |n, byte| n << 8 | usize::from(*byte))
}

/// A restart page of the log, as Windows writes two of them.
fn restart_page(version: u8, lsn: u8, in_use: [u8; 2], flags: u8) -> Vec<u8> {
    let mut page = vec![0; 4096];
    page[..4].copy_from_slice(b"RSTR");
    (page[4], page[6]) = (30, 9);
    (page[17], page[21], page[24], page[26], page[28]) = (16, 16, 48, 1, version);
    (page[48], page[56], page[62]) = (lsn, 1, flags);
    page[58..60].fill(0xff);
    page[60..62].copy_from_slice(&in_use);
    // The update sequence, and what it replaced.
    page[30] = 5;
    for sector in 1..9 {
        page[30 + 2 * sector] = page[512 * sector - 2];
        page[512 * sector - 2] = 5;
    }
    page
}

#[test]
fn an_ntfs_volume_whose_log_is_open_is_not_clean() {
    const CLOSED: u8 = 2;
    let original = image(IMAGE);
    let log = attribute(&original, MFT + 2 * 1024, 0x80);
    let log = 4096 * cluster(&original, first_cluster(&original, log));
    // A new volume has no pages in its log.
    assert_eq!(original[log..log + 4], [0xff; 4]);
    let (none, some) = ([0xff; 2], [0; 2]);
    let mut torn = restart_page(1, 9, some, CLOSED);
    torn[1022] = 4;
    for (first, second, state) in [
        (
            restart_page(1, 7, some, CLOSED),
            restart_page(1, 7, some, CLOSED),
            "Clean",
        ),
        (
            restart_page(1, 7, none, 0),
            restart_page(1, 7, none, 0),
            "Clean",
        ),
        (
            restart_page(1, 7, some, 0),
            restart_page(1, 7, some, 0),
            "log is open",
        ),
        // Windows 8 and later write version 2 until the volume is closed.
        (
            restart_page(2, 7, some, CLOSED),
            restart_page(2, 7, none, 0),
            "log is open",
        ),
        // The page with the higher number is the newer one.
        (
            restart_page(1, 7, some, CLOSED),
            restart_page(1, 8, some, 0),
            "log is open",
        ),
        (
            restart_page(1, 8, some, CLOSED),
            restart_page(1, 7, some, 0),
            "Clean",
        ),
        (torn.clone(), restart_page(1, 8, some, CLOSED), "Clean"),
        (torn, vec![0; 4096], "cannot be read"),
        (vec![0; 4096], vec![0; 4096], "cannot be read"),
    ] {
        let mut b = original.clone();
        b[log..log + 4096].copy_from_slice(&first);
        b[log + 4096..log + 8192].copy_from_slice(&second);
        let (_folder, doc) = open_bytes(&b).unwrap();
        let shown = fact(&doc, "State").unwrap();
        assert!(shown.contains(state), "{shown}: wanted {state}");
        assert_eq!(doc.warnings.contains(&shown), state != "Clean");
        assert_eq!(doc.entries.len(), 2);
    }
}

#[test]
fn an_ntfs_file_with_clusters_of_the_file_system_is_marked() {
    let original = image(IMAGE);
    let data = |record: usize| attribute(&original, MFT + record * 1024, 0x80);
    // The index of the top folder, the table of capital letters, the log.
    let upcase = cluster(&original, first_cluster(&original, data(10)));
    let log = cluster(&original, first_cluster(&original, data(2)));
    for start in [INDEX / 4096, upcase, log + 1] {
        let mut b = original.clone();
        b[FILE_DATA + 66..FILE_DATA + 68].copy_from_slice(&(start as u16).to_le_bytes());
        assert!(
            problem(&b, "Palette.bin").contains("another item"),
            "{start}"
        );
    }
}

#[test]
fn a_file_with_a_name_among_the_deleted_ones_is_read() {
    let mut b = image(FEATURES);
    let (_folder, doc) = open_bytes(&b).unwrap();
    let number = detail(&doc, "Palette.bin", "MFT record").unwrap();
    let number = number.parse::<u16>().unwrap().to_le_bytes();
    // A name in the hidden folder $Extend becomes one of this file, which has
    // three others. Windows keeps a deleted file there while it is open.
    let hidden = MFT + 11 * 1024;
    let raw: Vec<u8> = "$Quota".encode_utf16().flat_map(u16::to_le_bytes).collect();
    let at = b[hidden..hidden + 1024]
        .windows(raw.len())
        .position(|part| part == raw)
        .unwrap();
    b[hidden + at - 82..hidden + at - 80].copy_from_slice(&number);
    let (_folder, doc) = open_bytes(&b).unwrap();
    let palette = read_entry(&doc, entry(&doc, "Palette.bin")).unwrap();
    assert_eq!(palette.len(), 102_400);
}

#[test]
fn a_file_record_after_the_end_of_the_written_table_is_damage() {
    let mut b = image(IMAGE);
    // The table was written up to the record of the first file. The record of
    // the second one follows it, and both are read together.
    let table = attribute(&b, MFT, 0x80);
    let written = (LARGE - MFT) as u64;
    assert!(!written.is_multiple_of(16384));
    b[table + 56..table + 64].copy_from_slice(&written.to_le_bytes());
    assert!(problem(&b, "Palette.bin").contains("outside its attribute"));
}

/// Put one more attribute at the end of the file record at `at`.
fn add_attribute(b: &mut [u8], at: usize, bytes: &[u8]) {
    sequence(b, at, false);
    let used = usize::from(b[at + 24]) + 256 * usize::from(b[at + 25]);
    let end = at + used - 8;
    assert_eq!(b[end..end + 4], [0xff; 4]);
    assert!(used + bytes.len() < 1000);
    b.copy_within(end..end + 8, end + bytes.len());
    b[end..end + bytes.len()].copy_from_slice(bytes);
    let used = (used + bytes.len()) as u16;
    b[at + 24..at + 26].copy_from_slice(&used.to_le_bytes());
    sequence(b, at, true);
}

#[test]
fn a_cloud_file_that_ntfs_compressed_is_read_if_no_unit_is_missing() {
    let mut b = image(FEATURES);
    let (_folder, doc) = open_bytes(&b).unwrap();
    let mut point = vec![0; 40];
    (point[0], point[4], point[16], point[20]) = (0xc0, 40, 8, 24);
    point[24..28].copy_from_slice(&0x9000_701a_u32.to_le_bytes());
    for name in ["Packed/Words.txt", "Packed/Mixed.bin"] {
        let at = record_at(&doc, name);
        add_attribute(&mut b, at, &point);
    }
    let (_folder, doc) = open_bytes(&b).unwrap();
    let words = entry(&doc, "Packed/Words.txt");
    assert_eq!(read_entry(&doc, words).unwrap().len(), 300001);
    // Two units of this file are only zeros, or they are in the cloud.
    let reason = detail(&doc, "Packed/Mixed.bin", "Not read").unwrap();
    assert!(reason.contains("does not say which"), "{reason}");
}

#[test]
fn a_compressed_unit_without_a_hole_is_stored_as_it_is() {
    let mut b = image(FEATURES);
    let (_folder, doc) = open_bytes(&b).unwrap();
    let name = "Packed/Noise.bin";
    let whole = read_entry(&doc, entry(&doc, name)).unwrap();
    // Keep two clusters of data that did not get smaller. The map ends there.
    let data = attribute(&b, record_at(&doc, name), 0x80);
    let run = data + usize::from(b[data + 32]);
    assert_eq!((b[run] & 15, b[run + 1]), (1, 18));
    b[run + 1] = 2;
    let end = first_cluster(&b, data).end;
    b[end] = 0;
    b[data + 24] = 1;
    for (at, value) in [(40, 8192_u64), (48, 8000), (56, 8000), (64, 8192)] {
        b[data + at..data + at + 8].copy_from_slice(&value.to_le_bytes());
    }
    let (_folder, doc) = open_bytes(&b).unwrap();
    assert_eq!(read_entry(&doc, entry(&doc, name)).unwrap(), whole[..8000]);
}

#[test]
fn lznt1_data_that_ends_before_the_file_is_damage() {
    let mut b = image(FEATURES);
    let (_folder, doc) = open_bytes(&b).unwrap();
    let name = "Packed/Words.txt";
    let data = attribute(&b, record_at(&doc, name), 0x80);
    let start = 4096 * cluster(&b, first_cluster(&b, data));
    // The second chunk of the first unit becomes the end of the data.
    let header = usize::from(b[start]) + 256 * usize::from(b[start + 1]);
    let chunk = (header & 0xfff) + 3;
    assert_eq!(b[start + chunk + 1] >> 4, 0xb);
    b[start + chunk..start + chunk + 2].fill(0);
    let (_folder, doc) = open_bytes(&b).unwrap();
    match read_entry(&doc, entry(&doc, name)) {
        Err(ArchiveError::InvalidArchive(text)) => assert!(text.contains("LZNT1"), "{text}"),
        other => panic!("{:?}", other.map(|data| data.len())),
    }
}

#[test]
fn two_ntfs_files_with_the_same_clusters_are_both_marked() {
    let mut b = image(FEATURES);
    let (_folder, doc) = open_bytes(&b).unwrap();
    let run = |name| first_cluster(&b, attribute(&b, record_at(&doc, name), 0x80));
    let (from, to) = (run("Packed/Noise.bin"), run("Palette.bin"));
    assert_eq!(from.len(), to.len());
    b.copy_within(from, to.start);
    let (_folder, doc) = open_bytes(&b).unwrap();
    // Palette.bin is the first of them in the list, and has three names.
    for name in [
        "Palette.bin",
        "Documents/Second name.bin",
        "Packed/Noise.bin",
    ] {
        let reason = detail(&doc, name, "Not read").unwrap();
        assert!(reason.contains("another item"), "{name}: {reason}");
        assert!(read_entry(&doc, entry(&doc, name)).is_err());
    }
    assert_eq!(doc.session.damage(), None);
    let words = entry(&doc, "Packed/Words.txt");
    assert_eq!(read_entry(&doc, words).unwrap().len(), 300001);
}

#[test]
fn a_file_with_the_clusters_of_an_alternate_stream_is_marked() {
    let mut b = image(FEATURES);
    let (_folder, doc) = open_bytes(&b).unwrap();
    let note = record_at(&doc, "Documents/Field notes.txt");
    let mut stream = note + usize::from(b[note + 20]);
    while b[stream] != 0x80 || b[stream + 8] == 0 {
        stream += usize::from(b[stream + 4]);
    }
    let from = first_cluster(&b, stream);
    let to = first_cluster(&b, attribute(&b, record_at(&doc, "Palette.bin"), 0x80));
    assert_eq!(from.len(), to.len());
    b.copy_within(from, to.start);
    let (_folder, doc) = open_bytes(&b).unwrap();
    assert!(detail(&doc, "Palette.bin", "Not read").is_some());
    // The data of the note itself is somewhere else.
    let note = entry(&doc, "Documents/Field notes.txt");
    assert_eq!(read_entry(&doc, note).unwrap(), b"Blue notes.\n");
}

#[test]
fn a_file_with_the_clusters_of_an_ntfs_folder_is_marked() {
    let mut b = image(FEATURES);
    let (_folder, doc) = open_bytes(&b).unwrap();
    let many = record_at(&doc, "Many");
    let mut index = many + usize::from(b[many + 20]);
    while b[index] != 0xa0 {
        index += usize::from(b[index + 4]);
    }
    let from = first_cluster(&b, index);
    let to = first_cluster(&b, attribute(&b, record_at(&doc, "Palette.bin"), 0x80));
    assert_eq!(from.len(), to.len());
    b.copy_within(from, to.start);
    let (_folder, doc) = open_bytes(&b).unwrap();
    assert!(detail(&doc, "Palette.bin", "Not read").is_some());
    assert!(doc.session.damage().unwrap().contains("“Many”"));
    let name = "Many/A file with a rather long name, number 0699.txt";
    assert_eq!(read_entry(&doc, entry(&doc, name)).unwrap(), b"699\n");
}

#[test]
fn only_the_long_ntfs_name_has_the_short_one() {
    let mut b = image(FEATURES);
    let (_folder, doc) = open_bytes(&b).unwrap();
    let id = |name| {
        let id = detail(&doc, name, "MFT record").unwrap();
        id.parse::<u64>().unwrap().to_le_bytes()
    };
    let (note, palette) = (id("Documents/Field notes.txt"), id("Palette.bin"));
    // Make a further name of the other file one of the note, in the same
    // folder. In an index, a name is 82 bytes after the start of its entry.
    let raw: Vec<u8> = "Third name.bin"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let mut changed = 0;
    for at in 82..b.len() - raw.len() {
        let start = at - 82;
        if b[at..].starts_with(&raw) && b[start..start + 6] == palette[..6] {
            assert_eq!(b[at - 1], 0, "a further name has the form of Unix");
            b[start..start + 6].copy_from_slice(&note[..6]);
            changed += 1;
        }
    }
    assert_eq!(changed, 1);
    let (_folder, doc) = open_bytes(&b).unwrap();
    let link = entry(&doc, "Documents/Third name.bin");
    assert!(matches!(
        doc.entry(link).unwrap().link,
        Some(EntryLink::HardLink { .. })
    ));
    let short = |name| detail(&doc, name, "Short name");
    assert_eq!(short("Documents/Third name.bin"), None);
    assert_eq!(
        short("Documents/Field notes.txt").as_deref(),
        Some("FIELDN~1.TXT")
    );
}

#[test]
fn fifos_and_sockets_of_ntfs_3g_are_special_and_empty_windows_files_are_not() {
    let original = image(FEATURES);
    let (_folder, doc) = open_bytes(&original).unwrap();
    let name = "Documents/README";
    let at = record_at(&doc, name);
    let value = |kind| {
        let place = attribute(&original, at, kind);
        place + usize::from(original[place + 20])
    };
    let (flags, form) = (value(0x10) + 32, value(0x30) + 65);
    let size = attribute(&original, at, 0x80) + 16;
    assert_eq!((original[form], original[size]), (0, 6));
    for (attributes, bytes, long, mode) in [
        (0x24, 0, 0, Some(0o010_000)),
        (0x24, 1, 0, Some(0o140_000)),
        (0x24, 6, 0, None),
        // Hidden system files of Windows, such as BOOTNXT with one byte.
        (0x26, 1, 0, None),
        (0x20, 0, 0, None),
        (0x24, 0, 3, None),
    ] {
        let mut b = original.clone();
        (b[flags], b[size], b[form]) = (attributes, bytes, long);
        let (_folder, doc) = open_bytes(&b).unwrap();
        let row = doc.entry(entry(&doc, name)).unwrap();
        assert_eq!(row.unix_mode, mode, "{attributes:#x} {bytes}");
        let special = row.kind == EntryKind::Special;
        assert_eq!(special, mode.is_some(), "{attributes:#x} {bytes}");
    }
}

#[test]
fn a_file_with_only_a_short_ntfs_name_keeps_it() {
    let mut b = image(IMAGE);
    let (_folder, doc) = open_bytes(&b).unwrap();
    assert_eq!(doc.entries.len(), 2);
    // The form of the name in the index: 2 is a DOS name.
    b[INDEX + 1240 + 16 + 65] = 2;
    let (_folder, doc) = open_bytes(&b).unwrap();
    let note = entry(&doc, "Field notes.txt");
    assert_eq!(read_entry(&doc, note).unwrap(), b"Blue notes.\n");
}

/// Undo or redo the update sequence of the file record at `at`.
fn sequence(b: &mut [u8], at: usize, redo: bool) {
    let array = at + usize::from(b[at + 4]);
    for i in 1..3 {
        let end = at + i * 512 - 2;
        if redo {
            b.copy_within(end..end + 2, array + 2 * i);
            b.copy_within(array..array + 2, end);
        } else {
            b.copy_within(array + 2 * i..array + 2 * i + 2, end);
        }
    }
}

/// Put `attributes` after the header of the record at `at`.
fn set_attributes(b: &mut [u8], at: usize, attributes: &[u8]) {
    let first = usize::from(b[at + 20]);
    b[at + first..at + 1024].fill(0);
    b[at + first..at + first + attributes.len()].copy_from_slice(attributes);
    let end = at + first + attributes.len();
    b[end..end + 4].fill(0xff);
    let used = (first + attributes.len() + 8) as u32;
    b[at + 24..at + 28].copy_from_slice(&used.to_le_bytes());
}

#[test]
fn the_ntfs_table_itself_can_need_a_list_of_records() {
    let mut b = image(IMAGE);
    sequence(&mut b, MFT, false);
    let record = b[MFT..MFT + 1024].to_vec();
    // The attributes of the first record, and its map.
    let mut at = usize::from(record[20]);
    let (mut others, mut data) = (Vec::new(), Vec::new());
    while record[at..at + 4] != [0xff; 4] {
        let len = usize::from(record[at + 4]);
        let part = &record[at..at + len];
        if part[0] == 0x80 {
            data = part.to_vec();
        } else {
            others.push(part.to_vec());
        }
        at += len;
    }
    // One run becomes two, and the second goes to record 24.
    assert_eq!((data[64] & 15, data[64] >> 4), (1, 1));
    let (count, start) = (data[65], data[66]);
    let half = |first: u8, count: u8, start: u8| {
        let mut half = data.clone();
        half[16] = first;
        half[24] = first + count - 1;
        half[64..68].copy_from_slice(&[0x11, count, start, 0]);
        half
    };
    let split = 7;
    assert!(count > split);
    let first = half(0, split, start);
    let second = half(split, count - split, start + split);
    let mut list = Vec::new();
    for (kind, vcn, reference) in [
        (0x10u32, 0u64, 1u64 << 48),
        (0x80, 0, 1 << 48),
        (0x80, u64::from(split), (1 << 48) | 24),
    ] {
        list.extend(kind.to_le_bytes());
        list.extend([32, 0, 0, 26]);
        list.extend(vcn.to_le_bytes());
        list.extend(reference.to_le_bytes());
        list.extend([0; 8]);
    }
    let mut attribute = vec![0x20, 0, 0, 0, 24 + list.len() as u8, 0, 0, 0];
    attribute.extend([
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        list.len() as u8,
        0,
        0,
        0,
        24,
        0,
        0,
        0,
    ]);
    attribute.extend(list);
    let mut base = others[0].clone();
    base.extend(attribute);
    others[1..].iter().for_each(|part| base.extend(part));
    base.extend(first);
    set_attributes(&mut b, MFT, &base);
    sequence(&mut b, MFT, true);
    let extra = MFT + 24 * 1024;
    let header = b[SMALL..SMALL + 1024].to_vec();
    b[extra..extra + 1024].copy_from_slice(&header);
    sequence(&mut b, extra, false);
    b[extra + 44] = 24;
    b[extra + 16..extra + 18].copy_from_slice(&1u16.to_le_bytes());
    b[extra + 32..extra + 40].copy_from_slice(&(1u64 << 48).to_le_bytes());
    set_attributes(&mut b, extra, &second);
    sequence(&mut b, extra, true);
    // The two files are in the second part of the table.
    assert!(SMALL - MFT > usize::from(split) * 4096);
    let (_folder, doc) = open_bytes(&b).unwrap();
    assert_eq!(
        read_entry(&doc, entry(&doc, "Palette.bin")).unwrap(),
        palette()
    );
    // Without that record the files in the second part have no record.
    b[extra] = 0;
    let (_folder, doc) = open_bytes(&b).unwrap();
    assert!(doc.session.damage().unwrap().contains("master file table"));
    for name in ["Palette.bin", "Field notes.txt"] {
        assert!(detail(&doc, name, "Not read").is_some());
    }
}

#[test]
fn no_size_in_an_ntfs_boot_record_is_trusted() {
    let mut data = image(IMAGE);
    data.truncate(128 << 10);
    extremes(&data, 11..84);
}

#[test]
fn changed_bytes_never_stop_the_ntfs_reader() {
    // The boot record, the system records, the two files and the index.
    mutate(
        IMAGE,
        &[
            0..84,
            MFT..MFT + 6 * 1024,
            SMALL..LARGE + 1024,
            INDEX..INDEX + 2048,
        ],
        400,
    );
}

#[test]
fn changed_bytes_in_compressed_and_listed_ntfs_files_never_stop_the_reader() {
    let (_folder, doc) = open_bytes(&image(FEATURES)).unwrap();
    let mut places = Vec::new();
    for row in &doc.entries {
        let name = &row.name.display;
        if ["Packed/", "System/", "Links/", "Fragments"]
            .iter()
            .any(|start| name.starts_with(start))
        {
            let at = row.local_header_offset as usize;
            places.push(at..at + 1024);
        }
    }
    drop(doc);
    mutate(FEATURES, &places, 60);
}
