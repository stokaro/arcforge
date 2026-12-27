//! Names that are no text, and special files, in volumes of Unix and Windows:
//! neither stops the list nor an extraction.
use super::*;
use crate::archive::{
    ExtractionLimits, ExtractionReport, ExtractionSelection, ExtractionStatus, SkipReason,
    extract_archive,
};

const DEFAULT: &[u8] =
    include_bytes!("../../../../../../../tests/fixtures/disk/ext4-default.img.gz");
const EXT2: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/ext2-1024.img.gz");
const EXT3: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/ext3-1024.img.gz");
const NTFS: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/ntfs-features.img.gz");
const CRAMFS: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/little.cramfs");

/// Extract all of a volume.
fn extract(data: &[u8]) -> (Folder, ArchiveSnapshot, ExtractionReport) {
    let folder = Folder::new();
    let doc = open(&folder.write("volume", data), &budget(), None).unwrap();
    let report = extract_archive(
        &doc,
        &ExtractionSelection::All,
        &folder.0.join("out"),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
    (folder, doc, report)
}

/// The names of `reason` that an extraction left out, in their order.
fn skipped(report: &ExtractionReport, reason: SkipReason) -> Vec<&str> {
    let mut names: Vec<&str> = report
        .skipped
        .iter()
        .filter(|output| output.reason == reason)
        .map(|output| output.path.as_str())
        .collect();
    names.sort_unstable();
    names
}

#[test]
fn an_ext_name_in_another_encoding_does_not_stop_an_extraction() {
    let (folder, doc, report) = extract(&image(DEFAULT));
    let out = folder.0.join("out");
    let name = "names/latin-\u{FFFD}\u{FFFD}.txt";
    assert_eq!(fs::read(out.join(name)).unwrap(), b"2\n");
    let row = doc.entry(entry(&doc, name)).unwrap();
    assert_eq!(row.raw_name_hex, "6c6174696e2de4f62e747874");
    assert!(
        doc.warnings
            .iter()
            .any(|w| w.contains("One name is not UTF-8"))
    );
    assert_eq!(
        skipped(&report, SkipReason::SpecialFile),
        ["dev-disk", "dev-null", "pipe", "socket"]
    );
}

#[test]
fn two_ext_names_that_look_alike_are_both_extracted() {
    let mut b = image(EXT2);
    // The records of Palette.bin and Sparse in the top folder.
    let top = 548 * 1024;
    for (from, to) in [
        (&b"Palette.bin"[..], &b"Spars\xe4"[..]),
        (b"Sparse", b"Spars\xf6"),
    ] {
        let at = top
            + b[top..top + 1024]
                .windows(from.len())
                .position(|part| part == from)
                .unwrap();
        b[at - 2] = to.len() as u8;
        b[at..at + to.len()].copy_from_slice(to);
    }
    let (folder, doc, _) = extract(&b);
    assert!(
        doc.warnings
            .iter()
            .any(|w| w.contains("2 names are not UTF-8"))
    );
    let mut sizes: Vec<u64> = fs::read_dir(folder.0.join("out"))
        .unwrap()
        .map(|item| item.unwrap())
        .filter(|item| item.file_name().to_string_lossy().starts_with("Spars"))
        .map(|item| item.metadata().unwrap().len())
        .collect();
    sizes.sort_unstable();
    assert_eq!(sizes, [18436, 24832]);
}

#[test]
fn a_cramfs_name_in_another_encoding_is_shown_as_in_ext() {
    let mut b = CRAMFS.to_vec();
    let at = b.windows(8).position(|part| part == b"Blue.txt").unwrap();
    b[at + 3] = 0xe4;
    b[32..36].fill(0);
    let sum = crc32fast::hash(&b);
    b[32..36].copy_from_slice(&sum.to_le_bytes());
    let (_folder, doc, _) = extract(&b);
    let row = doc
        .entries
        .iter()
        .find(|row| row.name.display.ends_with("Blu\u{FFFD}.txt"))
        .unwrap();
    assert_eq!(row.name.state, crate::archive::NameState::Resolved);
    assert!(
        doc.warnings
            .iter()
            .any(|w| w.contains("One name is not UTF-8"))
    );
}

#[test]
fn special_files_on_ntfs_do_not_stop_an_extraction() {
    let (folder, _doc, report) = extract(&image(NTFS));
    assert_eq!(
        skipped(&report, SkipReason::SpecialFile),
        ["Links/Socket", "Links/null"]
    );
    let out = folder.0.join("out");
    assert_eq!(
        fs::read(out.join("Documents/Field notes.txt")).unwrap(),
        b"Blue notes.\n"
    );
    assert_eq!(fs::read(out.join("System/Tiny.txt")).unwrap().len(), 150);
}

#[test]
fn an_extraction_says_that_the_volume_was_not_clean() {
    let mut ext = image(EXT3);
    ext[1024 + 96] |= 4;
    let (_folder, doc, report) = extract(&ext);
    assert!(
        report
            .warnings
            .iter()
            .any(|w| w.contains("Not unmounted cleanly"))
    );
    assert_eq!(report.archive_damage, None);
    // What is said of the list is said of the files once.
    assert_eq!(report.warnings, doc.warnings);
    // Inodes that no folder names are not checked, and Info does not say so.
    assert!(doc.session.checks()[0].contains("that a folder names"));
    let mut ntfs = image(NTFS);
    let at = ntfs
        .windows(8)
        .position(|part| part == [0, 0, 0, 0, 3, 1, 0, 0])
        .unwrap();
    ntfs[at + 6] = 1;
    let (_folder, _doc, report) = extract(&ntfs);
    assert!(
        report
            .warnings
            .iter()
            .any(|w| w.contains("Marked as dirty"))
    );
    let (_folder, _doc, report) = extract(&image(DEFAULT));
    assert!(report.warnings.iter().any(|w| w.contains("not UTF-8")));
}

/// Change the UTF-16 name `from` everywhere, in the folder and in the record.
fn rename(b: &mut [u8], from: &str, unit: usize, to: u16) {
    let raw: Vec<u8> = from.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut changed = 0;
    for at in 0..b.len() - raw.len() {
        if b[at..].starts_with(&raw) {
            b[at + 2 * unit..at + 2 * unit + 2].copy_from_slice(&to.to_le_bytes());
            changed += 1;
        }
    }
    assert!(changed >= 2);
}

#[test]
fn an_ntfs_name_that_is_no_unicode_does_not_stop_an_extraction() {
    let mut b = image(NTFS);
    // Half of a surrogate pair.
    rename(&mut b, "Second name.bin", 3, 0xd800);
    let (folder, doc, _) = extract(&b);
    let name = "Documents/Sec\u{FFFD}nd name.bin";
    assert_eq!(
        fs::read(folder.0.join("out").join(name)).unwrap().len(),
        102400
    );
    assert!(
        doc.warnings
            .iter()
            .any(|w| w.contains("One name is not UTF-16"))
    );
}
