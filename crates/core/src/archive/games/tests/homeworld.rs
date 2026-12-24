//! Homeworld BIG.

use super::*;
use crate::archive::ArchiveError;
use crate::archive::members::test_support::{
    cancel_inside, change_bytes, detail, entry, extract_refusal, opened, refused,
};

const TIME: u32 = 946_684_800;

struct File<'a> {
    name: &'a str,
    data: &'a [u8],
    /// The size after unpacking, for packed data.
    size: Option<u32>,
}

impl<'a> File<'a> {
    fn stored(name: &'a str, data: &'a [u8]) -> Self {
        Self {
            name,
            data,
            size: None,
        }
    }
}

fn archive(files: &[File<'_>]) -> Vec<u8> {
    let start = 15 + 32 * files.len();
    let (mut table, mut data) = (Vec::new(), Vec::new());
    for file in files {
        let name = file.name.as_bytes();
        let lower = name.to_ascii_lowercase();
        let half = lower.len() / 2;
        for word in [
            crc32fast::hash(&lower[..half]),
            crc32fast::hash(&lower[half..2 * half]),
            name.len() as u32,
            file.data.len() as u32,
            file.size.unwrap_or(file.data.len() as u32),
            (start + data.len()) as u32,
            TIME,
        ] {
            table.extend(word.to_le_bytes());
        }
        table.extend([u8::from(file.size.is_some()), 0xc9, 0xca, 0xcb]);
        let mut last = 0xd5;
        for &byte in name {
            data.push(byte ^ last);
            last = byte;
        }
        data.push(0);
        data.extend(file.data);
    }
    let mut archive = b"RBF1.23".to_vec();
    archive.extend((files.len() as u32).to_le_bytes());
    archive.extend(1_u32.to_le_bytes());
    archive.extend(table);
    archive.extend(data);
    archive
}

/// Packed data, bit by bit.
#[derive(Default)]
struct Packer {
    bytes: Vec<u8>,
    left: u32,
}

impl Packer {
    fn bits(mut self, value: u32, count: u32) -> Self {
        for shift in (0..count).rev() {
            if self.left == 0 {
                self.bytes.push(0);
                self.left = 8;
            }
            self.left -= 1;
            *self.bytes.last_mut().unwrap() |= ((value >> shift & 1) as u8) << self.left;
        }
        self
    }

    fn literals(self, bytes: &[u8]) -> Self {
        bytes
            .iter()
            .fold(self, |packer, &byte| packer.bits(1, 1).bits(byte.into(), 8))
    }

    /// `length` bytes from place `at` of the ring.
    fn run(self, at: u32, length: u32) -> Self {
        self.bits(0, 1).bits(at, 12).bits(length - 2, 4)
    }

    fn end(self) -> Vec<u8> {
        self.bits(0, 13).bytes
    }
}

fn one_packed(data: &[u8], size: u32) -> Vec<u8> {
    archive(&[File {
        name: "a.txt",
        data,
        size: Some(size),
    }])
}

#[test]
fn an_archive_opens_with_its_masked_names_and_dates() {
    for (name, packed) in [("homeworld.big", false), ("homeworld-lzss.big", true)] {
        let snapshot = direct(name);
        assert_eq!(snapshot.capabilities.format.id, "homeworld-big");
        holds_the_inputs(&snapshot);
        unverified(&snapshot);
        let file = entry(&snapshot, "text/readme.txt");
        assert_eq!(file.modified_time.utc_seconds, Some(TIME.into()));
        let codec = file.container.codec.as_deref();
        assert_eq!(codec, Some(if packed { "lzss" } else { "stored" }));
        let checks = detail(&snapshot, None, "Checks").unwrap();
        assert!(checks.contains("none of the data"), "{checks}");
    }
}

/// The games leave the last character of an odd name out of its checksum.
/// The fixtures have it in.
#[test]
fn both_checksums_of_an_odd_name_are_known() {
    let (_folder, snapshot) = opened(&archive(&[File::stored("Data\\Abc.TXT", b"a")]));
    assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
    assert_eq!(names(&snapshot), ["Data/Abc.TXT"]);
    let (_folder, snapshot) = opened(&archive(&[File::stored("odd.t", b"a")]));
    assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);

    let mut wrong = archive(&[File::stored("odd.t", b"a")]);
    wrong[15] ^= 1;
    let (_folder, snapshot) = opened(&wrong);
    assert!(
        snapshot.warnings[0].contains("name of 1 file does not match its checksum"),
        "{:?}",
        snapshot.warnings
    );
    assert_eq!(read(&snapshot, 0).unwrap(), b"a");
}

/// A run can go on into what it writes, and the ring starts at place 1.
#[test]
fn packed_data_unpacks_to_its_size() {
    let packed = Packer::default().literals(b"abc").run(1, 17).run(3, 2);
    let (_folder, snapshot) = opened(&one_packed(&packed.end(), 22));
    assert_eq!(read(&snapshot, 0).unwrap(), b"abcabcabcabcabcabcabca");

    // The ring goes round: 4095 bytes after place 1 comes place 0 and then 1.
    let long: Vec<u8> = (0..5000_u32).map(|n| (n * 7 % 251) as u8).collect();
    let packed = Packer::default().literals(&long).run(1001, 9);
    let (_folder, snapshot) = opened(&one_packed(&packed.end(), 5009));
    let expected = [&long[..], &long[1000..1009]].concat();
    assert_eq!(read(&snapshot, 0).unwrap(), expected);

    // Without the mark at the end the size is enough.
    let packed = Packer::default().literals(b"abc").bytes;
    let (_folder, snapshot) = opened(&one_packed(&packed, 3));
    assert_eq!(read(&snapshot, 0).unwrap(), b"abc");
}

#[test]
fn packed_data_that_does_not_fit_is_damaged() {
    let literals = || Packer::default().literals(b"abc");
    for (packed, size, reason) in [
        (literals().end(), 4, "too few bytes"),
        (literals().end(), 2, "too many bytes"),
        (literals().run(1, 17).end(), 19, "a run past the size"),
        (
            literals().run(9, 2).end(),
            5,
            "a run from data that is not there",
        ),
        (literals().bytes[..2].to_vec(), 3, "cut data"),
        (Vec::new(), 3, "no data"),
    ] {
        let (_folder, snapshot) = opened(&one_packed(&packed, size));
        let error = read(&snapshot, 0).unwrap_err();
        assert!(
            matches!(error, ArchiveError::InvalidArchive(_)),
            "{reason}: {error:?}"
        );
    }
}

#[test]
fn a_list_that_is_cut_or_too_long_is_refused() {
    let whole = archive(&[File::stored("a.txt", b"a")]);
    let mut many = whole.clone();
    many[7..11].fill(0xff);
    for bytes in [&whole[..46], &whole[..10], &many[..]] {
        let error = refused(bytes);
        assert!(
            matches!(error, ArchiveError::InvalidArchive(_)),
            "{error:?}"
        );
    }
}

#[test]
fn a_file_outside_the_archive_has_a_number_and_the_others_are_read() {
    let whole = archive(&[File::stored("a.txt", b"a"), File::stored("b.txt", b"b")]);
    let (_folder, snapshot) = opened(&whole[..whole.len() - 1]);
    assert_eq!(names(&snapshot), ["a.txt", "unnamed-2"]);
    assert_eq!(read(&snapshot, 0).unwrap(), b"a");
    assert!(snapshot.warnings[0].contains("name and data of 1 file"));
    // A place, a length of a name and a size that overflow together, and two
    // sizes for a file that is not packed.
    for (at, damaged) in [(15 + 8..15 + 24, "unnamed-2"), (15 + 16..15 + 20, "a.txt")] {
        let mut bytes = whole.clone();
        bytes[at].fill(0xff);
        let (_folder, snapshot) = opened(&bytes);
        let id = entry(&snapshot, damaged).id;
        assert!(read(&snapshot, id).is_err());
        assert_eq!(read(&snapshot, entry(&snapshot, "b.txt").id).unwrap(), b"b");
    }
}

/// Its rows have 37 bytes and a fixed byte where the stored size starts.
#[test]
fn the_archives_of_homeworld_classic_are_refused_by_name() {
    let mut bytes = b"RBF1.23".to_vec();
    bytes.extend([1_u32, 1, 11, 22, 5].map(u32::to_le_bytes).concat());
    bytes.push(0xa7);
    bytes.extend(
        [1_u32, 1, 15 + 37, TIME, 0, 0]
            .map(u32::to_le_bytes)
            .concat(),
    );
    bytes.extend(b"\xb4masked");
    let error = refused(&bytes);
    assert!(
        matches!(&error, ArchiveError::Unsupported(text) if text.contains("Homeworld Classic")),
        "{error:?}"
    );
}

#[test]
fn hostile_and_repeated_names_stay_in_the_folder() {
    for name in ["..\\up.txt", "/root.txt", "C:\\up.txt", "a\\..\\..\\up.txt"] {
        let (_folder, snapshot) = opened(&archive(&[File::stored(name, b"a")]));
        let error = extract_refusal(&snapshot);
        assert!(
            matches!(error, ArchiveError::UnsafeEntryPath { .. }),
            "{name}: {error:?}"
        );
    }
    let (_folder, snapshot) = opened(&archive(&[
        File::stored("a.txt", b"a"),
        File::stored("a.txt", b"b"),
    ]));
    assert_eq!(read(&snapshot, 1).unwrap(), b"b");
    let error = extract_refusal(&snapshot);
    assert!(
        matches!(error, ArchiveError::PathCollision { .. }),
        "{error:?}"
    );
}

#[test]
fn cancel_works_inside_a_large_packed_file() {
    let mut packed = Packer::default().literals(b"a");
    let size = 1 + 17 * 50_000;
    for index in 0..50_000_u32 {
        // The last byte that was written.
        let place = (1 + index * 17) % 4096;
        packed = if place == 0 {
            packed.literals(&[b'a'; 17])
        } else {
            packed.run(place, 17)
        };
    }
    let (_folder, snapshot) = opened(&one_packed(&packed.end(), size));
    cancel_inside(&snapshot, 0, 100_000);
    let report = test(&snapshot);
    assert_eq!(report.damaged, 0, "{report:?}");
}

#[test]
fn changed_bytes_are_refused_or_read_within_the_limits() {
    for name in ["homeworld.big", "homeworld-lzss.big"] {
        let original = bytes(name);
        assert!(change_bytes(&original, 0..15 + 32 * 4 + 40) > 0);
    }
}
