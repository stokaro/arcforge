//! Saving edits to RAR archives: deletions, renames and comments, in place
//! and as a copy, and the archives whose editing stays off.
//!
//! Set `ARCFORGE_UNRAR` to the path of official UnRAR to have every saved
//! archive tested with `unrar t` too.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use super::super::memory::test_memory;
use super::super::{
    ArchiveCapability, ArchiveEdits, ArchiveError, ArchiveLimits, ArchiveSnapshot,
    CancellationToken, ChecksumAlgorithm, EntryKind, EntryLink, IntegrityMode, MemoryLimit,
    NO_STAGED_FILES, Publication, RenameTarget, Renames, SaveTarget, SavedArchive, StreamLimits,
    Utf8Conversions, WorkPhase, WorkProgressSink, archive_properties, create_archive, plan_rename,
    preview_archive_rewrite, preview_entry, save_archive, save_archive_with_progress,
    save_archive_with_review_id, test_archive, validate_archive_comment,
};
use super::tests::{
    Scratch, extract_all, fixture, names, open, plan, rar_options, rar7_archive, sample_folder,
    sha256, with_dictionary, with_file_headers,
};
use super::{RarVersion, rewrite};

fn edits<'a>(
    removed: &'a BTreeSet<u64>,
    renamed: &'a Renames,
    comment: Option<&'a str>,
) -> ArchiveEdits<'a> {
    ArchiveEdits {
        removed,
        renamed,
        utf8: &NO_CONVERSIONS,
        archive_comment: comment,
        new_folders: &super::super::editing::NO_NEW_FOLDERS,
        files: &NO_STAGED_FILES,
    }
}

static NO_CONVERSIONS: Utf8Conversions = Utf8Conversions::new();

fn save(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    target: SaveTarget<'_>,
) -> Result<SavedArchive, ArchiveError> {
    save_archive(
        snapshot,
        edits,
        target,
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
}

fn id(snapshot: &ArchiveSnapshot, name: &str) -> u64 {
    snapshot
        .entries
        .iter()
        .find(|entry| entry.name.display == name)
        .unwrap_or_else(|| panic!("{name} in {:?}", names(snapshot)))
        .id
}

fn detail(snapshot: &ArchiveSnapshot, label: &str) -> Option<String> {
    archive_properties(
        snapshot,
        &BTreeSet::new(),
        &BTreeSet::new(),
        &CancellationToken::new(),
    )
    .unwrap()
    .format_details
    .into_iter()
    .find(|detail| detail.label == label)
    .map(|detail| detail.value)
}

fn comment(snapshot: &ArchiveSnapshot) -> Option<String> {
    archive_properties(
        snapshot,
        &BTreeSet::new(),
        &BTreeSet::new(),
        &CancellationToken::new(),
    )
    .unwrap()
    .comment
    .text
}

fn file_names(directory: &Path) -> BTreeSet<String> {
    fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

/// Every file decodes and matches its checksum, and official UnRAR agrees
/// when `ARCFORGE_UNRAR` names it.
fn assert_tests_clean(path: &Path) {
    assert_decodes(path);
    assert_ne!(
        unrar_accepts(path),
        Some(false),
        "unrar t {}",
        path.display()
    );
}

/// Whether official UnRAR tests `path` without an error, when
/// `ARCFORGE_UNRAR` names it.
fn unrar_accepts(path: &Path) -> Option<bool> {
    let unrar = std::env::var_os("ARCFORGE_UNRAR")?;
    let status = std::process::Command::new(unrar)
        .args(["t", "-idq"])
        .arg(path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .expect("run UnRAR");
    Some(status.success())
}

fn assert_decodes(path: &Path) {
    let snapshot = open(path).unwrap();
    let report = test_archive(
        &snapshot,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(
        report.damaged,
        0,
        "{}: {:?}",
        path.display(),
        report.entries
    );
}

/// Each file's packed bytes in the archive at `path`, by stored name.
fn packed_data(path: &Path) -> BTreeMap<Vec<u8>, Vec<u8>> {
    let bytes = fs::read(path).unwrap();
    let ranges: Vec<_> = match rars::ArchiveReader::read_path(path).unwrap() {
        rars::Archive::Rar50Plus(archive) => archive
            .files()
            .filter(|file| !file.is_directory())
            .map(|file| (file.name.clone(), file.block.data_range.clone()))
            .collect(),
        rars::Archive::Rar15To40(archive) => archive
            .files()
            .filter(|file| !file.is_directory())
            .map(|file| (file.name.clone(), file.packed_range.clone()))
            .collect(),
        _ => panic!("{}: not a RAR 1.5 or later archive", path.display()),
    };
    ranges
        .into_iter()
        .map(|(name, range)| (name, bytes[range].to_vec()))
        .collect()
}

/// A RAR archive ArcForge wrote from the sample folder, and the files in it.
fn created(
    scratch: &Scratch,
    version: RarVersion,
    level: u8,
    solid: bool,
) -> (PathBuf, Vec<(String, Vec<u8>)>) {
    let (root, files) = sample_folder(scratch, version == RarVersion::Rar5);
    let path = scratch.0.join("sample.rar");
    create_archive(
        &plan(std::slice::from_ref(&root)),
        &path,
        &rar_options(version, level, solid),
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    (path, files)
}

#[test]
fn deleting_a_file_keeps_every_other_file_in_each_format_and_mode() {
    for (version, level, solid) in [
        (RarVersion::Rar5, 3, false),
        (RarVersion::Rar5, 5, true),
        (RarVersion::Rar5, 0, false),
        (RarVersion::Rar4, 3, false),
        (RarVersion::Rar4, 1, true),
    ] {
        let case = format!("{version:?} level {level} solid {solid}");
        let scratch = Scratch::new();
        let (path, files) = created(&scratch, version, level, solid);
        let source = open(&path).unwrap();
        let capabilities = source.capabilities();
        for capability in [
            ArchiveCapability::Delete,
            ArchiveCapability::Rename,
            ArchiveCapability::EditComment,
            ArchiveCapability::SaveCopy,
            ArchiveCapability::ReplaceArchive,
        ] {
            assert!(capabilities.supports(capability), "{case}: {capability:?}");
        }
        let original = fs::read(&path).unwrap();
        let dropped = "Field Notes/days/noise.bin";
        let removed = BTreeSet::from([id(&source, dropped)]);
        let output = scratch.0.join("edited.rar");
        let saved = save(
            &source,
            edits(&removed, &Renames::new(), None),
            SaveTarget::NewFile(&output),
        )
        .unwrap_or_else(|error| panic!("{case}: {error}"));
        assert_eq!(saved.report.publication, Publication::NewFile, "{case}");
        assert_eq!(saved.report.entries_removed, 1, "{case}");
        assert_eq!(
            saved.report.entries_retained,
            source.entries.len() - 1,
            "{case}"
        );
        // A non-solid archive's files keep their packed data and are not
        // decoded; a solid archive's are packed again and decoded.
        assert_eq!(saved.report.retained_crc32_verified, solid, "{case}");
        assert!(saved.report.post_commit_warnings.is_empty(), "{case}");
        assert_eq!(
            saved.report.metadata_policy.map(|policy| policy.operation),
            Some(super::super::MetadataOperation::Rewrite)
        );
        assert_eq!(saved.snapshot.path(), output);
        assert_eq!(fs::read(&path).unwrap(), original, "{case}: source changed");

        let reopened = open(&output).unwrap();
        let mut expected_names: Vec<_> = names(&source)
            .into_iter()
            .filter(|name| *name != dropped)
            .collect();
        assert_eq!(names(&reopened), expected_names, "{case}");
        assert_eq!(names(&saved.snapshot), expected_names, "{case}");
        expected_names.clear();
        let expected: BTreeSet<_> = files
            .iter()
            .filter(|(name, _)| name != dropped)
            .map(|(name, bytes)| (name.clone(), sha256(bytes)))
            .collect();
        let extracted: BTreeSet<_> = extract_all(&reopened).into_iter().collect();
        assert_eq!(extracted, expected, "{case}");
        for label in ["Version", "Solid"] {
            assert_eq!(
                detail(&reopened, label),
                detail(&source, label),
                "{case}: {label}"
            );
        }
        let codec = |snapshot: &ArchiveSnapshot| {
            snapshot.entries[id(snapshot, "Field Notes/readings.csv") as usize]
                .container
                .codec
                .clone()
        };
        assert_eq!(codec(&reopened), codec(&source), "{case}");
        let time = |snapshot: &ArchiveSnapshot| {
            snapshot.entries[id(snapshot, "Field Notes/readings.csv") as usize].modified_time
        };
        assert_eq!(time(&reopened), time(&source), "{case}");
        if !solid {
            let mut kept = packed_data(&path);
            kept.retain(|name, _| !name.ends_with(b"noise.bin"));
            assert_eq!(packed_data(&output), kept, "{case}: packed data");
        }
        assert_tests_clean(&output);
    }
}

/// A rename or a new comment changes no file, so in a non-solid archive
/// every file keeps its packed data.
#[test]
fn a_rename_or_comment_keeps_every_packed_file_of_a_non_solid_archive() {
    for version in [RarVersion::Rar5, RarVersion::Rar4] {
        let scratch = Scratch::new();
        let (path, _) = created(&scratch, version, 3, false);
        let source = open(&path).unwrap();
        let before = packed_data(&path);
        let renamed_output = scratch.0.join("renamed.rar");
        let renamed = Renames::from([(
            id(&source, "Field Notes/readings.csv"),
            Arc::from("data.csv"),
        )]);
        save(
            &source,
            edits(&BTreeSet::new(), &renamed, None),
            SaveTarget::NewFile(&renamed_output),
        )
        .unwrap();
        let mut expected = before.clone();
        let csv = expected
            .remove(b"Field Notes/readings.csv".as_slice())
            .or_else(|| expected.remove(b"Field Notes\\readings.csv".as_slice()))
            .unwrap_or_else(|| panic!("{version:?}: the CSV in {:?}", expected.keys()));
        let after = packed_data(&renamed_output);
        let renamed_key = after
            .keys()
            .find(|name| name.ends_with(b"data.csv"))
            .cloned()
            .unwrap();
        expected.insert(renamed_key, csv);
        assert_eq!(after, expected, "{version:?}: rename");
        assert_tests_clean(&renamed_output);

        let commented_output = scratch.0.join("commented.rar");
        save(
            &source,
            edits(&BTreeSet::new(), &Renames::new(), Some("A new comment")),
            SaveTarget::NewFile(&commented_output),
        )
        .unwrap();
        assert_eq!(
            packed_data(&commented_output),
            before,
            "{version:?}: comment"
        );
        assert_eq!(
            comment(&open(&commented_output).unwrap()).as_deref(),
            Some("A new comment")
        );
        assert_tests_clean(&commented_output);
    }
}

#[test]
fn renaming_a_file_and_a_folder_moves_its_contents() {
    for version in RarVersion::ALL {
        let case = format!("{version:?}");
        let scratch = Scratch::new();
        let (path, files) = created(&scratch, version, 3, true);
        let source = open(&path).unwrap();
        let none = BTreeSet::new();
        let mut renamed = plan_rename(
            &source,
            &none,
            RenameTarget::Folder("Field Notes/days"),
            "weeks",
            &CancellationToken::new(),
        )
        .unwrap();
        renamed.extend(
            plan_rename(
                &source,
                &none,
                RenameTarget::Entry(id(&source, "Field Notes/readings.csv")),
                "depths.csv",
                &CancellationToken::new(),
            )
            .unwrap(),
        );
        let output = scratch.0.join("renamed.rar");
        let saved = save(
            &source,
            edits(&none, &renamed, None),
            SaveTarget::NewFile(&output),
        )
        .unwrap_or_else(|error| panic!("{case}: {error}"));
        assert_eq!(saved.report.entries_renamed, renamed.len(), "{case}");
        let rename = |name: &str| {
            name.replace("Field Notes/days", "Field Notes/weeks")
                .replace("readings.csv", "depths.csv")
        };
        let reopened = open(&output).unwrap();
        let expected_names: Vec<_> = names(&source).into_iter().map(rename).collect();
        assert_eq!(names(&reopened), expected_names, "{case}");
        let expected: BTreeSet<_> = files
            .iter()
            .map(|(name, bytes)| (rename(name), sha256(bytes)))
            .collect();
        let extracted: BTreeSet<_> = extract_all(&reopened).into_iter().collect();
        assert_eq!(extracted, expected, "{case}");
        let folder = &reopened.entries[id(&reopened, "Field Notes/weeks") as usize];
        assert_eq!(folder.kind, EntryKind::Directory, "{case}");
        assert_tests_clean(&output);
    }
}

#[test]
fn two_entries_can_swap_names() {
    let scratch = Scratch::new();
    let (path, files) = created(&scratch, RarVersion::Rar5, 3, false);
    let source = open(&path).unwrap();
    let readme = "Field Notes/days/late/README.txt";
    let empty = "Field Notes/days/late/empty.txt";
    let renamed = Renames::from([
        (id(&source, readme), Arc::from(empty)),
        (id(&source, empty), Arc::from(readme)),
    ]);
    let output = scratch.0.join("swapped.rar");
    save(
        &source,
        edits(&BTreeSet::new(), &renamed, None),
        SaveTarget::NewFile(&output),
    )
    .unwrap();
    let digests: BTreeMap<_, _> = extract_all(&open(&output).unwrap()).into_iter().collect();
    let content = |name: &str| {
        files
            .iter()
            .find(|(file, _)| file == name)
            .map(|(_, bytes)| sha256(bytes))
            .unwrap()
    };
    assert_eq!(digests[empty], content(readme));
    assert_eq!(digests[readme], content(empty));
    assert_tests_clean(&output);
}

/// A save used to refuse an archive with a file comment over 1 MiB, and
/// opening turned editing off for an archive comment over 1 MiB (#543).
/// rars holds each comment as one buffer while it writes; a save keeps
/// comments of up to 128 MiB (`COMMENT_MEMORY`) byte for byte.
#[test]
fn a_save_keeps_archive_and_file_comments_over_one_mib() {
    let scratch = Scratch::new();
    let path = scratch.0.join("comments.rar");
    let archive_comment: Vec<u8> = (0..(2 << 20))
        .map(|index| b'a' + (index % 26) as u8)
        .collect();
    let file_comment: Vec<u8> = (0..(3 << 20) / 2)
        .map(|index| b'A' + (index % 23) as u8)
        .collect();
    let mut builder =
        rars::Builder::new(rars::ArchiveVersion::Rar50).comment(Some(archive_comment.clone()));
    builder
        .add_bytes(b"kept.txt".to_vec(), b"kept\n".to_vec(), None, None)
        .unwrap();
    let kept = builder.member_ids().last().unwrap();
    builder
        .set_file_comment_by_id(kept, Some(file_comment.clone()))
        .unwrap();
    builder
        .add_bytes(b"deleted.txt".to_vec(), b"deleted\n".to_vec(), None, None)
        .unwrap();
    builder.write_to_path(&path, None).unwrap();

    let source = super::super::open_archive(
        &path,
        &super::super::FilenamePolicy::default(),
        &ArchiveLimits::user_started(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert!(source.capabilities().supports(ArchiveCapability::SaveCopy));
    let output = scratch.0.join("saved.rar");
    let removed = BTreeSet::from([id(&source, "deleted.txt")]);
    save_archive(
        &source,
        edits(&removed, &Renames::new(), None),
        SaveTarget::NewFile(&output),
        &StreamLimits::user_started(),
        &CancellationToken::new(),
    )
    .unwrap();

    let written = rars::ArchiveReader::read_path(&output).unwrap();
    let mut comment = written.comment(None).unwrap().unwrap();
    while comment.last() == Some(&0) {
        comment.pop();
    }
    assert!(comment == archive_comment, "the archive comment changed");
    let comments = written.member_comments(None).unwrap();
    assert_eq!(comments.len(), 1);
    assert!(
        comments[0].as_deref() == Some(file_comment.as_slice()),
        "the file comment changed"
    );
    assert_tests_clean(&output);
}

/// A save decodes every file comment at once, so their recorded sizes are
/// added up and checked together against `COMMENT_MEMORY` first; the
/// archive comment, read on its own, is not part of that sum.
#[test]
fn a_save_adds_up_the_recorded_sizes_of_the_file_comments() {
    let scratch = Scratch::new();
    for version in [rars::ArchiveVersion::Rar50, rars::ArchiveVersion::Rar29] {
        let path = scratch.0.join(format!("comments-{version:?}.rar"));
        let mut builder = rars::Builder::new(version).comment(Some(vec![b'a'; 5000]));
        for (name, length) in [("one.txt", 1000), ("two.txt", 0), ("three.txt", 2000)] {
            builder
                .add_bytes(name.as_bytes().to_vec(), b"text\n".to_vec(), None, None)
                .unwrap();
            if length > 0 {
                let member = builder.member_ids().last().unwrap();
                builder
                    .set_file_comment_by_id(member, Some(vec![b'c'; length]))
                    .unwrap();
            }
        }
        builder.write_to_path(&path, None).unwrap();
        let archive = rars::ArchiveReader::read_path(&path).unwrap();
        assert_eq!(
            rewrite::recorded_file_comment_bytes(&archive),
            3000,
            "{version:?}"
        );
    }
}

/// A new archive comment may be as long as official RAR writes, 256 KB, in
/// RAR 5 and RAR 2.9 to 4, and as long as the comment block holds in RAR 1.5
/// and 2.0. One byte more is refused before anything is written (#543);
/// the comment was held to the 65,535 bytes of a ZIP end record before.
#[test]
fn a_new_comment_may_be_as_long_as_the_format_holds_and_no_longer() {
    use super::super::{MAX_RAR_COMMENT_BYTES, MAX_RAR15_COMMENT_BYTES};

    for (version, limit) in [
        (rars::ArchiveVersion::Rar50, MAX_RAR_COMMENT_BYTES),
        (rars::ArchiveVersion::Rar29, MAX_RAR_COMMENT_BYTES),
        (rars::ArchiveVersion::Rar20, MAX_RAR15_COMMENT_BYTES),
    ] {
        let case = format!("{version:?}");
        let scratch = Scratch::new();
        let path = scratch.0.join("source.rar");
        let mut builder = rars::Builder::new(version);
        builder
            .add_bytes(b"inside.txt".to_vec(), b"inside\n".to_vec(), None, None)
            .unwrap();
        builder.write_to_path(&path, None).unwrap();
        let source = open(&path).unwrap();
        assert_eq!(source.archive_comment_limit(), Some(limit), "{case}");

        let longest: String = (0..limit)
            .map(|index| match index % 64 {
                63 => '\n',
                column => char::from(b'a' + (column % 26) as u8),
            })
            .collect();
        let longer = format!("{longest}x");
        validate_archive_comment(&source, &longest)
            .unwrap_or_else(|error| panic!("{case}: {error}"));
        let error = validate_archive_comment(&source, &longer).unwrap_err();
        assert!(
            matches!(&error, ArchiveError::LimitExceeded(reason) if reason.contains(&limit.to_string())),
            "{case}: {error:?}"
        );

        let none = BTreeSet::new();
        let refused = scratch.0.join("refused.rar");
        assert!(
            save(
                &source,
                edits(&none, &Renames::new(), Some(&longer)),
                SaveTarget::NewFile(&refused),
            )
            .is_err(),
            "{case}"
        );
        assert!(!refused.exists(), "{case}");

        let output = scratch.0.join("commented.rar");
        save(
            &source,
            edits(&none, &Renames::new(), Some(&longest)),
            SaveTarget::NewFile(&output),
        )
        .unwrap_or_else(|error| panic!("{case}: {error}"));
        assert!(
            comment(&open(&output).unwrap()).as_deref() == Some(longest.as_str()),
            "{case}: the comment changed"
        );
        assert_tests_clean(&output);
        if let Some(shown) = unrar_comment(&output) {
            assert!(
                shown == longest.trim_end_matches('\n'),
                "{case}: UnRAR shows {} bytes of the {limit}-byte comment",
                shown.len()
            );
        }
    }
}

/// The archive comment official UnRAR shows when it lists `path`, when
/// `ARCFORGE_UNRAR` names it: the text between its "Archive comment:" line
/// and the "Archive:" line after it, without the line feeds around it.
fn unrar_comment(path: &Path) -> Option<String> {
    let unrar = std::env::var_os("ARCFORGE_UNRAR")?;
    let output = std::process::Command::new(unrar)
        .arg("l")
        .arg(path)
        .stderr(std::process::Stdio::null())
        .output()
        .expect("run UnRAR");
    assert!(output.status.success(), "unrar l {}", path.display());
    let listing = String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n");
    let start = listing
        .find("Archive comment:\n")
        .map(|start| start + "Archive comment:\n".len())
        .expect("UnRAR shows a comment");
    let end = listing
        .rfind("\nArchive: ")
        .expect("UnRAR names the archive");
    Some(listing[start..end].trim_end_matches('\n').to_owned())
}

#[test]
fn the_comment_is_set_changed_and_cleared() {
    for version in RarVersion::ALL {
        let case = format!("{version:?}");
        let scratch = Scratch::new();
        let (path, _) = created(&scratch, version, 3, false);
        let source = open(&path).unwrap();
        assert_eq!(comment(&source), None, "{case}");
        let none = BTreeSet::new();
        let text = "Survey of 2026.\nSecond line.";
        let first = scratch.0.join("commented.rar");
        let saved = save(
            &source,
            edits(&none, &Renames::new(), Some(text)),
            SaveTarget::NewFile(&first),
        )
        .unwrap_or_else(|error| panic!("{case}: {error}"));
        assert!(saved.report.archive_comment_changed, "{case}");
        assert_eq!(saved.report.entries_retained, source.entries.len());
        let commented = open(&first).unwrap();
        assert_eq!(comment(&commented).as_deref(), Some(text), "{case}");
        assert_tests_clean(&first);

        let second = scratch.0.join("cleared.rar");
        save(
            &commented,
            edits(&none, &Renames::new(), Some("")),
            SaveTarget::NewFile(&second),
        )
        .unwrap();
        assert_eq!(comment(&open(&second).unwrap()), None, "{case}");
        assert_tests_clean(&second);

        let unicode = "Привет, мир";
        match version {
            RarVersion::Rar5 => {
                validate_archive_comment(&commented, unicode).unwrap();
                let third = scratch.0.join("unicode.rar");
                save(
                    &commented,
                    edits(&none, &Renames::new(), Some(unicode)),
                    SaveTarget::NewFile(&third),
                )
                .unwrap();
                assert_eq!(comment(&open(&third).unwrap()).as_deref(), Some(unicode));
            }
            RarVersion::Rar4 => {
                let error = validate_archive_comment(&commented, unicode).unwrap_err();
                assert!(
                    matches!(&error, ArchiveError::Unsupported(reason) if reason.contains("ASCII")),
                    "{error:?}"
                );
            }
        }
        assert!(validate_archive_comment(&commented, "a\0b").is_err());
    }
}

#[test]
fn an_official_rar_comment_recovery_record_and_quick_open_data_are_kept() {
    let scratch = Scratch::new();
    let path = scratch.0.join("services.rar");
    fs::copy(fixture("rar50/rar723_unix_qo_rr_comment.rar"), &path).unwrap();
    let source = open(&path).unwrap();
    assert!(
        source.capabilities().supports(ArchiveCapability::Delete),
        "{:?}",
        source.warnings
    );
    let before: BTreeMap<_, _> = extract_all(&source).into_iter().collect();
    let first = source.entries[0].name.display.clone();
    let output = scratch.0.join("edited.rar");
    let renamed = Renames::from([(source.entries[0].id, Arc::from("renamed.txt"))]);
    save(
        &source,
        edits(&BTreeSet::new(), &renamed, None),
        SaveTarget::NewFile(&output),
    )
    .unwrap();
    let reopened = open(&output).unwrap();
    assert_eq!(comment(&reopened), comment(&source));
    assert_eq!(detail(&reopened, "Recovery record").as_deref(), Some("Yes"));
    let after: BTreeMap<_, _> = extract_all(&reopened).into_iter().collect();
    assert_eq!(after["renamed.txt"], before[&first]);
    let rars::Archive::Rar50Plus(written) = rars::ArchiveReader::read_path(&output).unwrap() else {
        panic!("RAR 5 output");
    };
    assert!(written.main.has_recovery_record());
    assert!(
        written
            .main
            .locator()
            .is_some_and(|locator| locator.quick_open_offset.is_some())
    );
    assert_tests_clean(&output);
}

#[test]
fn a_blake2_archive_keeps_its_hashes() {
    let scratch = Scratch::new();
    let path = scratch.0.join("blake2.rar");
    fs::copy(fixture("rar50/multifile.rar"), &path).unwrap();
    let source = open(&path).unwrap();
    let removed = BTreeSet::from([id(&source, "tiny.txt")]);
    let output = scratch.0.join("edited.rar");
    let saved = save(
        &source,
        edits(&removed, &Renames::new(), None),
        SaveTarget::NewFile(&output),
    )
    .unwrap();
    // Checked by BLAKE2sp, not CRC32.
    assert!(!saved.report.retained_crc32_verified);
    let reopened = open(&output).unwrap();
    assert_eq!(names(&reopened), ["hello.txt", "random_4k.bin"]);
    let hash = |snapshot: &ArchiveSnapshot, name: &str| {
        snapshot.entries[id(snapshot, name) as usize]
            .container
            .checksums
            .iter()
            .find(|checksum| checksum.algorithm == ChecksumAlgorithm::Blake2sp)
            .map(|checksum| checksum.value.clone())
    };
    for name in ["hello.txt", "random_4k.bin"] {
        assert!(hash(&reopened, name).is_some());
        assert_eq!(hash(&reopened, name), hash(&source, name));
    }
    assert_tests_clean(&output);
}

#[test]
fn archives_official_rar_3_and_older_wrote_are_edited() {
    for archive in [
        "rar15_40/rar300/solid_rar300.rar",
        "rar15_40/rar300/with_comment_rar300.rar",
        "rar15_40/rar202/comment_nopsw.rar",
        "rar15_40/rar154/readme_154_normal.rar",
    ] {
        let scratch = Scratch::new();
        let path = scratch.0.join("legacy.rar");
        fs::copy(fixture(archive), &path).unwrap();
        let source = open(&path).unwrap();
        assert!(
            source.capabilities().supports(ArchiveCapability::SaveCopy),
            "{archive}: {:?}",
            source.warnings
        );
        let before = extract_all(&source);
        let last = source
            .entries
            .iter()
            .rposition(|entry| entry.kind == EntryKind::File)
            .unwrap();
        let renamed = Renames::from([(last as u64, Arc::from("renamed.bin"))]);
        let output = scratch.0.join(Path::new(archive).file_name().unwrap());
        save(
            &source,
            edits(&BTreeSet::new(), &renamed, Some("ASCII comment")),
            SaveTarget::NewFile(&output),
        )
        .unwrap_or_else(|error| panic!("{archive}: {error}"));
        let reopened = open(&output).unwrap();
        assert_eq!(
            comment(&reopened).as_deref(),
            Some("ASCII comment"),
            "{archive}"
        );
        let after = extract_all(&reopened);
        assert_eq!(after.len(), before.len(), "{archive}");
        for ((before_name, before_digest), (after_name, after_digest)) in before.iter().zip(&after)
        {
            assert_eq!(before_digest, after_digest, "{archive}: {before_name}");
            if before_name != &source.entries[last].name.display {
                assert_eq!(before_name, after_name, "{archive}");
            } else {
                assert_eq!(after_name, "renamed.bin", "{archive}");
            }
        }
        assert_eq!(detail(&reopened, "Version"), detail(&source, "Version"));
        assert_decodes(&output);
        // UnRAR counts an error for each file comment WinRAR 2.02 wrote, so
        // it only has to accept the output when it accepts the source.
        if unrar_accepts(&path) == Some(true) {
            assert_tests_clean(&output);
        }
    }
}

#[test]
fn a_rar4_name_without_a_unicode_field_stays_ascii() {
    let scratch = Scratch::new();
    let (path, _) = created(&scratch, RarVersion::Rar4, 3, false);
    let source = open(&path).unwrap();
    let entry = id(&source, "Field Notes/readings.csv");
    let error = plan_rename(
        &source,
        &BTreeSet::new(),
        RenameTarget::Entry(entry),
        "Привет.csv",
        &CancellationToken::new(),
    )
    .and_then(|renamed| {
        save(
            &source,
            edits(&BTreeSet::new(), &renamed, None),
            SaveTarget::NewFile(&scratch.0.join("never.rar")),
        )
        .map(|_| Renames::new())
    })
    .unwrap_err();
    assert!(
        matches!(&error, ArchiveError::Unsupported(reason) if reason.contains("#410")),
        "{error:?}"
    );
    assert!(!scratch.0.join("never.rar").exists());
}

#[test]
fn links_are_kept_and_follow_a_renamed_target() {
    let scratch = Scratch::new();
    let path = scratch.0.join("links.rar");
    fs::copy(fixture("rar50/wild/symlink.rar"), &path).unwrap();
    let source = open(&path).unwrap();
    if !source.capabilities().supports(ArchiveCapability::SaveCopy) {
        panic!("{:?}", source.warnings);
    }
    let removed = BTreeSet::from([id(&source, "dir")]);
    let output = scratch.0.join("edited.rar");
    save(
        &source,
        edits(&removed, &Renames::new(), None),
        SaveTarget::NewFile(&output),
    )
    .unwrap();
    let reopened = open(&output).unwrap();
    let kinds: Vec<_> = reopened
        .entries
        .iter()
        .map(|entry| (entry.name.display.as_str(), entry.kind))
        .collect();
    assert_eq!(
        kinds,
        [
            ("file.txt", EntryKind::File),
            ("symlink.txt", EntryKind::Symlink),
            ("dirlink", EntryKind::Symlink),
        ]
    );
    assert_tests_clean(&output);
}

#[test]
fn save_replaces_the_opened_rar_and_keeps_its_permission_bits() {
    let scratch = Scratch::new();
    let (path, _) = created(&scratch, RarVersion::Rar5, 3, false);
    fs::rename(&path, scratch.0.join("kept.rar")).unwrap();
    let path = scratch.0.join("kept.rar");
    for entry in fs::read_dir(&scratch.0).unwrap() {
        let entry = entry.unwrap();
        if entry.path() != path {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    }
    let source = open(&path).unwrap();
    let removed = BTreeSet::from([id(&source, "Field Notes/days/noise.bin")]);
    let saved = save(
        &source,
        edits(&removed, &Renames::new(), None),
        SaveTarget::ReplaceSource,
    )
    .unwrap();
    assert_eq!(saved.report.publication, Publication::ReplaceSource);
    assert!(saved.report.post_commit_warnings.is_empty());
    assert_eq!(saved.snapshot.path(), path);
    assert_eq!(
        file_names(&scratch.0),
        BTreeSet::from(["kept.rar".to_owned()])
    );
    let reopened = open(&path).unwrap();
    assert_eq!(reopened.metadata_revision, saved.snapshot.metadata_revision);
    assert_eq!(names(&reopened), names(&saved.snapshot));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);
    }
    assert_tests_clean(&path);
    // The old snapshot no longer matches the file on disk.
    let other = BTreeSet::from([0]);
    assert_eq!(
        save(
            &source,
            edits(&other, &Renames::new(), None),
            SaveTarget::ReplaceSource
        )
        .unwrap_err(),
        ArchiveError::SourceChanged
    );
}

#[test]
fn save_as_over_an_existing_file_replaces_only_that_file() {
    let scratch = Scratch::new();
    let (path, _) = created(&scratch, RarVersion::Rar4, 3, false);
    let original = fs::read(&path).unwrap();
    let existing = scratch.0.join("existing.rar");
    fs::write(&existing, b"older file").unwrap();
    let source = open(&path).unwrap();
    let removed = BTreeSet::from([id(&source, "Field Notes/days/noise.bin")]);
    let saved = save(
        &source,
        edits(&removed, &Renames::new(), None),
        SaveTarget::ReplaceExisting(&existing),
    )
    .unwrap();
    assert_eq!(saved.report.publication, Publication::ReplaceExisting);
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(
        open(&existing).unwrap().entries.len(),
        source.entries.len() - 1
    );
    // Save As to a new name never replaces a file.
    let error = save(
        &source,
        edits(&removed, &Renames::new(), None),
        SaveTarget::NewFile(&existing),
    )
    .unwrap_err();
    assert!(
        matches!(error, ArchiveError::DestinationExists { .. }),
        "{error:?}"
    );
}

#[test]
fn a_save_reports_the_entries_it_writes_and_checks_and_stops_at_each_step() {
    for (version, solid) in [
        (RarVersion::Rar5, false),
        (RarVersion::Rar5, true),
        (RarVersion::Rar4, false),
    ] {
        let case = format!("{version:?} solid {solid}");
        let scratch = Scratch::new();
        let (path, _) = created(&scratch, version, 3, solid);
        let original = fs::read(&path).unwrap();
        let before = file_names(&scratch.0);
        let source = open(&path).unwrap();
        let removed = BTreeSet::from([id(&source, "Field Notes/days/noise.bin")]);
        let output = scratch.0.join("edited.rar");
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = {
            let seen = Arc::clone(&seen);
            WorkProgressSink::new(move |sample| seen.lock().unwrap().push(sample))
        };
        let saved = save_archive_with_progress(
            &source,
            edits(&removed, &Renames::new(), None),
            SaveTarget::NewFile(&output),
            &StreamLimits::default(),
            &CancellationToken::new(),
            &sink,
        )
        .unwrap_or_else(|error| panic!("{case}: {error}"));
        let total = saved.snapshot.entries.len() as u64;
        let seen = seen.lock().unwrap();
        let mut phases = Vec::new();
        for sample in seen.iter() {
            assert_eq!(sample.total, total, "{case}: {sample:?}");
            assert!(sample.done <= sample.total, "{case}: {sample:?}");
            if phases.last() != Some(&sample.phase) {
                phases.push(sample.phase);
            }
        }
        assert_eq!(
            phases,
            [WorkPhase::Writing, WorkPhase::CheckingWritten],
            "{case}"
        );
        drop(seen);
        fs::remove_file(&output).unwrap();

        // Stopped at either step, the save publishes nothing, leaves no
        // stage and keeps the source.
        for phase in [WorkPhase::Writing, WorkPhase::CheckingWritten] {
            let cancel = CancellationToken::new();
            let sink = {
                let cancel = cancel.clone();
                WorkProgressSink::new(move |sample| {
                    if sample.phase == phase {
                        cancel.cancel();
                    }
                })
            };
            let error = save_archive_with_progress(
                &source,
                edits(&removed, &Renames::new(), None),
                SaveTarget::NewFile(&output),
                &StreamLimits::default(),
                &cancel,
                &sink,
            )
            .unwrap_err();
            assert_eq!(error, ArchiveError::Cancelled, "{case}: {phase:?}");
            assert_eq!(fs::read(&path).unwrap(), original, "{case}: {phase:?}");
            assert_eq!(file_names(&scratch.0), before, "{case}: {phase:?}");
        }
    }
}

/// The source's bytes, and the files beside it, after `hook` runs just
/// before publication of an in-place save.
fn interrupted(
    hook: impl FnOnce(&Path, &CancellationToken) + 'static,
) -> (Vec<u8>, Vec<u8>, BTreeSet<String>, ArchiveError) {
    let scratch = Scratch::new();
    let (path, _) = created(&scratch, RarVersion::Rar5, 3, true);
    let folder = scratch.0.join("only");
    fs::create_dir(&folder).unwrap();
    let source_path = folder.join("source.rar");
    fs::rename(&path, &source_path).unwrap();
    let original = fs::read(&source_path).unwrap();
    let source = open(&source_path).unwrap();
    let removed = BTreeSet::from([id(&source, "Field Notes/days/noise.bin")]);
    let cancel = CancellationToken::new();
    let hook_path = source_path.clone();
    let hook_cancel = cancel.clone();
    rewrite::before_next_publish(move || hook(&hook_path, &hook_cancel));
    let error = save_archive(
        &source,
        edits(&removed, &Renames::new(), None),
        SaveTarget::ReplaceSource,
        &StreamLimits::default(),
        &cancel,
    )
    .unwrap_err();
    (
        original,
        fs::read(&source_path).unwrap(),
        file_names(&folder),
        error,
    )
}

/// A saved RAR's session is stamped once no handle that wrote the file is
/// open, as a saved TAR's is: Windows updates a file's last write time when
/// the last handle that wrote it closes, and a close after the stamp would
/// make the next read of the saved archive fail as changed. The pause
/// before publication puts such a close in a later tick of the clock.
#[test]
fn a_saved_rar_is_stamped_after_the_handles_that_wrote_it_close() {
    for in_place in [false, true] {
        let scratch = Scratch::new();
        let (path, files) = created(&scratch, RarVersion::Rar5, 3, false);
        let source = open(&path).unwrap();
        let removed = BTreeSet::from([id(&source, "Field Notes/days/noise.bin")]);
        let output = scratch.0.join("saved.rar");
        let target = if in_place {
            SaveTarget::ReplaceSource
        } else {
            SaveTarget::NewFile(&output)
        };
        rewrite::before_next_publish(|| std::thread::sleep(std::time::Duration::from_millis(50)));
        let saved = save(&source, edits(&removed, &Renames::new(), None), target).unwrap();
        let readings = "Field Notes/readings.csv";
        let preview = preview_entry(
            &saved.snapshot,
            id(&saved.snapshot, readings),
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap_or_else(|error| panic!("in place {in_place}: {error}"));
        let expected = &files.iter().find(|(name, _)| name == readings).unwrap().1;
        assert_eq!(&preview.bytes, expected, "in place {in_place}");
    }
}

#[test]
fn cancellation_before_publication_leaves_the_source_unchanged() {
    let (original, after, files, error) = interrupted(|_, cancel| cancel.cancel());
    assert_eq!(error, ArchiveError::Cancelled);
    assert_eq!(after, original);
    assert_eq!(files, BTreeSet::from(["source.rar".to_owned()]));
}

#[test]
fn a_source_change_before_publication_keeps_the_other_applications_bytes() {
    let (mut original, after, files, error) = interrupted(|path, _| {
        let mut bytes = fs::read(path).unwrap();
        bytes.extend_from_slice(b"appended");
        fs::write(path, bytes).unwrap();
    });
    assert_eq!(error, ArchiveError::SourceChanged);
    original.extend_from_slice(b"appended");
    assert_eq!(after, original);
    assert_eq!(files, BTreeSet::from(["source.rar".to_owned()]));
}

/// A RAR edit has no size limit, so its stage keeps the free-space reserve
/// of its volume: rars writes the archive itself and stops at its next
/// cancellation poll, and the program in front of a self-extracting archive
/// is copied through the same check as a ZIP save. A save that would go
/// below the reserve, as a new file or in place, is refused, leaves no
/// stage and keeps the source.
#[test]
fn a_rar_edit_keeps_the_free_space_reserve_and_leaves_nothing() {
    use super::super::free_space::{FREE_SPACE_RESERVE, test_space};
    use super::sfx_tests::{Stub, self_extracting};

    for case in ["rar5", "rar4 solid", "self-extracting rar4"] {
        let scratch = Scratch::new();
        let (made, _) = match case {
            "rar5" => created(&scratch, RarVersion::Rar5, 3, false),
            _ => created(&scratch, RarVersion::Rar4, 1, true),
        };
        let folder = scratch.0.join("only");
        fs::create_dir(&folder).unwrap();
        let path = if case == "self-extracting rar4" {
            let archive = fs::read(&made).unwrap();
            self_extracting(&folder, "setup.exe", Stub::Linux, 4_096, &archive).0
        } else {
            let path = folder.join("source.rar");
            fs::rename(&made, &path).unwrap();
            path
        };
        let original = fs::read(&path).unwrap();
        let before = file_names(&folder);
        let source = open(&path).unwrap();
        let removed = BTreeSet::from([id(&source, "Field Notes/days/noise.bin")]);
        let _space = test_space::set(FREE_SPACE_RESERVE);
        for target in [
            SaveTarget::NewFile(&folder.join("edited.rar")),
            SaveTarget::ReplaceSource,
        ] {
            let error = save_archive(
                &source,
                edits(&removed, &Renames::new(), None),
                target,
                &StreamLimits::default(),
                &CancellationToken::new(),
            )
            .unwrap_err();
            assert!(
                matches!(error, ArchiveError::InsufficientSpace { .. }),
                "{case}: {error:?}"
            );
            assert_eq!(fs::read(&path).unwrap(), original, "{case}");
            assert_eq!(file_names(&folder), before, "{case}");
        }
    }
}

#[test]
fn a_failed_replacement_keeps_the_source_and_the_verified_output() {
    let scratch = Scratch::new();
    let (path, _) = created(&scratch, RarVersion::Rar5, 3, false);
    let original = fs::read(&path).unwrap();
    let source = open(&path).unwrap();
    let removed = BTreeSet::from([id(&source, "Field Notes/days/noise.bin")]);
    super::super::provider::fail_next_replace(std::io::ErrorKind::PermissionDenied);
    let error = save(
        &source,
        edits(&removed, &Renames::new(), None),
        SaveTarget::ReplaceSource,
    )
    .unwrap_err();
    let ArchiveError::SaveNotPublished { recovery_path, .. } = error else {
        panic!("expected a recoverable unpublished save, got {error:?}");
    };
    assert_eq!(fs::read(&path).unwrap(), original);
    let recovered = open(Path::new(&recovery_path)).unwrap();
    assert_eq!(recovered.entries.len(), source.entries.len() - 1);
    assert_tests_clean(Path::new(&recovery_path));
}

#[test]
fn a_dry_run_reviews_the_save_and_its_id_approves_it() {
    let scratch = Scratch::new();
    let (path, _) = created(&scratch, RarVersion::Rar5, 3, false);
    let source = open(&path).unwrap();
    let removed = BTreeSet::from([id(&source, "Field Notes/days/noise.bin")]);
    let existing = scratch.0.join("existing.rar");
    fs::write(&existing, b"older file").unwrap();
    let review = preview_archive_rewrite(
        &source,
        edits(&removed, &Renames::new(), Some("note")),
        SaveTarget::ReplaceExisting(&existing),
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(review.publication, Publication::ReplaceExisting);
    assert!(review.needs_confirmation());
    assert!(review.entries.is_empty());
    assert_eq!(
        review.archive_comment.map(|change| change.output_bytes),
        Some(4)
    );
    assert_eq!(fs::read(&existing).unwrap(), b"older file");
    let review_id = review.review_id.expect("a review ID on this platform");
    let error = save_archive_with_review_id(
        &source,
        edits(&removed, &Renames::new(), Some("other")),
        SaveTarget::ReplaceExisting(&existing),
        &StreamLimits::default(),
        &CancellationToken::new(),
        &review_id,
        &WorkProgressSink::default(),
    )
    .unwrap_err();
    assert!(
        matches!(error, ArchiveError::RewriteReviewChanged { .. }),
        "{error:?}"
    );
    assert_eq!(fs::read(&existing).unwrap(), b"older file");
    save_archive_with_review_id(
        &source,
        edits(&removed, &Renames::new(), Some("note")),
        SaveTarget::ReplaceExisting(&existing),
        &StreamLimits::default(),
        &CancellationToken::new(),
        &review_id,
        &WorkProgressSink::default(),
    )
    .unwrap();
    assert_eq!(comment(&open(&existing).unwrap()).as_deref(), Some("note"));
}

/// Windows seals a reviewed stage against writers before the review is
/// accepted, so nothing of the write, such as its free-space watch, may
/// still hold the stage open for writing.
#[test]
fn a_reviewed_save_into_a_new_file_is_published() {
    let scratch = Scratch::new();
    let (path, _) = created(&scratch, RarVersion::Rar5, 3, false);
    let source = open(&path).unwrap();
    let removed = BTreeSet::from([id(&source, "Field Notes/days/noise.bin")]);
    let output = scratch.0.join("reviewed.rar");
    let review = preview_archive_rewrite(
        &source,
        edits(&removed, &Renames::new(), None),
        SaveTarget::NewFile(&output),
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(review.publication, Publication::NewFile);
    assert!(!output.exists());
    let before = file_names(&scratch.0);
    let review_id = review.review_id.expect("a review ID on this platform");
    let saved = save_archive_with_review_id(
        &source,
        edits(&removed, &Renames::new(), None),
        SaveTarget::NewFile(&output),
        &StreamLimits::default(),
        &CancellationToken::new(),
        &review_id,
        &WorkProgressSink::default(),
    )
    .unwrap();
    assert_eq!(saved.report.publication, Publication::NewFile);
    assert_eq!(saved.report.entries_removed, 1);
    let mut expected = before;
    expected.insert("reviewed.rar".into());
    assert_eq!(file_names(&scratch.0), expected, "no stage is left");
    assert_eq!(
        open(&output).unwrap().entries.len(),
        source.entries.len() - 1
    );
    assert_tests_clean(&output);
}

#[test]
fn rar13_and_unknown_method_archives_have_editing_turned_off() {
    // Encrypted archives are edited with the session's password (#507).
    for (archive, reason) in [
        ("rar13/README.RAR", "RAR 1.3"),
        (
            "rar50/algorithm_version_2.rar",
            "compression method ArcForge does not know",
        ),
    ] {
        let snapshot = open(&fixture(archive)).unwrap();
        let capabilities = snapshot.capabilities();
        for capability in [
            ArchiveCapability::Delete,
            ArchiveCapability::Rename,
            ArchiveCapability::EditComment,
            ArchiveCapability::SaveCopy,
            ArchiveCapability::ReplaceArchive,
        ] {
            assert!(
                !capabilities.supports(capability),
                "{archive}: {capability:?}"
            );
            assert!(capabilities.unavailable_reason(capability).is_some());
        }
        assert!(
            snapshot
                .warnings
                .iter()
                .any(|warning| warning.starts_with("Editing is turned off")
                    && warning.contains(reason)),
            "{archive}: {:?}",
            snapshot.warnings
        );
        let scratch = Scratch::new();
        let output = scratch.0.join("never.rar");
        let removed = BTreeSet::from([0]);
        let error = save(
            &snapshot,
            edits(&removed, &Renames::new(), None),
            SaveTarget::NewFile(&output),
        )
        .unwrap_err();
        assert!(
            matches!(&error, ArchiveError::Unsupported(message) if message.contains(reason)),
            "{archive}: {error:?}"
        );
        assert!(!output.exists());
    }
    // A locked archive: RAR does not change it.
    let scratch = Scratch::new();
    let mut builder = rars::Builder::new(rars::ArchiveVersion::Rar50)
        .archive_metadata(None, true, false)
        .unwrap();
    builder
        .add_bytes(b"a.txt".to_vec(), b"first".to_vec(), None, None)
        .unwrap();
    builder
        .add_bytes(b"b.txt".to_vec(), b"second".to_vec(), None, None)
        .unwrap();
    let locked = scratch.0.join("locked.rar");
    fs::write(&locked, builder.to_bytes().unwrap()).unwrap();
    let snapshot = open(&locked).unwrap();
    assert_eq!(detail(&snapshot, "Locked").as_deref(), Some("Yes"));
    assert!(!snapshot.capabilities().supports(ArchiveCapability::Delete));
    assert!(
        snapshot
            .warnings
            .iter()
            .any(|warning| warning.contains("locked")),
        "{:?}",
        snapshot.warnings
    );
}

/// Each member's host system and whether its name has a Unicode field, read
/// with rars.
fn headers(path: &Path) -> Vec<(Vec<u8>, Option<u64>, bool)> {
    let archive = rars::ArchiveReader::read_reader_with_options(
        fs::File::open(path).unwrap(),
        rars::ArchiveReadOptions::new(),
    )
    .unwrap();
    archive
        .members()
        .map(|member| {
            let unicode = member.name_is_unicode();
            (member.meta.name, member.meta.host_os, unicode)
        })
        .collect()
}

#[test]
fn members_made_on_windows_keep_their_host_and_ascii_names_gain_no_unicode_field() {
    for archive in [
        "rar15_40/rar300/solid_rar300.rar",
        "rar15_40/rar250/unpack20_audio_text.rar",
        "rar15_40/rar420/ext_time_rar420.rar",
    ] {
        let scratch = Scratch::new();
        let path = scratch.0.join("windows.rar");
        fs::copy(fixture(archive), &path).unwrap();
        let before = headers(&path);
        assert!(
            before.iter().any(|(_, host, _)| *host == Some(2)),
            "{archive} has a member made on Windows: {before:?}"
        );
        let source = open(&path).unwrap();
        assert!(
            source.capabilities().supports(ArchiveCapability::SaveCopy),
            "{archive}: {:?}",
            source.warnings
        );
        let files: Vec<_> = source
            .entries
            .iter()
            .filter(|entry| entry.kind == EntryKind::File)
            .collect();
        // Swap two names when there are two files, so the save goes through
        // temporary names; otherwise rename the one file.
        let renamed = match files.as_slice() {
            [first, second, ..] => Renames::from([
                (first.id, Arc::from(second.name.display.as_str())),
                (second.id, Arc::from(first.name.display.as_str())),
            ]),
            [only] => Renames::from([(only.id, Arc::from("renamed.bin"))]),
            [] => panic!("{archive} has no file"),
        };
        let output = scratch.0.join("edited.rar");
        save(
            &source,
            edits(&BTreeSet::new(), &renamed, None),
            SaveTarget::NewFile(&output),
        )
        .unwrap_or_else(|error| panic!("{archive}: {error}"));
        let after = headers(&output);
        assert_eq!(after.len(), before.len(), "{archive}");
        for ((_, host_before, _), (name, host_after, unicode)) in before.iter().zip(&after) {
            assert_eq!(host_before, host_after, "{archive}: {name:?}");
            assert!(
                !(*unicode && name.is_ascii()),
                "{archive}: {name:?} gained a Unicode field"
            );
        }
        assert_decodes(&output);
        if unrar_accepts(&path) == Some(true) {
            assert_tests_clean(&output);
        }
    }
}

#[test]
fn hard_links_and_copies_follow_their_file_into_a_renamed_folder() {
    let scratch = Scratch::new();
    let path = scratch.0.join("links.rar");
    fs::copy(fixture("rar50/flat_links.rar"), &path).unwrap();
    let source = open(&path).unwrap();
    assert!(
        source.capabilities().supports(ArchiveCapability::SaveCopy),
        "{:?}",
        source.warnings
    );
    let renamed = plan_rename(
        &source,
        &BTreeSet::new(),
        RenameTarget::Folder("c"),
        "d",
        &CancellationToken::new(),
    )
    .unwrap();
    let output = scratch.0.join("moved.rar");
    save(
        &source,
        edits(&BTreeSet::new(), &renamed, None),
        SaveTarget::NewFile(&output),
    )
    .unwrap();
    let reopened = open(&output).unwrap();
    let source_name = |name: &str| {
        let entry = reopened
            .entries
            .iter()
            .find(|entry| entry.name.display == name)
            .unwrap_or_else(|| panic!("{name} is listed"));
        let source = match entry.link {
            Some(EntryLink::HardLink { source } | EntryLink::Copy { source }) => source,
            ref other => panic!("{name}: {other:?}"),
        };
        reopened.entries[source as usize].name.display.clone()
    };
    assert_eq!(source_name("b/hard.txt"), "d/target.txt");
    assert_eq!(source_name("b/copy.txt"), "d/target.txt");
    assert_tests_clean(&output);
}

/// RAR 2.0 to 4 archives with a recovery record are edited, and the save
/// writes the record again in the form the source used: it repairs damage
/// in the saved archive, and official UnRAR tests the result.
#[test]
fn a_rar_2_to_4_recovery_record_is_written_again() {
    let scratch = Scratch::new();
    let made = scratch.0.join("made-rr.rar");
    let mut builder = rars::Builder::new(rars::ArchiveVersion::Rar40).recovery_percent(Some(5));
    for (name, line) in [
        ("notes/a.txt", "alpha line\n"),
        ("notes/b.txt", "beta line\n"),
        ("c.txt", "gamma line\n"),
    ] {
        builder
            .add_bytes(
                name.as_bytes().to_vec(),
                line.repeat(4000).into_bytes(),
                None,
                None,
            )
            .unwrap();
    }
    builder.write_to_path(&made, None).unwrap();
    for (case, source_path, delete) in [
        (
            "RAR 2.50 protect header",
            fixture("rar15_40/rar250_protect_head_rr5.rar"),
            false,
        ),
        (
            "RAR 3.00 recovery record",
            fixture("rar15_40/rar300/with_recovery_rar300.rar"),
            false,
        ),
        ("rars RAR 4 recovery record", made, true),
    ] {
        let path = scratch.0.join("source.rar");
        fs::copy(&source_path, &path).unwrap();
        let source = open(&path).unwrap();
        assert_eq!(
            detail(&source, "Recovery record").as_deref(),
            Some("Yes"),
            "{case}"
        );
        assert!(
            source.capabilities().supports(ArchiveCapability::Rename),
            "{case}: {:?}",
            source.warnings
        );
        let before: BTreeMap<_, _> = extract_all(&source).into_iter().collect();
        let first = source.entries[0].name.display.clone();
        let renamed = Renames::from([(source.entries[0].id, Arc::from("renamed.bin"))]);
        let removed = if delete {
            BTreeSet::from([id(&source, "c.txt")])
        } else {
            BTreeSet::new()
        };
        let output = scratch.0.join("edited.rar");
        let _ = fs::remove_file(&output);
        save(
            &source,
            edits(&removed, &renamed, None),
            SaveTarget::NewFile(&output),
        )
        .unwrap_or_else(|error| panic!("{case}: {error}"));
        let reopened = open(&output).unwrap();
        assert_eq!(
            detail(&reopened, "Recovery record").as_deref(),
            Some("Yes"),
            "{case}"
        );
        let after: BTreeMap<_, _> = extract_all(&reopened).into_iter().collect();
        assert_eq!(after["renamed.bin"], before[&first], "{case}");
        assert_eq!(after.len(), before.len() - removed.len(), "{case}");
        assert_tests_clean(&output);

        // The written record rebuilds a damaged byte of the first file.
        let good = fs::read(&output).unwrap();
        let first_data = packed_data(&output)
            .into_iter()
            .find(|(name, _)| name.as_slice() == b"renamed.bin")
            .map(|(_, data)| data)
            .unwrap();
        let at = good
            .windows(first_data.len().min(64))
            .position(|window| window == &first_data[..first_data.len().min(64)])
            .unwrap()
            + first_data.len() / 2;
        let mut damaged = good.clone();
        damaged[at] ^= 0x55;
        let damaged_path = scratch.0.join("damaged.rar");
        fs::write(&damaged_path, &damaged).unwrap();
        let repaired = rars::ArchiveReader::read_path(&damaged_path)
            .unwrap()
            .repair_recovery()
            .unwrap_or_else(|error| panic!("{case}: {error}"));
        assert!(
            repaired == good,
            "{case}: the record does not repair the saved archive"
        );
        fs::remove_file(&damaged_path).unwrap();
        fs::remove_file(&path).unwrap();
    }
}

/// A save that packs a damaged file again finds the damage and says so,
/// rather than reporting a changed source.
#[test]
fn a_damaged_file_in_the_source_is_reported_as_damaged_not_as_a_changed_source() {
    let scratch = Scratch::new();
    let (path, _) = created(&scratch, RarVersion::Rar5, 1, true);
    let rars::Archive::Rar50Plus(archive) = rars::ArchiveReader::read_path(&path).unwrap() else {
        panic!("RAR 5 output");
    };
    let range = archive
        .files()
        .find(|file| file.name == b"Field Notes/readings.csv")
        .map(|file| file.block.data_range.clone())
        .expect("the CSV");
    let mut bytes = fs::read(&path).unwrap();
    bytes[range.start + range.len() / 2] ^= 0x20;
    fs::write(&path, &bytes).unwrap();
    let source = open(&path).unwrap();
    let removed = BTreeSet::from([id(&source, "Field Notes/days/late/README.txt")]);
    let output = scratch.0.join("edited.rar");
    let error = save(
        &source,
        edits(&removed, &Renames::new(), None),
        SaveTarget::NewFile(&output),
    )
    .unwrap_err();
    assert!(
        matches!(&error, ArchiveError::InvalidArchive(message) if message.contains("damaged in the source archive")),
        "{error:?}"
    );
    assert!(!output.exists());
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

/// A save of a non-solid archive without a recovery record decodes nothing
/// it keeps: a damaged file it does not change keeps its packed bytes as
/// they were, as RAR keeps them, the report says nothing checked them, and
/// Test still finds the damage (#448).
#[test]
fn a_damaged_file_a_save_keeps_is_copied_without_decoding() {
    for version in [RarVersion::Rar5, RarVersion::Rar4] {
        let scratch = Scratch::new();
        let (path, _) = created(&scratch, version, 0, false);
        let mut bytes = fs::read(&path).unwrap();
        let at = bytes
            .windows(10)
            .position(|window| window == b"time,depth")
            .expect("the stored CSV");
        bytes[at] ^= 0x20;
        fs::write(&path, &bytes).unwrap();
        let source = open(&path).unwrap();
        let removed = BTreeSet::from([id(&source, "Field Notes/days/late/README.txt")]);
        let output = scratch.0.join("edited.rar");
        let saved = save(
            &source,
            edits(&removed, &Renames::new(), None),
            SaveTarget::NewFile(&output),
        )
        .unwrap_or_else(|error| panic!("{version:?}: {error}"));
        assert!(!saved.report.retained_crc32_verified, "{version:?}");
        assert!(saved.report.retained_copied > 0, "{version:?}");
        assert_eq!(
            saved.report.retained_unverified, saved.report.retained_copied,
            "{version:?}: no recovery record checked the copies"
        );
        let csv = |path: &Path| {
            packed_data(path)
                .into_iter()
                .find(|(name, _)| name.ends_with(b"readings.csv"))
                .map(|(_, data)| data)
                .unwrap()
        };
        assert_eq!(csv(&output), csv(&path), "{version:?}");
        let report = test_archive(
            &open(&output).unwrap(),
            &BTreeSet::new(),
            IntegrityMode::Test,
            &StreamLimits::user_started(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(report.damaged, 1, "{version:?}: {:?}", report.entries);
        assert_ne!(unrar_accepts(&output), Some(true), "{version:?}");
        assert_eq!(fs::read(&path).unwrap(), bytes, "{version:?}");
    }
}

/// A save keeps a self-extracting archive's program byte for byte in front
/// of the archive written again, in a new file and in place (#423).
#[test]
fn saving_a_self_extracting_rar_keeps_its_program_byte_for_byte() {
    use super::sfx_tests::{Stub, self_extracting};

    for (case, kind, length) in [
        ("rar5", Stub::Windows, 70_013),
        ("rar4 solid", Stub::Linux, 4_096),
        (
            "official rar 7.23 with quick open, recovery record and comment",
            Stub::MacOs,
            221_592,
        ),
    ] {
        let scratch = Scratch::new();
        let archive = match case {
            "rar5" => fs::read(created(&scratch, RarVersion::Rar5, 3, false).0).unwrap(),
            "rar4 solid" => fs::read(created(&scratch, RarVersion::Rar4, 1, true).0).unwrap(),
            _ => fs::read(fixture("rar50/rar723_unix_qo_rr_comment.rar")).unwrap(),
        };
        let (path, stub) = self_extracting(&scratch.0, "setup.exe", kind, length, &archive);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let source = open(&path).unwrap();
        for capability in [
            ArchiveCapability::Delete,
            ArchiveCapability::Rename,
            ArchiveCapability::EditComment,
            ArchiveCapability::SaveCopy,
            ArchiveCapability::ReplaceArchive,
        ] {
            assert!(
                source.capabilities().supports(capability),
                "{case}: {capability:?} {:?}",
                source.warnings
            );
        }
        let starts = detail(&source, "Archive starts at");
        assert!(starts.is_some(), "{case}");
        let before: BTreeMap<_, _> = extract_all(&source).into_iter().collect();
        let last = source
            .entries
            .iter()
            .rposition(|entry| entry.kind == EntryKind::File)
            .unwrap();
        let dropped = source.entries[last].name.display.clone();

        // Save As: the program, then the archive without the deleted file.
        let output = scratch.0.join("edited.exe");
        let removed = BTreeSet::from([last as u64]);
        let saved = save(
            &source,
            edits(&removed, &Renames::new(), None),
            SaveTarget::NewFile(&output),
        )
        .unwrap_or_else(|error| panic!("{case}: {error}"));
        assert_eq!(saved.report.entries_removed, 1, "{case}");
        assert_eq!(
            detail(&saved.snapshot, "Archive starts at"),
            starts,
            "{case}"
        );
        let written = fs::read(&output).unwrap();
        assert_eq!(&written[..length], &stub[..], "{case}: the program changed");
        // The new file is a program that can be run, with the permissions of
        // any new file besides.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&output).unwrap().permissions().mode();
            let new = scratch.0.join(format!("new-{case}").replace(' ', "-"));
            fs::write(&new, b"").unwrap();
            let new = fs::metadata(&new).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode & 0o777, new | (new & 0o444) >> 2, "{case}");
        }
        let reopened = open(&output).unwrap();
        assert_eq!(reopened.metadata_revision, saved.snapshot.metadata_revision);
        assert_eq!(detail(&reopened, "Self-extracting").as_deref(), Some("Yes"));
        assert_eq!(detail(&reopened, "Archive starts at"), starts, "{case}");
        assert_eq!(detail(&reopened, "Version"), detail(&source, "Version"));
        assert_eq!(
            detail(&reopened, "Recovery record"),
            detail(&source, "Recovery record"),
            "{case}"
        );
        assert_eq!(comment(&reopened), comment(&source), "{case}");
        let after: BTreeMap<_, _> = extract_all(&reopened).into_iter().collect();
        let mut expected = before.clone();
        expected.remove(&dropped);
        assert_eq!(after, expected, "{case}");
        assert_tests_clean(&output);
        // The archive after the program is a RAR archive of its own.
        let alone = scratch.0.join("alone.rar");
        fs::write(&alone, &written[length..]).unwrap();
        assert_eq!(names(&open(&alone).unwrap()), names(&reopened), "{case}");

        // Save in place keeps the program and the file's permissions.
        let source = open(&path).unwrap();
        let first = source
            .entries
            .iter()
            .position(|entry| entry.kind == EntryKind::File)
            .unwrap();
        let renamed = Renames::from([(first as u64, Arc::from("renamed.bin"))]);
        save(
            &source,
            edits(&BTreeSet::new(), &renamed, Some("Second edition")),
            SaveTarget::ReplaceSource,
        )
        .unwrap_or_else(|error| panic!("{case}: {error}"));
        let written = fs::read(&path).unwrap();
        assert_eq!(&written[..length], &stub[..], "{case}: the program changed");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o755, "{case}");
        }
        let reopened = open(&path).unwrap();
        assert_eq!(detail(&reopened, "Archive starts at"), starts, "{case}");
        assert_eq!(comment(&reopened).as_deref(), Some("Second edition"));
        assert!(names(&reopened).contains(&"renamed.bin"), "{case}");
        assert_tests_clean(&path);
    }
}

/// A non-solid archive rars wrote with three compressible files, with a
/// recovery record when `recovery` is set.
fn three_files(path: &Path, version: rars::ArchiveVersion, recovery: bool) {
    let mut builder = rars::Builder::new(version).recovery_percent(recovery.then_some(5));
    for (name, line) in [
        ("a.txt", "alpha line\n"),
        ("b.txt", "beta line\n"),
        ("c.txt", "gamma line\n"),
    ] {
        builder
            .add_bytes(
                name.as_bytes().to_vec(),
                line.repeat(4000).into_bytes(),
                None,
                None,
            )
            .unwrap();
    }
    builder.write_to_path(path, None).unwrap();
}

/// Where the packed bytes of the file `name` lie in the archive at `path`.
fn packed_range(path: &Path, name: &[u8]) -> std::ops::Range<usize> {
    match rars::ArchiveReader::read_path(path).unwrap() {
        rars::Archive::Rar50Plus(archive) => archive
            .files()
            .find(|file| file.name == name)
            .map(|file| file.block.data_range.clone()),
        rars::Archive::Rar15To40(archive) => archive
            .files()
            .find(|file| file.name == name)
            .map(|file| file.packed_range.clone()),
        _ => None,
    }
    .unwrap_or_else(|| panic!("{} in {}", String::from_utf8_lossy(name), path.display()))
}

/// Flip one byte in the middle of the packed data of `name`.
pub(super) fn damage(path: &Path, name: &[u8]) {
    let range = packed_range(path, name);
    let mut bytes = fs::read(path).unwrap();
    bytes[range.start + range.len() / 2] ^= 0x55;
    fs::write(path, bytes).unwrap();
}

/// A save copies the files it keeps without decoding them, and writes a
/// recovery record of its own. When the source's record finds a kept file
/// damaged, the save stops and asks for a repair first, both to a new file
/// and in place, rather than protect the damage with a new record (#448).
#[test]
fn a_kept_file_the_recovery_record_finds_damaged_stops_the_save() {
    for version in [rars::ArchiveVersion::Rar50, rars::ArchiveVersion::Rar40] {
        for in_place in [false, true] {
            let case = format!("{version:?}, in place: {in_place}");
            let scratch = Scratch::new();
            let path = scratch.0.join("source.rar");
            three_files(&path, version, true);
            damage(&path, b"a.txt");
            let bytes = fs::read(&path).unwrap();
            let source = open(&path).unwrap();
            assert_eq!(
                detail(&source, "Recovery record").as_deref(),
                Some("Yes"),
                "{case}"
            );
            let removed = BTreeSet::from([id(&source, "c.txt")]);
            let output = scratch.0.join("edited.rar");
            let target = if in_place {
                SaveTarget::ReplaceSource
            } else {
                SaveTarget::NewFile(&output)
            };
            let error = save(&source, edits(&removed, &Renames::new(), None), target).unwrap_err();
            assert!(
                matches!(&error, ArchiveError::InvalidArchive(message)
                    if message.starts_with("a.txt is damaged") && message.contains("repair the archive")),
                "{case}: {error:?}"
            );
            assert_eq!(fs::read(&path).unwrap(), bytes, "{case}");
            assert_eq!(
                file_names(&scratch.0),
                BTreeSet::from(["source.rar".to_owned()]),
                "{case}"
            );
        }
    }
}

/// Damage the record finds outside the files a save keeps does not stop
/// it: the kept files are decoded from the source and checked, then copied.
#[test]
fn damage_outside_the_kept_files_lets_the_save_check_them_by_decoding() {
    for version in [rars::ArchiveVersion::Rar50, rars::ArchiveVersion::Rar40] {
        let scratch = Scratch::new();
        let path = scratch.0.join("source.rar");
        three_files(&path, version, true);
        damage(&path, b"c.txt");
        let source = open(&path).unwrap();
        let removed = BTreeSet::from([id(&source, "c.txt")]);
        let output = scratch.0.join("edited.rar");
        let saved = save(
            &source,
            edits(&removed, &Renames::new(), None),
            SaveTarget::NewFile(&output),
        )
        .unwrap_or_else(|error| panic!("{version:?}: {error}"));
        assert!(saved.report.retained_crc32_verified, "{version:?}");
        assert_eq!(saved.report.retained_copied, 0, "{version:?}");
        assert_eq!(saved.report.retained_unverified, 0, "{version:?}");
        let (before, after) = (packed_data(&path), packed_data(&output));
        for name in [&b"a.txt"[..], b"b.txt"] {
            assert_eq!(after[name], before[name], "{version:?}");
        }
        assert_eq!(
            detail(&open(&output).unwrap(), "Recovery record").as_deref(),
            Some("Yes")
        );
        assert_tests_clean(&output);
    }
}

/// An undamaged source with a recovery record: the record checks the files
/// a save copies, and the report says so.
#[test]
fn the_recovery_record_checks_the_files_a_save_copies() {
    for version in [rars::ArchiveVersion::Rar50, rars::ArchiveVersion::Rar40] {
        let scratch = Scratch::new();
        let path = scratch.0.join("source.rar");
        three_files(&path, version, true);
        let source = open(&path).unwrap();
        let removed = BTreeSet::from([id(&source, "c.txt")]);
        let output = scratch.0.join("edited.rar");
        let saved = save(
            &source,
            edits(&removed, &Renames::new(), None),
            SaveTarget::NewFile(&output),
        )
        .unwrap_or_else(|error| panic!("{version:?}: {error}"));
        assert_eq!(saved.report.retained_copied, 2, "{version:?}");
        assert_eq!(saved.report.retained_unverified, 0, "{version:?}");
        assert!(!saved.report.retained_crc32_verified, "{version:?}");
        assert_tests_clean(&output);
    }
}

/// The read-back compares each copied file's packed bytes with the
/// source's, and its coding: a stage that differs in either is not
/// published.
#[test]
fn the_read_back_compares_the_packed_bytes_and_coding_of_copied_files() {
    for (version, fault) in [
        (rars::ArchiveVersion::Rar50, "data"),
        (rars::ArchiveVersion::Rar40, "data"),
        (rars::ArchiveVersion::Rar40, "solid flag"),
    ] {
        let case = format!("{version:?}, {fault}");
        let scratch = Scratch::new();
        let path = scratch.0.join("source.rar");
        three_files(&path, version, false);
        let bytes = fs::read(&path).unwrap();
        let source = open(&path).unwrap();
        let removed = BTreeSet::from([id(&source, "c.txt")]);
        let output = scratch.0.join("edited.rar");
        let solid_flag = fault == "solid flag";
        rewrite::after_next_write(move |stage| {
            use std::io::{Read, Seek, SeekFrom, Write};
            let mut written = Vec::new();
            stage.seek(SeekFrom::Start(0)).unwrap();
            stage.read_to_end(&mut written).unwrap();
            let archive = rars::ArchiveReader::read(&written).unwrap();
            if solid_flag {
                // Mark a.txt solid and give its header a valid checksum,
                // so only the coding differs.
                let rars::Archive::Rar15To40(archive) = archive else {
                    panic!("RAR 4 stage");
                };
                let header = archive
                    .files()
                    .find(|file| file.name == b"a.txt")
                    .map(|file| file.block.clone())
                    .unwrap();
                let at = header.offset;
                let flags = header.flags | 0x10;
                written[at + 3..at + 5].copy_from_slice(&flags.to_le_bytes());
                let size = usize::from(header.head_size);
                let crc = crc32(&written[at + 2..at + size]) as u16;
                written[at..at + 2].copy_from_slice(&crc.to_le_bytes());
            } else {
                let range = match archive {
                    rars::Archive::Rar50Plus(archive) => archive
                        .files()
                        .find(|file| file.name == b"a.txt")
                        .map(|file| file.block.data_range.clone()),
                    rars::Archive::Rar15To40(archive) => archive
                        .files()
                        .find(|file| file.name == b"a.txt")
                        .map(|file| file.packed_range.clone()),
                    _ => None,
                }
                .unwrap();
                written[range.start + range.len() / 2] ^= 0x55;
            }
            stage.seek(SeekFrom::Start(0)).unwrap();
            stage.write_all(&written).unwrap();
        });
        let error = save(
            &source,
            edits(&removed, &Renames::new(), None),
            SaveTarget::NewFile(&output),
        )
        .unwrap_err();
        let expected = if solid_flag {
            "does not keep how a.txt is packed as it was"
        } else {
            "does not keep the packed data of a.txt as it was"
        };
        assert!(
            matches!(&error, ArchiveError::InvalidArchive(message) if message.contains(expected)),
            "{case}: {error:?}"
        );
        assert!(!output.exists(), "{case}");
        assert_eq!(fs::read(&path).unwrap(), bytes, "{case}");
    }
}

/// CRC-32 (IEEE), bit by bit: enough for a header.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// Whether official UnRAR 7 or later, when `ARCFORGE_UNRAR` names it, tests
/// `path` with a dictionary of up to 5 GiB allowed. UnRAR 6 cannot decode
/// RAR 7 compression, so it gives `None`.
fn unrar7_accepts(path: &Path) -> Option<bool> {
    let unrar = std::env::var_os("ARCFORGE_UNRAR")?;
    let banner = std::process::Command::new(&unrar)
        .output()
        .expect("run UnRAR");
    let banner = String::from_utf8_lossy(&banner.stdout);
    let major: u32 = banner
        .split_whitespace()
        .skip_while(|word| *word != "UNRAR")
        .nth(1)?
        .split('.')
        .next()?
        .parse()
        .ok()?;
    if major < 7 {
        return None;
    }
    let status = std::process::Command::new(unrar)
        .args(["t", "-idq", "-mdx5g"])
        .arg(path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .expect("run UnRAR");
    Some(status.success())
}

/// A non-solid archive with files packed with RAR 7 compression is edited:
/// the save copies their packed data and headers as they were and never
/// packs them again (#448).
#[test]
fn files_packed_with_rar_7_compression_are_copied_by_a_save() {
    let scratch = Scratch::new();
    let path = rar7_archive(&scratch);
    let source = open(&path).unwrap();
    assert_eq!(detail(&source, "Solid").as_deref(), Some("No"));
    for operation in [ArchiveCapability::Delete, ArchiveCapability::Rename] {
        assert!(
            source.capabilities().supports(operation),
            "{operation:?}: {:?}",
            source.warnings
        );
    }
    let removed = BTreeSet::from([id(&source, "c.txt")]);
    let renamed = Renames::from([(id(&source, "b.txt"), Arc::from("renamed.txt"))]);
    let output = scratch.0.join("edited.rar");
    let saved = save(
        &source,
        edits(&removed, &renamed, Some("RAR 7 files")),
        SaveTarget::NewFile(&output),
    )
    .unwrap();
    assert_eq!(saved.report.retained_copied, 2);
    let (before, after) = (packed_data(&path), packed_data(&output));
    assert_eq!(after[&b"a.txt"[..]], before[&b"a.txt"[..]]);
    assert_eq!(after[&b"renamed.txt"[..]], before[&b"b.txt"[..]]);
    let info = |path: &Path, name: &[u8]| match rars::ArchiveReader::read_path(path).unwrap() {
        rars::Archive::Rar50Plus(archive) => archive
            .files()
            .find(|file| file.name == name)
            .map(|file| file.compression_info)
            .unwrap(),
        _ => panic!("RAR 5 format"),
    };
    assert_eq!(info(&output, b"a.txt"), info(&path, b"a.txt"));
    assert_eq!(info(&output, b"renamed.txt"), info(&path, b"b.txt"));
    assert_eq!(info(&output, b"a.txt") & 0x3f, 1, "still RAR 7 compression");
    let reopened = open(&output).unwrap();
    assert_eq!(names(&reopened), ["a.txt", "renamed.txt"]);
    assert_eq!(comment(&reopened).as_deref(), Some("RAR 7 files"));
    assert_ne!(unrar7_accepts(&output), Some(false));
}

/// A save decodes the files it keeps, to check them or to pack them
/// again, so it checks their windows before it writes anything: a kept
/// file whose window is over 4 GiB stops the save until the user agrees,
/// as RAR reads such a dictionary only when allowed (#583). The first
/// file's header is patched to declare 5 GiB of data and an 8 GiB
/// dictionary; with it deleted, the save needs only the other files.
#[test]
fn a_save_checks_the_windows_of_the_files_it_keeps_before_writing() {
    const GIB: u64 = 1024 * 1024 * 1024;
    let scratch = Scratch::new();
    let path = scratch.0.join("large.rar");
    fs::write(
        &path,
        with_file_headers(
            &fs::read(rar7_archive(&scratch)).unwrap(),
            |file, size, info| {
                if file == 0 {
                    *size = 5 * GIB;
                    *info = with_dictionary(*info, 16, 0);
                }
            },
        ),
    )
    .unwrap();
    let _available = test_memory::set(64 * GIB);
    let source = open(&path).unwrap();
    let output = scratch.0.join("edited.rar");
    let save = |removed: &str| {
        let removed = BTreeSet::from([id(&source, removed)]);
        save_archive(
            &source,
            edits(&removed, &Renames::new(), None),
            SaveTarget::NewFile(&output),
            &StreamLimits::user_started(),
            &CancellationToken::new(),
        )
    };
    assert_eq!(
        save("b.txt").map(|_| ()),
        Err(ArchiveError::MemoryNeeded {
            needed: 5 * GIB,
            limit: MemoryLimit::Unasked { bytes: 4 * GIB },
        })
    );
    assert!(!output.exists());
    save("a.txt").unwrap();
    assert_eq!(names(&open(&output).unwrap()), ["b.txt", "c.txt"]);
}

/// A RAR 7 file the writer would pack again keeps editing off: in a solid
/// archive every file is packed again.
#[test]
fn a_solid_archive_with_rar_7_files_keeps_editing_off() {
    let scratch = Scratch::new();
    let path = scratch.0.join("solid7.rar");
    // A dictionary that is not a power of two needs RAR 7 compression, and
    // more than 128 KiB of data keeps it from being fitted down.
    let mut builder = rars::Builder::new(rars::ArchiveVersion::Rar70)
        .solid(true)
        .dictionary_size(Some(192 << 10));
    for name in ["a.txt", "b.txt"] {
        builder
            .add_bytes(
                name.as_bytes().to_vec(),
                format!("{name} line\n").repeat(16_000).into_bytes(),
                None,
                None,
            )
            .unwrap();
    }
    builder.write_to_path(&path, None).unwrap();
    let source = open(&path).unwrap();
    assert_eq!(detail(&source, "Solid").as_deref(), Some("Yes"));
    assert!(!source.capabilities().supports(ArchiveCapability::Delete));
    assert!(
        source
            .warnings
            .iter()
            .any(|warning| warning.starts_with("Editing is turned off")
                && warning.contains("RAR 7 compression would have to be packed again")),
        "{:?}",
        source.warnings
    );
}
