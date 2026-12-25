//! Classic Mac files in BinHex, MacBinary, AppleSingle and AppleDouble
//! (#984): files that the tools of macOS wrote, against what the same tools
//! decoded, as recorded in tests/fixtures/mac-files/manifest.txt, and files
//! built here for damage, archives inside and sizes.
use super::*;
use crate::archive::apple_double;
use crate::archive::members::test_support::misses_the_rest;
use sha2::{Digest, Sha256};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/mac-files")
        .join(name)
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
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

fn crc(bytes: &[u8]) -> [u8; 2] {
    let mut crc = 0_u16;
    for &byte in bytes {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = (crc << 1) ^ if crc & 0x8000 != 0 { 0x1021 } else { 0 };
        }
    }
    crc.to_be_bytes()
}

/// A MacBinary file of `version` with one name, both forks and no dates.
fn macbinary(version: u8, name: &[u8], data: &[u8], resource: &[u8]) -> Vec<u8> {
    let mut header = [0_u8; 128];
    header[1] = name.len() as u8;
    header[2..2 + name.len()].copy_from_slice(name);
    header[65..73].copy_from_slice(b"BINAhDmp");
    header[83..87].copy_from_slice(&(data.len() as u32).to_be_bytes());
    header[87..91].copy_from_slice(&(resource.len() as u32).to_be_bytes());
    if version > 1 {
        if version == 3 {
            header[102..106].copy_from_slice(b"mBIN");
        }
        header[122] = 127 + version;
        header[123] = 129;
        let sum = crc(&header[..124]);
        header[124..126].copy_from_slice(&sum);
    }
    let mut file = header.to_vec();
    for fork in [data, resource] {
        file.extend_from_slice(fork);
        file.resize(file.len().next_multiple_of(128), 0);
    }
    file
}

/// Bytes as BinHex characters, 64 to a line.
fn characters(bytes: &[u8]) -> Vec<u8> {
    let alphabet = b"!\"#$%&'()*+,-012345689@ABCDEFGHIJKLMNPQRSTUVXYZ[`abcdefhijklmpqr";
    let mut text = Vec::new();
    for group in bytes.chunks(3) {
        let bits = (0..3).fold(0_u32, |bits, i| {
            bits << 8 | u32::from(*group.get(i).unwrap_or(&0))
        });
        for index in 0..=group.len() {
            text.push(alphabet[(bits >> (18 - 6 * index) & 63) as usize]);
            if text.len() % 65 == 64 {
                text.push(b'\n');
            }
        }
    }
    text
}

/// The header of BinHex for a file with forks of these sizes.
fn binhex_header(name: &[u8], data: u32, resource: u32) -> Vec<u8> {
    let mut header = vec![name.len() as u8];
    header.extend_from_slice(name);
    header.extend_from_slice(b"\0BINAhDmp\0\0");
    header.extend_from_slice(&data.to_be_bytes());
    header.extend_from_slice(&resource.to_be_bytes());
    header
}

/// BinHex text of these parts, each with its checksum, without runs.
fn binhex_text(parts: &[&[u8]]) -> Vec<u8> {
    let mut stream = Vec::new();
    for part in parts {
        for byte in part.iter().chain(&crc(part)) {
            stream.push(*byte);
            if *byte == 0x90 {
                stream.push(0);
            }
        }
    }
    let mut text = b"(This file must be converted with BinHex 4.0)\n\n:".to_vec();
    text.extend(characters(&stream));
    text.extend_from_slice(b":\n");
    text
}

fn binhex(name: &[u8], data: &[u8], resource: &[u8]) -> Vec<u8> {
    let header = binhex_header(name, data.len() as u32, resource.len() as u32);
    binhex_text(&[&header, data, resource])
}

/// An AppleSingle or AppleDouble file with these records, one after another.
fn records(magic: u32, version: u32, records: &[(u32, &[u8])]) -> Vec<u8> {
    let mut file = magic.to_be_bytes().to_vec();
    file.extend_from_slice(&version.to_be_bytes());
    file.extend_from_slice(&[0; 16]);
    file.extend_from_slice(&(records.len() as u16).to_be_bytes());
    let mut at = 26 + 12 * records.len();
    for (id, bytes) in records {
        for word in [*id, at as u32, bytes.len() as u32] {
            file.extend_from_slice(&word.to_be_bytes());
        }
        at += bytes.len();
    }
    for (_, bytes) in records {
        file.extend_from_slice(bytes);
    }
    file
}

const SINGLE: u32 = 0x0005_1600;
const DOUBLE: u32 = 0x0005_1607;

#[test]
fn files_from_the_tools_of_macos_give_both_forks() {
    let manifest = fs::read_to_string(fixture("manifest.txt")).unwrap();
    let recorded = |kind: &str| -> Vec<Vec<String>> {
        manifest
            .lines()
            .filter_map(|line| line.strip_prefix(kind)?.strip_prefix(' '))
            .map(|rest| rest.split(' ').map(str::to_owned).collect())
            .collect()
    };
    let forks = recorded("fork");
    let (data, resource) = (&forks[0], &forks[1]);
    assert_eq!((&data[0][..], &resource[0][..]), ("data", "resource"));
    let files = recorded("file");
    let accented = "R\u{e9}sum\u{e9} 1.txt";
    let expected = [
        ("appledouble.ad", "appledouble", "appledouble"),
        ("applesingle.as", "applesingle", accented),
        ("binhex-no-rle.hqx", "binhex", accented),
        ("binhex-unnamed.hqx", "binhex", "binhex-unnamed"),
        ("binhex.hqx", "binhex", accented),
        ("macbinary-unnamed.bin", "macbinary", "macbinary-unnamed"),
        ("macbinary1.bin", "macbinary", "Resume 1.txt"),
        ("macbinary2.bin", "macbinary", "Resume 1.txt"),
        ("macbinary3-macroman.bin", "macbinary", accented),
        ("macbinary3.bin", "macbinary", "Resume 1.txt"),
    ];
    assert_eq!(files.len(), expected.len());
    for (file, (name, format, shown)) in files.iter().zip(expected) {
        assert_eq!(file[0], name);
        let bytes = fs::read(fixture(name)).unwrap();
        assert_eq!(sha256(&bytes), file[1], "{name}");
        let doc = open(&fixture(name), &budget(), None).unwrap();
        assert_eq!(doc.capabilities().format.id, format, "{name}");
        // macOS composes or decomposes the accents, depending on the tool.
        let composed: Vec<String> = paths(&doc)
            .iter()
            .map(|path| path.replace("e\u{301}", "\u{e9}"))
            .collect();
        let last = composed.len() - 1;
        assert_eq!(composed[last], format!("._{shown}"), "{name}");
        if format == "appledouble" {
            // An empty file of that name could replace the one with data.
            assert_eq!(last, 0);
            assert!(doc.warnings[0].contains("beside it"));
        } else {
            assert_eq!(composed[..last], [shown], "{name}");
            let main = read_entry(&doc, 0).unwrap();
            assert_eq!(main.len().to_string(), data[1], "{name}");
            assert_eq!(sha256(&main), data[2], "{name}");
        }
        let sidecar = read_entry(&doc, last as EntryId).unwrap();
        assert_eq!(doc.entries[last].size, sidecar.len() as u64);
        let metadata = apple_double::parse(&sidecar).unwrap();
        let fork = metadata.resource_fork.unwrap();
        assert_eq!(fork.len().to_string(), resource[1], "{name}");
        assert_eq!(sha256(fork), resource[2], "{name}");
        let info = metadata.finder_info.unwrap();
        assert_eq!(&info[..8], b"TEXTttxt", "{name}");
        // The bundle and the custom icon flags, and the position, which
        // BinHex does not keep.
        let place = if format == "binhex" {
            [0; 4]
        } else {
            [0, 10, 0, 20]
        };
        assert_eq!(&info[8..10], [0x24, 0], "{name}");
        assert_eq!(&info[10..14], place, "{name}");
        assert_eq!(
            detail(&doc, Some(0), "File type").as_deref(),
            Some("TEXT"),
            "{name}"
        );
        assert!(detail(&doc, None, "Envelope").is_some());
        if format == "macbinary" {
            assert_eq!(
                doc.entries[0].modified.as_deref().map(|t| &t[..10]),
                Some("2001-02-03"),
                "{name}"
            );
        }
    }
}

#[test]
fn an_archive_in_an_envelope_opens_from_its_own_bytes() {
    let folder = Folder::new();
    let inner = zip(&[("deep.txt", b"deep")]);
    let resource = b"\0\0\x01\0 a resource fork";
    let single = records(
        SINGLE,
        0x0002_0000,
        &[(3, b"files.zip"), (1, &inner), (2, resource)],
    );
    for (name, bytes, copied) in [
        ("one.bin", macbinary(1, b"files.zip", &inner, resource), 0),
        ("two.bin", macbinary(2, b"files.zip", &inner, b""), 0),
        ("three.bin", macbinary(3, b"files.zip", &inner, resource), 0),
        ("single.as", single, 0),
        (
            "text.hqx",
            binhex(b"files.zip", &inner, resource),
            inner.len() as u64,
        ),
    ] {
        let path = folder.write(name, &bytes);
        let traversal = budget();
        let parent = open(&path, &traversal, None).unwrap();
        assert_eq!(paths(&parent)[0], "files.zip", "{name}");
        let doc = nested(&parent, 0, &traversal, Some(copied)).unwrap();
        assert_eq!(paths(&doc), ["deep.txt"], "{name}");
        assert_eq!(read_entry(&doc, 0).unwrap(), b"deep", "{name}");
        assert_eq!(traversal.usage().temp_bytes, copied, "{name}");
    }
}

#[test]
fn a_disk_image_in_an_envelope_does_not_hide_the_envelope() {
    let folder = Folder::new();
    // The trailer of a DMG ends the file, as the DMG has whole sectors.
    let mut image = vec![1_u8; 1024];
    image.extend_from_slice(b"koly");
    image.extend_from_slice(&4_u32.to_be_bytes());
    image.extend_from_slice(&512_u32.to_be_bytes());
    image.resize(1536, 0);
    for version in 1..=3 {
        let path = folder.write(
            "disk.dmg.bin",
            &macbinary(version, b"disk.dmg", &image, b""),
        );
        let found = detect_file(&path, &budget()).unwrap();
        assert_eq!(found.interpretations.len(), 1, "{found:?}");
        assert_eq!(found.interpretations[0].id, "macbinary@0");
        let doc = open(&path, &budget(), None).unwrap();
        assert_eq!(read_entry(&doc, 0).unwrap(), image);
    }
}

#[test]
fn a_damaged_or_short_fork_is_an_error_that_names_it() {
    let folder = Folder::new();
    let (data, resource) = (vec![b'd'; 1000], vec![b'r'; 1000]);
    let failure = |doc: &ArchiveSnapshot, id| read_entry(doc, id).unwrap_err().to_string();

    let whole = macbinary(3, b"File", &data, &resource);
    let doc = open(&folder.write("cut.bin", &whole[..1500]), &budget(), None).unwrap();
    assert_eq!(read_entry(&doc, 0).unwrap(), data);
    let error = failure(&doc, 1);
    assert!(error.contains("resource fork is cut off"), "{error}");
    let doc = open(&folder.write("cut.bin", &whole[..500]), &budget(), None).unwrap();
    let error = failure(&doc, 0);
    assert!(error.contains("data fork is cut off"), "{error}");

    // Both forks are whole, and the comment after them is not there.
    let mut noted = whole.clone();
    noted[99..101].copy_from_slice(&5_u16.to_be_bytes());
    let sum = crc(&noted[..124]);
    noted[124..126].copy_from_slice(&sum);
    let doc = open(&folder.write("noted.bin", &noted), &budget(), None).unwrap();
    assert!(
        doc.warnings[0].contains("before its Finder comment"),
        "{:?}",
        doc.warnings
    );
    misses_the_rest(&doc, 0);

    let single = records(SINGLE, 0x0002_0000, &[(1, &data), (2, &resource)]);
    let doc = open(&folder.write("cut", &single[..1500]), &budget(), None).unwrap();
    assert_eq!(read_entry(&doc, 0).unwrap(), data);
    assert!(failure(&doc, 1).contains("resource fork is cut off"));

    // One character of the text of each fork is another one.
    let text = binhex(b"File", &data, &resource);
    let change = |at: usize| {
        let mut text = text.clone();
        let at = (at..).find(|&i| text[i] != b'\n').unwrap();
        text[at] = if text[at] == b'!' { b'"' } else { b'!' };
        open(&folder.write("damaged.hqx", &text), &budget(), None).unwrap()
    };
    let doc = change(700);
    assert!(failure(&doc, 0).contains("data fork does not match"));
    // The other fork has its own checksum.
    let sidecar = read_entry(&doc, 1).unwrap();
    let parsed = apple_double::parse(&sidecar).unwrap();
    assert_eq!(parsed.resource_fork.unwrap(), resource);
    let doc = change(2000);
    assert_eq!(read_entry(&doc, 0).unwrap(), data);
    assert!(failure(&doc, 1).contains("resource fork does not match"));

    let doc = open(&folder.write("cut.hqx", &text[..900]), &budget(), None).unwrap();
    assert!(failure(&doc, 0).contains("text ends before"));
    let mut foreign = text.clone();
    foreign[700] = b'~';
    let doc = open(&folder.write("foreign.hqx", &foreign), &budget(), None).unwrap();
    assert!(failure(&doc, 0).contains("0x7E"));
    let mut header = text.clone();
    header[60] = if header[60] == b'!' { b'"' } else { b'!' };
    let error = open(&folder.write("header.hqx", &header), &budget(), None).unwrap_err();
    assert!(error.to_string().contains("header"), "{error}");
}

#[test]
fn an_ordinary_file_is_not_taken_for_macbinary() {
    let folder = Folder::new();
    let good = macbinary(1, b"File", &[b'd'; 300], &[b'r'; 300]);
    let is_mac = |bytes: &[u8]| {
        detect_file(&folder.write("some.bin", bytes), &budget())
            .unwrap()
            .interpretations
            .iter()
            .any(|i| i.format == "macbinary")
    };
    assert!(is_mac(&good));
    for (at, value, why) in [
        (0, 1, "a first byte"),
        (1, 0, "no name"),
        (1, 64, "a long name"),
        (3, 7, "a control character in the name"),
        (66, 0, "a control character in the type"),
        (74, 1, "a reserved byte"),
        (82, 1, "a reserved byte"),
        (99, 1, "a comment in version I"),
        (127, 1, "a reserved byte"),
        (83, 0x80, "a fork over 2 GiB"),
        (89, 0x40, "forks longer than the file"),
    ] {
        let mut bytes = good.clone();
        bytes[at] = value;
        assert!(!is_mac(&bytes), "{why}");
    }
    // Neither the padding of the last fork nor a fork may be missing.
    assert!(is_mac(&good[..128 + 384 + 300]));
    assert!(!is_mac(&good[..128 + 384 + 299]));
    // Two empty forks are no file at all.
    assert!(!is_mac(&macbinary(1, b"File", b"", b"")));
    // A checksum settles it for II and III, with any bytes in the name.
    let two = macbinary(2, b"a\x07b", b"data", b"");
    assert!(is_mac(&two));
    let mut wrong = two.clone();
    wrong[124] ^= 1;
    assert!(!is_mac(&wrong));
    assert!(!is_mac(&[0; 4096]));
}

#[test]
fn names_that_cannot_name_a_file_do_not_leave_the_folder() {
    let folder = Folder::new();
    for (stored, shown, warned) in [
        (&b"a/b"[..], "a:b", false),
        (b"..", "given", true),
        (b".", "given", true),
        (b"a\0b", "given", true),
        (b"", "given", false),
        (b"../../x", "..:..:x", false),
    ] {
        let bytes = macbinary(2, stored, b"data", b"fork");
        let doc = open(&folder.write("given.bin", &bytes), &budget(), None).unwrap();
        assert_eq!(paths(&doc), [shown.to_owned(), format!("._{shown}")]);
        assert_eq!(!doc.warnings.is_empty(), warned, "{:?}", doc.warnings);
    }
}

#[test]
fn a_message_with_binhex_text_in_it_stays_a_message() {
    let folder = Folder::new();
    let text = binhex(b"File", b"data", b"");
    let mut mail = b"From: a@example.org\nTo: b@example.org\nSubject: A file\nDate: Mon, 1 Jan 1996 10:00:00 +0000\n\n".to_vec();
    mail.extend_from_slice(&text);
    let path = folder.write("message", &mail);
    let found = detect_file(&path, &budget()).unwrap();
    assert_eq!(found.interpretations.len(), 1, "{found:?}");
    assert_eq!(found.interpretations[0].format, "eml");
    // Saved with its own suffix, or with a note before it, it is BinHex.
    let mut note = b"Here is the file you asked for: enjoy.\r\n\r\n".to_vec();
    note.extend_from_slice(&text);
    let long = [vec![b'x'; 2000], b"\n".to_vec(), text.clone()].concat();
    let bare = text[text.iter().position(|&b| b == b':').unwrap()..].to_vec();
    for (name, bytes) in [
        ("note.txt", &note),
        ("note.hqx", &note),
        ("long.hqx", &long),
        ("bare.HQX", &bare),
    ] {
        let doc = open(&folder.write(name, bytes), &budget(), None).unwrap();
        assert_eq!(doc.capabilities().format.id, "binhex", "{name}");
        assert_eq!(read_entry(&doc, 0).unwrap(), b"data", "{name}");
    }
    let error = open(&folder.write("empty.hqx", b"nothing"), &budget(), None).unwrap_err();
    assert!(error.to_string().contains("no BinHex text"), "{error}");
}

#[test]
fn both_forks_of_binhex_decode_the_text_once() {
    let folder = Folder::new();
    let data: Vec<u8> = (0..300_000_u32).map(|i| (i * 7 % 251) as u8).collect();
    let resource: Vec<u8> = (0..200_000_u32).map(|i| (i * 11 % 253) as u8).collect();
    let text = binhex(b"File", &data, &resource);
    let path = folder.write("big.hqx", &text);
    let cancel = CancellationToken::new();
    // The resource fork alone decodes past the data fork and counts it.
    let doc = open(&path, &budget(), None).unwrap();
    let mut stream = begin_stream(&doc, &StreamLimits::default(), &cancel).unwrap();
    let mut sidecar = Vec::new();
    let mut discarded = Vec::new();
    stream
        .copy_entry(1, &mut sidecar, &mut |p| discarded.push(p.bytes_discarded))
        .unwrap();
    assert!(discarded.is_sorted());
    assert_eq!(discarded.last(), Some(&(data.len() as u64)));
    let parsed = apple_double::parse(&sidecar).unwrap();
    assert_eq!(parsed.resource_fork.unwrap(), resource);
    // Now the place of the resource fork is known.
    let before = stream.totals().bytes_read;
    let mut again = Vec::new();
    stream.copy_entry(1, &mut again, &mut |_| {}).unwrap();
    assert_eq!(again, sidecar);
    assert!(stream.totals().bytes_read - before < 300_000);
    let mut main = Vec::new();
    stream.copy_entry(0, &mut main, &mut |_| {}).unwrap();
    assert_eq!(main, data);
    stream.finish().unwrap();
    // In the order of the list, the text is read once.
    let doc = open(&path, &budget(), None).unwrap();
    let mut stream = begin_stream(&doc, &StreamLimits::default(), &cancel).unwrap();
    for id in [0, 1] {
        stream
            .copy_entry(id, &mut std::io::sink(), &mut |_| {})
            .unwrap();
    }
    assert!(stream.totals().bytes_read < text.len() as u64 + 40_000);
    assert_eq!(stream.totals().bytes_discarded, 0);
}

#[test]
fn a_canceled_binhex_read_stops_inside_a_fork() {
    let folder = Folder::new();
    let text = binhex(b"File", &vec![1; 400_000], b"fork");
    let doc = open(&folder.write("big.hqx", &text), &budget(), None).unwrap();
    for id in [0, 1] {
        let cancel = CancellationToken::new();
        let mut stream = begin_stream(&doc, &StreamLimits::default(), &cancel).unwrap();
        let mut calls = 0;
        let result = stream.copy_entry(id, &mut std::io::sink(), &mut |_| {
            calls += 1;
            if calls == 3 {
                cancel.cancel();
            }
        });
        assert!(matches!(result, Err(ArchiveError::Cancelled)), "{result:?}");
        assert!(calls < 5, "{calls}");
    }
}

#[test]
fn a_size_that_the_text_cannot_hold_is_refused_on_open() {
    let folder = Folder::new();
    let empty = folder.write("empty.hqx", &binhex(b"File", b"", b""));
    let doc = open(&empty, &budget(), None).unwrap();
    assert_eq!(read_entry(&doc, 0).unwrap(), b"");
    let lie = binhex_text(&[&binhex_header(b"File", 0x7fff_ffff, 0), b"data"]);
    let error = open(&folder.write("lie.hqx", &lie), &budget(), None).unwrap_err();
    assert!(error.to_string().contains("ends before"), "{error}");
    // The densest text: every marker repeats the byte before it 254 times.
    let zeros = vec![0; 1 + 254 * 4000];
    let dense = [&[0_u8][..], &[0x90, 0xff].repeat(4000)].concat();
    let mut text = b"(This file must be converted with BinHex 4.0)\n\n:".to_vec();
    let header = binhex_header(b"File", zeros.len() as u32, 0);
    let mut raw = Vec::new();
    for byte in header.iter().chain(&crc(&header)) {
        raw.push(*byte);
        if *byte == 0x90 {
            raw.push(0);
        }
    }
    raw.extend_from_slice(&dense);
    raw.extend_from_slice(&[0; 4]);
    text.extend(characters(&raw));
    text.push(b':');
    let doc = open(&folder.write("dense.hqx", &text), &budget(), None).unwrap();
    assert_eq!(read_entry(&doc, 0).unwrap(), zeros);
}

/// Text can go on for a long time without one byte of the file in it.
#[test]
fn a_canceled_read_stops_inside_text_without_data() {
    let folder = Folder::new();
    let mut text = binhex(b"File", &vec![1; 1000], b"fork");
    let at = text.len() - 200;
    text.splice(at..at, vec![b'\n'; 4 << 20]);
    let doc = open(&folder.write("lines.hqx", &text), &budget(), None).unwrap();
    for id in [0, 1] {
        let cancel = CancellationToken::new();
        let mut stream = begin_stream(&doc, &StreamLimits::default(), &cancel).unwrap();
        let mut calls = 0;
        let result = stream.copy_entry(id, &mut std::io::sink(), &mut |_| {
            calls += 1;
            if calls == 5 {
                cancel.cancel();
            }
        });
        assert!(matches!(result, Err(ArchiveError::Cancelled)), "{result:?}");
        assert!(calls < 8, "{calls}");
    }
}

/// An archive that stores a BinHex file near its start is that archive.
#[test]
fn an_archive_with_binhex_text_near_its_start_opens_without_a_question() {
    let folder = Folder::new();
    let text = binhex(b"File", b"data", b"");
    let note = [&b"A note.\n"[..], &text].concat();
    let mut ar = b"!<arch>\n".to_vec();
    ar.extend(
        format!(
            "{:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n",
            "a.hqx/",
            0,
            0,
            0,
            644,
            text.len()
        )
        .bytes(),
    );
    ar.extend_from_slice(&text);
    for (name, bytes, format) in [
        ("a.zip", zip(&[("a.hqx", &note)]), "zip"),
        ("a.a", ar, "ar"),
    ] {
        let path = folder.write(name, &bytes);
        let found = detect_file(&path, &budget()).unwrap();
        assert_eq!(found.interpretations.len(), 1, "{found:?}");
        assert_eq!(found.interpretations[0].format, format);
        open(&path, &budget(), None).unwrap();
    }
}

#[test]
fn an_appledouble_file_that_is_cut_short_says_so() {
    let folder = Folder::new();
    let info = *b"TEXTttxt\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0";
    let mut whole = apple_double::layout(info, &[], 1000).unwrap();
    whole.extend_from_slice(&[b'r'; 1000]);
    let doc = open(&folder.write("._photo.jpg", &whole), &budget(), None).unwrap();
    assert_eq!(paths(&doc), ["._photo.jpg"]);
    assert_eq!(read_entry(&doc, 0).unwrap(), whole);
    assert_eq!(detail(&doc, Some(0), "File type").as_deref(), Some("TEXT"));
    let doc = open(&folder.write("._photo.jpg", &whole[..600]), &budget(), None).unwrap();
    assert!(doc.entries[0].warnings[0].contains("resource fork is cut off"));
    let error = read_entry(&doc, 0).unwrap_err();
    assert!(matches!(error, ArchiveError::InvalidArchive(_)), "{error}");
}

#[test]
fn applesingle_keeps_attributes_comments_dates_and_locks() {
    let folder = Folder::new();
    let layout = apple_double::layout(
        *b"TEXTttxt\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
        &[("org.example.note", 5)],
        0,
    )
    .unwrap();
    // The Finder information record of that file, with its places moved to
    // where the record is in the new file.
    let start = 26 + 12 * 6;
    let moved = start as i64 - 50;
    let mut finder = layout[50..].to_vec();
    finder.extend_from_slice(b"value");
    let shift = |bytes: &mut [u8]| {
        let value = u32::from_be_bytes(bytes.try_into().unwrap());
        bytes.copy_from_slice(&((i64::from(value) + moved) as u32).to_be_bytes());
    };
    shift(&mut finder[42..46]);
    shift(&mut finder[46..50]);
    shift(&mut finder[70..74]);
    let dates = [86_400_i32, 2 * 86_400, i32::MIN, i32::MIN]
        .iter()
        .flat_map(|d| d.to_be_bytes())
        .collect::<Vec<u8>>();
    let file = records(
        SINGLE,
        0x0002_0000,
        &[
            (9, &finder),
            (3, b"name"),
            (4, b"a comment"),
            (8, &dates),
            (10, &[0, 0, 0, 3]),
            (1, b"data"),
        ],
    );
    let doc = open(&folder.write("file", &file), &budget(), None).unwrap();
    assert_eq!(paths(&doc), ["name", "._name"]);
    assert_eq!(read_entry(&doc, 0).unwrap(), b"data");
    for (label, value) in [
        ("Comment", "a comment"),
        ("Created", "2000-01-02 00:00:00"),
        ("Locked", "Yes"),
        ("Protected", "Yes"),
        ("Creator", "ttxt"),
    ] {
        assert_eq!(
            detail(&doc, Some(0), label).as_deref(),
            Some(value),
            "{label}"
        );
    }
    assert_eq!(
        doc.entries[0].modified.as_deref(),
        Some("2000-01-03 00:00:00")
    );
    let sidecar = read_entry(&doc, 1).unwrap();
    let metadata = apple_double::parse(&sidecar).unwrap();
    assert_eq!(metadata.attributes.len(), 1);
    assert_eq!(metadata.attributes[0].name, "org.example.note");
    assert_eq!(metadata.attributes[0].value, b"value");

    // A damaged table costs the attributes, not the file, and says so.
    let mut damaged = finder.clone();
    damaged[70] = 0xff;
    let file = records(SINGLE, 0x0002_0000, &[(9, &damaged), (1, b"data")]);
    let doc = open(&folder.write("file.as", &file), &budget(), None).unwrap();
    assert_eq!(paths(&doc), ["file", "._file"]);
    assert!(doc.warnings[0].contains("extended attributes"));
}

#[test]
fn damaged_record_tables_are_refused() {
    let folder = Folder::new();
    for (why, magic, list) in [
        ("two data forks", SINGLE, &[(1, &b"a"[..]), (1, b"b")][..]),
        ("no kind", SINGLE, &[(0, b"a")]),
        ("a data fork", DOUBLE, &[(1, b"a")]),
    ] {
        let path = folder.write("file", &records(magic, 0x0002_0000, list));
        assert!(open(&path, &budget(), None).is_err(), "{why}");
    }
    // Two records over the same bytes.
    let mut overlap = records(SINGLE, 0x0002_0000, &[(1, b"data"), (2, b"fork")]);
    overlap.copy_within(30..34, 42);
    assert!(open(&folder.write("file", &overlap), &budget(), None).is_err());
    let short = records(SINGLE, 0x0002_0000, &[(1, b"data")]);
    assert!(open(&folder.write("file", &short[..30]), &budget(), None).is_err());
    // Version 1 of AppleDouble gets a `._` item that macOS reads.
    let old = records(DOUBLE, 0x0001_0000, &[(3, b"old"), (2, b"fork")]);
    let doc = open(&folder.write("file", &old), &budget(), None).unwrap();
    assert_eq!(paths(&doc), ["._old"]);
    let sidecar = read_entry(&doc, 0).unwrap();
    let metadata = apple_double::parse(&sidecar).unwrap();
    assert_eq!(metadata.resource_fork.unwrap(), b"fork");
}
