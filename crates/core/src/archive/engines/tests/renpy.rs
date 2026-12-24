//! Ren'Py RPA.

use std::io::Write as _;

use flate2::{Compression, write::ZlibEncoder};

use super::*;

/// The place of a run of bytes: an offset, a length and the bytes before it.
type Place<'a> = (u64, u64, Option<&'a [u8]>);

const KEY: u64 = 0xDEAD_BEEF;

fn zlib(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

/// The instructions that Python 2 writes for the rows of an index.
fn rows(files: &[(&[u8], &[Place<'_>])], key: u64) -> Vec<u8> {
    let number = |value: u64| {
        let mut bytes = vec![0x8a, 8];
        bytes.extend((value ^ key).to_le_bytes());
        bytes
    };
    let mut bytes = Vec::new();
    for (name, places) in files {
        bytes.push(b'T');
        bytes.extend((name.len() as u32).to_le_bytes());
        bytes.extend(*name);
        bytes.extend(b"](");
        for (at, length, start) in *places {
            bytes.push(b'(');
            bytes.extend(number(*at));
            bytes.extend(number(*length));
            if let Some(start) = start {
                bytes.extend([b'U', start.len() as u8]);
                bytes.extend(*start);
            }
            bytes.push(b't');
        }
        bytes.push(b'e');
    }
    bytes
}

fn index(files: &[(&[u8], &[Place<'_>])], key: u64) -> Vec<u8> {
    [b"\x80\x02}(".as_slice(), &rows(files, key), b"u."].concat()
}

/// An RPA-3.0 whose index is `pickle`, with `data` before it. The data starts
/// at byte 40.
fn rpa(data: &[u8], pickle: &[u8]) -> Vec<u8> {
    let mut bytes = format!("RPA-3.0 {:016x} {KEY:08x}\n", 40 + data.len()).into_bytes();
    bytes.resize(40, b' ');
    bytes.extend(data);
    bytes.extend(zlib(pickle));
    bytes
}

fn invalid_with(error: &ArchiveError, reason: &str) -> bool {
    matches!(error, ArchiveError::InvalidArchive(text) if text.contains(reason))
}

#[test]
fn archives_of_renpy_and_of_rpatool_are_read() {
    for (name, version) in [
        ("renpy1.rpi", "1.0"),
        ("renpy2.rpa", "2.0"),
        ("renpy3.rpa", "3.0"),
        ("rpatool3.rpa", "3.0"),
    ] {
        let snapshot = direct(name);
        assert_eq!(snapshot.capabilities.format.id, "renpy");
        holds_what_is_recorded(&snapshot, name);
        none_checked(&snapshot);
        assert_eq!(detail(&snapshot, None, "RPA version").unwrap(), version);
        assert!(
            detail(&snapshot, None, "Checks")
                .unwrap()
                .contains("no checksum")
        );
        assert!(snapshot.warnings.is_empty());
        // Nothing is compared, so an archive inside opens where it is.
        assert!(snapshot.session.entry_window(0).unwrap().is_some());
    }
    let first = direct("renpy1.rpi");
    assert_eq!(detail(&first, None, "Data file").unwrap(), "renpy1.rpa");
}

/// The index of an RPA-1.0 has no signature, so its name and its contents
/// both have to fit, and the data must be there.
#[test]
fn an_index_without_a_signature_needs_its_name_and_its_data() {
    let folder = Folder::new();
    let limits = ArchiveLimits::default();
    let bytes = std::fs::read(fixture("renpy1.rpi")).unwrap();
    let data = std::fs::read(fixture("renpy1.rpa")).unwrap();
    let index = folder.write("game.rpi", &bytes);
    let error = open_with(&index, &limits).unwrap_err();
    let ArchiveError::MissingSidecar {
        kind, reference, ..
    } = &error
    else {
        panic!("{error:?}");
    };
    assert_eq!(
        (kind.as_str(), reference.as_str()),
        ("data file", "game.rpa")
    );

    folder.write("game.rpa", &data);
    let snapshot = open_with(&index, &limits).unwrap();
    assert_eq!(names(&snapshot).len(), 4);
    // Data that is shorter than the index says belongs to another index.
    folder.write("game.rpa", &data[..data.len() - 1]);
    let error = open_with(&index, &limits).unwrap_err();
    assert!(invalid_with(&error, "outside the .rpa file"), "{error:?}");

    // The same bytes with another name, and other bytes with this name.
    let path = folder.write("game.bin", &bytes);
    assert!(open_with(&path, &limits).is_err());
    for other in [
        zlib(b"a text that is packed"),
        zlib(b"\x80\x02]."),
        b"\x78\x9c".to_vec(),
        Vec::new(),
    ] {
        let path = folder.write("game.rpi", &other);
        let format = open_with(&path, &limits).map(|snapshot| snapshot.capabilities.format.id);
        assert_ne!(format.ok().as_deref(), Some("renpy"));
    }
}

#[test]
fn versions_of_other_programs_are_refused_by_name() {
    for signature in ["RPA-3.2", "RPA-4.0", "ALT-1.0", "ZiX-12B"] {
        let error = refused(format!("{signature} 0000000000000022 00000000\n").as_bytes());
        assert!(
            matches!(&error, ArchiveError::Unsupported(text) if text.contains(signature)),
            "{error:?}"
        );
    }
}

/// An index is data. A name of anything that Python could call ends it.
#[test]
fn an_index_that_calls_a_function_is_refused_and_nothing_runs() {
    let call = b"\x80\x02c__builtin__\nprint\nU\x04evil\x85R.";
    let error = refused(&rpa(b"", call));
    assert!(
        invalid_with(&error, "it calls __builtin__.print"),
        "{error:?}"
    );
    for (pickle, reason) in [
        (b"\x80\x02cos\nsystem\n.".as_slice(), "it calls os.system"),
        (b"\x80\x04\x8c\x02os\x8c\x06system\x93.", "instruction 0x93"),
        (b"\x80\x02}(U\x01aN\x81u.", "instruction 0x81"),
        (b"\x80\x02}}b.", "instruction 0x62"),
        (b"\x80\x02}0.", "instruction 0x30"),
        (b"\x80\x02c__builtin__\nbytes\nU\x01a\x85R.", "a call"),
        (b"\x80\x02}(U\x01a}u.", "no list of places"),
        (b"\x80\x02}(U\x01a](NNtau.", "no offset and length"),
        (b"\x80\x02}(U\x01a](]\x85eu.", "another list"),
        (b"\x80\x02]q\x00h\x00.", "repeats a list"),
        (b"\x80\x02h\x07.", "does not have"),
        (b"\x80\x02}U\x01a.", "not a dict"),
        (b"\x80\x02].", "not a dict"),
        (b"\x80\x02u.", "a mark in it is missing"),
        (b"\x80\x02}(U\x01au.", "a name in it has no value"),
        (b"\x80\x02}(X\xff\xff\xff\xffa", "ends early"),
        (
            b"\x80\x02}(I12345678901234567890123456789012345678\n",
            "no end",
        ),
        (b"\x80\x02}(I0x1\n", "does not parse"),
        (b"\x80\x02}(\x8a\x09123456789", "longer than 64 bits"),
        (b"", "ends early"),
    ] {
        let error = refused(&rpa(b"", pickle));
        assert!(invalid_with(&error, reason), "{pickle:?}: {error:?}");
    }
}

/// The forms that Python 3 has for the same index: text, bytes as two calls,
/// frames, and short instructions for the numbers and the memo.
#[test]
fn an_index_of_python_3_is_read() {
    let pickle = [
        b"\x80\x04\x95\x00\x00\x00\x00\x00\x00\x00\x00}\x94(".as_slice(),
        b"\x8c\x05a.txt\x94]\x94K\x28K\x04\x86\x94a",
        b"X\x05\x00\x00\x00\xd0\xb1.md]M\x2c\x00J\x02\x00\x00\x00c_codecs\nencode\n",
        b"X\x00\x00\x00\x00X\x06\x00\x00\x00latin1\x86R\x87a",
        b"C\x05c.bin]q\x09((I46\nL3L\nNtr\x0a\x00\x00\x00e",
        b"u.",
    ]
    .concat();
    let (_folder, snapshot) = opened(&plain_archive(b"text\xd0\xb1bin", &pickle));
    assert_eq!(names(&snapshot), ["a.txt", "б.md", "c.bin"]);
    let contents: Vec<_> = (0..3).map(|id| read(&snapshot, id).unwrap()).collect();
    assert_eq!(contents, [b"text".as_slice(), b"\xd0\xb1", b"bin"]);
}

/// The numbers of `pickle` are not masked, so its archive has the key 0.
fn plain_archive(data: &[u8], pickle: &[u8]) -> Vec<u8> {
    let mut bytes = rpa(data, pickle);
    change_at(&mut bytes, 25, b"00000000");
    bytes
}

#[test]
fn a_file_in_several_parts_or_with_its_start_in_the_index_is_joined() {
    let bytes = rpa(
        b"first second",
        &index(
            &[
                (b"joined.txt", &[(46, 6, None), (40, 5, Some(b""))]),
                // The length counts the bytes in the index, as in the
                // archives that Ren'Py 6.10 wrote.
                (b"started.txt", &[(40, 5, Some(b"xy"))]),
                (b"empty.txt", &[]),
                (b"short.txt", &[(40, 1, Some(b"xy"))]),
            ],
            KEY,
        ),
    );
    let (_folder, snapshot) = opened(&bytes);
    assert_eq!(read(&snapshot, 0).unwrap(), b"secondfirst");
    assert_eq!(detail(&snapshot, Some(0), "Parts").unwrap(), "2");
    assert!(snapshot.session.entry_window(0).unwrap().is_none());
    assert_eq!(read(&snapshot, 1).unwrap(), b"xyfir");
    assert_eq!(
        detail(&snapshot, Some(1), "In the index").unwrap(),
        "the first 2 bytes"
    );
    assert!(snapshot.session.entry_window(1).unwrap().is_none());
    assert_eq!(read(&snapshot, 2).unwrap(), b"");
    assert_eq!(read(&snapshot, 3).unwrap(), b"x");
    let text = b"\x80\x02}(U\x01a]((K\x01K\x02X\x01\x00\x00\x00bteu.";
    let error = refused(&rpa(b"", text));
    assert!(
        invalid_with(&error, "a form that is not known"),
        "{error:?}"
    );
}

#[test]
fn a_place_outside_the_archive_is_damage_of_that_file() {
    let bytes = rpa(
        b"whole",
        &index(
            &[
                (b"far", &[(1 << 40, 5, None)]),
                (b"last", &[(u64::MAX, 5, None)]),
                (b"long", &[(40, 1 << 62, None)]),
                (b"good", &[(40, 5, None)]),
            ],
            KEY,
        ),
    );
    let (_folder, snapshot) = opened(&bytes);
    let report = test(&snapshot);
    for name in ["far", "last", "long"] {
        assert!(
            matches!(
                verdict(&report, &snapshot, name),
                EntryVerdict::Damaged { .. }
            ),
            "{name}"
        );
    }
    assert_eq!(read(&snapshot, 3).unwrap(), b"whole");
    // The size of a file is the sum of its parts, which must be a number.
    let parts: &[Place<'_>] = &[(40, u64::MAX, None), (40, 1, None)];
    let error = refused(&rpa(b"", &index(&[(b"sum", parts)], KEY)));
    assert!(invalid_with(&error, "not possible"), "{error:?}");
}

#[test]
fn a_header_or_an_index_that_is_damaged_is_refused() {
    let whole = std::fs::read(fixture("renpy3.rpa")).unwrap();
    let with = |at: usize, value: &[u8]| {
        let mut bytes = whole.clone();
        change_at(&mut bytes, at, value);
        bytes
    };
    for (bytes, reason) in [
        (with(8, b"+000000000001838"), "does not say where"),
        (with(8, b"ffffffffffffffff"), "outside the file"),
        (with(25, b"4242424x"), "does not say where"),
        (whole[..20].to_vec(), "does not say where"),
        (with(8, b"0000000000000030"), "zlib data is damaged"),
        (whole[..whole.len() - 20].to_vec(), "cut short"),
    ] {
        let error = refused(&bytes);
        assert!(invalid_with(&error, reason), "{reason}: {error:?}");
    }
}

/// A few kilobytes can stand for a very long index, and a short instruction
/// can repeat a long name.
#[test]
fn an_index_stays_within_the_limits_of_the_open() {
    let limits = ArchiveLimits {
        max_metadata_bytes: 1 << 20,
        ..ArchiveLimits::default()
    };
    let folder = Folder::new();
    let long = vec![b'a'; 60_000];
    let mut repeats = b"\x80\x02}(T\x60\xea\x00\x00".to_vec();
    repeats.extend(&long);
    repeats.extend(b"q\x00](K\x01K\x01tau(");
    for _ in 0..1000 {
        repeats.extend(b"h\x00](K\x01K\x01ta");
    }
    repeats.extend(b"u.");
    let marks = [b"\x80\x02".as_slice(), &vec![b'('; 900_000]].concat();
    let memo = [
        b"\x80\x04}".as_slice(),
        &[0x94].repeat(900_000),
        b".".as_slice(),
    ]
    .concat();
    for (what, pickle) in [
        ("a bomb", vec![b'N'; 4 << 20]),
        ("repeated names", repeats),
        ("marks", marks),
        ("the memo", memo),
    ] {
        let path = folder.write("test", &rpa(b"", &pickle));
        let error = open_with(&path, &limits).unwrap_err();
        assert!(
            matches!(error, ArchiveError::LimitExceeded(_)),
            "{what}: {error:?}"
        );
    }
    let place: &[Place<'_>] = &[(40, 0, None)];
    let three = index(&[(b"a", place), (b"b", place), (b"c", place)], KEY);
    let path = folder.write("test", &rpa(b"", &three));
    let two = ArchiveLimits {
        max_entries: 2,
        ..ArchiveLimits::default()
    };
    assert!(matches!(
        open_with(&path, &two).unwrap_err(),
        ArchiveError::LimitExceeded(_)
    ));
    let name = vec![b'n'; 0x1_0001];
    let error = refused(&rpa(b"", &index(&[(&name, place)], KEY)));
    assert!(
        invalid_with(&error, "a name in it is too long"),
        "{error:?}"
    );
}

#[test]
fn names_that_are_unsafe_repeated_or_of_another_encoding() {
    let place: &[Place<'_>] = &[(40, 1, None)];
    for path in ["../evil.txt", "/evil.txt", "C:/evil.txt", "a//b.txt", ""] {
        let (_folder, snapshot) = opened(&rpa(b"e", &index(&[(path.as_bytes(), place)], KEY)));
        let error = extract_refusal(&snapshot);
        assert!(
            matches!(error, ArchiveError::UnsafeEntryPath { .. }),
            "{path}: {error:?}"
        );
    }
    let twice = index(&[(b"a.txt", place), (b"a.txt", &[(41, 1, None)])], KEY);
    let (_folder, snapshot) = opened(&rpa(b"12", &twice));
    assert!(snapshot.entries[1].warnings[0].contains("also occurs at entry 0"));
    assert!(matches!(
        extract_refusal(&snapshot),
        ArchiveError::PathCollision { .. }
    ));
    assert_eq!(read(&snapshot, 1).unwrap(), b"2");

    // Python 2 wrote the bytes that the system of the author had.
    let folder = Folder::new();
    let name = b"\x89\xe6\x91\x9c.png"; // 画像 in Shift JIS
    let path = folder.write("test", &rpa(b"e", &index(&[(name, place)], KEY)));
    let snapshot = open_as_japanese(&path);
    assert_eq!(names(&snapshot), ["画像.png"]);
}

#[test]
fn cancel_stops_inside_a_large_file_of_an_rpa() {
    let large = vec![7; 3 << 20];
    let place: &[Place<'_>] = &[(40, 3 << 20, None)];
    let (_folder, snapshot) = opened(&rpa(&large, &index(&[(b"large.bin", place)], KEY)));
    cancel_inside(&snapshot, 0, 1 << 20);
}

#[test]
fn cut_and_changed_rpa_files_do_not_panic() {
    for name in ["renpy2.rpa", "renpy3.rpa"] {
        let whole = std::fs::read(fixture(name)).unwrap();
        let folder = Folder::new();
        for length in (0..whole.len()).step_by(97) {
            let path = folder.write("cut", &whole[..length]);
            assert!(open_with(&path, &ArchiveLimits::default()).is_err());
        }
        let tail = whole.len() - 120..whole.len();
        change_bytes(&whole, (0..34).chain(tail));
    }
    // Every byte of an index, without the checksum of zlib in the way.
    let place: &[Place<'_>] = &[(40, 5, None), (45, 7, Some(b"x"))];
    let whole = index(&[(b"a.txt", place), (b"b/c.txt", place)], KEY);
    for at in 0..whole.len() {
        for mask in [0x01, 0x80, 0xff] {
            let mut pickle = whole.clone();
            pickle[at] ^= mask;
            let folder = Folder::new();
            let path = folder.write("test", &rpa(b"first second", &pickle));
            if let Ok(snapshot) = open_with(&path, &ArchiveLimits::default()) {
                test(&snapshot);
            }
        }
    }
}
