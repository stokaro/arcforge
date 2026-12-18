//! Split images: parts found beside the one opened, missing, foreign or
//! chosen by the user.

use std::fs;
use std::path::Path;

use super::super::super::source::{
    OpenRequest, SidecarPolicy, SidecarReference, TraversalBudget, TraversalLimits,
};
use super::super::super::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, FilenamePolicy, IntegrityMode,
    OpenFailure, TestOutcome, builtin_registry, diagnose_open,
};
use super::fixtures::{Files, Folder, fixture, found, inside, open, test, tree};

const PARTS: [&str; 3] = ["split.swm", "split2.swm", "split3.swm"];

fn write_set(folder: &Folder) {
    for part in PARTS {
        folder.fixture(part);
    }
}

fn wanted() -> Files {
    let mut wanted = inside("Image 1 - Notes", tree("notes"));
    wanted.extend(inside("Image 2 - Черновики", tree("drafts")));
    wanted
}

fn open_choosing(path: &Path, chosen: &[(&str, &Path)]) -> Result<ArchiveSnapshot, ArchiveError> {
    let mut policy = SidecarPolicy::siblings_of(path);
    for (name, file) in chosen {
        policy.approve(
            &SidecarReference::Derived((*name).into()),
            file.to_path_buf(),
        );
    }
    let limits = ArchiveLimits::default();
    let cancel = CancellationToken::new();
    let budget = TraversalBudget::new(TraversalLimits::default(), &cancel);
    let filenames = FilenamePolicy::default();
    let mut request = OpenRequest::new(&filenames, &limits, &budget);
    request.sidecars = Some(&policy);
    builtin_registry().open_request(path, &request)
}

#[test]
fn a_split_image_opens_from_any_part() {
    let folder = Folder::new();
    write_set(&folder);
    for part in PARTS {
        let snapshot = open(&folder.0.join(part)).unwrap();
        assert_eq!(found(&snapshot), wanted(), "{part}");
        assert_eq!(
            test(&snapshot, IntegrityMode::Test).outcome,
            TestOutcome::Verified
        );
        let files: Vec<_> = snapshot
            .source_files()
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(files, PARTS, "{part}");
    }
}

#[test]
fn a_missing_part_is_named_and_can_be_chosen() {
    for (opened, missing) in [
        ("split.swm", "split2.swm"),
        ("split.swm", "split3.swm"),
        ("split3.swm", "split.swm"),
    ] {
        let folder = Folder::new();
        write_set(&folder);
        let moved = folder.0.join("elsewhere.bin");
        fs::rename(folder.0.join(missing), &moved).unwrap();
        let path = folder.0.join(opened);
        let error = open(&path).unwrap_err();
        assert!(
            matches!(&error, ArchiveError::MissingSidecar { reference, .. } if reference == missing),
            "{opened}: {error:?}"
        );
        assert!(
            matches!(
                diagnose_open(&path, &error).failure,
                OpenFailure::MissingSidecar { .. }
            ),
            "{opened}"
        );
        let snapshot = open_choosing(&path, &[(missing, &moved)]).unwrap();
        assert_eq!(found(&snapshot), wanted(), "{opened}");
    }
}

/// A part of another image, or in the wrong place, is refused by name.
#[test]
fn a_foreign_part_is_refused() {
    let mut other = fixture("split2.swm");
    other[24] ^= 0xff;
    let mut fewer = fixture("split2.swm");
    fewer[42] = 2;
    for (bytes, problem) in [
        (other, "belongs to another split image"),
        (fixture("split3.swm"), "says it is part 3 of 3"),
        (fewer, "says it is part 2 of 2"),
        (fixture("none.wim"), "belongs to another split image"),
        (b"MSWIM\0\0\0".to_vec(), "is not the part 2"),
        (vec![0; 400], "is not the part 2"),
    ] {
        let folder = Folder::new();
        write_set(&folder);
        folder.write("split2.swm", &bytes);
        let error = open(&folder.0.join("split.swm")).unwrap_err().to_string();
        assert!(error.contains("split2.swm"), "{error}");
        assert!(error.contains(problem), "{problem}: {error}");

        let chosen = folder.write("chosen.bin", &bytes);
        fs::remove_file(folder.0.join("split2.swm")).unwrap();
        let result = open_choosing(&folder.0.join("split.swm"), &[("split2.swm", &chosen)]);
        assert!(
            matches!(
                &result,
                Err(ArchiveError::SidecarDenied { selectable: true, reference, .. })
                    if reference == "split2.swm"
            ),
            "{problem}: {result:?}"
        );
    }
}

/// A later part that was renamed does not say which files belong to it.
#[test]
fn a_renamed_part_says_how_parts_are_named() {
    let folder = Folder::new();
    write_set(&folder);
    let renamed = folder.0.join("second.swm");
    fs::rename(folder.0.join("split2.swm"), &renamed).unwrap();
    let error = open(&renamed).unwrap_err().to_string();
    assert!(error.contains("does not end in 2"), "{error}");
}

/// A part replaced while the image is open ends the read.
#[test]
fn a_part_changed_later_ends_the_read() {
    let folder = Folder::new();
    write_set(&folder);
    let snapshot = open(&folder.0.join("split.swm")).unwrap();
    let mut bytes = fixture("split2.swm");
    bytes.push(0);
    fs::write(folder.0.join("split2.swm"), bytes).unwrap();
    let result = super::super::super::test_archive(
        &snapshot,
        &Default::default(),
        IntegrityMode::Test,
        &super::super::super::StreamLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    );
    assert!(
        matches!(result, Err(ArchiveError::SourceChanged)),
        "{result:?}"
    );
}
