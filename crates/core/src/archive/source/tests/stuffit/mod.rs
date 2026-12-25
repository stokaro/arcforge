//! StuffIt archives (#993): files that StuffIt itself wrote, against what
//! another program decoded, as recorded in tests/fixtures/stuffit/manifest.txt,
//! and archives built here for the methods that no file at hand has, for
//! damage, names, links and limits.
mod pack;

use super::*;
use crate::archive::members::test_support::misses_the_rest;
use crate::archive::{EntryKind, apple_double};
use pack::{Fork, Item, classic, crc, file, five, five_for, folder, reseal_record, seal};
use sha2::{Digest, Sha256};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/stuffit")
        .join(name)
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The lines of the manifest that start with `kind`, without it.
fn recorded(kind: &str) -> Vec<String> {
    fs::read_to_string(fixture("manifest.txt"))
        .unwrap()
        .lines()
        .filter_map(|line| line.strip_prefix(kind)?.strip_prefix(' '))
        .map(str::to_owned)
        .collect()
}

fn paths(doc: &ArchiveSnapshot) -> Vec<&str> {
    doc.entries
        .iter()
        .map(|e| e.name.display.as_str())
        .collect()
}

fn detail(doc: &ArchiveSnapshot, entry: Option<EntryId>, key: &str) -> Option<String> {
    doc.session
        .metadata_properties(entry)
        .format_details
        .into_iter()
        .find(|f| f.label == key)
        .map(|f| f.value)
}

fn failure(doc: &ArchiveSnapshot, path: &str) -> String {
    read_entry(doc, entry(doc, path)).unwrap_err().to_string()
}

fn resource_fork(doc: &ArchiveSnapshot, path: &str) -> Vec<u8> {
    let sidecar = read_entry(doc, entry(doc, path)).unwrap();
    let parsed = apple_double::parse(&sidecar).unwrap();
    parsed.resource_fork.unwrap_or_default().to_vec()
}

/// The archive that `write` makes, opened from a file of its own.
fn opened(folder: &Folder, bytes: &[u8]) -> ArchiveSnapshot {
    open(&folder.write("archive.sit", bytes), &budget(), None).unwrap()
}

/// Words in no order, which every method can pack a little.
fn text(length: usize) -> Vec<u8> {
    let words = ["Finder", "resource", "fork", "a", "icon", "of", "\r"];
    let mut state = 7_u32;
    let mut text = Vec::new();
    while text.len() < length {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12345);
        text.extend_from_slice(words[(state >> 16) as usize % words.len()].as_bytes());
        text.push(b' ' + (state >> 27) as u8);
    }
    text.truncate(length);
    text
}

fn noise(length: usize) -> Vec<u8> {
    let mut state = 1_u32;
    (0..length)
        .map(|_| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (state >> 16) as u8
        })
        .collect()
}

const METHODS: [(u8, &str); 7] = [
    (0, "stored"),
    (1, "RLE90"),
    (2, "LZW"),
    (3, "Huffman"),
    (13, "LZ+Huffman"),
    (14, "Deflate"),
    (15, "Arsenic"),
];

#[test]
fn archives_of_stuffit_give_what_another_program_decoded() {
    let entries = recorded("entry");
    let mut seen = 0;
    for line in recorded("file") {
        let (name, sum) = line.split_once(' ').unwrap();
        assert_eq!(sha256(&fs::read(fixture(name)).unwrap()), sum, "{name}");
        if !name.ends_with(".sit") || name.contains("password") {
            continue;
        }
        let doc = open(&fixture(name), &budget(), None).unwrap();
        assert_eq!(doc.capabilities().format.id, "stuffit", "{name}");
        assert_eq!(doc.capabilities.provider, "stuffit-rs");
        assert!(doc.warnings.is_empty(), "{name}: {:?}", doc.warnings);
        let mut expected = Vec::new();
        for line in &entries {
            let Some(line) = line.strip_prefix(name).and_then(|l| l.strip_prefix(' ')) else {
                continue;
            };
            let fields: Vec<&str> = line.splitn(3, ' ').collect();
            let id = entry(&doc, fields[2]);
            let bytes = read_entry(&doc, id).unwrap();
            assert_eq!(bytes.len().to_string(), fields[0], "{name}: {line}");
            assert_eq!(sha256(&bytes), fields[1], "{name}: {line}");
            let row = &doc.entries[id as usize];
            assert!(row.warnings.is_empty(), "{name}: {:?}", row.warnings);
            assert_eq!(row.size, bytes.len() as u64);
            expected.push(fields[2]);
            seen += 1;
        }
        let files: Vec<&str> = paths(&doc)
            .into_iter()
            .filter(|path| *path != "sources")
            .collect();
        assert_eq!(files, expected, "{name}");
    }
    assert_eq!(seen, entries.len());
}

#[test]
fn both_forks_and_the_finder_information_are_what_stuffit_stored() {
    for (name, resource_codec) in [("classic.sit", "LZ+Huffman"), ("stuffit5.sit", "Arsenic")] {
        let doc = open(&fixture(name), &budget(), None).unwrap();
        for line in recorded("fork") {
            let fields: Vec<&str> = line.splitn(4, ' ').collect();
            let bytes = if fields[0] == "data" {
                read_entry(&doc, entry(&doc, fields[3])).unwrap()
            } else {
                resource_fork(&doc, &format!("._{}", fields[3]))
            };
            assert_eq!(bytes.len().to_string(), fields[1], "{name}: {line}");
            assert_eq!(sha256(&bytes), fields[2], "{name}: {line}");
        }
        let picture = entry(&doc, "testfile.PICT");
        for (label, value) in [
            ("File type", "PICT"),
            ("Creator", "GKON"),
            ("Finder flags", "0x0500"),
        ] {
            let shown = detail(&doc, Some(picture), label);
            assert_eq!(shown.as_deref(), Some(value), "{name}: {label}");
        }
        assert!(detail(&doc, Some(picture), "Created").is_some());
        assert!(doc.entries[picture as usize].modified.is_some());
        let side = &doc.entries[entry(&doc, "._testfile.PICT") as usize];
        assert_eq!(side.container.codec.as_deref(), Some(resource_codec));
        // Only the resource fork of this file has bytes.
        let empty = entry(&doc, "Test Image");
        assert_eq!(read_entry(&doc, empty).unwrap(), b"");
    }
    // Windows has no types and no resource forks.
    let doc = open(&fixture("stuffit5-windows.sit"), &budget(), None).unwrap();
    assert_eq!(paths(&doc)[0], "sources");
    assert_eq!(doc.entries[0].kind, EntryKind::Directory);
    assert!(!paths(&doc).iter().any(|path| path.contains("._")));
    let one = entry(&doc, "sources/testfile.txt");
    assert_eq!(detail(&doc, Some(one), "File type"), None);
    assert_eq!(
        detail(&doc, Some(one), "Windows attributes").as_deref(),
        Some("0x20")
    );
    let dates: Vec<_> = doc.entries.iter().map(|e| e.modified.as_deref()).collect();
    assert_eq!(dates[0], Some("2021-09-17 23:18:57"));
    assert_eq!(dates[1..], [Some("2001-01-01 05:00:00"); 3]);
}

#[test]
fn an_archive_opens_from_an_envelope_and_from_other_archives() {
    let folder = Folder::new();
    let traversal = budget();
    let classic = fs::read(fixture("classic.sit")).unwrap();
    let envelope = open(&fixture("classic.sit.hqx"), &traversal, None).unwrap();
    assert_eq!(envelope.capabilities().format.id, "binhex");
    let doc = nested(&envelope, 0, &traversal, None).unwrap();
    let plain = open(&fixture("classic.sit"), &budget(), None).unwrap();
    assert_eq!(paths(&doc), paths(&plain));
    for id in 0..doc.entries.len() as EntryId {
        assert_eq!(
            read_entry(&doc, id).unwrap(),
            read_entry(&plain, id).unwrap()
        );
    }

    // A MacBinary header of version II, and the archive after it. The type
    // and the creator are those of a self-extracting file (#1051).
    let mut binary = [0_u8; 128];
    binary[1] = 5;
    binary[2..7].copy_from_slice(b"a.sea");
    binary[65..73].copy_from_slice(b"APPLaust");
    binary[83..87].copy_from_slice(&(classic.len() as u32).to_be_bytes());
    binary[122..124].copy_from_slice(&[129, 129]);
    let sum = binary[..124].iter().fold(0_u16, |mut crc, &byte| {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = (crc << 1) ^ if crc & 0x8000 != 0 { 0x1021 } else { 0 };
        }
        crc
    });
    binary[124..126].copy_from_slice(&sum.to_be_bytes());
    let mut binary = [&binary[..], &classic].concat();
    binary.resize(binary.len().next_multiple_of(128), 0);
    // The StuffIt archives in the other archives open from a checked copy.
    let length = classic.len() as u64;
    for (name, bytes, copied) in [
        ("a.sea.bin", binary, 0),
        ("a.zip", zip(&[("a.sit", &classic)]), length),
        (
            "outer.sit",
            pack::classic(&[file("a.sit", Fork::with(13, &classic), Fork::default())]),
            length,
        ),
    ] {
        let traversal = budget();
        let parent = open(&folder.write(name, &bytes), &traversal, None).unwrap();
        let doc = nested(&parent, 0, &traversal, Some(copied)).unwrap();
        assert_eq!(paths(&doc), paths(&plain), "{name}");
        let picture = entry(&doc, "testfile.PICT");
        assert_eq!(read_entry(&doc, picture).unwrap().len(), 2694, "{name}");
        assert_eq!(traversal.usage().temp_bytes, copied, "{name}");
    }
}

/// Stream and archive for each method, with data that crosses every buffer
/// and window. No archive of StuffIt with methods 1, 2, 3 or 14 is at hand.
#[test]
fn every_method_gives_back_what_was_packed() {
    let folder = Folder::new();
    let mut long_run = text(1000);
    long_run.extend(vec![b'r'; 100_000]);
    long_run.extend([0x90, 0x90, 0x90, 0x90, 0x90, 1, 0x90]);
    // The second half repeats the first from as far back as a match reaches.
    let far = [noise(1 << 16), noise(1 << 16)].concat();
    let samples = [
        ("empty", Vec::new()),
        ("one", vec![0x90]),
        ("same", vec![7; 70_000]),
        ("words", text(400_000)),
        ("noise", noise(90_000)),
        ("runs", long_run),
        ("far", far),
    ];
    for (method, name) in METHODS {
        for (what, bytes) in &samples {
            let fork = Fork::with(method, bytes);
            let other = Fork::with(method, b"the other fork");
            for archive in [
                classic(&[
                    file("data", fork.clone(), other.clone()),
                    file("resource", other.clone(), fork.clone()),
                ]),
                five(&[
                    file("data", fork.clone(), other.clone()),
                    file("resource", other.clone(), fork.clone()),
                ]),
            ] {
                let doc = opened(&folder, &archive);
                let id = entry(&doc, "data");
                let read = read_entry(&doc, id);
                assert!(read.is_ok(), "{name} {what}: {read:?}");
                assert!(read.unwrap() == *bytes, "{name} {what}");
                assert!(resource_fork(&doc, "._resource") == *bytes, "{name} {what}");
                assert_eq!(resource_fork(&doc, "._data"), b"the other fork");
                if !bytes.is_empty() {
                    let row = &doc.entries[id as usize];
                    assert_eq!(row.container.codec.as_deref(), Some(name));
                    assert_eq!(row.container.packed_size, Some(fork.packed.len() as u64));
                    // Arsenic keeps its checksum in its own data.
                    assert_eq!(row.container.checksums.len(), usize::from(method != 15));
                }
            }
        }
    }
}

fn hex(text: &str) -> Vec<u8> {
    let digits: String = text.split_whitespace().collect();
    (0..digits.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&digits[at..at + 2], 16).unwrap())
        .collect()
}

/// The examples in the description of the format. They do not come from the
/// encoders of these tests.
#[test]
fn the_examples_of_the_description_decode() {
    let folder = Folder::new();
    let two = |byte: u8| vec![byte; 240];
    let block = [b"ab".repeat(255), b"cd".to_vec()].concat();
    let long = [b"ab".repeat(551), b"c".to_vec()].concat();
    let hello = b"hello hello hello !".to_vec();
    for (method, packed, expected) in [
        (1, "41 90 05 42 90 00 43 90 03", b"AAAAAB\x90CCC".to_vec()),
        (2, "41 84 04 1C 08", b"ABABABA".to_vec()),
        (
            2,
            "41 84 00 1C 42 A4 88 91 23 48 92 28 01",
            b"ABHIJ".to_vec(),
        ),
        (2, "00 AB 56 AD 5A B5 6A D5 AA 41 84 00", b"AB".to_vec()),
        (3, "50 54 2A 1A F8", b"ABCCBA".to_vec()),
        (3, "AD 00", b"ZZZZZ".to_vec()),
        (13, "11 A4 5F 4A 36 B4 5B", b"abcabcabcd".to_vec()),
        (
            13,
            "08 E8 47 0C 76 23 E8 47 FF 1C 88 A0 18 08 BB E7 D0 74",
            b"aaaaaab".to_vec(),
        ),
        (13, "23 29 AE 28 1A 3B D2 F5 7B 1F", hello.clone()),
        (13, "34 23 8D 05 05 45 4D 3F EE 2E FC 1F", hello.clone()),
        (13, "41 5D 66 24 12 33 DE 9A C6 08", hello.clone()),
        (13, "51 8C 2F 18 84 60 E9 DB 6B FB 01", hello),
        (13, "11 E4 FF 11 DE 24", vec![b'a'; 101]),
        (13, "11 A4 DF FA 05 C2 D7 66 01", long),
        (
            13,
            "00 E8 47 0C D6 13 F4 A3 7F 08 44 D0 0C 84 7E F4 60 97 A0 1F FD 43 2C 82 64
             2C EC 76 64 86 6D 1D 07",
            b"abcabccabcda".to_vec(),
        ),
        (15, "42 C1 C3 61 8F 71 3D E7 5F 0C DA B8 90 00", vec![0; 5]),
        (
            15,
            "42 C1 C3 70 59 89 7C DE 5B 1A C6 78 2D 00 D4 D5 E2 4A F0",
            b"abababa".to_vec(),
        ),
        // Two blocks, a count of a run at the start of a block, flipped
        // bits, and a block of the largest size.
        (
            15,
            "42 C1 C3 70 49 53 A3 A4 47 09 48 43 0B 1E B7 77 00",
            b"aaaa\x03b".to_vec(),
        ),
        (
            15,
            "42 C1 C6 76 47 C5 FD C0 61 B9 F8 8B 8F 41 96 C0",
            two(0),
        ),
        (
            15,
            "42 C1 C3 70 6C 13 89 51 3E 27 BC 90 23 23 33 DA E3 A0 0D B0 00",
            block,
        ),
    ] {
        let fork = Fork::packed(method, &expected, hex(packed));
        let doc = opened(&folder, &classic(&[file("a", fork, Fork::default())]));
        assert_eq!(read_entry(&doc, 0).unwrap(), expected, "{method}: {packed}");
        // Every byte is needed, but for the padding at the end.
        for length in 0..hex(packed).len().saturating_sub(3) {
            let fork = Fork::packed(method, &expected, hex(packed)[..length].to_vec());
            let doc = opened(&folder, &classic(&[file("a", fork, Fork::default())]));
            assert!(read_entry(&doc, 0).is_err(), "{method}: {length}: {packed}");
        }
    }
}

#[test]
fn a_method_or_a_password_that_is_not_read_is_named_for_its_fork() {
    let folder = Folder::new();
    for (method, name) in [
        (5, "method 5 (LZAH)"),
        (6, "method 6 (Fixed Huffman)"),
        (8, "method 8 (MW)"),
        (9, "the unknown StuffIt method 9"),
    ] {
        let odd = Fork::packed(method, b"unpacked", b"packed".to_vec());
        for archive in [
            classic(&[
                file("data", odd.clone(), Fork::stored(b"fork")),
                file("resource", Fork::stored(b"text"), odd.clone()),
            ]),
            five(&[
                file("data", odd.clone(), Fork::stored(b"fork")),
                file("resource", Fork::stored(b"text"), odd.clone()),
            ]),
        ] {
            let doc = opened(&folder, &archive);
            assert_eq!(
                paths(&doc),
                ["data", "._data", "resource", "._resource"],
                "{name}"
            );
            for (path, fork) in [("data", "data fork"), ("._resource", "resource fork")] {
                let error = failure(&doc, path);
                assert!(error.contains(name) && error.contains(fork), "{error}");
                let row = &doc.entries[entry(&doc, path) as usize];
                assert!(row.warnings[0].contains(name));
                assert_eq!(row.size, 8);
            }
            assert_eq!(resource_fork(&doc, "._data"), b"fork");
            let text = entry(&doc, "resource");
            assert_eq!(read_entry(&doc, text).unwrap(), b"text");
        }
    }

    // StuffIt 4.5 encrypts each fork. The empty ones need no password.
    let doc = open(&fixture("classic-password.sit"), &budget(), None).unwrap();
    let plain = open(&fixture("classic.sit"), &budget(), None).unwrap();
    assert_eq!(paths(&doc), paths(&plain));
    let error = failure(&doc, "testfile.PICT");
    assert!(error.contains("data fork is encrypted"), "{error}");
    let error = failure(&doc, "._testfile.PICT");
    assert!(error.contains("resource fork is encrypted"), "{error}");
    let icon = entry(&doc, "._testfile.png");
    assert_eq!(read_entry(&doc, icon).unwrap().len(), 120);

    // In StuffIt 5 the whole file is, and keys stand before its forks.
    let mut archive = five(&[
        file("secret", Fork::stored(b"12345678"), Fork::default()),
        file("open", Fork::stored(b"open"), Fork::default()),
    ]);
    archive[114 + 9] |= 0x20;
    seal(&mut archive[114..114 + 48 + 6], 32);
    let doc = opened(&folder, &archive);
    let error = failure(&doc, "secret");
    assert!(error.contains("data fork is encrypted"), "{error}");
    let open = entry(&doc, "open");
    assert_eq!(read_entry(&doc, open).unwrap(), b"open");
}

#[test]
fn a_damaged_fork_is_named_and_the_other_one_stays_readable() {
    let folder = Folder::new();
    let (data, resource) = (text(5000), text(3000));
    for (method, name) in METHODS {
        for container in [classic as fn(&[Item]) -> Vec<u8>, five] {
            // A wrong bit changes the data, or the decoder notices it.
            let mut fork = Fork::with(method, &data);
            let middle = fork.packed.len() / 2;
            fork.packed[middle] ^= 0x10;
            let good = Fork::with(method, &resource);
            let doc = opened(
                &folder,
                &container(&[file("a", fork.clone(), good.clone())]),
            );
            let error = failure(&doc, "a");
            assert!(error.contains("the data fork"), "{name}: {error}");
            assert_eq!(resource_fork(&doc, "._a"), resource, "{name}");
            let doc = opened(&folder, &container(&[file("a", good.clone(), fork)]));
            let error = failure(&doc, "._a");
            assert!(error.contains("the resource fork"), "{name}: {error}");
            assert_eq!(read_entry(&doc, 0).unwrap(), resource, "{name}");

            // The stored size is another one than the data has.
            for size in [2999, 3001] {
                let mut fork = good.clone();
                fork.size = size;
                let doc = opened(&folder, &container(&[file("a", fork, Fork::default())]));
                let error = failure(&doc, "a");
                assert!(error.contains("data fork"), "{name}: {error}");
            }
            let mut fork = Fork::with(method, &resource);
            fork.packed.clear();
            let doc = opened(&folder, &container(&[file("a", fork, Fork::default())]));
            assert!(failure(&doc, "a").contains("no packed bytes"));
        }
        // The checksum is wrong and the data is not.
        if method != 15 {
            let mut fork = Fork::with(method, &data);
            fork.crc ^= 1;
            let doc = opened(&folder, &classic(&[file("a", fork, Fork::default())]));
            let error = failure(&doc, "a");
            assert!(
                error.contains("data fork does not match its StuffIt checksum"),
                "{error}"
            );
        }
    }
}

/// A resource fork that is no resource map is still what the file had.
#[test]
fn a_resource_fork_is_kept_whatever_it_holds() {
    let folder = Folder::new();
    for container in [classic as fn(&[Item]) -> Vec<u8>, five] {
        let doc = opened(
            &folder,
            &container(&[file("a", Fork::default(), Fork::stored(b"\xffno map"))]),
        );
        assert_eq!(paths(&doc), ["a", "._a"]);
        assert_eq!(read_entry(&doc, 0).unwrap(), b"");
        assert_eq!(resource_fork(&doc, "._a"), b"\xffno map");
    }
}

#[test]
fn folders_names_comments_and_dates_are_shown() {
    let folder_ = Folder::new();
    let one = |text: &[u8]| Fork::stored(text);
    let mut accented = file("", one(b"1"), Fork::default());
    accented.name = b"R\x8esum\x8e 1/2".to_vec();
    accented.comment = b"Caf\x8e".to_vec();
    let mut inner = folder("Inner", vec![accented]);
    inner.flags = 0x0400;
    let items = [
        folder("Empty", Vec::new()),
        folder("Outer", vec![file("a", one(b"2"), one(b"r")), inner]),
        file("last", one(b"3"), Fork::default()),
    ];
    let expected = [
        "Empty",
        "Outer",
        "Outer/a",
        "Outer/._a",
        "Outer/Inner",
        "Outer/._Inner",
        "Outer/Inner/R\u{e9}sum\u{e9} 1:2",
        "Outer/Inner/._R\u{e9}sum\u{e9} 1:2",
        "last",
        "._last",
    ];
    for (archive, is_five) in [(classic(&items), false), (five(&items), true)] {
        let doc = opened(&folder_, &archive);
        assert_eq!(paths(&doc), expected);
        assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
        for row in &doc.entries {
            let directory = matches!(row.name.display.as_str(), "Empty" | "Outer" | "Outer/Inner");
            assert_eq!(row.is_directory, directory, "{}", row.name.display);
            // The items for metadata have no date of their own.
            let date = (!row.name.display.contains("._")).then_some("2001-12-27 23:30:53");
            assert_eq!(row.modified.as_deref(), date, "{}", row.name.display);
        }
        let id = entry(&doc, expected[6]);
        assert_eq!(read_entry(&doc, id).unwrap(), b"1");
        let comment = detail(&doc, Some(id), "Comment");
        assert_eq!(comment.as_deref(), is_five.then_some("Caf\u{e9}"));
        assert_eq!(
            detail(&doc, Some(id), "Created").as_deref(),
            Some("2001-12-27 23:30:53")
        );
        let inner = entry(&doc, "Outer/Inner");
        assert_eq!(
            detail(&doc, Some(inner), "Finder flags").as_deref(),
            Some("0x0400")
        );
        let sidecar = read_entry(&doc, entry(&doc, "Outer/._Inner")).unwrap();
        let info = apple_double::parse(&sidecar).unwrap().finder_info.unwrap();
        assert_eq!(info[8..10], [4, 0]);
        let version = detail(&doc, None, "Written by").unwrap();
        assert_eq!(version == "StuffIt 5 to 7", is_five, "{version}");
    }
    // The names of StuffIt on Mac OS X are UTF-8, also on Windows.
    let items = [file("R\u{e9}sum\u{e9}", one(b"1"), Fork::default())];
    let doc = opened(&folder_, &five_for(true, &items));
    assert_eq!(paths(&doc)[0], "R\u{e9}sum\u{e9}");
}

#[test]
fn a_dangerous_name_stays_in_its_folder() {
    let folder_ = Folder::new();
    for (stored, shown) in [
        (&b"../../x"[..], "..:..:x"),
        (b"/etc/passwd", ":etc:passwd"),
        (b"..", "Unnamed file"),
        (b".", "Unnamed file"),
        (b"", "Unnamed file"),
        (b"a\0b", "Unnamed file"),
    ] {
        let mut item = file("", Fork::stored(b"data"), Fork::default());
        item.name = stored.to_vec();
        let items = [folder("..", vec![item])];
        for archive in [classic(&items), five(&items)] {
            let doc = opened(&folder_, &archive);
            let inside = format!("Unnamed folder/{shown}");
            let beside = format!("Unnamed folder/._{shown}");
            assert_eq!(paths(&doc), ["Unnamed folder", &inside, &beside]);
            assert_eq!(read_entry(&doc, 1).unwrap(), b"data");
            assert!(doc.entries[0].warnings[0].contains("stored name"));
            assert_eq!(
                !doc.entries[1].warnings.is_empty(),
                shown.starts_with('U'),
                "{shown}"
            );
        }
    }
}

#[test]
fn zeros_in_place_of_a_header_do_not_end_a_classic_archive() {
    let folder_ = Folder::new();
    let one = |name| file(name, Fork::stored(b"fork"), Fork::default());
    let mut archive = classic(&[one("first"), one("second"), one("third")]);
    let second = archive.windows(6).position(|w| w == b"second").unwrap() - 3;
    archive[second..second + 112].fill(0);
    let doc = opened(&folder_, &archive);
    assert_eq!(paths(&doc), ["first", "._first"]);
    assert!(doc.warnings[0].contains("is empty"), "{:?}", doc.warnings);
    misses_the_rest(&doc, 0);
    // With zeros up to its end it holds nothing more.
    archive[second..].fill(0);
    let doc = opened(&folder_, &archive);
    assert_eq!(paths(&doc), ["first", "._first"]);
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
}

#[test]
fn an_archive_that_is_cut_off_lists_what_is_left() {
    let folder_ = Folder::new();
    let items = [
        file("first", Fork::stored(b"first"), Fork::default()),
        folder(
            "folder",
            vec![file(
                "second",
                Fork::stored(&[b'd'; 1000]),
                Fork::stored(&[b'r'; 1000]),
            )],
        ),
        file("third", Fork::stored(b"third"), Fork::default()),
    ];
    for archive in [classic(&items), five(&items)] {
        let at = archive.windows(20).position(|w| w == [b'd'; 20]).unwrap();
        let doc = opened(&folder_, &archive[..at + 500]);
        assert_eq!(
            paths(&doc),
            [
                "first",
                "._first",
                "folder",
                "folder/second",
                "folder/._second"
            ]
        );
        assert!(doc.warnings[0].contains("cut off"), "{:?}", doc.warnings);
        assert_eq!(read_entry(&doc, 0).unwrap(), b"first");
        misses_the_rest(&doc, 0);
        assert_eq!(resource_fork(&doc, "folder/._second"), [b'r'; 1000]);
        let error = failure(&doc, "folder/second");
        assert!(error.contains("data fork is cut off"), "{error}");
        // Without one whole header there is nothing to list.
        for length in [100, 114, 130] {
            let path = folder_.write("cut.sit", &archive[..length]);
            assert!(open(&path, &budget(), None).is_err(), "{length}");
        }
    }
}

#[test]
fn lengths_past_the_end_are_named_and_nothing_overflows() {
    let folder_ = Folder::new();
    let items = [
        file("a", Fork::stored(b"data"), Fork::stored(b"fork")),
        file("b", Fork::stored(b"last"), Fork::default()),
    ];
    let good = classic(&items);
    for (field, broken) in [(92, "resource fork"), (96, "data fork")] {
        let mut archive = good.clone();
        archive[22 + field..22 + field + 4].fill(0xff);
        reseal_record(&mut archive, 22);
        let doc = opened(&folder_, &archive);
        // Where the next file starts is not known any more.
        assert_eq!(paths(&doc), ["a", "._a"]);
        assert!(doc.warnings[0].contains("missing"), "{:?}", doc.warnings);
        let path = if field == 92 { "._a" } else { "a" };
        let error = failure(&doc, path);
        assert!(error.contains(broken), "{error}");
        assert!(error.contains("cut off"), "{error}");
    }
    let good = five(&items);
    let entry_length = 48 + 1;
    for at in [114 + 38, 114 + entry_length + 36 + 4] {
        let mut archive = good.clone();
        archive[at..at + 4].fill(0xff);
        let doc = opened(&folder_, &archive);
        // The links still lead to the other file.
        assert_eq!(paths(&doc), ["a", "._a", "b", "._b"]);
        let mut warnings = doc.entries.iter().flat_map(|row| &row.warnings);
        assert!(warnings.any(|text| text.contains("header of this item")));
        assert_eq!(read_entry(&doc, entry(&doc, "b")).unwrap(), b"last");
        assert!(failure(&doc, "a").contains("data fork"));
    }
}

#[test]
fn links_that_lead_back_or_overlap_end_the_list() {
    let folder_ = Folder::new();
    let item = |name| file(name, Fork::stored(b"data"), Fork::default());
    let good = five(&[item("a"), item("b"), item("c")]);
    let size = 48 + 1 + 36 + 4;
    let link = |archive: &mut Vec<u8>, entry: usize, field: usize, value: usize| {
        let at = 114 + entry * size;
        archive[at + field..at + field + 4].copy_from_slice(&(value as u32).to_be_bytes());
        seal(&mut archive[at..at + 49], 32);
    };
    let doc = opened(&folder_, &good);
    assert_eq!(paths(&doc), ["a", "._a", "b", "._b", "c", "._c"]);
    // The second file leads to the first one, or to itself.
    for back in [114, 114 + size] {
        let mut archive = good.clone();
        link(&mut archive, 1, 22, back);
        let doc = opened(&folder_, &archive);
        assert_eq!(paths(&doc), ["a", "._a", "b", "._b"]);
        assert!(doc.warnings[0].contains("leads back"), "{:?}", doc.warnings);
        assert_eq!(read_entry(&doc, 2).unwrap(), b"data");
    }
    // It leads to no entry, past the end, or nowhere.
    for (to, message) in [
        (114 + size + 7, "no entry is"),
        (u32::MAX as usize, "no entry is"),
        (0, "are missing"),
    ] {
        let mut archive = good.clone();
        link(&mut archive, 1, 22, to);
        let doc = opened(&folder_, &archive);
        assert_eq!(paths(&doc), ["a", "._a", "b", "._b"]);
        assert!(doc.warnings[0].contains(message), "{:?}", doc.warnings);
    }
    // There are more files than the archive counts.
    let mut archive = good.clone();
    archive[93] = 2;
    seal(&mut archive[..114], 98);
    let doc = opened(&folder_, &archive);
    assert_eq!(paths(&doc).len(), 4);
    assert!(doc.warnings[0].contains("more entries"));

    // A folder that has itself in it.
    let mut archive = five(&[folder("f", vec![item("a")]), item("b")]);
    archive[114 + 34..114 + 38].copy_from_slice(&114_u32.to_be_bytes());
    seal(&mut archive[114..114 + 49], 32);
    let doc = opened(&folder_, &archive);
    assert_eq!(paths(&doc), ["f", "b", "._b"]);
    assert!(doc.warnings[0].contains("“f” leads back"));

    // The data of a file holds entries of its own, and the link of the file
    // leads into it. Those bytes would then be used twice.
    let inside = five(&[
        file("x", Fork::stored(&[b'x'; 400]), Fork::default()),
        item("y"),
    ]);
    let mut archive = five(&[file("a", Fork::stored(&inside), Fork::default()), item("b")]);
    let hidden = 114 + size - 4 + 114;
    link(&mut archive, 0, 22, hidden);
    let doc = opened(&folder_, &archive);
    assert_eq!(paths(&doc), ["a", "._a"]);
    assert!(doc.warnings[0].contains("overlaps"), "{:?}", doc.warnings);
    assert_eq!(read_entry(&doc, 0).unwrap(), inside);
}

/// The header has the place of the first entry twice, and some programs store
/// both combined with a mask. Without either it is after the longer header.
#[test]
fn the_first_entry_is_found_where_the_header_says() {
    let folder_ = Folder::new();
    let items = [file("a", Fork::stored(b"data"), Fork::default())];
    for (windows, first) in [(false, 114_u32), (true, 100)] {
        let good = five_for(windows, &items);
        let masked = first ^ 0xa5a5_a5a5;
        for (flags, at_88, at_94) in [
            (0x10, first, 0),
            (0x10, 0, first),
            (0, masked, masked),
            (0, 7, 7),
        ] {
            let mut archive = good.clone();
            archive[83] = flags;
            archive[88..92].copy_from_slice(&at_88.to_be_bytes());
            archive[94..98].copy_from_slice(&at_94.to_be_bytes());
            seal(&mut archive[..first as usize], 98);
            let path = folder_.write("first.sit", &archive);
            let result = open(&path, &budget(), None);
            if windows && at_88 == 7 {
                assert!(result.is_err());
                continue;
            }
            let doc = result.unwrap();
            assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
            assert_eq!(read_entry(&doc, 0).unwrap(), b"data");
        }
    }
}

#[test]
fn folders_that_go_too_deep_are_not_listed() {
    let folder_ = Folder::new();
    let nest = |depth: usize| {
        let mut item = file("a", Fork::stored(b"data"), Fork::default());
        for _ in 0..depth {
            item = folder("f", vec![item]);
        }
        [item, file("b", Fork::stored(b"last"), Fork::default())]
    };
    for container in [classic as fn(&[Item]) -> Vec<u8>, five] {
        let doc = opened(&folder_, &container(&nest(64)));
        assert_eq!(doc.entries.len(), 64 + 4);
        assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
        let doc = opened(&folder_, &container(&nest(65)));
        assert!(doc.warnings[0].contains("64 deep"), "{:?}", doc.warnings);
        assert!(!paths(&doc).iter().any(|path| path.ends_with("/a")));
    }
    let mut item = file("a", Fork::stored(b"data"), Fork::default());
    for _ in 0..5 {
        item = folder(&"long".repeat(250), vec![item]);
    }
    let path = folder_.write("long.sit", &five(&[item]));
    let error = open(&path, &budget(), None).unwrap_err();
    assert!(error.to_string().contains("4095"), "{error}");
}

#[test]
fn an_archive_without_files_opens_and_a_damaged_header_is_an_error() {
    let folder_ = Folder::new();
    for archive in [classic(&[]), five(&[])] {
        let doc = opened(&folder_, &archive);
        assert!(doc.entries.is_empty() && doc.warnings.is_empty());
    }
    let items = [
        file("a", Fork::stored(b"data"), Fork::default()),
        file("b", Fork::stored(b"data"), Fork::default()),
    ];
    let mut archive = classic(&items);
    archive[22 + 50] ^= 1;
    let error = open(&folder_.write("a.sit", &archive), &budget(), None).unwrap_err();
    assert!(error.to_string().contains("byte 22 is damaged"), "{error}");
    let mut archive = classic(&items);
    archive[22 + 112 + 4 + 50] ^= 1;
    let doc = opened(&folder_, &archive);
    assert_eq!(paths(&doc), ["a", "._a"]);
    assert!(doc.warnings[0].contains("byte 138 is damaged"));
    // Zeros after the last file are padding.
    let mut archive = classic(&items);
    archive.resize(archive.len() + 512, 0);
    let length = archive.len() as u32;
    archive[6..10].copy_from_slice(&length.to_be_bytes());
    let doc = opened(&folder_, &archive);
    assert_eq!(doc.entries.len(), 4);
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
}

#[test]
fn only_the_signatures_of_stuffit_are_recognized() {
    let folder_ = Folder::new();
    let formats = |bytes: &[u8]| -> Vec<String> {
        detect_file(&folder_.write("file", bytes), &budget())
            .unwrap()
            .interpretations
            .into_iter()
            .map(|found| found.format)
            .collect()
    };
    let old = classic(&[file("a", Fork::stored(b"data"), Fork::default())]);
    for signature in [b"SIT!", b"STin", b"ST46", b"STi3"] {
        let mut archive = old.clone();
        archive[..4].copy_from_slice(signature);
        assert_eq!(formats(&archive), ["stuffit"]);
    }
    for (at, value) in [(0, b'T'), (3, b'x'), (10, b'R')] {
        let mut archive = old.clone();
        archive[at] = value;
        assert!(formats(&archive).is_empty(), "{at}");
    }
    let new = five(&[file("a", Fork::stored(b"data"), Fork::default())]);
    assert_eq!(formats(&new), ["stuffit"]);
    for at in [0, 17, 30, 82] {
        let mut archive = new.clone();
        archive[at] = b'x';
        assert!(formats(&archive).is_empty(), "{at}");
    }
}

/// A few bytes can stand for 4 GiB. Every limit applies before they unpack.
#[test]
fn a_fork_that_unpacks_to_a_lot_keeps_to_the_limits() {
    let folder_ = Folder::new();
    let mut bomb = Fork::packed(3, b"Z", hex("AD 00"));
    bomb.size = u32::MAX;
    let doc = opened(&folder_, &classic(&[file("a", bomb, Fork::default())]));
    assert_eq!(doc.entries[0].size, u64::from(u32::MAX));
    let cancel = CancellationToken::new();
    let limits = StreamLimits {
        max_entry_bytes: 1 << 20,
        ..StreamLimits::default()
    };
    let mut stream = begin_stream(&doc, &limits, &cancel).unwrap();
    let mut bytes = Vec::new();
    let result = stream.copy_entry(0, &mut bytes, &mut |_| {});
    assert!(
        matches!(result, Err(ArchiveError::LimitExceeded(_))),
        "{result:?}"
    );
    assert!(bytes.is_empty());

    // More data than the header says never gets out.
    for (method, name) in METHODS {
        let mut fork = Fork::with(method, &text(200_000));
        fork.size = 100_000;
        fork.crc = crc(&text(200_000)[..100_000]);
        let doc = opened(&folder_, &classic(&[file("a", fork, Fork::default())]));
        let mut stream = begin_stream(&doc, &StreamLimits::default(), &cancel).unwrap();
        let mut bytes = Vec::new();
        let result = stream.copy_entry(0, &mut bytes, &mut |_| {});
        // Methods 1, 2, 3 and 13 stop at the size, as their data has no end.
        assert_eq!(result.is_err(), matches!(method, 0 | 14 | 15), "{name}");
        assert!(bytes.len() <= 100_000, "{name}");
    }

    // A block of Arsenic can take 80 MiB, which the memory limit has to allow.
    let mut fork = Fork::with(15, b"data");
    fork.size = 1 << 30;
    let doc = opened(&folder_, &classic(&[file("a", fork, Fork::default())]));
    let need = doc.session.copy_workspace(0).unwrap();
    assert!((80 << 20..81 << 20).contains(&need), "{need}");
}

#[test]
fn a_canceled_read_stops_inside_one_fork() {
    let folder_ = Folder::new();
    let data = text(600_000);
    for (method, name) in METHODS {
        let fork = Fork::with(method, &data);
        let archive = classic(&[file("a", fork.clone(), fork)]);
        let doc = opened(&folder_, &archive);
        for id in [0, 1] {
            let cancel = CancellationToken::new();
            let mut stream = begin_stream(&doc, &StreamLimits::default(), &cancel).unwrap();
            let mut calls = 0;
            let mut written = 0;
            let result = stream.copy_entry(id, &mut std::io::sink(), &mut |progress| {
                calls += 1;
                written = progress.entry_bytes_written;
                if calls == 3 {
                    cancel.cancel();
                }
            });
            assert!(
                matches!(result, Err(ArchiveError::Cancelled)),
                "{name}: {result:?}"
            );
            assert!(calls < 5, "{name}: {calls}");
            assert!(written < 200_000, "{name}: {written}");
        }
    }
}

/// Change single bytes of every fixture. The reader may refuse the result or
/// read it, but it comes back, without a panic and within the limits.
#[test]
fn changed_bytes_never_panic_or_hang() {
    let folder_ = Folder::new();
    let started = Instant::now();
    // The largest fork is refused at once. The others take the same decoders
    // and keep this test short.
    let limits = StreamLimits {
        max_entry_bytes: 16 << 10,
        ..StreamLimits::default()
    };
    let small = [
        file("a", Fork::with(1, &text(300)), Fork::with(2, &text(300))),
        folder(
            "f",
            vec![file("b", Fork::with(3, &text(300)), Fork::with(14, b"b"))],
        ),
    ];
    let mut archives: Vec<Vec<u8>> = [
        "classic.sit",
        "classic-password.sit",
        "stuffit5.sit",
        "stuffit5-windows.sit",
    ]
    .iter()
    .map(|name| fs::read(fixture(name)).unwrap())
    .collect();
    archives.extend([classic(&small), five(&small)]);
    for original in archives {
        // Every byte of the first headers as 0xff, and some of all bytes with
        // one bit changed.
        let step = original.len() / 100 + 1;
        let whole = (0..original.len().min(230)).map(|at| (at, 0xff));
        let bits = (0..original.len()).step_by(step);
        for (at, value) in whole.chain(bits.map(|at| (at, original[at] ^ 1))) {
            let mut changed = original.clone();
            changed[at] = value;
            // The checksum of a header would hide what its fields do.
            if original.starts_with(b"SIT!") && (22..22 + 110).contains(&at) {
                reseal_record(&mut changed, 22);
            }
            let path = folder_.write("changed.sit", &changed);
            let Ok(doc) = open(&path, &budget(), Some("stuffit@0")) else {
                continue;
            };
            for id in 0..doc.entries.len() as EntryId {
                let cancel = CancellationToken::new();
                let mut stream = begin_stream(&doc, &limits, &cancel).unwrap();
                let _ = stream.copy_entry(id, &mut std::io::sink(), &mut |_| {});
            }
        }
    }
    assert!(started.elapsed() < Duration::from_secs(120));
}
