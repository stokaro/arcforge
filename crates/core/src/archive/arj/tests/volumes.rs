//! Archives in volumes (#1050): sets that ARJ 3.10 wrote, and sets built
//! here with missing, foreign and damaged volumes.

use super::*;
use crate::archive::{ExtractionLimits, ExtractionSelection, plan_extraction};

const LARGE: &str = "d77cc2c4fdca52dfde73e100d320b0421c2f994f6b23ca8fe71bcb1aa3fc794e";
const PARTS: [&str; 3] = ["parts.arj", "parts.a01", "parts.a02"];

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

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

fn unlocked(snapshot: &ArchiveSnapshot) {
    let password = ArchivePassword::new("secret".into()).unwrap();
    snapshot
        .unlock_for_extraction(
            &password,
            None,
            &StreamLimits::user_started(),
            &CancellationToken::new(),
        )
        .unwrap();
}

/// A volume with `members`, of which `more` follow.
fn volume(name: &str, more: bool, members: &[Member]) -> Vec<u8> {
    let flags = if more { VOLUME } else { 0 };
    archive_with(main_named(name.as_bytes(), flags, b""), members)
}

/// The parts of `data` as ARJ splits it, `count` stored bytes in each.
fn split<'a>(name: &'a [u8], data: &'a [u8], count: usize) -> Vec<Member<'a>> {
    let parts = data.len().div_ceil(count);
    (0..parts)
        .map(|part| {
            let start = part * count;
            let end = data.len().min(start + count);
            let more = if part + 1 < parts { VOLUME } else { 0 };
            Member {
                flags: more | if part > 0 { CONTINUED } else { 0 },
                start: u32::try_from(start).unwrap(),
                ..Member::stored(name, &data[start..end])
            }
        })
        .collect()
}

#[test]
fn a_set_opens_from_any_of_its_volumes() {
    let folder = parts();
    let mut revision = None;
    for name in PARTS {
        let snapshot = open_in(&folder, name).unwrap();
        assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
        assert_eq!(
            names(&snapshot),
            ["text.txt", "large.bin", "noise.bin", "empty.dat"],
            "{name}"
        );
        let large = &snapshot.entries[1];
        let bytes = read(&snapshot, 1).unwrap();
        assert_eq!(digest(&bytes), LARGE);
        assert_eq!((large.size, large.compressed_size), (24_000, 24_000));
        assert_eq!(large.crc32, crc32fast::hash(&bytes));
        assert_eq!(
            detail(&snapshot, Some(1), "Volumes").as_deref(),
            Some("parts.arj, parts.a01, parts.a02")
        );
        assert_eq!(
            detail(&snapshot, Some(2), "Volumes").as_deref(),
            Some("parts.a02")
        );
        assert_eq!(
            detail(&snapshot, None, "Volumes").as_deref(),
            Some("parts.arj, parts.a01, parts.a02")
        );
        let properties = snapshot.session.metadata_properties(None);
        assert_eq!(properties.volume_count, Some(3));
        assert_eq!(
            snapshot.session.volume_files(),
            PARTS.map(|name| folder.path().join(name)),
            "{name}"
        );
        let report = test(&snapshot);
        assert_eq!(report.outcome, TestOutcome::Verified, "{report:?}");
        assert_eq!(report.bytes_verified, 5631 + 24_000 + 2056);
        // It is the same archive, whichever file was opened.
        let revision = revision.get_or_insert(snapshot.metadata_revision.clone());
        assert_eq!(*revision, snapshot.metadata_revision);
    }
}

#[test]
fn a_set_is_found_whatever_the_case_of_its_names() {
    let folder = copies(&[
        ("parts.arj", "PARTS.ARJ"),
        ("parts.a01", "Parts.a01"),
        ("parts.a02", "parts.A02"),
    ]);
    for name in ["PARTS.ARJ", "Parts.a01", "parts.A02"] {
        let snapshot = open_in(&folder, name).unwrap();
        assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
        assert_eq!(digest(&read(&snapshot, 1).unwrap()), LARGE);
    }
}

#[test]
fn a_set_with_a_password_is_read_with_it() {
    let names = ["locked.arj", "locked.a01", "locked.a02"];
    let folder = copies(&names.map(|name| (name, name)));
    let snapshot = open_in(&folder, "locked.a02").unwrap();
    assert_eq!(snapshot.password_status(), PasswordStatus::Missing);
    assert!(matches!(
        read(&snapshot, 2),
        Err(ArchiveError::PasswordRequired { .. })
    ));
    unlocked(&snapshot);
    assert_eq!(digest(&read(&snapshot, 2).unwrap()), LARGE);
    assert_eq!(test(&snapshot).outcome, TestOutcome::Verified);
}

#[test]
fn a_missing_volume_is_named_and_other_files_are_read() {
    for (missing, readable, reason) in [
        (
            "parts.arj",
            &["noise.bin", "empty.dat"][..],
            "the start of the file is in “parts.arj”, which is missing",
        ),
        (
            "parts.a01",
            &["text.txt", "noise.bin", "empty.dat"],
            "the file goes on in “parts.a01”, which is missing",
        ),
        (
            "parts.a02",
            &["text.txt"],
            "the file goes on in “parts.a02”, which is missing",
        ),
    ] {
        let folder = parts();
        std::fs::remove_file(folder.path().join(missing)).unwrap();
        for name in PARTS.into_iter().filter(|name| *name != missing) {
            let snapshot = match open_in(&folder, name) {
                Ok(snapshot) => snapshot,
                Err(error) => panic!("{name} without {missing}: {error}"),
            };
            assert!(
                snapshot.warnings[0].contains(&format!("“{missing}” is missing")),
                "{:?}",
                snapshot.warnings
            );
            let mut read_well = Vec::new();
            for file in &snapshot.entries {
                match read(&snapshot, file.id) {
                    Ok(_) => read_well.push(file.name.shown()),
                    Err(error) => {
                        assert_eq!(file.name.shown(), "large.bin");
                        // The size of the whole file is not known.
                        assert_eq!(file.container.size, None);
                        assert!(file.container.checksums.is_empty());
                        assert!(matches!(error, ArchiveError::Unsupported(_)), "{error:?}");
                    }
                }
            }
            assert_eq!(read_well, readable, "{name} without {missing}");
            assert!(
                snapshot
                    .entries
                    .iter()
                    .any(|file| file.warnings.iter().any(|text| text.contains(reason))),
                "{:?}",
                snapshot.entries
            );
            let report = test(&snapshot);
            assert_ne!(report.outcome, TestOutcome::Verified, "{report:?}");
            let plan = plan_extraction(
                &snapshot,
                &ExtractionSelection::All,
                &ExtractionLimits::default(),
                &CancellationToken::new(),
            );
            assert!(plan.is_ok(), "{plan:?}");
        }
    }
}

#[test]
fn a_volume_without_a_whole_file_asks_for_the_next_one() {
    for (name, missing, index) in [
        ("volume.arj", "volume.a01", "volume 2"),
        ("volume.a01", "volume.arj", "volume 1"),
    ] {
        let folder = copies(&[(name, name)]);
        let error = open_in(&folder, name).unwrap_err();
        assert!(
            matches!(
                &error,
                ArchiveError::MissingSidecar { kind, reference, .. }
                    if kind == index && reference == missing
            ),
            "{error:?}"
        );
    }
    let snapshot = direct("volume.a01");
    assert_eq!(names(&snapshot), ["three.txt"]);
    assert_eq!(read(&snapshot, 0).unwrap().len(), 16_893);
}

#[test]
fn a_volume_of_another_set_is_named_and_not_used() {
    let not_arj = b"Not an archive at all, but long enough to look at.";
    for (other, reason) in [
        (
            std::fs::read(fixture("locked.a01")).unwrap(),
            "does not go on in it",
        ),
        (
            std::fs::read(fixture("volume.a01")).unwrap(),
            "does not go on in it",
        ),
        (
            std::fs::read(fixture("method1.arj")).unwrap(),
            "does not go on in it",
        ),
        (not_arj.to_vec(), "does not start with the ARJ signature"),
        (Vec::new(), "is cut short"),
    ] {
        let folder = parts();
        folder.write("parts.a01", &other);
        let snapshot = open_in(&folder, "parts.arj").unwrap();
        assert!(
            snapshot.warnings[0].contains("“parts.a01” is not a volume of this set")
                && snapshot.warnings[0].contains(reason),
            "{:?}",
            snapshot.warnings
        );
        assert_eq!(
            names(&snapshot),
            [
                "text.txt",
                "large.bin",
                "large.bin",
                "noise.bin",
                "empty.dat"
            ]
        );
        assert!(read(&snapshot, 0).is_ok() && read(&snapshot, 3).is_ok());
        for id in [1, 2] {
            let error = read(&snapshot, id).unwrap_err().to_string();
            assert!(error.contains("which is not of this set"), "{error}");
        }
        // A file of another set is not moved or removed with this one.
        let files = snapshot.session.volume_files();
        assert_eq!(
            files,
            ["parts.arj", "parts.a02"].map(|name| folder.path().join(name))
        );
    }
    // The file that was opened decides which set it is.
    let folder = parts();
    folder.write("parts.arj", &std::fs::read(fixture("method1.arj")).unwrap());
    let snapshot = open_in(&folder, "parts.a01").unwrap();
    assert!(
        snapshot.warnings[0].contains("“parts.arj” is not a volume of this set")
            && snapshot.warnings[0].contains("the last volume"),
        "{:?}",
        snapshot.warnings
    );
    assert_eq!(names(&snapshot), ["large.bin", "noise.bin", "empty.dat"]);
}

#[test]
fn volumes_that_end_with_a_whole_file_belong_together_by_name() {
    let folder = Folder::new();
    let file = |name: &'static [u8]| Member::stored(name, name);
    folder.write("SET.ARJ", &volume("SET.ARJ", true, &[file(b"ONE")]));
    folder.write("SET.A01", &volume("SET.A01", true, &[file(b"TWO")]));
    folder.write("SET.A02", &volume("SET.A02", false, &[file(b"THREE")]));
    // A file of an older set, after the last volume.
    folder.write("SET.A03", &volume("SET.A03", false, &[file(b"OLD")]));
    for name in ["SET.ARJ", "SET.A01", "SET.A02"] {
        let snapshot = open_in(&folder, name).unwrap();
        assert_eq!(names(&snapshot), ["ONE", "TWO", "THREE"], "{name}");
        assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
    }
    // An archive in one file can have any name.
    let whole = folder.write("whole.a01", &archive(&[file(b"ALL")]));
    let snapshot = open_with(&whole, &ArchiveLimits::default()).unwrap();
    assert_eq!(names(&snapshot), ["ALL"]);
    assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
    assert!(snapshot.session.volume_files().is_empty());
}

#[test]
fn a_file_goes_on_through_more_than_99_volumes() {
    let data: Vec<u8> = (0..1040_u32).map(|n| (n * 7) as u8).collect();
    let parts = split(b"DATA", &data, 10);
    assert_eq!(parts.len(), 104);
    let folder = Folder::new();
    let name = |number: usize| match number {
        0 => "many.arj".to_owned(),
        1..=99 => format!("many.a{number:02}"),
        _ => format!("many.{number}"),
    };
    for (number, part) in parts.iter().enumerate() {
        let bytes = volume(
            &name(number),
            number + 1 < parts.len(),
            std::slice::from_ref(part),
        );
        folder.write(&name(number), &bytes);
    }
    for number in [0, 50, 99, 100, 103] {
        let snapshot = open_in(&folder, &name(number)).unwrap();
        assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
        assert_eq!(names(&snapshot), ["DATA"]);
        assert!(read(&snapshot, 0).unwrap() == data, "{number}");
    }
    // Many missing volumes make one line.
    for number in 2..=98 {
        std::fs::remove_file(folder.path().join(name(number))).unwrap();
    }
    folder.write(
        "many.a01",
        &volume("many.a01", true, &[Member::stored(b"WHOLE", b"1")]),
    );
    let snapshot = open_in(&folder, "many.a01").unwrap();
    assert!(
        snapshot
            .warnings
            .iter()
            .any(|text| text == "“many.a02” to “many.a98” are missing."),
        "{:?}",
        snapshot.warnings
    );
}

#[test]
fn a_damaged_part_is_named_and_other_files_are_read() {
    let folder = parts();
    let mut bytes = std::fs::read(fixture("parts.a01")).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 1;
    folder.write("parts.a01", &bytes);
    let snapshot = open_in(&folder, "parts.arj").unwrap();
    let error = read(&snapshot, 1).unwrap_err();
    assert!(invalid_archive(&error), "{error:?}");
    assert!(error.to_string().contains("“parts.a01”"), "{error}");
    let report = test(&snapshot);
    assert_eq!((report.damaged, report.bytes_verified), (1, 5631 + 2056));

    // Cut off inside its only file.
    folder.write("parts.a01", &bytes[..middle]);
    let snapshot = open_in(&folder, "parts.a02").unwrap();
    assert!(
        snapshot.warnings[0].contains("damaged: “parts.a01”"),
        "{:?}",
        snapshot.warnings
    );
    assert!(read(&snapshot, 0).is_ok());
    for id in [1, 2] {
        assert!(read(&snapshot, id).is_err(), "{id}");
    }
    assert!(read(&snapshot, 3).is_ok());
    assert_ne!(test(&snapshot).outcome, TestOutcome::Verified);
}

#[test]
fn a_preview_host_reads_one_volume_alone() {
    let folder = parts();
    let source = crate::archive::source::HostFile::from_open(
        folder.path().join("parts.arj"),
        std::fs::File::open(folder.path().join("parts.arj")).unwrap(),
        None,
        true,
    )
    .unwrap();
    let opened = crate::archive::arj::ArjProvider
        .open_lent(
            std::sync::Arc::new(source),
            &crate::archive::source::ReadMeter::default(),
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
fn parts_that_do_not_fit_are_not_joined() {
    let data = [b'x'; 60];
    let parts = split(b"DATA", &data, 20);
    let one = volume("set.arj", true, &parts[..1]);
    for (second, note) in [
        // The third part in the place of the second one.
        (parts[2].clone(), "a gap"),
        (parts[0].clone(), "the start again"),
        (
            Member {
                name: b"OTHER",
                ..parts[1].clone()
            },
            "another name",
        ),
        (
            Member {
                time: 1 << 21,
                ..parts[1].clone()
            },
            "another time",
        ),
    ] {
        let folder = Folder::new();
        folder.write("set.arj", &one);
        folder.write("set.a01", &volume("set.a01", false, &[second]));
        let path = folder.path().join("set.arj");
        let snapshot = open_with(&path, &ArchiveLimits::default())
            .unwrap_or_else(|error| panic!("{note}: {error}"));
        assert_eq!(names(&snapshot), ["DATA"], "{note}");
        assert!(read(&snapshot, 0).is_err(), "{note}");
        assert!(
            snapshot.warnings[0].contains("is not a volume of this set"),
            "{note}: {:?}",
            snapshot.warnings
        );
    }
    // A part that goes on and is not the last file of its volume.
    let folder = Folder::new();
    let lost = [parts[0].clone(), Member::stored(b"NEXT", b"1")];
    folder.write("set.arj", &volume("set.arj", true, &lost));
    folder.write(
        "set.a01",
        &volume("set.a01", false, &[Member::stored(b"END", b"2")]),
    );
    let snapshot = open_in(&folder, "set.arj").unwrap();
    assert_eq!(names(&snapshot), ["DATA", "NEXT", "END"]);
    assert!(read(&snapshot, 0).is_err());
    assert_eq!(read(&snapshot, 1).unwrap(), b"1");
    assert_eq!(read(&snapshot, 2).unwrap(), b"2");
}

#[test]
fn the_limits_count_for_all_volumes() {
    let folder = parts();
    // Two headers of files in the first volume, one in the second and three
    // in the last.
    for (count, opens) in [(5, false), (6, true)] {
        let limits = ArchiveLimits {
            max_entries: count,
            ..ArchiveLimits::default()
        };
        let result = open_with(&folder.path().join("parts.arj"), &limits);
        assert_eq!(result.is_ok(), opens, "{count}");
    }
}

#[test]
fn cancel_stops_inside_a_file_in_several_volumes() {
    let data = vec![7; 3 << 20];
    let parts = split(b"DATA", &data, 1 << 20);
    let folder = Folder::new();
    for (number, part) in parts.iter().enumerate() {
        let name = ["set.arj", "set.a01", "set.a02"][number];
        folder.write(name, &volume(name, number < 2, std::slice::from_ref(part)));
    }
    let snapshot = open_in(&folder, "set.arj").unwrap();
    cancel_inside(&snapshot, 0, (1 << 20) + 5);
}

#[test]
fn a_changed_volume_never_panics_or_hangs() {
    let original = std::fs::read(fixture("parts.a02")).unwrap();
    let headers = (0..320).chain(original.len() - 220..original.len());
    let folder = parts();
    for at in headers {
        for mask in [0x01, 0x80, 0xff] {
            let mut bytes = original.clone();
            bytes[at] ^= mask;
            folder.write("parts.a02", &bytes);
            for name in ["parts.arj", "parts.a02"] {
                let Ok(snapshot) = open_in(&folder, name) else {
                    continue;
                };
                for file in &snapshot.entries {
                    let _ = read(&snapshot, file.id);
                }
            }
        }
    }
}
