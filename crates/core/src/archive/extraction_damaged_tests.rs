//! Files with damaged data in an extraction. The archives are LHA files with
//! stored data, built here byte by byte.

use std::fs;
use std::path::Path;

use super::*;
use crate::archive::members::test_support::{Folder, leaves_out, open_with};
use crate::archive::{ArchiveLimits, ArchiveSnapshot};

/// A file of an LHA archive. A damaged one has the wrong CRC-16.
fn member(name: &str, data: &[u8], damaged: bool) -> Vec<u8> {
    let crc = data.iter().fold(0_u16, |crc, &byte| {
        (0..8).fold(crc ^ u16::from(byte), |crc, _| {
            if crc & 1 == 0 {
                crc >> 1
            } else {
                crc >> 1 ^ 0xa001
            }
        })
    });
    let size = u32::try_from(data.len()).unwrap().to_le_bytes();
    let mut header = b"-lh0-".to_vec();
    header.extend(size);
    header.extend(size);
    header.extend([0, 0, 0x21, 0x28, 0x20, 0]);
    header.push(u8::try_from(name.len()).unwrap());
    header.extend(name.as_bytes());
    header.extend((crc ^ u16::from(damaged)).to_le_bytes());
    let sum = header
        .iter()
        .fold(0_u8, |sum, &byte| sum.wrapping_add(byte));
    let length = u8::try_from(header.len()).unwrap();
    [&[length, sum], &header[..], data].concat()
}

pub(in crate::archive) fn open(
    folder: &Folder,
    members: &[(&str, &[u8], bool)],
) -> ArchiveSnapshot {
    let mut bytes: Vec<u8> = members
        .iter()
        .flat_map(|&(name, data, damaged)| member(name, data, damaged))
        .collect();
    bytes.push(0);
    open_with(
        &folder.write("source.lzh", &bytes),
        &ArchiveLimits::default(),
    )
    .unwrap()
}

fn into(output: &Path, snapshot: &ArchiveSnapshot, files: ConflictChoice) -> ExtractionReport {
    let options = ExtractionOptions {
        files,
        ..ExtractionOptions::default()
    };
    into_with(output, snapshot, options)
}

fn into_with(
    output: &Path,
    snapshot: &ArchiveSnapshot,
    options: ExtractionOptions,
) -> ExtractionReport {
    extract_archive_with(
        snapshot,
        &ExtractionSelection::All,
        output,
        &ExtractionOptions {
            placement: Placement::ExistingDirectory,
            ..options
        },
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap()
}

fn listed(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn a_damaged_file_is_left_out_and_the_others_are_extracted() {
    let folder = Folder::new();
    // More than one write of the decoder.
    let long = vec![b'x'; 3 << 20];
    let snapshot = open(
        &folder,
        &[
            ("first.txt", b"first", false),
            ("long.bin", &long, true),
            ("empty.txt", b"", false),
            ("short.txt", b"short", true),
            ("last.txt", b"last", false),
        ],
    );
    let report = leaves_out(&snapshot, &[1, 3]);
    assert_eq!(report.completed_entries, [0, 1, 2, 3, 4]);
    assert_eq!((report.files_written, report.bytes_written), (3, 9));
    let damage = report.damage.as_deref().unwrap();
    assert!(matches!(damage, ArchiveError::InvalidArchive(_)));
    // The same reason is given once.
    assert_eq!(report.warnings.len(), 1, "{:?}", report.warnings);
    assert!(
        report.warnings[0].ends_with(" The same is true of 1 more file."),
        "{:?}",
        report.warnings
    );
}

/// Also on a volume without owners, where the unfinished copy is beside the
/// file.
#[test]
fn a_damaged_file_replaces_nothing_and_leaves_no_copy() {
    replaces_nothing();
    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    {
        let _volume = tests::without_owners::WithoutOwners::everywhere();
        replaces_nothing();
    }
}

/// A file that gets its name when it is complete, as an exported message.
#[test]
fn a_damaged_whole_file_leaves_no_hidden_copy_and_takes_no_name() {
    let folder = Folder::new();
    let snapshot = open(
        &folder,
        &[
            ("a.txt", b"one", false),
            ("a.txt", b"two", true),
            ("a.txt", b"three", false),
        ],
    );
    for choice in [ConflictChoice::Replace, ConflictChoice::KeepBoth] {
        let output = folder.path().join(format!("{choice:?}"));
        fs::create_dir(&output).unwrap();
        fs::write(output.join("b.txt"), b"old").unwrap();
        let options = ExtractionOptions {
            files: choice,
            whole_files: true,
            ..ExtractionOptions::default()
        };
        let report = into_with(&output, &snapshot, options);
        assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
        assert_eq!((report.unread(), report.files_written), (1, 2));
        let mut expected = report.outputs.clone();
        expected.push("b.txt".into());
        expected.sort();
        assert_eq!(listed(&output), expected);
    }
}

/// A name that was changed for a damaged file is not one of the new names,
/// and the number that its name got on the disk is free again.
#[test]
fn a_damaged_file_has_no_new_name() {
    let folder = Folder::new();
    let members: [(&str, &[u8], bool); 3] = [
        ("a.txt", b"one", false),
        ("a.txt", b"two", true),
        ("a.txt", b"three", false),
    ];
    let snapshot = open(&folder, &members);
    let output = folder.path().join("new");
    let report = extract_archive(
        &snapshot,
        &ExtractionSelection::All,
        &output,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    let [last] = &report.changed_names[..] else {
        panic!("{report:?}")
    };
    assert_eq!((last.entry_id, &*last.path), (Some(2), "a.txt"));
    assert_eq!(report.outputs, ["a.txt".to_owned(), last.written.clone()]);
    assert_eq!(listed(&output), {
        let mut names = report.outputs.clone();
        names.sort();
        names
    });

    // Another file has the name here, and the damaged one got a number.
    let snapshot = open(&folder, &members[1..2]);
    let output = folder.path().join("there");
    fs::create_dir(&output).unwrap();
    fs::write(output.join("a.txt"), b"old").unwrap();
    let report = into(&output, &snapshot, ConflictChoice::KeepBoth);
    assert_eq!(report.unread(), 1, "{report:?}");
    assert!(report.changed_names.is_empty() && report.kept_both.is_empty());
    assert_eq!(listed(&output), ["a.txt"]);
    let plan = plan_extraction(
        &snapshot,
        &ExtractionSelection::All,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let options = ExtractionOptions::default();
    let homes = StageHomes::new(&output);
    let mut placer = Placer::new(&plan, &options, &snapshot, None, homes, false);
    let file = File::from_std(fs::File::open(output.join("a.txt")).unwrap());
    let numbered = "a (2).txt";
    let key = placer.rules.key(numbered);
    placer.reserved.insert(key.clone());
    placer.give_back(numbered, &file, false);
    assert!(placer.reserved.contains(&key), "it was not numbered");
    placer.give_back(numbered, &file, true);
    assert!(!placer.reserved.contains(&key));
}

fn replaces_nothing() {
    let folder = Folder::new();
    let snapshot = open(
        &folder,
        &[("a.txt", b"new", true), ("b.txt", b"new", false)],
    );
    for choice in [ConflictChoice::Replace, ConflictChoice::KeepBoth] {
        let output = folder.path().join(format!("{choice:?}"));
        fs::create_dir(&output).unwrap();
        for name in ["a.txt", "b.txt"] {
            fs::write(output.join(name), b"old").unwrap();
        }
        let report = into(&output, &snapshot, choice);
        assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
        assert_eq!((report.unread(), report.files_written), (1, 1));
        assert!(report.incomplete.is_none());
        assert_eq!(fs::read(output.join("a.txt")).unwrap(), b"old");
        // The second copy has a name that depends on the system.
        let mut expected = vec!["a.txt".to_owned(), "b.txt".to_owned()];
        if choice == ConflictChoice::KeepBoth {
            expected.push(report.outputs[0].clone());
            expected.sort();
        }
        assert_eq!(listed(&output), expected);
        let replaced: Vec<_> = report.replaced.iter().map(|item| item.entry_id).collect();
        let kept: Vec<_> = report.kept_both.iter().map(|item| item.entry_id).collect();
        if choice == ConflictChoice::Replace {
            assert_eq!((replaced, kept.len()), (vec![1], 0));
        } else {
            assert_eq!((replaced.len(), kept), (0, vec![Some(1)]));
        }
    }
}

/// Cancel while the damaged file is written is a cancel, not damage.
#[test]
fn cancel_still_stops_an_extraction_with_damage() {
    let folder = Folder::new();
    let long = vec![b'x'; 3 << 20];
    let snapshot = open(
        &folder,
        &[
            ("damaged.txt", b"x", true),
            ("long.bin", &long, true),
            ("last.txt", b"last", false),
        ],
    );
    let token = CancellationToken::new();
    let report = extract_archive(
        &snapshot,
        &ExtractionSelection::All,
        &folder.path().join("out"),
        &ExtractionLimits::default(),
        &token,
        &mut |progress| {
            if progress.bytes_written > 0 && progress.current_entry == Some(1) {
                token.cancel();
            }
        },
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Cancelled);
    assert_eq!(report.incomplete.unwrap().entry_id, 1);
    // What was left out before is still named.
    assert_eq!(report.skipped.len(), 1);
    assert_eq!(report.warnings.len(), 1, "{:?}", report.warnings);
}

/// An archive can have thousands of damaged files, each for its own reason.
#[test]
fn the_reasons_of_many_damaged_files_are_limited() {
    let mut reasons = damaged::Reasons::default();
    for number in 0..15 {
        reasons.add(&format!("reason {number}"), &format!("{number}.txt"));
        reasons.add("reason 0", "again.txt");
    }
    let notes = reasons.notes("is gone", "are gone", "Look there.");
    assert_eq!(notes.len(), 11);
    assert_eq!(
        notes[0],
        "“0.txt” is gone: reason 0. The same is true of 15 more files."
    );
    assert_eq!(
        notes[10],
        "5 more files are gone for other reasons. Look there."
    );
}
