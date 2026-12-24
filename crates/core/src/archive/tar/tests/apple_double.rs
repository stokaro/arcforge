//! TARs from macOS that carry AppleDouble members (#494): `._name` beside
//! `name`, and `._.` for the archive's own folder. By default macOS applies
//! them to what the extraction writes and other systems leave them out;
//! any system can keep them as `._` files instead. Every choice lists them
//! in the plan, the preview and the report.

use std::fs;
use std::io::Read as _;
use std::path::Path;

use super::super::super::apple_double::build;
use super::super::super::{
    AppleDoubleAction, AppleDoubleChoice, AppleDoubleOf, AppleDoubleOutcome, AppleDoubleResult,
    AppleDoubleSkip, ArchiveError, ArchiveSnapshot, CancellationToken, ConflictChoice, EntryId,
    ExtractionLimits, ExtractionOptions, ExtractionReport, ExtractionSelection, OutputAction,
    Placement, extract_archive_with, plan_extraction, preview_extraction,
};
use super::fixtures::{Folder, Magic, Raw, open, tree};

/// `tar -czf` of macOS 27's bsdtar 3.5.3 (libarchive 3.7.4) over a folder
/// with extended attributes on the folder itself (`._.`), on `Notes`
/// (with Finder info), on `Notes/a.txt` (Finder info `TEXTttxt` and
/// `com.example.note`) and a resource fork on `Notes/b.txt`. macOS added
/// `com.apple.provenance` to each.
const MACOS_TAR_GZ: &str =
    include_str!("../../../../../../tests/fixtures/bsdtar-3.5.3-macos-appledouble.hex");

fn unhex(text: &str) -> Vec<u8> {
    let digits: Vec<u8> = text.bytes().filter(u8::is_ascii_hexdigit).collect();
    digits
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

fn macos_tar_gz() -> Vec<u8> {
    unhex(MACOS_TAR_GZ)
}

fn macos_tar() -> Vec<u8> {
    let mut tar = Vec::new();
    flate2::read::GzDecoder::new(&macos_tar_gz()[..])
        .read_to_end(&mut tar)
        .unwrap();
    tar
}

fn finder(text: &[u8]) -> [u8; 32] {
    let mut info = [0; 32];
    info[..text.len()].copy_from_slice(text);
    info
}

fn id(snapshot: &ArchiveSnapshot, name: &str) -> EntryId {
    snapshot
        .entries
        .iter()
        .find(|entry| entry.name.display == name)
        .unwrap_or_else(|| panic!("{name} is listed"))
        .id
}

fn extract(
    snapshot: &ArchiveSnapshot,
    selection: ExtractionSelection,
    output: &Path,
    options: &ExtractionOptions,
) -> Result<ExtractionReport, ArchiveError> {
    extract_archive_with(
        snapshot,
        &selection,
        output,
        options,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
}

fn outcome<'a>(report: &'a ExtractionReport, path: &str) -> &'a AppleDoubleOutcome {
    report
        .apple_double
        .iter()
        .find(|outcome| outcome.path == path)
        .unwrap_or_else(|| panic!("{path} is reported: {:?}", report.apple_double))
}

#[cfg(target_os = "macos")]
fn applied(outcome: &AppleDoubleOutcome) -> Vec<&str> {
    match &outcome.result {
        AppleDoubleResult::Applied { applied, .. } => applied.iter().map(String::as_str).collect(),
        other => panic!("{} not applied: {other:?}", outcome.path),
    }
}

fn skipped(outcome: &AppleDoubleOutcome) -> AppleDoubleSkip {
    match &outcome.result {
        AppleDoubleResult::Skipped { reason } => *reason,
        other => panic!("{} not skipped: {other:?}", outcome.path),
    }
}

fn kept(outcome: &AppleDoubleOutcome) -> &str {
    match &outcome.result {
        AppleDoubleResult::Kept { written } => written,
        other => panic!("{} not kept: {other:?}", outcome.path),
    }
}

fn choosing(apple_double: AppleDoubleChoice) -> ExtractionOptions {
    ExtractionOptions {
        apple_double,
        ..ExtractionOptions::default()
    }
}

#[cfg(target_os = "macos")]
fn attribute(path: &Path, name: &str) -> Option<Vec<u8>> {
    let mut value = vec![0; 4096];
    let length = rustix::fs::getxattr(path, name, &mut value[..]).ok()?;
    value.truncate(length);
    Some(value)
}

/// What the plan does with members by default: apply on macOS, leave out
/// elsewhere.
fn stored() -> AppleDoubleAction {
    if cfg!(target_os = "macos") {
        AppleDoubleAction::Apply
    } else {
        AppleDoubleAction::Skip {
            reason: AppleDoubleSkip::LeftOut,
        }
    }
}

fn check_macos_fixture(archive: &Path, folder: &Folder) {
    let snapshot = open(archive).unwrap();
    for (member, of) in [
        ("._.", AppleDoubleOf::Root),
        ("._Notes", AppleDoubleOf::Entry(id(&snapshot, "Notes/"))),
        (
            "Notes/._a.txt",
            AppleDoubleOf::Entry(id(&snapshot, "Notes/a.txt")),
        ),
        (
            "Notes/._b.txt",
            AppleDoubleOf::Entry(id(&snapshot, "Notes/b.txt")),
        ),
    ] {
        assert_eq!(snapshot.apple_double(id(&snapshot, member)), Some(of));
    }
    assert_eq!(snapshot.apple_double(id(&snapshot, "Notes/a.txt")), None);
    assert!(snapshot.has_apple_double());

    let plan = plan_extraction(
        &snapshot,
        &ExtractionSelection::All,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(plan.apple_double.len(), 5);
    assert!(plan.apple_double.iter().all(|item| item.action == stored()));
    assert_eq!(plan.single_top_level.as_deref(), Some("Notes"));
    assert!(plan.entries.iter().all(|entry| !entry.path.contains("._")));

    let output = folder.path("out");
    let report = extract(
        &snapshot,
        ExtractionSelection::All,
        &output,
        &ExtractionOptions::default(),
    )
    .unwrap();
    assert!(report.error.is_none(), "{:?}", report.error);
    assert_eq!(
        tree(&output),
        vec![
            ("Notes/".to_owned(), Vec::new()),
            ("Notes/a.txt".to_owned(), b"alpha\n".to_vec()),
            ("Notes/b.txt".to_owned(), b"bravo\n".to_vec()),
            ("Notes/c.txt".to_owned(), b"charlie\n".to_vec()),
        ]
    );
    assert_eq!(report.files_written, 3);
    assert_eq!(report.apple_double.len(), 5);
    assert_eq!(outcome(&report, "._.").describes, "");
    assert_eq!(outcome(&report, "Notes/._a.txt").describes, "Notes/a.txt");
    #[cfg(target_os = "macos")]
    {
        assert_eq!(applied(outcome(&report, "._.")), ["com.example.root"]);
        assert_eq!(
            applied(outcome(&report, "._Notes")),
            ["com.example.folder", "com.apple.FinderInfo"]
        );
        assert_eq!(
            applied(outcome(&report, "Notes/._a.txt")),
            ["com.example.note", "com.apple.FinderInfo"]
        );
        assert_eq!(
            applied(outcome(&report, "Notes/._b.txt")),
            ["com.apple.ResourceFork"]
        );
        let AppleDoubleResult::Applied { not_applied, .. } =
            &outcome(&report, "Notes/._c.txt").result
        else {
            panic!("._c.txt applied")
        };
        assert_eq!(not_applied[0].name, "com.apple.provenance");
        assert_eq!(
            attribute(&output, "com.example.root").unwrap(),
            b"root attr"
        );
        assert_eq!(
            attribute(&output.join("Notes"), "com.example.folder").unwrap(),
            b"folder attr"
        );
        assert_eq!(
            attribute(&output.join("Notes"), "com.apple.FinderInfo").unwrap()[8..10],
            [0x00, 0x0c]
        );
        let a = output.join("Notes/a.txt");
        assert_eq!(
            attribute(&a, "com.example.note").unwrap(),
            b"tagged by test"
        );
        assert_eq!(
            attribute(&a, "com.apple.FinderInfo").unwrap(),
            finder(b"TEXTttxt")
        );
        assert_eq!(
            attribute(&output.join("Notes/b.txt"), "com.apple.ResourceFork").unwrap(),
            [1, 2, 3, 4, 5, 6, 7, 8]
        );
    }
    #[cfg(not(target_os = "macos"))]
    for outcome in &report.apple_double {
        assert_eq!(skipped(outcome), AppleDoubleSkip::LeftOut);
    }
}

#[test]
fn a_compressed_tar_from_macos_tar_extracts_with_its_metadata() {
    let folder = Folder::new();
    let archive = folder.write("macos.tar.gz", &macos_tar_gz());
    check_macos_fixture(&archive, &folder);
}

#[test]
fn a_raw_tar_from_macos_tar_extracts_with_its_metadata() {
    let folder = Folder::new();
    let archive = folder.write("macos.tar", &macos_tar());
    check_macos_fixture(&archive, &folder);
}

/// The members of [`synthetic`] and their bytes, in archive order.
fn synthetic_members() -> [(&'static str, Vec<u8>); 4] {
    [
        ("._.", build([0; 32], &[("com.example.root", b"root")], b"")),
        (
            "._Notes",
            build(finder(b"\0\0\0\0\0\0\0\0\0\x0c"), &[], b""),
        ),
        (
            "Notes/._a.txt",
            build(finder(b"TEXTttxt"), &[("com.example.a", b"first")], b"fork"),
        ),
        (
            "Notes/._b.txt",
            build([0; 32], &[("com.example.b", b"later")], b""),
        ),
    ]
}

/// A TAR built here, the same on every system: members in macOS tar's
/// order, a member stored after its file, members that are not metadata
/// and a damaged one, which is an ordinary file.
fn synthetic() -> Vec<u8> {
    let [root, notes, a, b] = synthetic_members().map(|(_, data)| data);
    Raw::default()
        .file(Magic::Ustar, "./._.", &root)
        .directory(Magic::Ustar, "./")
        .file(Magic::Ustar, "./._Notes", &notes)
        .directory(Magic::Ustar, "./Notes/")
        .file(Magic::Ustar, "./Notes/._a.txt", &a)
        .file(Magic::Ustar, "./Notes/a.txt", b"alpha")
        // Stored after its file, as a tar made elsewhere may hold it.
        .file(Magic::Ustar, "./Notes/b.txt", b"bravo")
        .file(Magic::Ustar, "./Notes/._b.txt", &b)
        // A `._` name with nothing beside it is an ordinary file.
        .file(
            Magic::Ustar,
            "./Notes/._lonely",
            &build([0; 32], &[("com.example.x", b"x")], b""),
        )
        // A `._` file beside its name that is not AppleDouble data.
        .file(Magic::Ustar, "./Notes/._plain", b"just a file")
        .file(Magic::Ustar, "./Notes/plain", b"plain")
        // AppleDouble whose record table points past its end.
        .file(Magic::Ustar, "./Notes/._damaged", &{
            let mut data = build([0; 32], &[("com.example.d", b"d")], b"");
            data[34..38].copy_from_slice(&[0xff, 0xff, 0xff, 0xff]);
            data
        })
        .file(Magic::Ustar, "./Notes/damaged", b"damaged")
        .end()
}

#[test]
fn members_are_applied_or_left_out_and_never_written_as_files() {
    let folder = Folder::new();
    let archive = folder.write("synthetic.tar", &synthetic());
    let snapshot = open(&archive).unwrap();
    assert_eq!(snapshot.apple_double(id(&snapshot, "Notes/._lonely")), None);
    assert_eq!(snapshot.apple_double(id(&snapshot, "Notes/._plain")), None);
    assert_eq!(
        snapshot.apple_double(id(&snapshot, "Notes/._damaged")),
        None
    );
    let output = folder.path("out");
    let report = extract(
        &snapshot,
        ExtractionSelection::All,
        &output,
        &ExtractionOptions::default(),
    )
    .unwrap();
    assert!(report.error.is_none(), "{:?}", report.error);
    let names: Vec<String> = tree(&output).into_iter().map(|(name, _)| name).collect();
    assert_eq!(
        names,
        [
            "Notes/",
            "Notes/._damaged",
            "Notes/._lonely",
            "Notes/._plain",
            "Notes/a.txt",
            "Notes/b.txt",
            "Notes/damaged",
            "Notes/plain",
        ]
    );
    assert_eq!(report.apple_double.len(), 4);
    #[cfg(target_os = "macos")]
    {
        assert_eq!(
            applied(outcome(&report, "Notes/._a.txt")),
            [
                "com.example.a",
                "com.apple.FinderInfo",
                "com.apple.ResourceFork"
            ]
        );
        // Applied to the file written before it.
        assert_eq!(
            applied(outcome(&report, "Notes/._b.txt")),
            ["com.example.b"]
        );
        assert_eq!(
            attribute(&output.join("Notes/b.txt"), "com.example.b").unwrap(),
            b"later"
        );
        assert_eq!(attribute(&output, "com.example.root").unwrap(), b"root");
        assert_eq!(
            attribute(&output.join("Notes/damaged"), "com.example.d"),
            None
        );
    }
    #[cfg(not(target_os = "macos"))]
    for outcome in &report.apple_double {
        assert_eq!(skipped(outcome), AppleDoubleSkip::LeftOut);
    }
}

#[test]
fn a_member_whose_item_is_not_extracted_is_not_written() {
    let folder = Folder::new();
    let archive = folder.write("synthetic.tar", &synthetic());
    let snapshot = open(&archive).unwrap();
    let member = id(&snapshot, "Notes/._a.txt");
    let output = folder.path("out");
    let report = extract(
        &snapshot,
        ExtractionSelection::ExactEntries(vec![member]),
        &output,
        &ExtractionOptions::default(),
    )
    .unwrap();
    assert!(report.error.is_none(), "{:?}", report.error);
    assert!(tree(&output).is_empty());
    assert_eq!(report.files_written, 0);
    let outcome = outcome(&report, "Notes/._a.txt");
    assert_eq!(outcome.describes, "Notes/a.txt");
    assert_eq!(skipped(outcome), not_extracted());
}

#[test]
fn a_flat_extraction_applies_file_metadata_and_leaves_folder_metadata_out() {
    let folder = Folder::new();
    let archive = folder.write("synthetic.tar", &synthetic());
    let snapshot = open(&archive).unwrap();
    let options = ExtractionOptions {
        flatten: true,
        ..ExtractionOptions::default()
    };
    let report = extract(
        &snapshot,
        ExtractionSelection::All,
        &folder.path("out"),
        &options,
    )
    .unwrap();
    assert!(report.error.is_none(), "{:?}", report.error);
    assert_eq!(outcome(&report, "Notes/._a.txt").describes, "a.txt");
    assert_eq!(skipped(outcome(&report, "._Notes")), not_extracted());
}

/// Why the system's default choice does not apply a member whose item is
/// not extracted: macOS applies members and names that reason; Windows and
/// Linux leave every member out.
fn not_extracted() -> AppleDoubleSkip {
    if cfg!(target_os = "macos") {
        AppleDoubleSkip::NotExtracted
    } else {
        AppleDoubleSkip::LeftOut
    }
}

/// The folder chosen for "Directly in", and items that exist there, keep
/// their own metadata; a Keep Both copy gets the archive's.
#[test]
fn existing_items_keep_their_own_metadata() {
    let folder = Folder::new();
    let archive = folder.write("synthetic.tar", &synthetic());
    let snapshot = open(&archive).unwrap();
    let output = folder.path("existing");
    fs::create_dir_all(output.join("Notes")).unwrap();
    fs::write(output.join("Notes/a.txt"), b"mine").unwrap();
    fs::write(output.join("Notes/b.txt"), b"mine too").unwrap();
    let options = ExtractionOptions {
        placement: Placement::ExistingDirectory,
        files: ConflictChoice::Skip,
        choices: [("Notes/b.txt".to_owned(), ConflictChoice::KeepBoth)]
            .into_iter()
            .collect(),
        ..ExtractionOptions::default()
    };
    let preview = preview_extraction(
        &snapshot,
        &ExtractionSelection::All,
        &output,
        &options,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let action = |path: &str| {
        preview
            .apple_double
            .iter()
            .find(|item| item.path == path)
            .unwrap()
            .clone()
    };
    let existed = |reason| {
        if cfg!(target_os = "macos") {
            AppleDoubleAction::Skip { reason }
        } else {
            stored()
        }
    };
    assert_eq!(action("._.").action, existed(AppleDoubleSkip::Existed));
    assert_eq!(action("._Notes").action, existed(AppleDoubleSkip::Existed));
    assert_eq!(
        action("Notes/._a.txt").action,
        existed(AppleDoubleSkip::NotWritten)
    );
    let kept = action("Notes/._b.txt");
    assert_eq!(kept.action, stored());
    if cfg!(target_os = "macos") {
        assert_eq!(kept.describes, "Notes/b 2.txt");
    }

    let report = extract(&snapshot, ExtractionSelection::All, &output, &options).unwrap();
    assert!(report.error.is_none(), "{:?}", report.error);
    assert_eq!(fs::read(output.join("Notes/a.txt")).unwrap(), b"mine");
    #[cfg(target_os = "macos")]
    {
        assert_eq!(skipped(outcome(&report, "._.")), AppleDoubleSkip::Existed);
        assert_eq!(
            skipped(outcome(&report, "._Notes")),
            AppleDoubleSkip::Existed
        );
        assert_eq!(
            skipped(outcome(&report, "Notes/._a.txt")),
            AppleDoubleSkip::NotWritten
        );
        assert_eq!(attribute(&output, "com.example.root"), None);
        assert_eq!(
            attribute(&output.join("Notes/a.txt"), "com.example.a"),
            None
        );
        let copy = outcome(&report, "Notes/._b.txt");
        assert_eq!(copy.describes, "Notes/b 2.txt");
        assert_eq!(applied(copy), ["com.example.b"]);
        assert_eq!(
            attribute(&output.join("Notes/b 2.txt"), "com.example.b").unwrap(),
            b"later"
        );
        assert_eq!(
            attribute(&output.join("Notes/b.txt"), "com.example.b"),
            None
        );
    }
}

/// With Keep metadata the entries are written folder by folder and modes
/// are restored, so the metadata goes on before a mode can make a file
/// read-only.
#[test]
fn members_apply_when_metadata_is_restored_too() {
    let folder = Folder::new();
    let archive = folder.write("macos.tar", &macos_tar());
    let snapshot = open(&archive).unwrap();
    let output = folder.path("out");
    let options = ExtractionOptions {
        preserve_metadata: true,
        ..ExtractionOptions::default()
    };
    let report = extract(&snapshot, ExtractionSelection::All, &output, &options).unwrap();
    assert!(report.error.is_none(), "{:?}", report.error);
    assert_eq!(report.apple_double.len(), 5);
    #[cfg(target_os = "macos")]
    {
        for outcome in &report.apple_double {
            applied(outcome);
        }
        assert_eq!(
            attribute(&output.join("Notes/a.txt"), "com.example.note").unwrap(),
            b"tagged by test"
        );
        assert_eq!(
            attribute(&output.join("Notes"), "com.example.folder").unwrap(),
            b"folder attr"
        );
    }
    #[cfg(not(target_os = "macos"))]
    for outcome in &report.apple_double {
        assert_eq!(skipped(outcome), AppleDoubleSkip::LeftOut);
    }
}

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
#[test]
fn extraction_restores_tar_times_and_safe_modes_without_claiming_payload_crc() {
    use std::time::{Duration, UNIX_EPOCH};

    for (name, bytes) in [("notes.tar", macos_tar()), ("notes.tar.gz", macos_tar_gz())] {
        let folder = Folder::new();
        let archive = folder.write(name, &bytes);
        let snapshot = open(&archive).unwrap();
        let output = folder.path("out");
        fs::create_dir(&output).unwrap();
        let options = ExtractionOptions {
            preserve_metadata: true,
            placement: Placement::ExistingDirectory,
            ..ExtractionOptions::default()
        };
        let report = extract(&snapshot, ExtractionSelection::All, &output, &options).unwrap();
        assert!(report.error.is_none(), "{name}: {report:?}");
        assert!(!report.crc32_verified, "{name}: TAR has no member CRC");
        let metadata = report.metadata.expect("metadata restoration report");
        assert_eq!(
            metadata.modification_times_restored, 4,
            "{name}: {metadata:?}"
        );
        assert_eq!(
            metadata.permissions_restored,
            if cfg!(unix) { 4 } else { 0 }
        );
        let time = UNIX_EPOCH + Duration::from_secs(1_796_122_800);
        for path in ["Notes", "Notes/a.txt"] {
            let actual = fs::metadata(output.join(path)).unwrap();
            assert_eq!(actual.modified().unwrap(), time, "{name}: {path}");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let expected_mode = if path == "Notes" { 0o755 } else { 0o644 };
                assert_eq!(
                    actual.permissions().mode() & 0o7777,
                    expected_mode,
                    "{name}: {path}"
                );
            }
        }
        assert_eq!(fs::read(&archive).unwrap(), bytes);
    }
}

/// A member over the size ArcForge reads as macOS metadata is not read as
/// metadata: it is an ordinary file, written with its bytes.
#[test]
fn an_oversized_member_is_an_ordinary_file() {
    let folder = Folder::new();
    let mut member = build([0; 32], &[("com.example.big", b"big")], b"");
    member.resize(32 * 1024 * 1024 + 1, 0);
    let tar = Raw::default()
        .file(Magic::Ustar, "._big.txt", &member)
        .file(Magic::Ustar, "big.txt", b"payload")
        .end();
    let archive = folder.write("big.tar", &tar);
    let snapshot = open(&archive).unwrap();
    assert_eq!(snapshot.apple_double(id(&snapshot, "._big.txt")), None);
    let output = folder.path("out");
    let report = extract(
        &snapshot,
        ExtractionSelection::All,
        &output,
        &ExtractionOptions::default(),
    )
    .unwrap();
    assert!(report.error.is_none(), "{:?}", report.error);
    let names: Vec<String> = tree(&output).into_iter().map(|(name, _)| name).collect();
    assert_eq!(names, ["._big.txt", "big.txt"]);
    // Compared without printing 32 MiB on a failure.
    assert!(fs::read(output.join("._big.txt")).unwrap() == member);
    assert!(report.apple_double.is_empty());
}

/// A `._name` file beside `name` that starts like AppleDouble but holds
/// more than metadata (a data fork, a record of unknown kind, overlapping
/// records, bytes outside its records) may be a user's file. It is an
/// ordinary file on every system, written with every byte, never applied
/// or dropped (#494 review).
#[test]
fn members_that_hold_more_than_metadata_are_ordinary_files() {
    let cases = super::super::super::apple_double::more_than_metadata();
    let mut raw = Raw::default();
    for (index, (data, _)) in cases.iter().enumerate() {
        raw.file(Magic::Ustar, &format!("._{index}.txt"), data)
            .file(Magic::Ustar, &format!("{index}.txt"), b"item");
    }
    // One member that holds only metadata, beside them.
    let tar = raw
        .file(
            Magic::Ustar,
            "._meta.txt",
            &build([0; 32], &[("com.example.m", b"m")], b""),
        )
        .file(Magic::Ustar, "meta.txt", b"meta")
        .end();
    let folder = Folder::new();
    let archive = folder.write("payload.tar", &tar);
    let snapshot = open(&archive).unwrap();
    for index in 0..cases.len() {
        let member = format!("._{index}.txt");
        assert_eq!(
            snapshot.apple_double(id(&snapshot, &member)),
            None,
            "{member}"
        );
    }
    let plan = plan_extraction(
        &snapshot,
        &ExtractionSelection::All,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(plan.apple_double.len(), 1);
    assert_eq!(plan.apple_double[0].path, "._meta.txt");

    // Whatever the choice for macOS metadata.
    for &choice in AppleDoubleChoice::AVAILABLE {
        let output = folder.path(choice.key());
        let report = extract(
            &snapshot,
            ExtractionSelection::All,
            &output,
            &choosing(choice),
        )
        .unwrap();
        assert!(report.error.is_none(), "{:?}", report.error);
        for (index, (data, expected)) in cases.iter().enumerate() {
            let written = fs::read(output.join(format!("._{index}.txt"))).unwrap();
            assert!(
                written == *data,
                "._{index}.txt ({expected}) keeps its bytes with {choice:?}"
            );
            #[cfg(target_os = "macos")]
            assert_eq!(
                attribute(&output.join(format!("{index}.txt")), "com.example.a"),
                None,
                "{expected}"
            );
        }
        assert_eq!(report.apple_double.len(), 1);
        let meta = outcome(&report, "._meta.txt");
        assert_eq!(
            output.join("._meta.txt").exists(),
            choice == AppleDoubleChoice::Keep
        );
        match choice {
            AppleDoubleChoice::Apply => {
                #[cfg(target_os = "macos")]
                assert_eq!(applied(meta), ["com.example.m"]);
            }
            AppleDoubleChoice::Keep => assert_eq!(kept(meta), "._meta.txt"),
            AppleDoubleChoice::Skip => assert_eq!(skipped(meta), AppleDoubleSkip::LeftOut),
        }
    }

    // `._.` that holds more than metadata is a file named `._.`, which the
    // path policy refuses, as before: nothing is written.
    let (payload, _) = &cases[0];
    let root = Raw::default()
        .file(Magic::Ustar, "./._.", payload)
        .directory(Magic::Ustar, "./")
        .file(Magic::Ustar, "./a.txt", b"alpha")
        .end();
    let archive = folder.write("root.tar", &root);
    let snapshot = open(&archive).unwrap();
    assert_eq!(snapshot.apple_double(id(&snapshot, "._.")), None);
    let error = extract(
        &snapshot,
        ExtractionSelection::All,
        &folder.path("root"),
        &ExtractionOptions::default(),
    )
    .unwrap_err();
    assert!(
        matches!(&error, ArchiveError::UnsafeEntryPath { reason, .. } if reason.contains("trailing dot")),
        "{error:?}"
    );
    assert!(!folder.path("root").exists());
}

/// Only the trailing dot of `._.` is accepted on every system, as the name
/// of a folder's metadata. Windows refuses any other such name before
/// anything is written. macOS and Linux write it.
#[test]
fn other_names_with_a_trailing_dot_or_a_colon_follow_the_system() {
    let folder = Folder::new();
    let dotted = Raw::default()
        .file(
            Magic::Ustar,
            "./._a.",
            &build([0; 32], &[("com.example.x", b"x")], b""),
        )
        .file(Magic::Ustar, "./a.", b"trailing dot")
        .end();
    let archive = folder.write("dotted.tar", &dotted);
    let snapshot = open(&archive).unwrap();
    let result = extract(
        &snapshot,
        ExtractionSelection::All,
        &folder.path("dotted"),
        &ExtractionOptions::default(),
    );
    if cfg!(windows) {
        let error = result.unwrap_err();
        assert!(
            matches!(&error, ArchiveError::UnsafeEntryPath { reason, .. } if reason.contains("trailing dot")),
            "{error:?}"
        );
        assert!(!folder.path("dotted").exists());
    } else {
        result.unwrap();
        assert!(folder.path("dotted/a.").exists());
    }

    let colon = Raw::default()
        .file(
            Magic::Ustar,
            "./bad:name/._.",
            &build([0; 32], &[("com.example.x", b"x")], b""),
        )
        .directory(Magic::Ustar, "./bad:name/")
        .end();
    let archive = folder.write("colon.tar", &colon);
    let snapshot = open(&archive).unwrap();
    assert_eq!(
        snapshot.apple_double(id(&snapshot, "bad:name/._.")),
        Some(AppleDoubleOf::Entry(id(&snapshot, "bad:name/")))
    );
    let result = extract(
        &snapshot,
        ExtractionSelection::All,
        &folder.path("colon"),
        &ExtractionOptions::default(),
    );
    if cfg!(windows) {
        let error = result.unwrap_err();
        assert!(
            matches!(&error, ArchiveError::UnsafeEntryPath { reason, .. } if reason.contains("reserved filename characters")),
            "{error:?}"
        );
        assert!(!folder.path("colon").exists());
    } else {
        result.unwrap();
        assert!(folder.path("colon/bad:name").exists());
    }

    // `._.` below a folder that is not in the archive is no metadata, and
    // its trailing dot is refused as before.
    let unpaired = Raw::default()
        .file(
            Magic::Ustar,
            "./Missing/._.",
            &build([0; 32], &[("com.example.x", b"x")], b""),
        )
        .end();
    let archive = folder.write("unpaired.tar", &unpaired);
    let snapshot = open(&archive).unwrap();
    assert_eq!(snapshot.apple_double(0), None);
    assert!(matches!(
        extract(
            &snapshot,
            ExtractionSelection::All,
            &folder.path("out"),
            &ExtractionOptions::default(),
        ),
        Err(ArchiveError::UnsafeEntryPath { .. })
    ));
}

/// Keep as ._ Files writes each member as an ordinary file with its exact
/// bytes, on every system, and applies nothing. `._.` cannot be written,
/// since the path policy refuses a name that ends in a dot, so it is
/// reported as not written.
#[test]
fn keep_writes_each_member_as_a_file_with_its_exact_bytes() {
    let folder = Folder::new();
    let archive = folder.write("synthetic.tar", &synthetic());
    let snapshot = open(&archive).unwrap();
    let options = choosing(AppleDoubleChoice::Keep);
    let output = folder.path("out");
    let preview = preview_extraction(
        &snapshot,
        &ExtractionSelection::All,
        &output,
        &options,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let action = |path: &str| {
        preview
            .apple_double
            .iter()
            .find(|item| item.path == path)
            .unwrap_or_else(|| panic!("{path} is reviewed"))
            .action
            .clone()
    };
    assert_eq!(
        action("._."),
        AppleDoubleAction::Skip {
            reason: AppleDoubleSkip::TrailingDot
        }
    );
    for (path, _) in synthetic_members().into_iter().skip(1) {
        assert_eq!(
            action(path),
            AppleDoubleAction::Keep {
                written: path.to_owned()
            }
        );
    }
    // The folder and its `._Notes` are both at the top now.
    assert_eq!(preview.single_top_level, None);

    let report = extract(&snapshot, ExtractionSelection::All, &output, &options).unwrap();
    assert!(report.error.is_none(), "{:?}", report.error);
    let written = tree(&output);
    for (path, data) in synthetic_members().into_iter().skip(1) {
        let (_, bytes) = written
            .iter()
            .find(|(name, _)| name == path)
            .unwrap_or_else(|| panic!("{path} is written"));
        assert!(*bytes == data, "{path} keeps its bytes");
        assert_eq!(kept(outcome(&report, path)), path);
    }
    assert!(!written.iter().any(|(name, _)| name.ends_with('.')));
    assert_eq!(
        skipped(outcome(&report, "._.")),
        AppleDoubleSkip::TrailingDot
    );
    // Three members and the seven ordinary files.
    assert_eq!(report.files_written, 10);
    #[cfg(target_os = "macos")]
    {
        assert_eq!(attribute(&output, "com.example.root"), None);
        assert_eq!(
            attribute(&output.join("Notes/a.txt"), "com.example.a"),
            None
        );
        assert_eq!(
            attribute(&output.join("Notes/b.txt"), "com.example.b"),
            None
        );
    }

    // A flat extraction writes them at the top, as any other file.
    let flat = folder.path("flat");
    let options = ExtractionOptions {
        flatten: true,
        ..options
    };
    let report = extract(&snapshot, ExtractionSelection::All, &flat, &options).unwrap();
    assert!(report.error.is_none(), "{:?}", report.error);
    assert_eq!(kept(outcome(&report, "Notes/._a.txt")), "._a.txt");
    assert!(fs::read(flat.join("._a.txt")).unwrap() == synthetic_members()[2].1);
}

/// A member kept as a file meets what exists as any other file does: Stop
/// blocks it, Skip keeps the file that is there, and Replace and Keep Both
/// write it with its bytes.
#[test]
fn kept_members_follow_the_conflict_choices() {
    let folder = Folder::new();
    let archive = folder.write("synthetic.tar", &synthetic());
    let snapshot = open(&archive).unwrap();
    let output = folder.path("existing");
    fs::create_dir_all(output.join("Notes")).unwrap();
    fs::write(output.join("._Notes"), b"mine").unwrap();
    fs::write(output.join("Notes/._a.txt"), b"mine too").unwrap();
    fs::write(output.join("Notes/._b.txt"), b"mine as well").unwrap();
    let preview = |options: &ExtractionOptions| {
        preview_extraction(
            &snapshot,
            &ExtractionSelection::All,
            &output,
            options,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap()
    };
    let stop = ExtractionOptions {
        placement: Placement::ExistingDirectory,
        ..choosing(AppleDoubleChoice::Keep)
    };
    assert_eq!(preview(&stop).blocked, 3);
    let error = extract(&snapshot, ExtractionSelection::All, &output, &stop).unwrap_err();
    assert!(
        matches!(&error, ArchiveError::OutputConflicts { count: 3, .. }),
        "{error:?}"
    );
    assert!(!output.join("Notes/a.txt").exists());

    let chosen = ExtractionOptions {
        choices: [
            ("._Notes", ConflictChoice::Skip),
            ("Notes/._a.txt", ConflictChoice::Replace),
            ("Notes/._b.txt", ConflictChoice::KeepBoth),
        ]
        .into_iter()
        .map(|(path, choice)| (path.to_owned(), choice))
        .collect(),
        ..stop
    };
    let checked = preview(&chosen);
    assert_eq!(checked.blocked, 0);
    let copy = checked
        .items
        .iter()
        .find_map(|item| match &item.action {
            OutputAction::KeepBoth { written } if item.path == "Notes/._b.txt" => {
                Some(written.clone())
            }
            _ => None,
        })
        .expect("Keep Both names a copy");
    let action = |path: &str| {
        checked
            .apple_double
            .iter()
            .find(|item| item.path == path)
            .unwrap()
            .action
            .clone()
    };
    assert_eq!(
        action("._Notes"),
        AppleDoubleAction::Skip {
            reason: AppleDoubleSkip::FileNotWritten
        }
    );
    assert_eq!(
        action("Notes/._a.txt"),
        AppleDoubleAction::Keep {
            written: "Notes/._a.txt".into()
        }
    );
    assert_eq!(
        action("Notes/._b.txt"),
        AppleDoubleAction::Keep {
            written: copy.clone()
        }
    );

    let report = extract(&snapshot, ExtractionSelection::All, &output, &chosen).unwrap();
    assert!(report.error.is_none(), "{:?}", report.error);
    let members = synthetic_members();
    assert_eq!(fs::read(output.join("._Notes")).unwrap(), b"mine");
    assert_eq!(
        skipped(outcome(&report, "._Notes")),
        AppleDoubleSkip::FileNotWritten
    );
    assert!(fs::read(output.join("Notes/._a.txt")).unwrap() == members[2].1);
    assert_eq!(kept(outcome(&report, "Notes/._a.txt")), "Notes/._a.txt");
    assert_eq!(
        fs::read(output.join("Notes/._b.txt")).unwrap(),
        b"mine as well"
    );
    assert!(fs::read(output.join(&copy)).unwrap() == members[3].1);
    assert_eq!(kept(outcome(&report, "Notes/._b.txt")), copy);
    assert_eq!(
        skipped(outcome(&report, "._.")),
        AppleDoubleSkip::TrailingDot
    );
}

/// Leave Out writes no member and applies none, on every system.
#[test]
fn leave_out_neither_applies_nor_writes_members() {
    let folder = Folder::new();
    let archive = folder.write("macos.tar.gz", &macos_tar_gz());
    let snapshot = open(&archive).unwrap();
    let options = choosing(AppleDoubleChoice::Skip);
    let output = folder.path("out");
    let preview = preview_extraction(
        &snapshot,
        &ExtractionSelection::All,
        &output,
        &options,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(preview.apple_double.len(), 5);
    assert!(preview.apple_double.iter().all(|item| item.action
        == AppleDoubleAction::Skip {
            reason: AppleDoubleSkip::LeftOut
        }));
    assert_eq!(preview.single_top_level.as_deref(), Some("Notes"));
    let report = extract(&snapshot, ExtractionSelection::All, &output, &options).unwrap();
    assert!(report.error.is_none(), "{:?}", report.error);
    let names: Vec<String> = tree(&output).into_iter().map(|(name, _)| name).collect();
    assert_eq!(
        names,
        ["Notes/", "Notes/a.txt", "Notes/b.txt", "Notes/c.txt"]
    );
    assert_eq!(report.apple_double.len(), 5);
    for outcome in &report.apple_double {
        assert_eq!(skipped(outcome), AppleDoubleSkip::LeftOut);
    }
    #[cfg(target_os = "macos")]
    {
        assert_eq!(attribute(&output, "com.example.root"), None);
        assert_eq!(
            attribute(&output.join("Notes/a.txt"), "com.example.note"),
            None
        );
    }
}

/// The default is the system's: Apply on macOS, Leave Out elsewhere,
/// which cannot apply the metadata and refuses to be asked to.
#[test]
fn the_default_comes_from_the_system_and_only_macos_applies() {
    let expected = if cfg!(target_os = "macos") {
        AppleDoubleChoice::Apply
    } else {
        AppleDoubleChoice::Skip
    };
    assert_eq!(AppleDoubleChoice::default(), expected);
    assert_eq!(ExtractionOptions::default().apple_double, expected);
    assert_eq!(
        AppleDoubleChoice::Apply.is_available(),
        cfg!(target_os = "macos")
    );
    assert!(AppleDoubleChoice::Keep.is_available());
    assert!(AppleDoubleChoice::Skip.is_available());
    for choice in [
        AppleDoubleChoice::Apply,
        AppleDoubleChoice::Keep,
        AppleDoubleChoice::Skip,
    ] {
        assert_eq!(AppleDoubleChoice::from_key(choice.key()), Some(choice));
    }
    assert_eq!(
        serde_json::to_value(AppleDoubleAction::Keep {
            written: "._a.txt".into()
        })
        .unwrap(),
        serde_json::json!({"action": "keep", "written": "._a.txt"})
    );
    assert_eq!(
        serde_json::to_value(AppleDoubleResult::Kept {
            written: "._a.txt".into()
        })
        .unwrap(),
        serde_json::json!({"result": "kept", "written": "._a.txt"})
    );

    #[cfg(not(target_os = "macos"))]
    {
        let folder = Folder::new();
        let archive = folder.write("synthetic.tar", &synthetic());
        let snapshot = open(&archive).unwrap();
        let options = choosing(AppleDoubleChoice::Apply);
        let output = folder.path("out");
        let refused = |error: ArchiveError| {
            assert!(
                matches!(&error, ArchiveError::Unsupported(reason) if reason.contains("only macOS")),
                "{error:?}"
            );
        };
        refused(
            preview_extraction(
                &snapshot,
                &ExtractionSelection::All,
                &output,
                &options,
                &ExtractionLimits::default(),
                &CancellationToken::new(),
            )
            .unwrap_err(),
        );
        refused(extract(&snapshot, ExtractionSelection::All, &output, &options).unwrap_err());
        assert!(!output.exists());
    }
}
