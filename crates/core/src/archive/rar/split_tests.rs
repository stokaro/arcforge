//! Numbered byte splits (#84), made here from one of rars's fixture RAR
//! archives with `split_file`: a split opens from any part as the archive
//! its parts make, a missing, cut, swapped, duplicated or linked part is
//! refused, and splitting and joining check every length and hash.

use std::fs;
use std::path::{Path, PathBuf};

use super::super::{
    ArchiveError, CancellationToken, WorkPhase, WorkProgressSink, join_parts, preview_entry,
    split_file,
};
use super::tests::{Scratch, fixture, names, open, sha256};

const SOURCE: &str = "rar50/m3_default.rar";

/// Split rars's fixture into three parts named `Notes.rar.001` on, and
/// return them.
fn three_parts(scratch: &Scratch, base: impl AsRef<Path>) -> Vec<PathBuf> {
    let input = scratch.0.join("input.rar");
    fs::copy(fixture(SOURCE), &input).unwrap();
    let size = fs::metadata(&input).unwrap().len();
    let report = split_file(
        &input,
        &scratch.0.join(base),
        size.div_ceil(3),
        &CancellationToken::new(),
        &WorkProgressSink::default(),
    )
    .expect("split the fixture");
    fs::remove_file(&input).unwrap();
    assert_eq!(report.written.len(), 3);
    assert_eq!(report.sha256, sha256(&fs::read(fixture(SOURCE)).unwrap()));
    report.written.iter().map(PathBuf::from).collect()
}

/// Open `path` as `choice`, as `--open-as` does.
fn open_as(path: &Path, choice: &str) -> Result<super::super::ArchiveSnapshot, ArchiveError> {
    use super::super::source::{OpenRequest, TraversalBudget, TraversalLimits};
    let policy = super::super::FilenamePolicy::default();
    let limits = super::super::ArchiveLimits::default();
    let budget = TraversalBudget::new(TraversalLimits::default(), &CancellationToken::new());
    let mut request = OpenRequest::new(&policy, &limits, &budget);
    request.open_as = Some(choice);
    super::super::builtin_registry().open_request(path, &request)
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

/// A part whose name is not UTF-8, as Linux allows, is named in the error
/// as the file system has it, and a file chosen for that name is used.
#[cfg(target_os = "linux")]
#[test]
fn a_missing_part_whose_name_is_not_utf8_can_be_chosen() {
    use super::super::source::{
        OpenRequest, SidecarPolicy, SidecarReference, TraversalBudget, TraversalLimits,
    };
    use super::super::{OpenFailure, diagnose_open};
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt as _;

    let scratch = Scratch::new();
    let base = OsStr::from_bytes(b"Notes-\xff.rar");
    // The report has the parts' native names, and its JSON their bytes.
    let parts = three_parts(&scratch, base);
    for (index, part) in parts.iter().enumerate() {
        let mut name = base.to_owned();
        name.push(format!(".{:03}", index + 1));
        assert_eq!(part, &scratch.0.join(name));
        assert!(part.is_file());
    }
    let input = scratch.0.join("again.rar");
    fs::copy(fixture(SOURCE), &input).unwrap();
    let report = split_file(
        &input,
        &scratch.0.join(OsStr::from_bytes(b"again-\xfe.rar")),
        1 << 20,
        &CancellationToken::new(),
        &WorkProgressSink::default(),
    )
    .unwrap();
    let json = serde_json::to_value(&report).unwrap();
    let written = &json["written"][0];
    assert_eq!(written["native_path"]["encoding"], "unix-bytes");
    let hex: String = report.written[0]
        .as_os_str()
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert!(hex.contains("616761696e2dfe2e7261722e303031"), "{hex}");
    assert_eq!(written["native_path"]["hex"], hex);
    assert!(
        written["display_path"]
            .as_str()
            .unwrap()
            .ends_with("again-\u{fffd}.rar.001"),
        "{json}"
    );
    assert_eq!(
        json["read"][0]["display_path"],
        input.to_string_lossy().as_ref()
    );
    let moved = scratch.0.join("moved.bin");
    fs::rename(&parts[1], &moved).unwrap();
    let error = open(&parts[0]).unwrap_err();
    let ArchiveError::MissingSidecar {
        reference, native, ..
    } = &error
    else {
        panic!("{error:?}");
    };
    assert_eq!(native.as_os_str(), parts[1].file_name().unwrap());
    assert_eq!(reference, "Notes-\u{fffd}.rar.002");
    let OpenFailure::MissingSidecar {
        native: diagnosed, ..
    } = diagnose_open(&parts[0], &error).failure
    else {
        panic!("{error:?}");
    };
    assert_eq!(&diagnosed, &**native);

    let mut sidecars = SidecarPolicy::siblings_of(&parts[0]);
    sidecars.approve(&SidecarReference::Derived(diagnosed), moved);
    let policy = super::super::FilenamePolicy::default();
    let limits = super::super::ArchiveLimits::default();
    let budget = TraversalBudget::new(TraversalLimits::default(), &CancellationToken::new());
    let mut request = OpenRequest::new(&policy, &limits, &budget);
    request.sidecars = Some(&sidecars);
    let snapshot = super::super::builtin_registry()
        .open_request(&parts[0], &request)
        .unwrap();
    assert_eq!(names(&snapshot), names(&open(&fixture(SOURCE)).unwrap()));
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
        &WorkProgressSink::default(),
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

/// A split flushes every part before publishing any, with one full flush
/// for the whole split rather than one per part, which on macOS costs a
/// drive cache flush each: a thousand 4 KiB parts took 6 to 10 seconds
/// that way and 1.3 seconds this way (#84).
#[test]
fn a_split_of_many_parts_asks_for_one_full_flush() {
    let scratch = Scratch::new();
    let input = scratch.0.join("input.bin");
    let bytes: Vec<u8> = (0..64 * 1024_u32)
        .map(|index| (index.wrapping_mul(2_654_435_761) >> 24) as u8)
        .collect();
    fs::write(&input, &bytes).unwrap();
    let before = crate::durable::FULL_SYNCS.with(std::cell::Cell::get);
    let report = split_file(
        &input,
        &scratch.0.join("parts.bin"),
        512,
        &CancellationToken::new(),
        &WorkProgressSink::default(),
    )
    .unwrap();
    let after = crate::durable::FULL_SYNCS.with(std::cell::Cell::get);
    assert_eq!(report.written.len(), 128);
    // The parts, and on Unix the folder once they are published; on
    // Windows `sync_parent` flushes no folder, which std cannot do there.
    assert_eq!(after - before, if cfg!(unix) { 2 } else { 1 });
    let mut joined = Vec::new();
    for part in &report.written {
        joined.extend(fs::read(part).unwrap());
    }
    assert_eq!(joined, bytes);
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
        &WorkProgressSink::default(),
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

/// A file only named like a split's part is read for what it is: an
/// archive whose own error is a password keeps that error, not a missing
/// part's, and a real archive beside an unrelated file of the next number
/// opens, offering the joined parts for Open As when they exist (#84).
#[test]
fn a_file_named_like_a_part_keeps_its_own_reading_and_errors() {
    use super::super::source::SPLIT_CHOICE;
    // Encrypted headers: the password is what the archive needs.
    let scratch = Scratch::new();
    let notes = scratch.0.join("notes.123");
    fs::copy(fixture("rar50/header_encrypted.rar"), &notes).unwrap();
    assert!(
        matches!(open(&notes), Err(ArchiveError::PasswordRequired { .. })),
        "{:?}",
        open(&notes)
    );

    // A real archive as part 1, with an unrelated, longer file as part 2.
    let scratch = Scratch::new();
    let scan = scratch.0.join("scan.001");
    fs::copy(fixture(SOURCE), &scan).unwrap();
    fs::write(scratch.0.join("scan.002"), vec![b'x'; 20_000]).unwrap();
    let snapshot = open(&scan).unwrap();
    assert_eq!(names(&snapshot), names(&open(&fixture(SOURCE)).unwrap()));

    // With a shorter part 2 the parts join, and RAR reads the same archive
    // from them, with the other file's bytes after it: the archive ends
    // inside part 1, so the file opens alone and editable, and Open As
    // offers the joined parts, which would copy the other file and drop
    // Save.
    fs::write(scratch.0.join("scan.002"), b"unrelated").unwrap();
    let ids = |snapshot: &super::super::ArchiveSnapshot| {
        let layer = snapshot.location.as_ref().unwrap().current().unwrap();
        (
            layer.interpretation.id.clone(),
            layer
                .alternatives
                .iter()
                .map(|alternative| alternative.id.clone())
                .collect::<Vec<_>>(),
        )
    };
    let alone = open(&scan).unwrap();
    assert_eq!(ids(&alone), ("rar@0".into(), vec![SPLIT_CHOICE.into()]));
    assert!(
        alone
            .capabilities()
            .supports(super::super::ArchiveCapability::ReplaceArchive)
    );
    let joined = open_as(&scan, SPLIT_CHOICE).unwrap();
    assert_eq!(names(&alone), names(&joined));
    assert_eq!(ids(&joined), ("split:rar@0".into(), vec!["rar@0".into()]));
    assert!(joined.capabilities().save_as_only.is_some());
    assert_eq!(ids(&open_as(&scan, "rar@0").unwrap()), ids(&alone));
}

/// `--open-as` chooses between the parts joined and the file alone: `split`
/// or a `split:` ID reads the parts, any other choice the file alone, and
/// reopening a joined split keeps reading the parts (#84).
#[test]
fn open_as_chooses_the_joined_parts_or_the_file_alone() {
    use super::super::revalidate_archive;
    let scratch = Scratch::new();
    let parts = three_parts(&scratch, "Notes.rar");
    let joined = open(&parts[0]).unwrap();
    let layer = joined.location.as_ref().unwrap().current().unwrap();
    assert!(
        layer.interpretation.id.starts_with("split:rar"),
        "{layer:?}"
    );
    let id = layer.interpretation.id.clone();
    for choice in ["split", "SPLIT", id.as_str()] {
        let snapshot =
            open_as(&parts[0], choice).unwrap_or_else(|error| panic!("{choice}: {error}"));
        assert_eq!(names(&snapshot), names(&joined), "{choice}");
    }
    // The first part alone is a RAR archive cut short.
    let alone = open_as(&parts[0], "rar");
    assert!(alone.is_err(), "{alone:?}");
    let reopened = revalidate_archive(
        &joined,
        &super::super::ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(reopened.metadata_revision, joined.metadata_revision);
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
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = {
        let seen = std::sync::Arc::clone(&seen);
        WorkProgressSink::new(move |sample| seen.lock().unwrap().push(sample))
    };
    let report = join_parts(&parts[1], &joined, None, &CancellationToken::new(), &sink).unwrap();
    assert_eq!(
        fs::read(&joined).unwrap(),
        fs::read(fixture(SOURCE)).unwrap()
    );
    assert_eq!(report.read.len(), 3);
    // The three parts are read into the file, which is then read back;
    // the sink passes a phase's first report at once.
    let seen = seen.lock().unwrap();
    let phases: Vec<_> = seen.iter().map(|sample| sample.phase).collect();
    let checking = phases
        .iter()
        .position(|phase| *phase == WorkPhase::CheckingWritten)
        .unwrap();
    assert!(checking > 0, "{phases:?}");
    assert!(
        phases[..checking]
            .iter()
            .all(|phase| *phase == WorkPhase::Writing)
    );
    assert!(
        seen[..checking]
            .iter()
            .all(|sample| sample.total == 3 && sample.done <= 3 && sample.bytes <= report.bytes)
    );
    assert!(
        seen[checking..]
            .iter()
            .all(|sample| sample.phase == WorkPhase::CheckingWritten
                && sample.total == 1
                && sample.bytes <= report.bytes)
    );
    drop(seen);
    let again = join_parts(
        &parts[0],
        &joined,
        None,
        &CancellationToken::new(),
        &WorkProgressSink::default(),
    );
    assert!(matches!(again, Err(ArchiveError::DestinationExists(_))));
    // Cancelling leaves no output and no stage.
    let cancel = CancellationToken::new();
    let other = scratch.0.join("Other.rar");
    let canceling = {
        let cancel = cancel.clone();
        WorkProgressSink::new(move |_| cancel.cancel())
    };
    let canceled = join_parts(&parts[0], &other, None, &cancel, &canceling);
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
        &WorkProgressSink::default(),
    );
    assert!(matches!(split, Err(ArchiveError::DestinationExists(_))));
    assert_eq!(fs::read(scratch.0.join("input.rar.002")).unwrap(), b"kept");
    fs::remove_file(scratch.0.join("input.rar.002")).unwrap();
    let cancel = CancellationToken::new();
    let canceling = {
        let cancel = cancel.clone();
        WorkProgressSink::new(move |_| cancel.cancel())
    };
    let split = split_file(&input, &input, 4_000, &cancel, &canceling);
    assert_eq!(split.unwrap_err(), ArchiveError::Cancelled);
    assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 1);
    assert!(matches!(
        split_file(
            &input,
            &input,
            0,
            &CancellationToken::new(),
            &WorkProgressSink::default()
        ),
        Err(ArchiveError::Unsupported(_))
    ));
}

/// A split's parts and a joined file have no size limit, so each keeps the
/// free-space reserve of its volume, as a ZIP stage does. Room for the
/// whole file passes the check before writing; once the volume has no more
/// than its reserve free, the next check stops the write, at the next part
/// of a split or within 32 MiB of one file, and nothing is left (#84).
#[test]
fn splitting_and_joining_keep_the_free_space_reserve_and_leave_nothing() {
    use super::super::free_space::{CHECK_INTERVAL, FREE_SPACE_RESERVE, test_space};
    let scratch = Scratch::new();
    let input = scratch.0.join("small.bin");
    fs::write(&input, [0x5a; 3_000]).unwrap();
    // A joined file past one check interval, so it is checked again while
    // it is written. Its parts are written here, without a check.
    let parts_folder = scratch.0.join("parts");
    fs::create_dir(&parts_folder).unwrap();
    let part = vec![0x5a; (CHECK_INTERVAL / 2 + 1024 * 1024) as usize];
    let parts: Vec<PathBuf> = (1..=3)
        .map(|index| {
            let path = parts_folder.join(format!("big.bin.{index:03}"));
            fs::write(&path, &part).unwrap();
            path
        })
        .collect();
    let output = scratch.0.join("out");
    fs::create_dir(&output).unwrap();
    // The volume fills once the first bytes are written.
    let filling = || {
        WorkProgressSink::new(|sample| {
            if sample.phase == WorkPhase::Writing && sample.bytes > 0 {
                test_space::replace(FREE_SPACE_RESERVE);
            }
        })
    };
    let room = FREE_SPACE_RESERVE + 4 * part.len() as u64;
    let _space = test_space::set(room);
    let split = split_file(
        &input,
        &output.join("small.bin"),
        1_000,
        &CancellationToken::new(),
        &filling(),
    );
    assert!(
        matches!(split, Err(ArchiveError::InsufficientSpace { .. })),
        "{split:?}"
    );
    assert_eq!(fs::read_dir(&output).unwrap().count(), 0);

    test_space::replace(room);
    let joined = join_parts(
        &parts[0],
        &output.join("joined.bin"),
        None,
        &CancellationToken::new(),
        &filling(),
    );
    assert!(
        matches!(joined, Err(ArchiveError::InsufficientSpace { .. })),
        "{joined:?}"
    );
    assert_eq!(fs::read_dir(&output).unwrap().count(), 0);
    assert_eq!(fs::read_dir(&parts_folder).unwrap().count(), 3);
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
    let rewritten = std::sync::atomic::AtomicBool::new(false);
    let rewrite = {
        let input = input.clone();
        WorkProgressSink::new(move |_| {
            if !rewritten.swap(true, std::sync::atomic::Ordering::Relaxed) {
                // Same length, same file, other bytes where the first part
                // was already read from: the parts would no longer make it.
                let mut file = fs::OpenOptions::new().write(true).open(&input).unwrap();
                file.seek(SeekFrom::Start(0)).unwrap();
                file.write_all(&[0x5a; 16]).unwrap();
                file.sync_all().unwrap();
            }
        })
    };
    let split = split_file(
        &input,
        &input,
        length.div_ceil(3),
        &CancellationToken::new(),
        &rewrite,
    );
    assert_eq!(split.unwrap_err(), ArchiveError::SourceChanged);
    assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 1);
}

/// A joined file or a new RAR archive is never written under a name
/// ArcForge keeps for its extraction stages, which a later extraction
/// could take for a stage a crash left. A split's parts and a set's
/// volumes cannot take one: their numbers rule it out, so a stage-like
/// base name splits as usual (#84).
#[test]
fn a_file_named_like_an_extraction_stage_is_refused() {
    use super::super::{CreateFormat, CreateOptions, StreamLimits};
    let scratch = Scratch::new();
    let parts = three_parts(&scratch, "Notes.rar");
    let stage = format!(".arcforge-extract-{}", "0123456789abcdef".repeat(2));
    for name in [stage.clone(), format!("{stage}.part")] {
        let joined = join_parts(
            &parts[0],
            &scratch.0.join(&name),
            None,
            &CancellationToken::new(),
            &WorkProgressSink::default(),
        );
        assert!(
            matches!(&joined, Err(ArchiveError::InvalidDestination(reason)) if reason.contains("extraction stages")),
            "{name}: {joined:?}"
        );
        assert!(!scratch.0.join(&name).exists());
    }
    let created = super::super::create_archive(
        &super::tests::plan(&[parts[0].clone()]),
        &scratch.0.join(&stage),
        &CreateOptions {
            format: CreateFormat::Rar(super::RarWriteOptions::default()),
            ..CreateOptions::default()
        },
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    );
    assert!(
        matches!(&created, Err(ArchiveError::InvalidDestination(_))),
        "{:?}",
        created.as_ref().map(|created| &created.report)
    );
    // Parts of a stage-like base end in their numbers.
    let input = scratch.0.join("input.rar");
    fs::copy(fixture(SOURCE), &input).unwrap();
    let report = split_file(
        &input,
        &scratch.0.join(&stage),
        100_000,
        &CancellationToken::new(),
        &WorkProgressSink::default(),
    )
    .unwrap();
    assert_eq!(report.written, [scratch.0.join(format!("{stage}.001"))]);
    assert!(!scratch.0.join(&stage).exists());
}

/// Open `path` with `chosen` chosen for the name `name`, as Choose File…
/// and `--sidecar` do.
fn open_choosing(
    path: &Path,
    name: &str,
    chosen: &Path,
) -> Result<super::super::ArchiveSnapshot, ArchiveError> {
    use super::super::source::{
        OpenRequest, SidecarPolicy, SidecarReference, TraversalBudget, TraversalLimits,
    };
    let mut sidecars = SidecarPolicy::siblings_of(path);
    sidecars.approve(&SidecarReference::Derived(name.into()), chosen.to_owned());
    let policy = super::super::FilenamePolicy::default();
    let limits = super::super::ArchiveLimits::default();
    let budget = TraversalBudget::new(TraversalLimits::default(), &CancellationToken::new());
    let mut request = OpenRequest::new(&policy, &limits, &budget);
    request.sidecars = Some(&sidecars);
    super::super::builtin_registry().open_request(path, &request)
}

/// A part the user chose is used before a wrong file beside the parts
/// under its name, and a chosen file of the wrong length is a refused
/// choice the user can make again (#84 review).
#[test]
fn a_chosen_part_wins_over_a_wrong_file_beside_and_a_wrong_choice_is_refused() {
    let scratch = Scratch::new();
    let parts = three_parts(&scratch, "Notes.rar");
    let second = parts[1].file_name().unwrap().to_str().unwrap().to_owned();
    let moved = scratch.0.join("moved.bin");
    fs::rename(&parts[1], &moved).unwrap();
    // A file cut short sits beside the parts under the name.
    let mut short = fs::read(&moved).unwrap();
    short.truncate(short.len() / 2);
    fs::write(&parts[1], &short).unwrap();
    assert!(open(&parts[0]).is_err());
    let snapshot = open_choosing(&parts[0], &second, &moved).unwrap();
    assert_eq!(names(&snapshot), names(&open(&fixture(SOURCE)).unwrap()));
    // The short file chosen for the name, with nothing beside.
    let wrong = scratch.0.join("wrong.bin");
    fs::rename(&parts[1], &wrong).unwrap();
    match open_choosing(&parts[0], &second, &wrong).unwrap_err() {
        ArchiveError::SidecarDenied {
            selectable, reason, ..
        } => {
            assert!(selectable);
            assert!(reason.contains("the chosen file"), "{reason}");
        }
        other => panic!("{other:?}"),
    }
}

/// How a part is put out of step with what was resolved: another file
/// renamed over its name, or new bytes written into it in place, keeping
/// its length.
#[derive(Clone, Copy, Debug)]
enum Replacement {
    RenamedOver,
    RewrittenInPlace,
}

impl Replacement {
    /// Replace `part`, or say why it could not be: Windows may refuse to
    /// write a file another handle reads, which keeps it as it was.
    fn apply(self, part: &Path) -> bool {
        use std::io::Write as _;
        let mut bytes = fs::read(part).unwrap();
        for byte in &mut bytes[..16] {
            *byte ^= 0x5a;
        }
        match self {
            Self::RenamedOver => {
                let other = part.with_extension("replacement");
                fs::write(&other, &bytes).unwrap();
                match fs::rename(&other, part) {
                    Ok(()) => true,
                    Err(_) if cfg!(windows) => {
                        fs::remove_file(&other).unwrap();
                        false
                    }
                    Err(error) => panic!("{error}"),
                }
            }
            Self::RewrittenInPlace => match fs::OpenOptions::new().write(true).open(part) {
                Ok(mut file) => {
                    file.write_all(&bytes[..16]).unwrap();
                    file.sync_all().unwrap();
                    true
                }
                Err(_) if cfg!(windows) => false,
                Err(error) => panic!("{error}"),
            },
        }
    }
}

/// A part replaced while the open copies the parts into its private file
/// fails that reading, and its copy is removed: the archive never opens
/// from a mix of two files (#84). The open reads the parts again as they
/// are then, and fails with `SourceChanged` when they change during every
/// reading.
#[test]
fn a_part_replaced_while_the_open_copies_the_split_opens_nothing() {
    use super::super::{
        ArchiveLimits, FilenamePolicy, OpenPhase, OpenProgressSink, builtin_registry,
        temporary::process_session,
    };
    use std::collections::BTreeSet;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    for replacement in [Replacement::RenamedOver, Replacement::RewrittenInPlace] {
        for every_reading in [false, true] {
            let scratch = Scratch::new();
            // A name of its own, to find the open's copies among the session's.
            let base = format!(
                "Copied-{}-{replacement:?}-{every_reading}.rar",
                std::process::id()
            );
            let parts = three_parts(&scratch, &base);
            let session = process_session().unwrap();
            // Every copy seen, the first reading's first.
            let copies: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
            let replaced = Arc::new(AtomicBool::new(false));
            let sink = {
                let (copies, replaced) = (Arc::clone(&copies), Arc::clone(&replaced));
                let (second, root, base) =
                    (parts[1].clone(), session.path().to_owned(), base.clone());
                // Every report, so each reading sees the change.
                OpenProgressSink::every_report(move |sample| {
                    if sample.phase != OpenPhase::Copying {
                        return;
                    }
                    let mut copies = copies.lock().unwrap();
                    let first = copies.is_empty();
                    let known: BTreeSet<PathBuf> = copies.iter().cloned().collect();
                    let found: Vec<PathBuf> = fs::read_dir(&root)
                        .unwrap()
                        .filter_map(|folder| Some(folder.ok()?.path().join(&base)))
                        .filter(|file| file.exists() && !known.contains(file))
                        .collect();
                    copies.extend(found);
                    if (first || every_reading) && !copies.is_empty() {
                        replaced.store(replacement.apply(&second), Ordering::SeqCst);
                    }
                })
            };
            let opened = builtin_registry().open_with_progress(
                &parts[0],
                &FilenamePolicy::default(),
                &ArchiveLimits::user_started(),
                &CancellationToken::new(),
                None,
                &sink,
            );
            let copies = copies.lock().unwrap().clone();
            assert!(!copies.is_empty(), "{replacement:?}: the open made a copy");
            if !replaced.load(Ordering::SeqCst) {
                // Windows kept the part as it was.
                assert!(opened.is_ok(), "{replacement:?}");
                continue;
            }
            if every_reading {
                assert_eq!(
                    opened.map(|snapshot| snapshot.entries.len()).unwrap_err(),
                    ArchiveError::SourceChanged,
                    "{replacement:?}"
                );
                for copy in &copies {
                    assert!(!copy.exists(), "{replacement:?}: {}", copy.display());
                }
            } else {
                // The second reading copied the parts as they are now.
                let snapshot = opened.unwrap();
                assert_eq!(snapshot.entries.len(), 1, "{replacement:?}");
                assert!(
                    !copies[0].exists(),
                    "{replacement:?}: {}",
                    copies[0].display()
                );
            }
        }
    }
}

/// A part replaced while `join` reads it fails the join with
/// `SourceChanged`, and neither the joined file nor its stage is left
/// (#84).
#[test]
fn a_part_replaced_while_it_is_joined_writes_nothing() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    for replacement in [Replacement::RenamedOver, Replacement::RewrittenInPlace] {
        let scratch = Scratch::new();
        let parts = three_parts(&scratch, "Notes.rar");
        let joined = scratch.0.join("Joined.rar");
        let started = Arc::new(AtomicBool::new(false));
        let replaced = Arc::new(AtomicBool::new(false));
        let sink = {
            let (started, replaced) = (Arc::clone(&started), Arc::clone(&replaced));
            let second = parts[1].clone();
            WorkProgressSink::new(move |_| {
                if !started.swap(true, Ordering::SeqCst) {
                    replaced.store(replacement.apply(&second), Ordering::SeqCst);
                }
            })
        };
        let result = join_parts(&parts[0], &joined, None, &CancellationToken::new(), &sink);
        if !replaced.load(Ordering::SeqCst) {
            assert!(result.is_ok(), "{replacement:?}");
            continue;
        }
        assert_eq!(
            result.unwrap_err(),
            ArchiveError::SourceChanged,
            "{replacement:?}"
        );
        let mut left: Vec<_> = fs::read_dir(&scratch.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(
            left,
            ["Notes.rar.001", "Notes.rar.002", "Notes.rar.003"],
            "{replacement:?}"
        );
    }
}
