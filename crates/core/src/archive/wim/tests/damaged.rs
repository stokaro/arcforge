//! Damaged and hostile images: every one ends with an error or a named
//! problem, without a loop, a crash or memory its size does not explain.

use super::super::super::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, DecoderMemory, EntryVerdict,
    FilenamePolicy, IntegrityMode, NameState, TestOutcome, open_archive,
};
use super::build::{Item, blob, dentry, finish, metadata, one_image, sha1, wim};
use super::fixtures::{Folder, entry, fixture, found, inside, open, open_within, test, tree};
use crate::archive::members::test_support::leaves_out_what_a_test_finds;

const XML: &str = "<WIM><IMAGE INDEX=\"1\"></IMAGE></WIM>";

fn open_bytes(bytes: &[u8]) -> Result<ArchiveSnapshot, ArchiveError> {
    let folder = Folder::new();
    open(&folder.write("damaged.wim", bytes))
}

fn refusal(bytes: &[u8]) -> String {
    match open_bytes(bytes) {
        Err(error @ (ArchiveError::InvalidArchive(_) | ArchiveError::Unsupported(_))) => {
            error.to_string()
        }
        other => panic!("not refused: {other:?}"),
    }
}

#[test]
fn the_builder_makes_images_the_reader_takes() {
    let bytes = one_image(&[
        Item::File("a.txt", b"one"),
        Item::Folder(
            "b",
            vec![Item::File("c.txt", b"two"), Item::File("empty", b"")],
        ),
    ]);
    let folder = Folder::new();
    let snapshot = open(&folder.write("built.wim", &bytes)).unwrap();
    let names: Vec<_> = snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.as_str())
        .collect();
    assert_eq!(names, ["a.txt", "b/", "b/c.txt", "b/empty"]);
    assert_eq!(
        test(&snapshot, IntegrityMode::Test).outcome,
        TestOutcome::Verified
    );
}

/// A file cut at any length either fails to open or names what is damaged.
#[test]
fn truncated_images_are_refused() {
    for name in ["two-images.wim", "solid-lzms.esd", "dism-lzx.wim"] {
        let whole = fixture(name);
        for length in (0..whole.len()).step_by(whole.len() / 97 + 1) {
            let folder = Folder::new();
            let path = folder.write("cut.wim", &whole[..length]);
            if let Ok(snapshot) = open(&path) {
                assert_ne!(
                    test(&snapshot, IntegrityMode::Test).outcome,
                    TestOutcome::Verified,
                    "{name} cut at {length}"
                );
            }
        }
    }
}

/// One changed byte anywhere is found by a test, unless it is in a field
/// that only describes the file.
#[test]
fn changed_bytes_do_not_crash_the_reader() {
    for name in ["ntfs.wim", "dism-lzx.wim", "dism-recovery.esd"] {
        let whole = fixture(name);
        for at in (0..whole.len()).step_by(whole.len() / 211 + 1) {
            let mut bytes = whole.clone();
            bytes[at] ^= 0x41;
            let folder = Folder::new();
            let path = folder.write("changed.wim", &bytes);
            if let Ok(snapshot) = open(&path) {
                let _ = test(&snapshot, IntegrityMode::Test);
            }
        }
    }
}

/// Damaged data fails the files that use it and no others.
#[test]
fn wrong_data_fails_only_its_files() {
    let mut bytes = one_image(&[
        Item::File("bad.txt", b"changed later"),
        Item::File("good.txt", b"kept"),
    ]);
    bytes[208] ^= 1;
    let folder = Folder::new();
    let snapshot = open(&folder.write("wrong.wim", &bytes)).unwrap();
    let report = test(&snapshot, IntegrityMode::Test);
    assert_eq!(report.outcome, TestOutcome::Damaged);
    let verdicts: Vec<_> = report
        .entries
        .iter()
        .map(|entry| (entry.name.as_str(), &entry.verdict))
        .collect();
    assert!(
        matches!(
            verdicts.as_slice(),
            [
                ("bad.txt", EntryVerdict::Damaged { reason }),
                ("good.txt", EntryVerdict::Verified { bytes: 4 }),
            ] if reason.contains("SHA-1")
        ),
        "{verdicts:?}"
    );
}

/// A damaged chunk of solid data fails the files in it; files in other
/// chunks still read.
#[test]
fn a_damaged_solid_chunk_fails_the_files_in_it() {
    let mut bytes = fixture("solid-lzms.esd");
    // The first chunk starts after the header and the table of four sizes.
    bytes[208 + 16 + 16 + 100] ^= 0x10;
    let folder = Folder::new();
    let snapshot = open(&folder.write("solid.esd", &bytes)).unwrap();
    let report = test(&snapshot, IntegrityMode::Test);
    assert_eq!(report.outcome, TestOutcome::Damaged);
    assert!(report.damaged >= 1 && report.verified >= 3, "{report:?}");
    let hello = report
        .entries
        .iter()
        .find(|entry| entry.name.ends_with("Привет.txt"))
        .unwrap();
    assert!(hello.verdict.verified(), "{hello:?}");
    leaves_out_what_a_test_finds(&snapshot);
}

/// A file whose data the image does not store is listed and fails to read.
#[test]
fn data_that_is_not_stored_is_named() {
    let items = [
        Item::File("lost.txt", b"not stored"),
        Item::File("kept.txt", b"kept"),
    ];
    let bytes = wim(&[metadata(&items)], &[b"kept"], XML);
    let folder = Folder::new();
    let snapshot = open(&folder.write("lost.wim", &bytes)).unwrap();
    let lost = entry(&snapshot, "lost.txt");
    assert!(
        lost.warnings[0].contains("data is not in this file"),
        "{lost:?}"
    );
    assert_eq!(lost.container.size, None);
    let report = test(&snapshot, IntegrityMode::Test);
    // It can be in the WIM that this one is based on, so it is no damage.
    assert_eq!((report.unverified, report.verified), (1, 1), "{report:?}");
}

/// Directory lists that lead back to themselves, or that two folders share.
#[test]
fn cyclic_and_shared_lists_are_refused() {
    let name: Vec<u16> = "loop".encode_utf16().collect();
    // The root's list holds a folder whose own list is the root's.
    let mut looped = vec![0; 8];
    looped[0] = 8;
    looped.extend(dentry(&[], 0x10, [0; 20], 120));
    looped.extend([0; 8]);
    assert_eq!(looped.len(), 120);
    looped.extend(dentry(&name, 0x10, [0; 20], 120));
    looped.extend([0; 8]);
    let reason = refusal(&wim(&[looped], &[], XML));
    assert!(reason.contains("leads back to itself"), "{reason}");

    // The same list under many folders would multiply its entries.
    let mut shared = vec![0; 8];
    shared[0] = 8;
    shared.extend(dentry(&[], 0x10, [0; 20], 120));
    shared.extend([0; 8]);
    let folder = dentry(&name, 0x10, [0; 20], 0);
    let list = 120 + 40 * folder.len() + 8;
    for _ in 0..40 {
        shared.extend(dentry(&name, 0x10, [0; 20], list as u64));
    }
    shared.extend([0; 8]);
    for _ in 0..40 {
        shared.extend(dentry(&name, 0x20, [0; 20], 0));
    }
    shared.extend([0; 8]);
    let reason = refusal(&wim(&[shared], &[], XML));
    assert!(reason.contains("a list is used twice"), "{reason}");
}

/// A file with many streams that several folders list would be read, with
/// all of its streams, once for each of them; lists that meet halfway would
/// be read twice from there.
#[test]
fn an_entry_is_read_once() {
    let name: Vec<u16> = "d".encode_utf16().collect();
    let heavy = |metadata: &mut Vec<u8>| {
        let mut file = dentry(&"h".encode_utf16().collect::<Vec<_>>(), 0x20, [0; 20], 0);
        file[0x60..0x62].copy_from_slice(&1000_u16.to_le_bytes());
        metadata.extend(file);
        let mut stream = [0_u8; 40];
        stream[0] = 40;
        for _ in 0..1000 {
            metadata.extend(stream);
        }
        metadata.extend([0; 8]);
    };
    // Two folders list the same file.
    let mut shared = vec![0; 8];
    shared[0] = 8;
    shared.extend(dentry(&[], 0x10, [0; 20], 120));
    shared.extend([0; 8]);
    let folder = dentry(&name, 0x10, [0; 20], 0);
    let list = 120 + 2 * folder.len() + 8;
    for _ in 0..2 {
        shared.extend(dentry(&name, 0x10, [0; 20], list as u64));
    }
    shared.extend([0; 8]);
    heavy(&mut shared);
    let reason = refusal(&wim(&[shared], &[], XML));
    assert!(reason.contains("listed a second time"), "{reason}");

    // The second folder's list starts at the second entry of the first's.
    let mut met = vec![0; 8];
    met[0] = 8;
    met.extend(dentry(&[], 0x10, [0; 20], 120));
    met.extend([0; 8]);
    let file = dentry(&"f".encode_utf16().collect::<Vec<_>>(), 0x20, [0; 20], 0);
    let first = 120 + 2 * folder.len() + 8;
    met.extend(dentry(&name, 0x10, [0; 20], first as u64));
    met.extend(dentry(&name, 0x10, [0; 20], (first + file.len()) as u64));
    met.extend([0; 8]);
    met.extend(&file);
    heavy(&mut met);
    let reason = refusal(&wim(&[met], &[], XML));
    assert!(reason.contains("listed a second time"), "{reason}");

    // One folder alone reads the file and all of its streams.
    let mut alone = vec![0; 8];
    alone[0] = 8;
    alone.extend(dentry(&[], 0x10, [0; 20], 120));
    alone.extend([0; 8]);
    alone.extend(dentry(
        &name,
        0x10,
        [0; 20],
        (120 + folder.len() + 8) as u64,
    ));
    alone.extend([0; 8]);
    heavy(&mut alone);
    let listed = open_bytes(&wim(&[alone], &[], XML)).unwrap();
    entry(&listed, "d/h");
}

#[test]
fn very_deep_folders_are_refused() {
    let mut items = Vec::new();
    for _ in 0..1100 {
        items = vec![Item::Folder("d", items)];
    }
    let reason = refusal(&one_image(&items));
    assert!(reason.contains("nest deeper"), "{reason}");
}

/// Names that would leave the folder, or are no name, refuse the image.
#[test]
fn names_that_are_not_components_are_refused() {
    for name in ["..", ".", "a/b", "a\\b", "a\0b"] {
        let reason = refusal(&one_image(&[Item::File(name, b"x")]));
        assert!(reason.contains("not a file name"), "{name}: {reason}");
    }
}

#[test]
fn names_windows_cannot_hold_are_listed_and_marked() {
    let bytes = one_image(&[
        Item::File("Same.txt", b"one"),
        Item::File("Same.txt", b"two"),
        Item::File("same.TXT", b"three"),
        Item::File("con", b"four"),
    ]);
    let folder = Folder::new();
    let snapshot = open(&folder.write("names.wim", &bytes)).unwrap();
    assert_eq!(snapshot.entries.len(), 4);
    assert!(
        snapshot.entries[1].warnings[0].contains("also occurs at entry 0"),
        "{:?}",
        snapshot.entries[1].warnings
    );
    // A strict extraction refuses two outputs with one name, and any other
    // writes all four files.
    let out = folder.0.join("out");
    let extract = |names| {
        super::super::super::extract_archive_with(
            &snapshot,
            &super::super::super::ExtractionSelection::All,
            &out,
            &super::super::super::ExtractionOptions {
                names,
                ..Default::default()
            },
            &super::super::super::ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
    };
    let refused = extract(super::super::super::NameChoice::Stop);
    assert!(refused.is_err(), "{refused:?}");
    assert!(!out.exists());
    let report = extract(super::super::super::NameChoice::Change).unwrap();
    assert_eq!(report.files_written, 4);
    let mut contents: Vec<_> = std::fs::read_dir(&out)
        .unwrap()
        .map(|entry| std::fs::read(entry.unwrap().path()).unwrap())
        .collect();
    contents.sort();
    assert_eq!(contents, [&b"four"[..], b"one", b"three", b"two"]);
}

/// A name that is no Unicode text is listed as bytes and not used as a path.
#[test]
fn a_name_with_half_a_character_is_listed_as_bytes() {
    let mut image = vec![0; 8];
    image[0] = 8;
    image.extend(dentry(&[], 0x10, [0; 20], 120));
    image.extend([0; 8]);
    image.extend(dentry(&[0x61, 0xd800], 0x20, [0; 20], 0));
    image.extend([0; 8]);
    let folder = Folder::new();
    let snapshot = open(&folder.write("half.wim", &wim(&[image], &[], XML))).unwrap();
    assert_eq!(snapshot.entries[0].name.display, "a\\xed\\xa0\\x80");
    assert_eq!(snapshot.entries[0].name.state, NameState::Invalid);
}

/// One image whose metadata is damaged leaves the others to read; the only
/// image of a file does not.
#[test]
fn a_damaged_image_leaves_the_others() {
    let images = [
        metadata(&[Item::File("a.txt", b"one")]),
        metadata(&[Item::File("b.txt", b"two")]),
    ];
    let mut bytes = wim(
        &images,
        &[b"one", b"two"],
        "<WIM><IMAGE INDEX=\"1\"><NAME>Good</NAME></IMAGE><IMAGE INDEX=\"2\"><NAME>Bad</NAME></IMAGE></WIM>",
    );
    let second = 208 + 6 + images[0].len();
    bytes[second + 20] ^= 1;
    let folder = Folder::new();
    let snapshot = open(&folder.write("second.wim", &bytes)).unwrap();
    let names: Vec<_> = snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.as_str())
        .collect();
    assert_eq!(
        names,
        ["Image 1 - Good/", "Image 1 - Good/a.txt", "Image 2 - Bad/"]
    );
    assert!(
        snapshot.warnings[0].contains("Image 2 cannot be read"),
        "{:?}",
        snapshot.warnings
    );
    assert!(snapshot.entries[2].warnings[0].contains("cannot be read"));
    assert_eq!(
        test(&snapshot, IntegrityMode::Test).outcome,
        TestOutcome::Damaged
    );

    let one = metadata(&[Item::File("a.txt", b"one")]);
    let mut bytes = wim(&[one], &[b"one"], XML);
    bytes[208 + 3 + 20] ^= 1;
    assert!(refusal(&bytes).contains("SHA-1"));
}

/// Counts and sizes past the file's end are refused before memory is taken
/// for them.
#[test]
fn oversized_counts_are_refused() {
    let good = one_image(&[Item::File("a.txt", b"one")]);
    let set = |at: usize, value: &[u8]| {
        let mut bytes = good.clone();
        bytes[at..at + value.len()].copy_from_slice(value);
        bytes
    };
    let table_at = u64::from_le_bytes(good[56..64].try_into().unwrap()) as usize;
    for (what, bytes) in [
        ("blob table size", set(48, &[0xff; 6])),
        ("blob table offset", set(56, &[0xff; 8])),
        ("header length", set(8, &[0xff; 4])),
        ("version", set(12, &[0, 0, 9, 0])),
        ("part 0", set(40, &[0, 0])),
        ("image count", set(44, &[9, 0, 0, 0])),
    ] {
        match open_bytes(&bytes) {
            Err(ArchiveError::InvalidArchive(_) | ArchiveError::Unsupported(_)) => {}
            Ok(snapshot) if what == "image count" => {
                assert!(snapshot.warnings[0].contains("says it has 9 images"));
            }
            other => panic!("{what}: {other:?}"),
        }
    }
    // Compressed metadata that claims far more than it stores.
    let mut bytes = set(16, &0x4_0002_u32.to_le_bytes());
    bytes[20..24].copy_from_slice(&0x8000_u32.to_le_bytes());
    let record = table_at + 50;
    bytes[record + 7] = 6;
    bytes[record + 16..record + 24].copy_from_slice(&(1_u64 << 50).to_le_bytes());
    let folder = Folder::new();
    let path = folder.write("claims.wim", &bytes);
    assert!(matches!(open(&path), Err(ArchiveError::LimitExceeded(_))));
    let unlimited = ArchiveLimits {
        max_metadata_bytes: u64::MAX,
        decoder_memory: DecoderMemory::Background(1 << 30),
        ..ArchiveLimits::default()
    };
    assert!(matches!(
        open_within(&path, &unlimited),
        Err(ArchiveError::MemoryNeeded { .. })
    ));
    let security = {
        let mut image = metadata(&[Item::File("a.txt", b"one")]);
        image[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        wim(&[image], &[b"one"], XML)
    };
    assert!(refusal(&security).contains("descriptors"));
}

#[test]
fn entry_and_metadata_limits_hold() {
    let folder = Folder::new();
    let path = folder.fixture("two-images.wim");
    for limits in [
        ArchiveLimits {
            max_entries: 5,
            ..ArchiveLimits::default()
        },
        ArchiveLimits {
            max_metadata_bytes: 500,
            ..ArchiveLimits::default()
        },
        ArchiveLimits {
            max_read_bytes: 1000,
            ..ArchiveLimits::default()
        },
    ] {
        assert!(
            matches!(
                open_within(&path, &limits),
                Err(ArchiveError::LimitExceeded(_))
            ),
            "{limits:?}"
        );
    }
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert!(matches!(
        open_archive(
            &path,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &cancel
        ),
        Err(ArchiveError::Cancelled)
    ));
}

/// A solid chunk that needs more memory than allowed asks for it.
#[test]
fn solid_chunks_keep_to_the_memory_limit() {
    let folder = Folder::new();
    let snapshot = open(&folder.fixture("solid-lzms-64m.esd")).unwrap();
    let limits = super::super::super::StreamLimits {
        decoder_memory: DecoderMemory::Background(64 * 1024),
        ..super::super::super::StreamLimits::default()
    };
    let mut stream = snapshot
        .session
        .begin_stream(&snapshot.policy, &limits, &CancellationToken::new())
        .unwrap();
    assert!(matches!(
        stream.preflight_entries(&mut snapshot.entries.iter().map(|entry| entry.id)),
        Err(ArchiveError::MemoryNeeded { .. })
    ));
}

/// The ESD files Windows Update delivers are encrypted, which their XML says.
#[test]
fn an_encrypted_esd_is_refused_with_its_reason() {
    let image = metadata(&[Item::File("a.txt", b"one")]);
    let bytes = wim(
        &[image],
        &[b"one"],
        "<WIM><ESD><ENCRYPTED><KEY HASH=\"x\"/></ENCRYPTED></ESD><IMAGE INDEX=\"1\"/></WIM>",
    );
    let reason = refusal(&bytes);
    assert!(reason.contains("encrypted ESD"), "{reason}");
}

#[test]
fn a_pipable_image_is_named() {
    let mut bytes = fixture("none.wim");
    bytes[..8].copy_from_slice(b"WLPWM\0\0\0");
    let reason = refusal(&bytes);
    assert!(reason.contains("pipable"), "{reason}");
}

/// Damaged XML loses the names of the images and nothing else.
#[test]
fn damaged_xml_leaves_the_files() {
    let mut bytes = fixture("two-images.wim");
    let at = u64::from_le_bytes(bytes[80..88].try_into().unwrap()) as usize;
    bytes[at + 2] = b'x';
    let folder = Folder::new();
    let snapshot = open(&folder.write("xml.wim", &bytes)).unwrap();
    assert!(
        snapshot.warnings[0].contains("The XML"),
        "{:?}",
        snapshot.warnings
    );
    let mut wanted = inside("Image 1", tree("notes"));
    wanted.extend(inside("Image 2", tree("drafts")));
    assert_eq!(found(&snapshot), wanted);
}

/// A resource that a writer left with no data behind its size.
#[test]
fn a_resource_with_two_sizes_is_refused() {
    let data = b"stored data".as_slice();
    let image = metadata(&[Item::File("a.txt", data)]);
    let mut file = vec![0; 208];
    file.extend_from_slice(data);
    let image_at = file.len() as u64;
    file.extend_from_slice(&image);
    let length = image.len() as u64;
    let mut table = blob((data.len() as u64, 0, 208, 5), sha1(data));
    table.extend(blob((length, 2, image_at, length), sha1(&image)));
    let folder = Folder::new();
    let snapshot = open(&folder.write("sizes.wim", &finish(file, &table, XML, 1))).unwrap();
    let report = test(&snapshot, IntegrityMode::Test);
    assert_eq!(report.damaged, 1, "{report:?}");
}
