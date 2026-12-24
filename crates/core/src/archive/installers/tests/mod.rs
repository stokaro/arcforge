//! install4j, Wise and CreateInstall installers: the fixtures, and
//! installers built here for what no sample has, such as hostile names and
//! wrong lengths. Their programs are a header without code.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::archive::members::test_support::{copy, names, open_with, read, test};
use crate::archive::{
    ArchiveLimits, ArchiveSnapshot, CancellationToken, EntryId, StreamLimits, TestOutcome,
};

mod createinstall;
mod install4j;
mod wise;

pub(super) fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/installers")
        .join(name)
}

fn direct(name: &str) -> ArchiveSnapshot {
    open_with(&fixture(name), &ArchiveLimits::default())
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

/// The files of `snapshot` are those that the manifest records for `name`,
/// with the same sizes and contents. Folders have no line there.
fn holds_what_is_recorded(snapshot: &ArchiveSnapshot, name: &str) {
    let manifest = std::fs::read_to_string(fixture("manifest.txt")).unwrap();
    let prefix = format!("entry {name} ");
    let recorded: Vec<&str> = manifest
        .lines()
        .filter_map(|line| line.strip_prefix(&prefix))
        .collect();
    assert!(!recorded.is_empty(), "{name}");
    // The program is not in the list, so the files are not all of it.
    assert!(snapshot.session.unlisted_part().is_some(), "{name}");
    let read: Vec<String> = snapshot
        .entries
        .iter()
        .zip(names(snapshot))
        .filter(|(entry, _)| !entry.is_directory)
        .map(|(entry, shown)| {
            let bytes = read(snapshot, entry.id).unwrap();
            assert_eq!(bytes.len() as u64, entry.size, "{shown}");
            format!("{} {:x} {shown}", bytes.len(), Sha256::digest(&bytes))
        })
        .collect();
    assert_eq!(read, recorded, "{name}");
}

/// A test finds every entry whole.
fn all_verified(snapshot: &ArchiveSnapshot) {
    let report = test(snapshot);
    assert!(
        matches!(report.outcome, TestOutcome::Verified),
        "{:?}",
        report.problems().collect::<Vec<_>>()
    );
}

/// All of a file, whatever its size.
fn whole(snapshot: &ArchiveSnapshot, id: EntryId) -> Vec<u8> {
    let mut output = Vec::new();
    let limits = StreamLimits::user_started();
    copy(
        snapshot,
        id,
        &limits,
        &CancellationToken::new(),
        &mut output,
    )
    .unwrap();
    output
}

/// Text that packs well.
pub(in crate::archive) fn text() -> Vec<u8> {
    (0..120)
        .flat_map(|line| format!("Line {line}: the payload of a test installer.\n").into_bytes())
        .collect()
}

/// The header of a Windows program with one section, which `section` starts.
pub(in crate::archive) fn program(section: &[u8]) -> Vec<u8> {
    let length = section.len().next_multiple_of(0x200).max(0x200);
    let mut bytes = vec![0; 0x200 + length];
    let mut put = |at: usize, value: &[u8]| bytes[at..at + value.len()].copy_from_slice(value);
    put(0, b"MZ");
    put(0x3c, &0x40_u32.to_le_bytes());
    put(0x40, b"PE\0\0\x4c\x01\x01\0");
    put(0x54, &0xe0_u16.to_le_bytes());
    put(0x58, &0x10b_u16.to_le_bytes());
    put(0x58 + 60, &0x200_u32.to_le_bytes());
    put(0x58 + 92, &16_u32.to_le_bytes());
    let table = 0x58 + 0xe0;
    put(table, b".data");
    put(table + 16, &(length as u32).to_le_bytes());
    put(table + 20, &0x200_u32.to_le_bytes());
    put(0x200, section);
    bytes
}

/// A 16-bit Windows program with one segment that ends 9 bytes into a unit
/// of 16 and a resource that ends in the unit after it. What follows starts
/// 11 bytes before the end of that unit.
pub(in crate::archive) fn sixteen_bit_program() -> Vec<u8> {
    let mut bytes = vec![0; 0x145];
    let mut put = |at: usize, value: &[u8]| bytes[at..at + value.len()].copy_from_slice(value);
    put(0, b"MZ");
    put(0x3c, &0x40_u32.to_le_bytes());
    put(0x40, b"NE");
    // One segment; the tables of the segments, the resources and the names;
    // units of 16 bytes.
    put(0x40 + 0x1c, &1_u16.to_le_bytes());
    put(0x40 + 0x22, &0x40_u16.to_le_bytes());
    put(0x40 + 0x24, &0x48_u16.to_le_bytes());
    put(0x40 + 0x26, &0x60_u16.to_le_bytes());
    put(0x40 + 0x32, &4_u16.to_le_bytes());
    // The segment at 0x100 has 0x29 bytes.
    put(0x80, &0x10_u16.to_le_bytes());
    put(0x82, &0x29_u16.to_le_bytes());
    // One resource of two units at 0x130.
    put(0x88, &4_u16.to_le_bytes());
    put(0x8a, &0x8006_u16.to_le_bytes());
    put(0x8c, &1_u16.to_le_bytes());
    put(0x92, &0x13_u16.to_le_bytes());
    put(0x94, &2_u16.to_le_bytes());
    bytes
}

/// A file of a ZIP that is built here.
pub(in crate::archive) struct Zipped<'a> {
    pub name: &'a [u8],
    pub data: &'a [u8],
    pub deflated: bool,
    /// Bit 0 says that it is encrypted.
    pub flags: u16,
    /// Whether the directory has it.
    pub listed: bool,
}

impl<'a> Zipped<'a> {
    pub fn new(name: &'a str, data: &'a [u8]) -> Self {
        Self {
            name: name.as_bytes(),
            data,
            deflated: false,
            flags: 0,
            listed: true,
        }
    }

    pub fn deflated(self) -> Self {
        Self {
            deflated: true,
            ..self
        }
    }
}

const DATE: u16 = 21 << 9 | 2 << 5 | 3;
const TIME: u16 = 4 << 11 | 5 << 5;

/// The entries of a ZIP that starts at `base`, where each of them is, and
/// the directory with its end record.
fn zip_parts(files: &[Zipped<'_>], base: usize) -> (Vec<u8>, Vec<(usize, usize)>, Vec<u8>) {
    use std::io::Write as _;
    let (mut entries, mut places, mut directory) = (Vec::new(), Vec::new(), Vec::new());
    for file in files {
        let packed = if file.deflated {
            let mut encoder =
                flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
            encoder.write_all(file.data).unwrap();
            encoder.finish().unwrap()
        } else {
            file.data.to_vec()
        };
        let mut fields = Vec::new();
        for word in [
            20,
            file.flags,
            if file.deflated { 8 } else { 0 },
            TIME,
            DATE,
        ] {
            fields.extend(word.to_le_bytes());
        }
        for word in [
            crc32fast::hash(file.data),
            packed.len() as u32,
            file.data.len() as u32,
        ] {
            fields.extend(word.to_le_bytes());
        }
        fields.extend((file.name.len() as u16).to_le_bytes());
        fields.extend([0, 0]);
        let at = base + entries.len();
        entries.extend(b"PK\x03\x04");
        entries.extend(&fields);
        entries.extend(file.name);
        entries.extend(packed);
        places.push((at, base + entries.len()));
        if file.listed {
            directory.extend(b"PK\x01\x02\x14\x00");
            directory.extend(fields);
            directory.extend([0; 10]);
            directory.extend((at as u32).to_le_bytes());
            directory.extend(file.name);
        }
    }
    let count = files.iter().filter(|file| file.listed).count() as u16;
    let size = directory.len() as u32;
    directory.extend(b"PK\x05\x06\0\0\0\0");
    directory.extend(count.to_le_bytes());
    directory.extend(count.to_le_bytes());
    directory.extend(size.to_le_bytes());
    directory.extend(((base + entries.len()) as u32).to_le_bytes());
    directory.extend([0, 0]);
    (entries, places, directory)
}

/// A ZIP of its own.
pub(in crate::archive) fn zip(files: &[Zipped<'_>]) -> Vec<u8> {
    let (mut bytes, _, directory) = zip_parts(files, 0);
    bytes.extend(directory);
    bytes
}
