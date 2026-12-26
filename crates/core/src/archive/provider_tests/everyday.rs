//! Archives that everyday programs write, from `everyday-corpus.txt`, which
//! `scripts/generate_everyday_fixtures.py` made with those programs.

use std::io::Read as _;

use super::*;
use crate::archive::{
    ExtractionLimits, ExtractionReport, ExtractionSelection, SkipReason, extract_archive,
};

const CORPUS: &str = include_str!("../../../../../tests/fixtures/everyday-corpus.txt");

/// The archive `name` of the corpus.
pub(super) fn corpus(name: &str) -> Vec<u8> {
    let hex = CORPUS
        .lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix(' '))
        .unwrap_or_else(|| panic!("{name} is not in the corpus"));
    let packed: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect();
    let mut bytes = Vec::new();
    flate2::read::ZlibDecoder::new(&*packed)
        .read_to_end(&mut bytes)
        .unwrap();
    bytes
}

/// The archive `name` of the corpus under its own name on the disk.
fn on_disk(name: &str) -> TempArchive {
    let mut file = TempArchive::new(b"");
    file.path = file.directory.join(name);
    fs::write(&file.path, corpus(name)).unwrap();
    file
}

fn extract_all(file: &TempArchive) -> ExtractionReport {
    extract_archive(
        &file.open(),
        &ExtractionSelection::All,
        &file.directory.join("out"),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap()
}

/// What an extraction wrote: each path with the data of a file, the target of
/// a link after `-> `, or `/` for a folder.
fn written(file: &TempArchive) -> Vec<(String, String)> {
    fn walk(root: &Path, folder: &Path, found: &mut Vec<(String, String)>) {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.strip_prefix(root).unwrap().to_str().unwrap();
            let name = name.replace('\\', "/");
            let kind = fs::symlink_metadata(&path).unwrap().file_type();
            let shown = if kind.is_symlink() {
                format!("-> {}", fs::read_link(&path).unwrap().display())
            } else if kind.is_dir() {
                walk(root, &path, found);
                "/".to_owned()
            } else {
                String::from_utf8_lossy(&fs::read(&path).unwrap()).into_owned()
            };
            found.push((name, shown));
        }
    }
    let root = file.directory.join("out");
    let mut found = Vec::new();
    walk(&root, &root, &mut found);
    found.sort();
    found
}

fn pairs(files: &[(&str, &str)]) -> Vec<(String, String)> {
    files
        .iter()
        .map(|&(name, data)| (name.to_owned(), data.to_owned()))
        .collect()
}

#[test]
fn an_entry_that_a_program_read_from_a_pipe_is_a_file() {
    for (archive, name) in [
        ("zip-pipe.zip", "-"),
        ("7z-pipe.7z", "dump.sql"),
        // 7-Zip stores no name here and gives the file that of the archive.
        ("7z-pipe-unnamed.zip", "7z-pipe-unnamed"),
        ("7z-pipe-unnamed.7z", "7z-pipe-unnamed"),
    ] {
        let file = on_disk(archive);
        assert_eq!(file.open().entries[0].kind, EntryKind::File, "{archive}");
        let report = extract_all(&file);
        assert!(report.is_complete(), "{archive}: {report:?}");
        assert_eq!(written(&file), pairs(&[(name, "sql\n")]), "{archive}");
    }
}

#[test]
fn a_real_pipe_is_left_out_and_the_report_is_not_complete() {
    let file = on_disk("bsdtar-real-pipe.7z");
    let report = extract_all(&file);
    assert_eq!(written(&file), pairs(&[("a.txt", "hello\n")]));
    assert_eq!(report.skipped.len(), 1);
    assert_eq!(report.skipped[0].path, "real-pipe");
    assert_eq!(report.skipped[0].reason, SkipReason::SpecialFile);
    assert!(report.is_whole() && !report.is_complete());
    assert_eq!((report.left_out(), report.finished()), (1, (1, 2)));
}

/// The formats say in different ways that an entry is no file, such as a
/// device in an NTFS volume, which has no Unix mode there. Whatever it is, it is
/// left out alone.
#[test]
fn an_entry_that_is_no_file_does_not_stop_the_others_in_any_format() {
    let entries = [
        EntryFixture::stored(b"odd", b""),
        EntryFixture::stored(b"a.txt", b"hello\n"),
    ];
    let file = TempArchive::new(&zip_fixture(&entries, b"").bytes);
    for (kind, mode, size, reason) in [
        (EntryKind::Special, None, 0, SkipReason::UnknownType),
        (
            EntryKind::Special,
            Some(0o010_644),
            0,
            SkipReason::SpecialFile,
        ),
        (
            EntryKind::Special,
            Some(0o020_666),
            0,
            SkipReason::SpecialFile,
        ),
        (
            EntryKind::Special,
            Some(0o060_660),
            0,
            SkipReason::SpecialFile,
        ),
        (
            EntryKind::Special,
            Some(0o140_755),
            0,
            SkipReason::SpecialFile,
        ),
        // A link whose target is not known, and a folder that has data.
        (EntryKind::Symlink, None, 0, SkipReason::UnknownType),
        (EntryKind::Directory, None, 5, SkipReason::UnknownType),
    ] {
        let mut snapshot = file.open();
        snapshot.entries[0].kind = kind;
        snapshot.entries[0].unix_mode = mode;
        snapshot.entries[0].size = size;
        let output = file.directory.join("out");
        let report = extract_archive(
            &snapshot,
            &ExtractionSelection::All,
            &output,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        let skipped: Vec<_> = report.skipped.iter().map(|output| output.reason).collect();
        assert_eq!(skipped, [reason], "{kind:?} {mode:?}");
        assert_eq!((report.left_out(), report.files_written), (1, 1));
        assert_eq!(written(&file), pairs(&[("a.txt", "hello\n")]));
        fs::remove_dir_all(&output).unwrap();
    }
}
