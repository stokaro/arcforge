//! What can follow the end of an archive (#1071): padding, which means
//! nothing, and other data, which a stream passes with a warning and an
//! archive without an end mark takes for a damaged header.

use super::super::members::test_support::{Folder, open_with, test};
use super::*;

/// What fills the last block of a disk or of a transfer.
fn paddings() -> [Vec<u8>; 6] {
    [
        vec![0],
        vec![0; 2],
        vec![0; 700],
        vec![0; 4096],
        vec![0x1a; 128],
        [vec![0x1a], vec![0; 511]].concat(),
    ]
}

fn fixture(name: &str) -> Vec<u8> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    fs::read(folder.join(name)).unwrap()
}

fn extract(snapshot: &ArchiveSnapshot, output: &Path) -> ExtractionReport {
    let report = extract_archive(
        snapshot,
        &ExtractionSelection::All,
        output,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
    report
}

fn gzip(data: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

fn bzip2(data: &[u8]) -> Vec<u8> {
    let mut encoder = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::best());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

/// Streams with one member and with two.
fn streams() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("text.txt.gz", gzip(b"text")),
        ("text.txt.gz", [gzip(b"te"), gzip(b"xt")].concat()),
        ("text.txt.bz2", bzip2(b"text")),
        ("text.txt.bz2", [bzip2(b"te"), bzip2(b"xt")].concat()),
    ]
}

#[test]
fn padding_behind_a_stream_is_no_damage() {
    let folder = Folder::new();
    for (name, bytes) in streams() {
        for (index, padding) in paddings().into_iter().enumerate() {
            let path = folder.write(name, &[&bytes[..], &padding].concat());
            let snapshot = open_with(&path, &ArchiveLimits::default()).unwrap();
            let tested = test(&snapshot);
            assert_eq!(tested.outcome, TestOutcome::Verified, "{name} {index}");
            assert!(tested.warnings.is_empty(), "{:?}", tested.warnings);
            let output = folder.path().join("out");
            let report = extract(&snapshot, &output);
            assert!(report.is_whole() && report.crc32_verified, "{report:?}");
            assert!(report.warnings.is_empty(), "{:?}", report.warnings);
            assert_eq!(fs::read(output.join("text.txt")).unwrap(), b"text");
            fs::remove_dir_all(output).unwrap();
        }
    }
}

/// `gzip` and `bzip2` leave such data out with a warning too.
#[test]
fn other_data_behind_a_stream_is_left_out_with_a_warning() {
    let folder = Folder::new();
    for (name, bytes) in streams() {
        for tail in [&b"x"[..], b"\0\0text", b"some text\n"] {
            let path = folder.write(name, &[&bytes[..], tail].concat());
            let snapshot = open_with(&path, &ArchiveLimits::default()).unwrap();
            let says = |warnings: &[String]| {
                let [warning] = warnings else {
                    panic!("{name}: {warnings:?}");
                };
                let place = format!("follows it at byte {}. It was left out.", bytes.len());
                assert!(warning.starts_with("Data that is not part of the "));
                assert!(warning.ends_with(&place), "{warning}");
            };
            let tested = test(&snapshot);
            assert_eq!(tested.outcome, TestOutcome::Verified, "{name}");
            says(&tested.warnings);
            let output = folder.path().join("out");
            let report = extract(&snapshot, &output);
            assert!(report.is_whole() && report.crc32_verified, "{report:?}");
            says(&report.warnings);
            assert_eq!(fs::read(output.join("text.txt")).unwrap(), b"text");
            fs::remove_dir_all(output).unwrap();
        }
    }
}

/// The start of another member is no padding and no other data.
#[test]
fn a_member_that_is_cut_off_after_a_complete_one_is_damage() {
    for (name, bytes) in streams().into_iter().step_by(2) {
        for length in [1, 2, bytes.len() / 2, bytes.len() - 1] {
            let folder = Folder::new();
            let path = folder.write(name, &[&bytes[..], &bytes[..length]].concat());
            let snapshot = open_with(&path, &ArchiveLimits::default()).unwrap();
            let tested = test(&snapshot);
            assert_eq!(tested.outcome, TestOutcome::Damaged, "{name} {length}");
        }
    }
}

/// Archives of formats that do not mark their end, or that programs wrote
/// without the mark.
#[cfg(not(arcforge_variant = "unpacker-free"))]
#[test]
fn padding_behind_an_archive_without_an_end_is_no_damage() {
    for (name, others) in [
        ("rars/rar13/README.RAR", &[][..]),
        (
            "rars/rar13/MULTIVOL.RAR",
            &["MULTIVOL.R00", "MULTIVOL.R01", "MULTIVOL.R02"],
        ),
        ("rars/rar15_40/rar154/readme_154_normal.rar", &[]),
        ("rars/rar15_40/rar202/comment_nopsw.rar", &[]),
        ("ace/solid.ace", &[]),
        ("ace/parts.ace", &["parts.c00", "parts.c01"]),
        ("lhasa-lha/lz5.lzs", &[]),
    ] {
        let folder = Folder::new();
        let (parent, leaf) = name.rsplit_once('/').unwrap();
        for other in others {
            folder.write(other, &fixture(&format!("{parent}/{other}")));
        }
        let bytes = fixture(name);
        let open = |bytes: &[u8]| {
            open_with(&folder.write(leaf, bytes), &ArchiveLimits::default()).unwrap()
        };
        let output = folder.path().join("whole");
        let whole = extract(&open(&bytes), &output);
        assert!(whole.is_whole() && whole.files_written > 0, "{whole:?}");
        fs::remove_dir_all(&output).unwrap();
        for (index, padding) in paddings().into_iter().enumerate() {
            let snapshot = open(&[&bytes[..], &padding].concat());
            let tested = test(&snapshot);
            assert_eq!(
                tested.outcome,
                TestOutcome::Verified,
                "{name} {index}: {:?}",
                snapshot.warnings
            );
            let report = extract(&snapshot, &output);
            assert!(report.is_whole(), "{name} {index}: {report:?}");
            assert_eq!(report.warnings, whole.warnings, "{name} {index}");
            assert_eq!(report.outputs, whole.outputs, "{name} {index}");
            assert_eq!(report.bytes_written, whole.bytes_written, "{name} {index}");
            fs::remove_dir_all(&output).unwrap();
        }
        // Anything else can be what is left of a header.
        if others.is_empty() {
            let snapshot = open(&[&bytes[..], b"text"].concat());
            let report = extract(&snapshot, &output);
            assert_eq!(report.outputs, whole.outputs, "{name}");
            assert!(!report.is_whole(), "{name}: {report:?}");
        }
    }
}

/// Zeros that took the place of files are no padding: an archive has files,
/// and since RAR 3 it has an end header too.
#[cfg(not(arcforge_variant = "unpacker-free"))]
#[test]
fn zeros_in_place_of_files_are_damage() {
    for (name, from) in [
        ("rars/rar13/README.RAR", 7),
        ("rars/rar15_40/rar154/readme_154_normal.rar", 20),
        ("rars/rar15_40/rar300/compressed_text_rar300.rar", 20),
        ("rars/rar15_40/rar300/compressed_text_rar300.rar", 118),
        ("ace/solid.ace", 0),
    ] {
        let folder = Folder::new();
        let mut bytes = fixture(name);
        let from = match from {
            0 => 4 + usize::from(u16::from_le_bytes([bytes[2], bytes[3]])),
            from => from,
        };
        bytes[from..].fill(0);
        let path = folder.write(name.rsplit_once('/').unwrap().1, &bytes);
        match open_with(&path, &ArchiveLimits::default()) {
            Ok(snapshot) => {
                let tested = test(&snapshot);
                assert_eq!(tested.outcome, TestOutcome::Damaged, "{name} {from}");
            }
            Err(error) => assert!(
                matches!(error, ArchiveError::InvalidArchive(_)),
                "{name} {from}: {error}"
            ),
        }
    }
}

/// A disk image without its end is opened as the stream that it starts with.
/// It must not look like a complete file.
#[test]
fn a_stream_at_the_start_of_another_format_is_not_the_whole_file() {
    let folder = Folder::new();
    let bytes = [&bzip2(b"text")[..], b"the next block"].concat();
    let path = folder.write("image.dmg", &bytes);
    let snapshot = open_with(&path, &ArchiveLimits::default()).unwrap();
    let tested = test(&snapshot);
    assert_eq!(tested.outcome, TestOutcome::Damaged, "{tested:?}");
    let report = extract(&snapshot, &folder.path().join("out"));
    assert_eq!(report.files_written, 1);
    assert!(!report.is_whole(), "{report:?}");
    let damage = report.archive_damage.unwrap();
    assert!(
        damage.contains(".dmg") && damage.contains("bzip2"),
        "{damage}"
    );
}
