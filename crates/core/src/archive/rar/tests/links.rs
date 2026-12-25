//! RAR symbolic links, hard links and file copies: extraction places them
//! under the link rules, and Test reads them. Hostile archives are built
//! with the rars writer.
//!
//! Windows creates symbolic links only in Developer Mode or with the Create
//! symbolic links privilege. There a link may instead be reported as not
//! created, which these tests accept, but never written as a file.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use rars::{ArchiveMember, ArchiveMemberDetail, ArchiveReader, ArchiveVersion, Builder, Timestamp};
use same_file::is_same_file;

use super::super::super::extraction::one_file;
use super::super::super::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, EntryKind, EntryLink,
    EntryVerdict, ExtractionLimits, ExtractionOptions, ExtractionReport, ExtractionSelection,
    ExtractionStatus, IntegrityMode, SkipReason, StreamLimits, TestOutcome, extract_archive_with,
    preview_entry, preview_extraction, test_archive,
};
use super::{Scratch, fixture, open, sha256};

fn extract_with(
    snapshot: &ArchiveSnapshot,
    selection: ExtractionSelection,
    destination: &Path,
    options: &ExtractionOptions,
) -> Result<ExtractionReport, ArchiveError> {
    extract_archive_with(
        snapshot,
        &selection,
        destination,
        options,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
}

fn extract(snapshot: &ArchiveSnapshot, destination: &Path) -> ExtractionReport {
    extract_options(snapshot, destination, false)
}

fn extract_options(
    snapshot: &ArchiveSnapshot,
    destination: &Path,
    preserve_metadata: bool,
) -> ExtractionReport {
    let options = ExtractionOptions {
        preserve_metadata,
        ..ExtractionOptions::default()
    };
    let report = extract_with(snapshot, ExtractionSelection::All, destination, &options).unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
    report
}

/// Write the builder's archive in `scratch` and open it.
fn crafted(scratch: &Scratch, name: &str, builder: &Builder) -> ArchiveSnapshot {
    let path = scratch.0.join(name);
    fs::write(&path, builder.to_bytes().unwrap()).unwrap();
    open(&path).unwrap()
}

/// A member of a fixture, to copy the header fields of a redirection from.
fn template(name: &str, index: usize) -> ArchiveMember {
    let archive = ArchiveReader::read_owned(fs::read(fixture(name)).unwrap()).unwrap();
    archive.members().nth(index).unwrap()
}

fn redirect(member: &mut ArchiveMember, kind: u64, flags: u64, target: &str) {
    let ArchiveMemberDetail::Rar50Plus {
        redirection: Some(link),
        ..
    } = &mut member.detail
    else {
        panic!("a RAR 5 redirection");
    };
    link.redirection_type = kind;
    link.flags = flags;
    link.target_name = target.as_bytes().to_vec();
}

/// A Windows symbolic link (kind 2) or junction (kind 3).
fn windows_link(name: &str, kind: u64, target: &str, directory: bool) -> ArchiveMember {
    let mut member = template("rar50/wild/symlink.rar", 1);
    member.meta.name = name.as_bytes().to_vec();
    member.meta.host_os = Some(0);
    member.meta.file_attr = 0x400 | if directory { 0x10 } else { 0x20 };
    member.meta.is_directory = directory;
    redirect(&mut member, kind, u64::from(directory), target);
    member
}

/// A hard link (kind 4) or file copy (kind 5) to `target` of `size` bytes.
fn reference(name: &str, kind: u64, target: &str, size: u64) -> ArchiveMember {
    let mut member = template("rar50/wild/hardlink.rar", 1);
    member.meta.name = name.as_bytes().to_vec();
    member.meta.unpacked_size = size;
    redirect(&mut member, kind, 0, target);
    member
}

fn entries_in(path: &Path) -> BTreeSet<String> {
    fs::read_dir(path)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

/// The target of the link at `path`, or `None` when the system refused to
/// create it, which only Windows does, as the report then says.
fn created_link(report: &ExtractionReport, out: &Path, path: &str) -> Option<PathBuf> {
    match fs::symlink_metadata(out.join(path)) {
        Ok(metadata) => {
            assert!(metadata.file_type().is_symlink(), "{path} is a link");
            Some(fs::read_link(out.join(path)).unwrap())
        }
        Err(error) => {
            if !cfg!(windows) {
                panic!("{path} is missing: {error}");
            }
            assert!(
                report.skipped.iter().any(|skipped| {
                    skipped.path == path && skipped.reason == SkipReason::LinkNotCreated
                }),
                "{path} is reported as not created"
            );
            None
        }
    }
}

/// Links the system refused to create.
fn not_created(report: &ExtractionReport) -> u64 {
    report
        .skipped
        .iter()
        .filter(|skipped| skipped.reason == SkipReason::LinkNotCreated)
        .count() as u64
}

/// The skipped outputs other than links the system refused to create.
fn refused(report: &ExtractionReport) -> Vec<(&str, SkipReason)> {
    report
        .skipped
        .iter()
        .filter(|skipped| skipped.reason != SkipReason::LinkNotCreated)
        .map(|skipped| (skipped.path.as_str(), skipped.reason))
        .collect()
}

fn same_file(left: &Path, right: &Path) -> bool {
    is_same_file(left, right).unwrap()
}

fn modified_seconds(path: &Path) -> u64 {
    fs::metadata(path)
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

#[test]
fn hard_links_and_copies_become_files_and_name_their_source() {
    let snapshot = open(&fixture("rar50/flat_links.rar")).unwrap();
    let kind = |id: usize| (snapshot.entries[id].kind, snapshot.entries[id].link.clone());
    assert_eq!(
        kind(2),
        (EntryKind::File, Some(EntryLink::HardLink { source: 0 }))
    );
    assert_eq!(
        kind(3),
        (EntryKind::File, Some(EntryLink::Copy { source: 0 }))
    );
    assert_eq!(
        kind(4),
        (
            EntryKind::Symlink,
            Some(EntryLink::Symbolic {
                target: Some("/etc/hosts".into()),
                directory: Some(false),
                junction: false,
            })
        )
    );
    // A hard link or copy previews the data of the file it names.
    let preview = preview_entry(
        &snapshot,
        3,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(preview.bytes, b"target\n");
}

#[test]
fn links_inside_the_destination_are_created_and_others_refused() {
    let snapshot = open(&fixture("rar50/flat_links.rar")).unwrap();
    for preserve_metadata in [false, true] {
        let scratch = Scratch::new();
        let out = scratch.0.join("out");
        let report = extract_options(&snapshot, &out, preserve_metadata);
        if let Some(target) = created_link(&report, &out, "a/sym.txt") {
            assert_eq!(target, Path::new("../c/target.txt"));
            assert_eq!(fs::read(out.join("a/sym.txt")).unwrap(), b"target\n");
        }
        if let Some(target) = created_link(&report, &out, "a/near.txt") {
            assert_eq!(target, Path::new("local.txt"));
        }
        // The absolute link is refused and nothing takes its place.
        assert!(fs::symlink_metadata(out.join("a/abs.txt")).is_err());
        assert!(!entries_in(&out.join("a")).contains("abs.txt"));
        assert!(same_file(
            &out.join("b/hard.txt"),
            &out.join("c/target.txt")
        ));
        assert!(!same_file(
            &out.join("b/copy.txt"),
            &out.join("c/target.txt")
        ));
        assert_eq!(fs::read(out.join("b/copy.txt")).unwrap(), b"target\n");
        assert!(
            fs::symlink_metadata(out.join("b/copy.txt"))
                .unwrap()
                .is_file()
        );
        assert_eq!(report.files_written, 3);
        assert_eq!(report.links_created + not_created(&report), 3);
        assert_eq!(report.completed_entries.len(), 10);
        assert!(report.crc32_verified);
        assert_eq!(
            refused(&report),
            [("a/abs.txt", SkipReason::LinkTargetOutside)]
        );
        assert!(report.warnings[0].contains("\"/etc/hosts\" is outside the destination"));
        assert_eq!(report.warnings.len() as u64, 1 + not_created(&report));
    }
}

/// A flat extraction checks a link's target from the folder the link is
/// placed in, so a target that climbed out of the original folder is now
/// outside.
#[test]
fn a_flat_extraction_checks_link_targets_where_the_links_are_placed() {
    let snapshot = open(&fixture("rar50/flat_links.rar")).unwrap();
    let scratch = Scratch::new();
    let out = scratch.0.join("out");
    let options = ExtractionOptions {
        flatten: true,
        ..ExtractionOptions::default()
    };
    let report = extract_with(&snapshot, ExtractionSelection::All, &out, &options).unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
    assert!(same_file(&out.join("hard.txt"), &out.join("target.txt")));
    assert_eq!(fs::read(out.join("copy.txt")).unwrap(), b"target\n");
    if let Some(target) = created_link(&report, &out, "near.txt") {
        assert_eq!(target, Path::new("local.txt"));
    }
    let links: Vec<_> = refused(&report)
        .into_iter()
        .filter(|(_, reason)| *reason != SkipReason::Layout)
        .collect();
    assert_eq!(
        links,
        [
            ("abs.txt", SkipReason::LinkTargetOutside),
            ("sym.txt", SkipReason::LinkTargetOutside),
        ]
    );
    let expected = ["copy.txt", "hard.txt", "local.txt", "target.txt"];
    let mut present = entries_in(&out);
    present.remove("near.txt");
    assert_eq!(present, expected.map(String::from).into());
}

#[test]
fn a_hard_link_or_copy_without_its_source_is_written_from_the_archive() {
    let snapshot = open(&fixture("rar50/flat_links.rar")).unwrap();
    let scratch = Scratch::new();
    let out = scratch.0.join("out");
    let report = extract_with(
        &snapshot,
        ExtractionSelection::ExactEntries(vec![2, 3]),
        &out,
        &ExtractionOptions::default(),
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
    assert_eq!(fs::read(out.join("b/hard.txt")).unwrap(), b"target\n");
    assert_eq!(fs::read(out.join("b/copy.txt")).unwrap(), b"target\n");
    assert!(!out.join("c").exists());
    assert_eq!(report.files_written, 2);
    assert_eq!(report.links_created, 0);
    assert!(report.crc32_verified);
    // Only the hard link says it became a copy.
    assert_eq!(report.warnings.len(), 1, "{:?}", report.warnings);
    assert!(report.warnings[0].contains("b/hard.txt"));
    assert!(report.warnings[0].contains("not as a hard link"));
}

/// A hard link and a copy have the data of a file, so they are missing with it.
#[test]
fn links_and_copies_of_a_damaged_file_are_left_out() {
    let scratch = Scratch::new();
    let mut bytes = fs::read(fixture("rar50/flat_links.rar")).unwrap();
    let at = bytes
        .windows(7)
        .position(|part| part == b"target\n")
        .unwrap();
    bytes[at] ^= 1;
    let path = scratch.0.join("damaged.rar");
    fs::write(&path, bytes).unwrap();
    let snapshot = open(&path).unwrap();
    let damaged = |report: &ExtractionReport| -> BTreeSet<String> {
        assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
        (report.skipped.iter())
            .filter(|skipped| skipped.reason == SkipReason::Damaged)
            .map(|skipped| skipped.path.clone())
            .collect()
    };
    let out = scratch.0.join("out");
    let report = extract_with(
        &snapshot,
        ExtractionSelection::All,
        &out,
        &ExtractionOptions::default(),
    )
    .unwrap();
    let source = snapshot.entries.iter().find_map(|entry| match entry.link {
        Some(EntryLink::HardLink { source }) => snapshot.entry(source),
        _ => None,
    });
    let source = source.unwrap().name.display.clone();
    let expected = BTreeSet::from(["b/copy.txt".into(), "b/hard.txt".into(), source]);
    assert_eq!(damaged(&report), expected);
    for name in &expected {
        assert!(fs::symlink_metadata(out.join(name)).is_err(), "{name}");
    }
    // Without the file they are written from the archive, which fails too.
    let out = scratch.0.join("alone");
    let report = extract_with(
        &snapshot,
        ExtractionSelection::ExactEntries(vec![2, 3]),
        &out,
        &ExtractionOptions::default(),
    )
    .unwrap();
    assert_eq!(damaged(&report).len(), 2);
    assert!(entries_in(&out.join("b")).is_empty());
}

#[test]
fn wild_links_and_hard_links_extract_as_rar_wrote_them() {
    let scratch = Scratch::new();
    let out = scratch.0.join("symlink");
    let report = extract(&open(&fixture("rar50/wild/symlink.rar")).unwrap(), &out);
    if let Some(target) = created_link(&report, &out, "symlink.txt") {
        assert_eq!(target, Path::new("file.txt"));
        assert_eq!(fs::read(out.join("symlink.txt")).unwrap(), b"1234\n");
    }
    if let Some(target) = created_link(&report, &out, "dirlink") {
        assert_eq!(target, Path::new("dir"));
        // A link to a folder is a folder link on Windows too.
        assert!(fs::metadata(out.join("dirlink")).unwrap().is_dir());
    }
    assert!(
        fs::symlink_metadata(out.join("file.txt"))
            .unwrap()
            .is_file()
    );

    let out = scratch.0.join("hardlink");
    let report = extract(&open(&fixture("rar50/wild/hardlink.rar")).unwrap(), &out);
    assert!(same_file(&out.join("file.txt"), &out.join("hardlink.txt")));
    assert_eq!(report.links_created, 1);

    let out = scratch.0.join("hlink");
    let report = extract(
        &open(&fixture("rar50/wild/rarfile_hlink.rar")).unwrap(),
        &out,
    );
    assert!(same_file(&out.join("stest1.txt"), &out.join("stest2.txt")));
    assert!(same_file(&out.join("stest1.txt"), &out.join("stest3.txt")));
    assert_eq!(fs::read(out.join("stest3.txt")).unwrap().len(), 2048);
    assert_eq!((report.files_written, report.links_created), (1, 2));
}

#[test]
fn test_reads_every_link_and_reference() {
    let snapshot = open(&fixture("rar50/flat_links.rar")).unwrap();
    let test = |selected: BTreeSet<u64>, mode| {
        test_archive(
            &snapshot,
            &selected,
            mode,
            &StreamLimits::user_started(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap()
    };
    let report = test(BTreeSet::new(), IntegrityMode::Test);
    assert_eq!(
        report.outcome,
        TestOutcome::Verified,
        "{:?}",
        report.entries
    );
    assert!(report.entries.iter().all(|entry| entry.verdict.verified()));

    let report = test(BTreeSet::new(), IntegrityMode::Sha256);
    let digest = |id| {
        report
            .entries
            .iter()
            .find(|entry| entry.entry_id == id)
            .and_then(|entry| entry.sha256.clone())
    };
    let expected = Some(sha256(b"target\n"));
    assert_eq!(digest(0), expected);
    assert_eq!(digest(2), expected);
    assert_eq!(digest(3), expected);

    // A hard link tested without its source reads the source's data.
    let report = test(BTreeSet::from([2]), IntegrityMode::Sha256);
    assert_eq!(report.entries[0].sha256, expected);
    assert_eq!(
        report.entries[0].verdict,
        EntryVerdict::Verified { bytes: 7 }
    );
}

#[test]
fn hostile_link_targets_are_refused_and_never_followed() {
    let scratch = Scratch::new();
    let mut builder = Builder::new(ArchiveVersion::Rar50).store(true);
    builder
        .add_bytes(b"f.txt".to_vec(), b"inside".to_vec(), None, Some(0o644))
        .unwrap();
    builder
        .add_directory(b"sub".to_vec(), None, Some(0o755))
        .unwrap();
    for (name, target) in [
        ("abs", "/etc/passwd"),
        ("esc", "../outside"),
        ("sub/back", "../../outside"),
        ("sub/r", ".."),
        // `sub/r` leads to the root, so `sub/r/..` would lead out of it.
        ("via", "sub/r/../outside"),
        ("ok", "sub/r/f.txt"),
        ("drive", "C:/Windows"),
    ] {
        builder
            .add_unix_symlink(
                name.as_bytes().to_vec(),
                target.as_bytes().to_vec(),
                false,
                None,
                None,
            )
            .unwrap();
    }
    let snapshot = crafted(&scratch, "hostile.rar", &builder);
    let out = scratch.0.join("out");
    let report = extract(&snapshot, &out);
    assert_eq!(
        refused(&report),
        [
            ("abs", SkipReason::LinkTargetOutside),
            ("esc", SkipReason::LinkTargetOutside),
            ("sub/back", SkipReason::LinkTargetOutside),
            ("via", SkipReason::LinkTargetUnsupported),
            ("drive", SkipReason::LinkTargetOutside),
        ]
    );
    for name in ["abs", "esc", "sub/back", "via", "drive"] {
        assert!(fs::symlink_metadata(out.join(name)).is_err(), "{name}");
    }
    if let Some(target) = created_link(&report, &out, "sub/r") {
        assert_eq!(target, Path::new(".."));
    }
    if created_link(&report, &out, "ok").is_some() {
        assert_eq!(fs::read(out.join("ok")).unwrap(), b"inside");
    }
    assert!(!scratch.0.join("outside").exists());
    assert_eq!(
        entries_in(&scratch.0),
        ["hostile.rar", "out"].map(String::from).into()
    );
}

#[test]
fn no_entry_is_written_through_a_link() {
    for path in ["l/f.txt", "L/f.txt"] {
        let scratch = Scratch::new();
        let mut builder = Builder::new(ArchiveVersion::Rar50).store(true);
        builder
            .add_directory(b"sub".to_vec(), None, Some(0o755))
            .unwrap();
        builder
            .add_unix_symlink(b"l".to_vec(), b"sub".to_vec(), true, None, None)
            .unwrap();
        builder
            .add_bytes(
                path.as_bytes().to_vec(),
                b"through".to_vec(),
                None,
                Some(0o644),
            )
            .unwrap();
        let snapshot = crafted(&scratch, "through.rar", &builder);
        let out = scratch.0.join("out");
        let result = extract_with(
            &snapshot,
            ExtractionSelection::All,
            &out,
            &ExtractionOptions::default(),
        );
        if path == "L/f.txt" && !one_file(&scratch.0, "l", "L") {
            // The file is in a folder of its own, not where the link points.
            result.unwrap();
            assert!(fs::symlink_metadata(out.join("L")).unwrap().is_dir());
            assert_eq!(fs::read(out.join(path)).unwrap(), b"through");
            assert!(!out.join("sub/f.txt").exists());
            continue;
        }
        // The link has the name, and the folder that holds the file another.
        let report = result.unwrap();
        let [changed] = &report.changed_names[..] else {
            panic!("{path}: {report:?}");
        };
        let folder = path.split_once('/').unwrap().0;
        assert_eq!((&*changed.path, changed.directory), (folder, true));
        assert_eq!(changed.written, format!("{folder} (1)"));
        let written = out.join(&changed.written);
        assert!(fs::symlink_metadata(&written).unwrap().is_dir());
        assert_eq!(fs::read(written.join("f.txt")).unwrap(), b"through");
        assert_eq!(fs::read_dir(out.join("sub")).unwrap().count(), 0);
    }
}

#[test]
fn windows_links_and_junctions_follow_the_same_rules() {
    let scratch = Scratch::new();
    let mut builder = Builder::new(ArchiveVersion::Rar50).store(true);
    builder.add_directory(b"dir".to_vec(), None, None).unwrap();
    builder
        .add_bytes(b"dir/file.txt".to_vec(), b"data".to_vec(), None, None)
        .unwrap();
    for member in [
        windows_link("file-link", 2, "dir\\file.txt", false),
        windows_link("dir-link", 2, "dir", true),
        windows_link("absolute", 2, "\\??\\C:\\Windows\\win.ini", false),
        windows_link("junction", 3, "\\??\\C:\\Users", true),
        windows_link("relative-junction", 3, "dir", true),
    ] {
        builder.add_archive_redirection(&member).unwrap();
    }
    let snapshot = crafted(&scratch, "windows.rar", &builder);
    let kinds: Vec<_> = snapshot
        .entries
        .iter()
        .map(|entry| (entry.kind, entry.is_directory))
        .collect();
    assert_eq!(
        kinds[2..],
        [(EntryKind::Symlink, false); 5],
        "a Windows folder link is a link, not a folder"
    );
    assert!(matches!(
        &snapshot.entries[5].link,
        Some(EntryLink::Symbolic {
            junction: true,
            directory: Some(true),
            ..
        })
    ));
    let out = scratch.0.join("out");
    let report = extract(&snapshot, &out);
    if let Some(target) = created_link(&report, &out, "file-link") {
        assert_eq!(target, Path::new("dir/file.txt"));
        assert_eq!(fs::read(out.join("file-link")).unwrap(), b"data");
    }
    if let Some(target) = created_link(&report, &out, "dir-link") {
        assert_eq!(target, Path::new("dir"));
        assert!(fs::metadata(out.join("dir-link")).unwrap().is_dir());
    }
    // A relative junction becomes a folder link.
    if let Some(target) = created_link(&report, &out, "relative-junction") {
        assert_eq!(target, Path::new("dir"));
        assert!(
            fs::metadata(out.join("relative-junction"))
                .unwrap()
                .is_dir()
        );
    }
    assert_eq!(
        refused(&report),
        [
            ("absolute", SkipReason::LinkTargetOutside),
            ("junction", SkipReason::LinkTargetOutside),
        ]
    );
}

#[test]
fn rar4_links_store_their_target_as_data() {
    let scratch = Scratch::new();
    let mut builder = Builder::new(ArchiveVersion::Rar40);
    builder
        .add_bytes(b"file.txt".to_vec(), b"legacy".to_vec(), None, Some(0o644))
        .unwrap();
    builder
        .add_unix_symlink(b"link".to_vec(), b"file.txt".to_vec(), false, None, None)
        .unwrap();
    builder
        .add_unix_symlink(
            b"escape".to_vec(),
            b"../outside".to_vec(),
            false,
            None,
            None,
        )
        .unwrap();
    let snapshot = crafted(&scratch, "legacy.rar", &builder);
    assert_eq!(snapshot.entries[1].kind, EntryKind::Symlink);
    assert_eq!(
        snapshot.entries[1].link,
        Some(EntryLink::Symbolic {
            target: None,
            directory: None,
            junction: false,
        })
    );
    let out = scratch.0.join("out");
    let report = extract(&snapshot, &out);
    if let Some(target) = created_link(&report, &out, "link") {
        assert_eq!(target, Path::new("file.txt"));
        assert_eq!(fs::read(out.join("link")).unwrap(), b"legacy");
    }
    assert!(fs::symlink_metadata(out.join("escape")).is_err());
    assert_eq!(
        refused(&report),
        [("escape", SkipReason::LinkTargetOutside)]
    );
    // Neither link target is counted as file data.
    assert_eq!(report.bytes_written, 6);
    assert!(report.crc32_verified);

    // Test decodes each target and checks it against its CRC32, as for a
    // file.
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
        report.outcome,
        TestOutcome::Verified,
        "{:?}",
        report.entries
    );
    assert_eq!(
        report.entries[1].verdict,
        EntryVerdict::Verified { bytes: 8 }
    );
    assert_eq!(
        report.entries[2].verdict,
        EntryVerdict::Verified { bytes: 10 }
    );

    // A damaged target fails the test like damaged file data.
    let path = scratch.0.join("legacy.rar");
    let mut bytes = fs::read(&path).unwrap();
    let at = bytes
        .windows(10)
        .position(|window| window == b"../outside")
        .expect("the stored target");
    bytes[at] ^= 0x20;
    let damaged = scratch.0.join("damaged.rar");
    fs::write(&damaged, &bytes).unwrap();
    let report = test_archive(
        &open(&damaged).unwrap(),
        &BTreeSet::new(),
        IntegrityMode::Test,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert!(report.entries[1].verdict.verified());
    assert!(
        report.entries[2].verdict.damaged(),
        "{:?}",
        report.entries[2]
    );
}

#[test]
fn a_folder_keeps_its_time_until_the_hard_link_inside_it_is_made() {
    let scratch = Scratch::new();
    let time = |seconds| Some(Timestamp::from_unix_seconds(seconds));
    let mut builder = Builder::new(ArchiveVersion::Rar50).store(true);
    builder
        .add_directory(b"b".to_vec(), time(1_000_000_000), Some(0o755))
        .unwrap();
    builder
        .add_directory(b"c".to_vec(), time(1_100_000_000), Some(0o755))
        .unwrap();
    builder
        .add_bytes(
            b"c/target.txt".to_vec(),
            b"target".to_vec(),
            time(1_200_000_000),
            Some(0o644),
        )
        .unwrap();
    builder
        .add_archive_redirection(&reference("b/hard.txt", 4, "c/target.txt", 6))
        .unwrap();
    builder
        .add_archive_redirection(&reference("b/copy.txt", 5, "c/target.txt", 6))
        .unwrap();
    let snapshot = crafted(&scratch, "times.rar", &builder);
    let out = scratch.0.join("out");
    // The review lists no metadata for the hard link: it shares its file's.
    let options = ExtractionOptions {
        preserve_metadata: true,
        ..ExtractionOptions::default()
    };
    let preview = preview_extraction(
        &snapshot,
        &ExtractionSelection::All,
        &out,
        &options,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let listed: BTreeSet<_> = preview
        .metadata
        .unwrap()
        .into_iter()
        .map(|item| item.path)
        .collect();
    assert_eq!(
        listed,
        ["b", "b/copy.txt", "c", "c/target.txt"]
            .map(String::from)
            .into()
    );
    let report = extract_options(&snapshot, &out, true);
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert!(same_file(
        &out.join("b/hard.txt"),
        &out.join("c/target.txt")
    ));
    assert_eq!(modified_seconds(&out.join("b")), 1_000_000_000);
    assert_eq!(modified_seconds(&out.join("c")), 1_100_000_000);
    assert_eq!(fs::read(out.join("b/copy.txt")).unwrap(), b"target");
}

/// Each folder that waits for its hard link holds a handle, so only so
/// many wait; past that, the hard link is written from the archive.
#[test]
fn only_a_bounded_number_of_folders_wait_for_their_hard_links() {
    const FOLDERS: usize = 40;
    let scratch = Scratch::new();
    let time = |seconds| Some(Timestamp::from_unix_seconds(seconds));
    // Extraction with Keep metadata goes folder by folder in archive order.
    // Each folder starts before the file its hard link names, which is
    // written later, so the folder must wait for it.
    let mut builder = Builder::new(ArchiveVersion::Rar50).store(true);
    for folder in 0..FOLDERS {
        let name = format!("a{folder:02}");
        builder
            .add_directory(name.as_bytes().to_vec(), time(1_000_000_000), Some(0o755))
            .unwrap();
        builder
            .add_bytes(
                format!("{name}/early").into_bytes(),
                b"early".to_vec(),
                time(1_100_000_000),
                Some(0o644),
            )
            .unwrap();
    }
    builder
        .add_bytes(
            b"z/target".to_vec(),
            b"shared".to_vec(),
            time(1_200_000_000),
            Some(0o644),
        )
        .unwrap();
    for folder in 0..FOLDERS {
        builder
            .add_archive_redirection(&reference(&format!("a{folder:02}/hard"), 4, "z/target", 6))
            .unwrap();
    }
    let snapshot = crafted(&scratch, "many.rar", &builder);
    let out = scratch.0.join("out");
    let report = extract_options(&snapshot, &out, true);
    let linked = (0..FOLDERS)
        .filter(|folder| {
            same_file(
                &out.join(format!("a{folder:02}/hard")),
                &out.join("z/target"),
            )
        })
        .count();
    assert_eq!(linked, 32);
    assert_eq!(report.links_created, 32);
    assert_eq!(report.files_written, 1 + 2 * FOLDERS as u64 - 32);
    assert_eq!(report.warnings.len(), FOLDERS - 32, "{:?}", report.warnings);
    assert!(
        report
            .warnings
            .iter()
            .all(|warning| warning.ends_with("this extraction writes that file later.")),
        "{:?}",
        report.warnings
    );
    for folder in 0..FOLDERS {
        let path = out.join(format!("a{folder:02}"));
        assert_eq!(fs::read(path.join("hard")).unwrap(), b"shared");
        assert_eq!(modified_seconds(&path), 1_000_000_000, "{path:?}");
    }
}

#[cfg(unix)]
#[test]
fn existing_paths_get_the_same_choices_for_links_as_for_files() {
    use super::super::super::{ConflictChoice, Placement};
    use crate::archive::placement::keep_both_name;
    use std::os::unix::fs::PermissionsExt;

    let snapshot = open(&fixture("rar50/wild/symlink.rar")).unwrap();
    // A folder other accounts can change gets the same result, set here
    // rather than left to the process umask.
    for (mode, choice) in [0o755, 0o777].into_iter().flat_map(|mode| {
        [
            ConflictChoice::Replace,
            ConflictChoice::KeepBoth,
            ConflictChoice::Skip,
        ]
        .map(|choice| (mode, choice))
    }) {
        let scratch = Scratch::new();
        let out = scratch.0.join("out");
        fs::create_dir(&out).unwrap();
        fs::set_permissions(&out, fs::Permissions::from_mode(mode)).unwrap();
        let outside = scratch.0.join("outside.txt");
        fs::write(&outside, b"outside").unwrap();
        std::os::unix::fs::symlink(&outside, out.join("symlink.txt")).unwrap();
        fs::write(out.join("file.txt"), b"old").unwrap();
        let options = ExtractionOptions {
            placement: Placement::ExistingDirectory,
            files: choice,
            ..ExtractionOptions::default()
        };
        let report = extract_with(&snapshot, ExtractionSelection::All, &out, &options).unwrap();
        assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
        let target = |name: &str| created_link(&report, &out, name).unwrap();
        // The existing link is replaced or kept, never followed.
        assert_eq!(fs::read(&outside).unwrap(), b"outside");
        match choice {
            ConflictChoice::Replace => {
                assert_eq!(target("symlink.txt"), Path::new("file.txt"));
                assert_eq!(fs::read(out.join("symlink.txt")).unwrap(), b"1234\n");
                assert_eq!(report.replaced.len(), 2);
            }
            ConflictChoice::KeepBoth => {
                assert_eq!(target("symlink.txt"), outside);
                let kept = keep_both_name("symlink.txt", 2, false);
                assert_eq!(target(&kept), Path::new("file.txt"));
                assert_eq!(report.kept_both.len(), 2);
            }
            _ => {
                assert_eq!(target("symlink.txt"), outside);
                assert_eq!(fs::read(out.join("file.txt")).unwrap(), b"old");
                assert_eq!(report.skipped.len(), 2);
            }
        }
        // No staging folder is left behind.
        let entries = entries_in(&out);
        assert!(
            entries.iter().all(|name| !name.starts_with(".arcforge")),
            "{mode:o} {choice:?}: {entries:?} {:?}",
            report.warnings
        );
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    }
}
