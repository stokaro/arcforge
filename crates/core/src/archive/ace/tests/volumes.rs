//! Archives in volumes: sets of a script that ACE 2.0 and acefile read, and
//! sets built here with missing, foreign and damaged volumes.

use std::sync::Arc;

use super::*;
use crate::archive::registry::ArchiveProvider;
use crate::archive::source::{HostFile, ReadMeter};

const PARTS: [&str; 3] = ["parts.ace", "parts.c00", "parts.c01"];
const FILES: [&str; 3] = ["SMALL.TXT", "LARGE.TXT", "LAST.TXT"];

/// Copies of fixtures in a folder, each with its new name.
fn copies(files: &[(&str, &str)]) -> Folder {
    let folder = Folder::new();
    for (source, name) in files {
        folder.write(name, &std::fs::read(fixture(source)).unwrap());
    }
    folder
}

fn parts() -> Folder {
    copies(&PARTS.map(|name| (name, name)))
}

fn open_in(folder: &Folder, name: &str) -> Result<ArchiveSnapshot, ArchiveError> {
    open_with(&folder.path().join(name), &ArchiveLimits::default())
}

#[test]
fn a_set_opens_from_any_of_its_volumes() {
    let folder = parts();
    let mut revision = None;
    for name in PARTS {
        let snapshot = open_in(&folder, name).unwrap();
        assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
        assert_eq!(names(&snapshot), FILES, "{name}");
        matches_manifest(&snapshot, "parts.ace");
        let volumes = |id| detail(&snapshot, id, "Volumes");
        assert_eq!(
            volumes(None).as_deref(),
            Some("parts.ace, parts.c00, parts.c01")
        );
        assert_eq!(volumes(Some(1)), volumes(None));
        assert_eq!(volumes(Some(2)).as_deref(), Some("parts.c01"));
        let properties = snapshot.session.metadata_properties(None);
        assert_eq!(properties.volume_count, Some(3));
        assert_eq!(
            snapshot.session.volume_files(),
            PARTS.map(|name| folder.path().join(name)),
            "{name}"
        );
        assert_eq!(test(&snapshot).outcome, TestOutcome::Verified);
        // It is the same archive, whichever file was opened.
        let revision = revision.get_or_insert(snapshot.metadata_revision.clone());
        assert_eq!(*revision, snapshot.metadata_revision);
    }
}

#[test]
fn a_set_is_found_whatever_the_case_of_its_names() {
    let folder = copies(&[
        ("parts.ace", "PARTS.ACE"),
        ("parts.c00", "Parts.c00"),
        ("parts.c01", "parts.C01"),
    ]);
    for name in ["PARTS.ACE", "Parts.c00", "parts.C01"] {
        let snapshot = open_in(&folder, name).unwrap();
        assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
        matches_manifest(&snapshot, "parts.ace");
    }
}

#[test]
fn a_file_with_a_password_goes_on_in_the_next_volumes() {
    let names = ["safe.ace", "safe.c00", "safe.c01"];
    let folder = copies(&names.map(|name| (name, name)));
    let snapshot = open_in(&folder, "safe.c01").unwrap();
    assert_eq!(snapshot.password_status(), PasswordStatus::Missing);
    assert!(matches!(
        read(&snapshot, 1),
        Err(ArchiveError::PasswordRequired { .. })
    ));
    unlocked(&snapshot, "secret").unwrap();
    matches_manifest(&snapshot, "safe.ace");
    assert_eq!(test(&snapshot).outcome, TestOutcome::Verified);
}

#[test]
fn a_missing_volume_is_named_and_other_files_are_read() {
    for (missing, readable) in [
        ("parts.ace", &["LAST.TXT"][..]),
        ("parts.c00", &["SMALL.TXT", "LAST.TXT"]),
        ("parts.c01", &["SMALL.TXT"]),
    ] {
        let folder = parts();
        std::fs::remove_file(folder.path().join(missing)).unwrap();
        for name in PARTS.into_iter().filter(|&name| name != missing) {
            let snapshot = open_in(&folder, name).unwrap();
            assert!(
                snapshot
                    .warnings
                    .iter()
                    .any(|warning| warning.contains(missing)),
                "{missing}: {:?}",
                snapshot.warnings
            );
            for entry in &snapshot.entries {
                let name = entry.name.shown();
                let result = read(&snapshot, entry.id);
                assert_eq!(result.is_ok(), readable.contains(&&*name), "{name}");
                if let Err(error) = result {
                    assert!(error.to_string().contains(missing), "{error}");
                }
            }
            assert_ne!(test(&snapshot).outcome, TestOutcome::Verified);
        }
    }
}

#[test]
fn a_volume_without_a_whole_file_asks_for_the_missing_one() {
    let folder = copies(&[("parts.c00", "parts.c00")]);
    let error = open_in(&folder, "parts.c00").unwrap_err();
    assert!(
        matches!(
            &error,
            ArchiveError::MissingSidecar { kind, reference, .. }
                if kind == "volume 1" && reference == "parts.ace"
        ),
        "{error:?}"
    );
}

/// A volume that says another number than its name does is not used.
#[test]
fn a_volume_of_another_set_is_named_and_not_used() {
    let folder = copies(&[
        ("parts.ace", "parts.ace"),
        ("parts.c01", "parts.c00"),
        ("parts.c01", "parts.c01"),
    ]);
    let snapshot = open_in(&folder, "parts.ace").unwrap();
    assert!(
        snapshot
            .warnings
            .iter()
            .any(|warning| warning.contains("parts.c00") && warning.contains("number 3")),
        "{:?}",
        snapshot.warnings
    );
    assert!(read(&snapshot, 0).is_ok());
    // An archive that is no volume.
    let folder = copies(&[("parts.ace", "parts.ace"), ("solid.ace", "parts.c00")]);
    let snapshot = open_in(&folder, "parts.ace").unwrap();
    assert!(
        snapshot
            .warnings
            .iter()
            .any(|warning| warning.contains("an archive of its own")),
        "{:?}",
        snapshot.warnings
    );
}

/// The files of a solid archive go on needing the ones before them, in
/// whatever volume those are.
#[test]
fn a_solid_file_after_a_missing_volume_says_what_is_wrong() {
    let solid = |member: Member<'static>, flags| Member {
        flags: SOLID | flags,
        ..member
    };
    let first = solid(Member::stored(b"A", b"aaaa"), 0);
    let mut start = solid(Member::stored(b"B", b"bb"), AFTER);
    start.size = 4;
    let mut end = solid(Member::stored(b"B", b"bb"), BEFORE);
    (end.size, end.crc) = (4, crc32(b"bbbb"));
    let last = solid(Member::stored(b"C", b"cccc"), 0);
    let folder = Folder::new();
    let volume = |number| main_header(VOLUME | SOLID, number);
    folder.write("set.ace", &archive_with(volume(0), &[first, start]));
    folder.write("set.c00", &archive_with(volume(1), &[end, last]));
    let snapshot = open_in(&folder, "set.ace").unwrap();
    let read_all = |snapshot: &ArchiveSnapshot| -> Vec<_> {
        let ids = snapshot.entries.iter().map(|entry| entry.id);
        ids.map(|id| read(snapshot, id)).collect()
    };
    let all: Result<Vec<_>, _> = read_all(&snapshot).into_iter().collect();
    assert_eq!(
        all.unwrap(),
        [b"aaaa".to_vec(), b"bbbb".to_vec(), b"cccc".to_vec()]
    );
    std::fs::remove_file(folder.path().join("set.ace")).unwrap();
    let snapshot = open_in(&folder, "set.c00").unwrap();
    let results = read_all(&snapshot);
    assert!(
        results[0]
            .as_ref()
            .unwrap_err()
            .to_string()
            .contains("set.ace")
    );
    // This one repeats nothing, and its CRC-32 says that it is right.
    assert_eq!(results[1].as_ref().unwrap(), b"cccc");
}

/// ACE counts `.c00` to `.c99` and goes on with `.100`. The number in a
/// header has 8 bits.
#[test]
fn a_file_goes_on_through_more_than_256_volumes() {
    let data: Vec<u8> = (0..300_u16).map(|at| (at % 251) as u8).collect();
    let folder = Folder::new();
    for (number, part) in data.chunks(1).enumerate() {
        let member = Member {
            size: data.len() as u64,
            crc: crc32(&data[..=number]),
            flags: if number > 0 { BEFORE } else { 0 }
                | if number + 1 < data.len() { AFTER } else { 0 },
            ..Member::stored(b"LONG.BIN", part)
        };
        let name = match number {
            0 => "long.ace".to_owned(),
            1..=100 => format!("long.c{:02}", number - 1),
            _ => format!("long.{}", number - 1),
        };
        folder.write(
            &name,
            &archive_with(main_header(VOLUME, number as u8), &[member]),
        );
    }
    for name in ["long.ace", "long.c99", "long.100", "long.298"] {
        let snapshot = open_in(&folder, name).unwrap();
        assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
        assert_eq!(snapshot.session.volume_files().len(), 300);
        assert_eq!(read(&snapshot, 0).unwrap(), data, "{name}");
    }
}

#[test]
fn a_preview_host_reads_one_volume_alone() {
    let folder = parts();
    let path = folder.path().join("parts.ace");
    let file = std::fs::File::open(&path).unwrap();
    let source = HostFile::from_open(path, file, None, true).unwrap();
    let opened = crate::archive::ace::AceProvider
        .open_lent(
            Arc::new(source),
            &ReadMeter::default(),
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &CancellationToken::new(),
            None,
            &OpenProgressSink::default(),
        )
        .unwrap();
    let warnings = &opened.contents.warnings;
    assert!(
        warnings[0].contains("the others are not read here"),
        "{warnings:?}"
    );
    assert_eq!(opened.contents.entries.len(), 2);
    let refused = &opened.contents.entries[1].warnings[0];
    assert!(refused.contains("another volume"), "{refused}");
}

#[test]
fn cancel_stops_inside_a_file_in_several_volumes() {
    let data = vec![b'a'; 4 << 20];
    let folder = Folder::new();
    for (number, part) in data.chunks(2 << 20).enumerate() {
        let member = Member {
            size: data.len() as u64,
            crc: crc32(&data),
            flags: if number > 0 { BEFORE } else { AFTER },
            ..Member::stored(b"LONG.BIN", part)
        };
        let main = main_header(VOLUME, number as u8);
        folder.write(
            ["long.ace", "long.c00"][number],
            &archive_with(main, &[member]),
        );
    }
    let snapshot = open_in(&folder, "long.ace").unwrap();
    cancel_inside(&snapshot, 0, 3 << 20);
}
