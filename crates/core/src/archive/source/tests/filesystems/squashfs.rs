//! Images of squashfs-tools and squashfs-tools-ng, for each compressor. The
//! writer's own reader checked each image before it came here
//! (`research/disk-fixtures/squashfs.py`).
use super::*;
use crate::archive::EntryKind;
use sha2::{Digest, Sha256};

macro_rules! image {
    ($name:literal) => {
        (
            $name,
            include_bytes!(concat!(
                "../../../../../../../tests/fixtures/disk/squashfs/",
                $name,
                ".sqfs"
            ))
            .as_slice(),
        )
    };
}

const XZ: (&str, &[u8]) = image!("xz");
const LZO: (&str, &[u8]) = image!("lzo");
const OPTIONS: (&str, &[u8]) = image!("options");
const ATTRIBUTES: (&str, &[u8]) = image!("attributes");
const PROGRAMS: (&str, &[u8]) = image!("xz-programs");
const EMPTY: (&str, &[u8]) = image!("empty");
const ALL: [(&str, &[u8]); 10] = [
    XZ,
    LZO,
    OPTIONS,
    ATTRIBUTES,
    image!("xz-x86"),
    image!("zstd"),
    image!("lz4"),
    image!("lzma"),
    image!("gensquashfs"),
    image!("tar2sqfs"),
];

const TIME: i64 = 1_767_225_600;

/// The bytes that `code` in the generator makes.
fn code() -> Vec<u8> {
    let mut data = Vec::new();
    for n in 0..1200_u32 {
        let place = 0x4000 - (data.len() as i32 + 5);
        data.push(0xe8);
        data.extend(place.to_le_bytes());
        data.push(0x89);
        data.extend(&Sha256::digest([(n % 7) as u8])[..4]);
    }
    data
}

fn sparse() -> Vec<u8> {
    let mut data = b"Lake".repeat(1024);
    data.resize(data.len() + 40960, 0);
    data.extend(b"Last page.\n");
    data
}

fn fact(doc: &ArchiveSnapshot, id: Option<EntryId>, label: &str) -> Vec<String> {
    let details = doc.session.metadata_properties(id).format_details;
    let found = details.into_iter().filter(|fact| fact.label == label);
    found.map(|fact| fact.value).collect()
}

#[test]
fn each_compressor_and_writer_gives_the_same_files() {
    let lines: String = (0..1500)
        .map(|n| format!("Line {n} of the notes\n"))
        .collect();
    for (name, data) in ALL {
        let folder = Folder::new();
        let doc = open(&folder.write(name, data), &budget(), None)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        let read = |path: &str| {
            read_entry(&doc, entry(&doc, path)).unwrap_or_else(|e| panic!("{name} {path}: {e}"))
        };
        assert!(read("Code.bin") == code(), "{name}");
        assert_eq!(read("Guide.txt"), b"Read the field notes.\n", "{name}");
        assert_eq!(read("Notes/Blue.txt"), b"Blue notes.\n", "{name}");
        assert_eq!(read("Notes/Same.txt"), b"Blue notes.\n", "{name}");
        assert_eq!(read("Notes/Empty"), b"", "{name}");
        assert_eq!(read("Notes/Link"), b"Blue.txt", "{name}");
        assert!(read("Notes/Lines.txt") == lines.as_bytes(), "{name}");
        assert!(read("Notes/Sparse.bin") == sparse(), "{name}");
        assert_eq!(read("Notes/Noise.bin").len(), 5000, "{name}");
        assert_eq!(doc.entries.len(), if name == "options" { 11 } else { 10 });
        for row in &doc.entries {
            assert_eq!(row.modified_time.utc_seconds, Some(TIME), "{name}");
        }
        let kind = |path: &str| doc.entry(entry(&doc, path)).unwrap().kind;
        assert_eq!(kind("Notes/Link"), EntryKind::Symlink, "{name}");
        assert_eq!(kind("Notes"), EntryKind::Directory, "{name}");
    }
}

/// A filter gives the last bytes of a block before the decoder reads the mark
/// behind them, and the first block of each file fills its room.
#[test]
fn the_xz_filters_of_every_processor_give_whole_blocks() {
    let folder = Folder::new();
    let doc = open(&folder.write("image", PROGRAMS.1), &budget(), None).unwrap();
    for (name, sum) in [
        (
            "arm.bin",
            "2ed673baabcd5e9b7b478a5642fad77db388d43a5c1e7eb5d34ea9e60e5f076c",
        ),
        (
            "armthumb.bin",
            "23fdc8bbcb96181568719dc730d24064a770de429319673d75a6796d4bb15eab",
        ),
        (
            "ia64.bin",
            "860acd990a6848b676adb771d3a5d74f745394a273ba48b9765a9b9fc6c2119c",
        ),
        (
            "powerpc.bin",
            "487d373312cef12d5952a0cb3b9d25d150bca31b29eea34b33ba67efc11ed328",
        ),
        (
            "sparc.bin",
            "284b8fbbbdc5acb64854c418a2f8e3cafdd76994d0ea6c209cdede04055b5675",
        ),
    ] {
        let data =
            read_entry(&doc, entry(&doc, name)).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(format!("{:x}", Sha256::digest(&data)), sum, "{name}");
    }
}

#[test]
fn a_volume_without_a_file_opens() {
    let folder = Folder::new();
    let doc = open(&folder.write("image", EMPTY.1), &budget(), None).unwrap();
    assert!(doc.entries.is_empty());
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
}

#[test]
fn info_shows_the_compressor_its_options_and_extended_attributes() {
    let folder = Folder::new();
    let doc = open(&folder.write("a", OPTIONS.1), &budget(), None).unwrap();
    assert_eq!(fact(&doc, None, "Compression"), ["gzip (zlib)"]);
    assert_eq!(
        fact(&doc, None, "Compressor options"),
        ["level 5, window size 14, strategy default, huffman_only"]
    );
    let doc = open(&folder.write("b", LZO.1), &budget(), None).unwrap();
    assert_eq!(fact(&doc, None, "Compression"), ["lzo"]);
    let doc = open(&folder.write("c", ATTRIBUTES.1), &budget(), None).unwrap();
    let shown = |path: &str| fact(&doc, Some(entry(&doc, path)), "Extended attribute");
    let remark = format!("user.remark = {}", "The same long remark. ".repeat(20));
    let long = format!(
        "{}… (440 bytes)",
        &remark["".len().."user.remark = ".len() + 256]
    );
    let mut guide = shown("Guide.txt");
    guide.sort();
    assert_eq!(guide, ["user.comment = First", &long]);
    // This value is stored once, and the second name refers to it.
    let mut code = shown("Code.bin");
    code.sort();
    assert_eq!(
        code,
        [
            "security.capability = 0x0100000200200000000000000000000000000000",
            &long
        ]
    );
    assert_eq!(shown("Notes"), ["trusted.color = blue"]);
    assert_eq!(shown("Notes/Link"), ["trusted.kind = link"]);
    assert!(shown("Notes/Blue.txt").is_empty());
}

#[test]
fn damaged_attributes_leave_the_files_readable() {
    let folder = Folder::new();
    let mut data = ATTRIBUTES.1.to_vec();
    let table = u64::from_le_bytes(data[56..64].try_into().unwrap()) as usize;
    for (at, value) in [(56, u64::MAX - 8), (table, u64::MAX / 2), (table + 16, 90)] {
        let old = data[at..at + 8].to_vec();
        data[at..at + 8].copy_from_slice(&value.to_le_bytes());
        let doc = open(&folder.write("image", &data), &budget(), None).unwrap();
        assert!(
            doc.warnings.iter().any(|w| w.contains("attributes")),
            "{at}"
        );
        assert_eq!(
            read_entry(&doc, entry(&doc, "Guide.txt")).unwrap(),
            b"Read the field notes.\n"
        );
        data[at..at + 8].copy_from_slice(&old);
    }
}

#[test]
fn older_versions_and_unknown_compressors_are_named() {
    let folder = Folder::new();
    let refused = |data: &[u8]| match open(&folder.write("image", data), &budget(), None) {
        Err(ArchiveError::Unsupported(text)) => text,
        other => panic!("{:?}", other.map(|doc| doc.entries.len())),
    };
    let mut data = XZ.1.to_vec();
    data[28] = 3;
    data[30] = 1;
    assert!(refused(&data).contains("SquashFS 3.1 "));
    // The byte order of a PowerPC router.
    data[..4].copy_from_slice(b"sqsh");
    data[28..32].copy_from_slice(&[0, 3, 0, 0]);
    assert!(refused(&data).contains("SquashFS 3.0 "));
    data[28..32].copy_from_slice(&[0, 4, 0, 0]);
    assert!(refused(&data).contains("big-endian"));
    let mut data = XZ.1.to_vec();
    data[20] = 9;
    assert!(refused(&data).contains("method 9 "));
}

#[test]
fn an_image_behind_a_program_is_a_choice() {
    // An ELF file of a header and one table, and the image behind it.
    let mut program = vec![0; 64 + 2 * 64];
    program[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    program[8..11].copy_from_slice(b"AI\x02");
    program[16] = 2;
    program[20] = 1;
    program[40] = 64;
    program[52] = 64;
    program[58] = 64;
    program[60] = 2;
    program[64 + 64 + 4] = 1;
    let folder = Folder::new();
    for gap in [0, 832] {
        let mut data = program.clone();
        data.resize(data.len() + gap, 0);
        let start = data.len();
        data.extend(XZ.1);
        let path = folder.write("Station.AppImage", &data);
        let choices = detect_file(&path, &budget()).unwrap();
        let id = format!("squashfs@{start}");
        let found = choices.find(&id).unwrap();
        assert_eq!(
            found.description(),
            format!("SquashFS volume at byte {}", group_digits(start as u64))
        );
        // The program is what opens without a choice.
        let default = &choices.interpretations[choices.default.unwrap()];
        assert_eq!(default.offset, 0);
        let doc = open(&path, &budget(), Some(&id)).unwrap();
        assert_eq!(
            read_entry(&doc, entry(&doc, "Notes/Blue.txt")).unwrap(),
            b"Blue notes.\n"
        );
    }
    // The magic number alone is no image.
    program.extend(b"hsqs");
    program.resize(1000, 0);
    let path = folder.write("Station", &program);
    assert!(
        detect_file(&path, &budget())
            .unwrap()
            .find("squashfs")
            .is_err()
    );
}

#[test]
fn a_name_that_is_not_utf_8_does_not_stop_the_volume() {
    // The names of this image are in a stored block.
    let mut data = include_bytes!("../../../../../../../tests/fixtures/disk/stored.sqfs").to_vec();
    let at = data
        .windows(9)
        .position(|name| name == b"Guide.txt")
        .unwrap();
    data[at + 1] = 0xfc;
    let folder = Folder::new();
    let doc = open(&folder.write("image", &data), &budget(), None).unwrap();
    let id = entry(&doc, "G\u{fffd}ide.txt");
    assert_eq!(read_entry(&doc, id).unwrap(), b"Read the field notes.\n");
    assert!(doc.warnings.iter().any(|w| w.contains("not UTF-8")));
}

/// Every cut and every changed byte ends in a result, not in a panic or a
/// long search.
#[test]
fn cut_and_changed_images_end_in_an_error_or_in_files() {
    let folder = Folder::new();
    let attempt = |data: &[u8]| {
        let limits = TraversalLimits {
            max_memory_bytes: 32 << 20,
            ..Default::default()
        };
        let budget = TraversalBudget::new(limits, &CancellationToken::new());
        if let Ok(doc) = open(&folder.write("image", data), &budget, None) {
            for row in &doc.entries {
                let _ = read_entry(&doc, row.id);
            }
        }
    };
    for (_, data) in ALL.into_iter().chain([PROGRAMS, EMPTY]) {
        for part in 1..24 {
            attempt(&data[..data.len() * part / 24]);
        }
        let mut changed = data.to_vec();
        let tables = u64::from_le_bytes(data[64..72].try_into().unwrap()) as usize;
        let places = (4..96)
            .chain(96..100)
            .chain((tables..data.len()).step_by(7));
        for at in places {
            for value in [0, 0xff, data[at] ^ 0x10] {
                changed[at] = value;
                attempt(&changed);
            }
            changed[at] = data[at];
        }
    }
}

/// Blocks are decoded ahead on other threads. The entries come in any order,
/// can be left out and can fail, and each has its own data all the same.
#[test]
fn entries_in_any_order_get_their_own_blocks() {
    let folder = Folder::new();
    let doc = open(&folder.write("image", LZO.1), &budget(), None).unwrap();
    let ids: Vec<EntryId> = doc.entries.iter().map(|row| row.id).collect();
    let wanted: Vec<_> = ids.iter().map(|id| read_entry(&doc, *id)).collect();
    let cancel = CancellationToken::new();
    let limits = StreamLimits::default();
    let files: Vec<usize> = (0..ids.len()).filter(|n| wanted[*n].is_ok()).collect();
    let planned: Vec<EntryId> = files.iter().map(|n| ids[*n]).collect();
    let every_second = files.iter().copied().step_by(2).collect();
    let backwards = files.iter().rev().copied().collect();
    let twice = files.iter().chain(&files).copied().collect();
    let orders: [Vec<usize>; 4] = [files.clone(), every_second, backwards, twice];
    for order in orders {
        let mut stream = begin_stream(&doc, &limits, &cancel).unwrap();
        stream
            .preflight_entries(&mut planned.iter().copied())
            .unwrap();
        for n in order {
            let mut data = Vec::new();
            stream.copy_entry(ids[n], &mut data, &mut |_| {}).unwrap();
            assert!(Ok(data) == wanted[n], "{}", doc.entries[n].name.display);
        }
        stream.finish().unwrap();
    }
    // A damaged block stops its own file, and the others are read.
    let mut data = LZO.1.to_vec();
    data[96 + 8 + 2000] ^= 0xff;
    let doc = open(&folder.write("image", &data), &budget(), None).unwrap();
    let mut stream = begin_stream(&doc, &limits, &cancel).unwrap();
    stream
        .preflight_entries(&mut planned.iter().copied())
        .unwrap();
    let mut failed = 0;
    for n in files {
        let mut data = Vec::new();
        match stream.copy_entry(ids[n], &mut data, &mut |_| {}) {
            Ok(_) => assert!(Ok(data) == wanted[n]),
            Err(ArchiveError::InvalidArchive(_)) => {
                failed += 1;
                assert!(stream.resume_after_entry_error());
            }
            Err(error) => panic!("{error}"),
        }
    }
    assert_eq!(failed, 1);
}
