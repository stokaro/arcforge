//! Numbered byte splits (#84), made here from one of rars's fixture RAR
//! archives with `split_file`: a split opens from any part as the archive
//! its parts make, a missing, cut, swapped, duplicated or linked part is
//! refused, and splitting and joining check every length and hash.

use std::fs;
use std::path::{Path, PathBuf};

use super::super::{
    ArchiveError, CancellationToken, SplitProgress, join_parts, preview_entry, split_file,
};
use super::tests::{Scratch, fixture, names, open, sha256};

const SOURCE: &str = "rar50/m3_default.rar";

/// Split rars's fixture into three parts named `Notes.rar.001` on, and
/// return them.
fn three_parts(scratch: &Scratch, base: &str) -> Vec<PathBuf> {
    let input = scratch.0.join("input.rar");
    fs::copy(fixture(SOURCE), &input).unwrap();
    let size = fs::metadata(&input).unwrap().len();
    let report = split_file(
        &input,
        &scratch.0.join(base),
        size.div_ceil(3),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .expect("split the fixture");
    fs::remove_file(&input).unwrap();
    assert_eq!(report.written.len(), 3);
    assert_eq!(report.sha256, sha256(&fs::read(fixture(SOURCE)).unwrap()));
    report.written.iter().map(PathBuf::from).collect()
}

fn entry_names(path: &Path) -> Vec<String> {
    names(&open(path).unwrap())
        .into_iter()
        .map(str::to_owned)
        .collect()
}

#[test]
fn a_split_opens_from_any_part_as_the_archive_its_parts_make() {
    let scratch = Scratch::new();
    let parts = three_parts(&scratch, "Notes.rar");
    let names: Vec<_> = parts
        .iter()
        .map(|part| part.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["Notes.rar.001", "Notes.rar.002", "Notes.rar.003"]);
    let expected = entry_names(&fixture(SOURCE));
    for part in &parts {
        assert_eq!(entry_names(part), expected, "{}", part.display());
    }
    let original = open(&fixture(SOURCE)).unwrap();
    let joined = open(&parts[2]).unwrap();
    let cancel = CancellationToken::new();
    let limits = super::super::ArchiveLimits::default();
    assert_eq!(
        preview_entry(&joined, 0, &limits, &cancel).unwrap().bytes,
        preview_entry(&original, 0, &limits, &cancel).unwrap().bytes
    );
    // A split with no format name in it is found by its content.
    let bare = Scratch::new();
    let parts = three_parts(&bare, "Notes");
    assert_eq!(entry_names(&parts[0]), expected);
}

#[test]
fn a_missing_part_is_named() {
    let scratch = Scratch::new();
    let parts = three_parts(&scratch, "Notes.rar");
    fs::remove_file(&parts[1]).unwrap();
    for opened in [&parts[0], &parts[2]] {
        match open(opened) {
            Err(ArchiveError::MissingSidecar { reference, .. }) => {
                assert_eq!(reference, "Notes.rar.002", "{}", opened.display());
            }
            other => panic!("{}: {other:?}", opened.display()),
        }
    }
    let scratch = Scratch::new();
    let parts = three_parts(&scratch, "Notes.rar");
    fs::remove_file(&parts[0]).unwrap();
    match open(&parts[2]) {
        Err(ArchiveError::MissingSidecar { reference, .. }) => {
            assert_eq!(reference, "Notes.rar.001");
        }
        other => panic!("{other:?}"),
    }
}

/// Split rars's fixture into parts of `size` bytes named `Notes.rar.001`
/// on, and return them.
fn parts_of(scratch: &Scratch, size: u64) -> Vec<PathBuf> {
    let input = scratch.0.join("input.rar");
    fs::copy(fixture(SOURCE), &input).unwrap();
    let report = split_file(
        &input,
        &scratch.0.join("Notes.rar"),
        size,
        &CancellationToken::new(),
        &mut |_| {},
    )
    .expect("split the fixture");
    fs::remove_file(&input).unwrap();
    report.written.iter().map(PathBuf::from).collect()
}

/// Two parts missing together are a gap too, not the end of the split,
/// whichever part is opened (#84).
#[test]
fn several_missing_parts_in_a_row_are_a_gap() {
    let scratch = Scratch::new();
    let length = fs::metadata(fixture(SOURCE)).unwrap().len();
    let parts = parts_of(&scratch, length.div_ceil(7));
    assert_eq!(parts.len(), 7);
    for gone in &parts[3..6] {
        fs::remove_file(gone).unwrap();
    }
    for opened in [&parts[0], &parts[2], &parts[6]] {
        match open(opened) {
            Err(ArchiveError::MissingSidecar { reference, .. }) => {
                assert_eq!(reference, "Notes.rar.004", "{}", opened.display());
            }
            other => panic!("{}: {other:?}", opened.display()),
        }
    }
}

/// Past part 999 the numbers widen, as 7-Zip writes them: `.999`, then
/// `.1000`. Such a split is written, opened from any part and joined, and
/// a split numbered from `.0001` opens too (#84).
#[test]
fn part_numbers_past_999_widen_as_7_zip_writes_them() {
    let scratch = Scratch::new();
    let length = fs::metadata(fixture(SOURCE)).unwrap().len();
    let parts = parts_of(&scratch, length.div_ceil(1_002));
    assert!(parts.len() > 1_000, "{}", parts.len());
    let name = |index: usize| {
        parts[index]
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned()
    };
    assert_eq!(name(0), "Notes.rar.001");
    assert_eq!(name(998), "Notes.rar.999");
    assert_eq!(name(999), "Notes.rar.1000");
    let expected = entry_names(&parts[0]);
    for opened in [&parts[1], &parts[999], parts.last().unwrap()] {
        assert_eq!(entry_names(opened), expected, "{}", opened.display());
    }
    let joined = scratch.0.join("joined.rar");
    join_parts(
        &parts[1_000],
        &joined,
        None,
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(
        fs::read(&joined).unwrap(),
        fs::read(fixture(SOURCE)).unwrap()
    );

    // The same parts numbered from `.0001`.
    let other = Scratch::new();
    let renamed: Vec<PathBuf> = (1..=parts.len())
        .zip(&parts)
        .map(|(index, part)| {
            let to = other.0.join(format!("Notes.rar.{index:04}"));
            fs::copy(part, &to).unwrap();
            to
        })
        .collect();
    for opened in [&renamed[1], &renamed[999], renamed.last().unwrap()] {
        assert_eq!(entry_names(opened), expected, "{}", opened.display());
    }
}

#[test]
fn a_cut_swapped_or_duplicated_part_does_not_open() {
    let scratch = Scratch::new();
    let parts = three_parts(&scratch, "Notes.rar");
    let bytes = fs::read(&parts[1]).unwrap();
    fs::write(&parts[1], &bytes[..bytes.len() - 7]).unwrap();
    match open(&parts[0]) {
        Err(ArchiveError::InvalidArchive(message)) => {
            assert!(message.contains("part 2 (“Notes.rar.002”)"), "{message}");
        }
        other => panic!("{other:?}"),
    }
    // Swapped and duplicated parts have the right lengths, so the archive
    // they make is what fails, before anything is extracted.
    for damage in ["swapped", "duplicated"] {
        let scratch = Scratch::new();
        let parts = three_parts(&scratch, "Notes.rar");
        if damage == "swapped" {
            let first = fs::read(&parts[0]).unwrap();
            fs::copy(&parts[1], &parts[0]).unwrap();
            fs::write(&parts[1], first).unwrap();
        } else {
            fs::copy(&parts[0], &parts[1]).unwrap();
        }
        let opened = open(&parts[0]);
        let failed = match &opened {
            Err(_) => true,
            Ok(snapshot) => super::super::test_archive(
                snapshot,
                &std::collections::BTreeSet::new(),
                super::super::IntegrityMode::Test,
                &super::super::StreamLimits::user_started(),
                &CancellationToken::new(),
                &mut |_| {},
            )
            .map_or(true, |report| report.damaged > 0),
        };
        assert!(
            failed,
            "{damage}: {:?}",
            opened.map(|snapshot| snapshot.entries.len())
        );
    }
}

#[cfg(unix)]
#[test]
fn a_part_that_is_a_link_is_refused() {
    let scratch = Scratch::new();
    let parts = three_parts(&scratch, "Notes.rar");
    let elsewhere = scratch.0.join("elsewhere.bin");
    fs::rename(&parts[1], &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &parts[1]).unwrap();
    assert!(matches!(
        open(&parts[0]),
        Err(ArchiveError::SidecarDenied { .. })
    ));
}

#[test]
fn joining_checks_every_length_and_hash_and_never_replaces_a_file() {
    let scratch = Scratch::new();
    let parts = three_parts(&scratch, "Notes.rar");
    let joined = scratch.0.join("Joined.rar");
    let mut phases = Vec::new();
    let report = join_parts(
        &parts[1],
        &joined,
        None,
        &CancellationToken::new(),
        &mut |progress: SplitProgress| phases.push(progress.verifying),
    )
    .unwrap();
    assert_eq!(
        fs::read(&joined).unwrap(),
        fs::read(fixture(SOURCE)).unwrap()
    );
    assert_eq!(report.read.len(), 3);
    assert!(phases.contains(&false) && phases.contains(&true));
    let again = join_parts(
        &parts[0],
        &joined,
        None,
        &CancellationToken::new(),
        &mut |_| {},
    );
    assert!(matches!(again, Err(ArchiveError::DestinationExists(_))));
    // Cancelling leaves no output and no stage.
    let cancel = CancellationToken::new();
    let other = scratch.0.join("Other.rar");
    let canceled = join_parts(&parts[0], &other, None, &cancel, &mut |_| cancel.cancel());
    assert_eq!(canceled.unwrap_err(), ArchiveError::Cancelled);
    let mut left: Vec<_> = fs::read_dir(&scratch.0)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    assert_eq!(
        left,
        [
            "Joined.rar",
            "Notes.rar.001",
            "Notes.rar.002",
            "Notes.rar.003"
        ]
    );
}

#[test]
fn splitting_refuses_an_existing_part_and_leaves_nothing_on_cancel() {
    let scratch = Scratch::new();
    let input = scratch.0.join("input.rar");
    fs::copy(fixture(SOURCE), &input).unwrap();
    fs::write(scratch.0.join("input.rar.002"), b"kept").unwrap();
    let split = split_file(
        &input,
        &input,
        4_000,
        &CancellationToken::new(),
        &mut |_| {},
    );
    assert!(matches!(split, Err(ArchiveError::DestinationExists(_))));
    assert_eq!(fs::read(scratch.0.join("input.rar.002")).unwrap(), b"kept");
    fs::remove_file(scratch.0.join("input.rar.002")).unwrap();
    let cancel = CancellationToken::new();
    let split = split_file(&input, &input, 4_000, &cancel, &mut |_| cancel.cancel());
    assert_eq!(split.unwrap_err(), ArchiveError::Cancelled);
    assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 1);
    assert!(matches!(
        split_file(&input, &input, 0, &CancellationToken::new(), &mut |_| {}),
        Err(ArchiveError::Unsupported(_))
    ));
}

/// A file rewritten in place while it is split keeps its identity and
/// length; its modification and change times give it away, and no part is
/// written (#84).
#[test]
fn an_input_rewritten_in_place_while_it_is_split_writes_no_part() {
    use std::io::{Seek, SeekFrom, Write};
    let scratch = Scratch::new();
    let input = scratch.0.join("input.rar");
    fs::copy(fixture(SOURCE), &input).unwrap();
    let length = fs::metadata(&input).unwrap().len();
    let mut rewritten = false;
    let split = split_file(
        &input,
        &input,
        length.div_ceil(3),
        &CancellationToken::new(),
        &mut |_| {
            if !rewritten {
                rewritten = true;
                // Same length, same file, other bytes where the first part
                // was already read from: the parts would no longer make it.
                let mut file = fs::OpenOptions::new().write(true).open(&input).unwrap();
                file.seek(SeekFrom::Start(0)).unwrap();
                file.write_all(&[0x5a; 16]).unwrap();
                file.sync_all().unwrap();
            }
        },
    );
    assert_eq!(split.unwrap_err(), ArchiveError::SourceChanged);
    assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 1);
}
