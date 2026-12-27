//! New archives have the names that the disk has (#1155, #1156).

#[cfg(unix)]
use std::collections::BTreeMap;
use std::collections::BTreeSet;

use super::super::rar::{RarVersion, RarWriteOptions};
use super::super::sevenz::SevenZipWriteOptions;
use super::super::tar::{TarVariant, TarWriteOptions, create_tar_report};
use super::super::wim::WimWriteOptions;
use super::no_hard_links::plan;
use super::*;
use crate::archive::{CreateReport, InputSkip, create_archive_files};

fn create(
    root: &Path,
    archive: &Path,
    format: CreateFormat,
    skip_problems: bool,
) -> Result<CreateReport, ArchiveError> {
    let options = CreateOptions {
        format,
        skip_problems,
        ..CreateOptions::default()
    };
    create_archive_files(
        &plan(&[root.to_owned()]),
        archive,
        &options,
        None,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .map(|created| created.report)
}

fn formats() -> Vec<(&'static str, CreateFormat)> {
    let tar = |variant| {
        CreateFormat::Tar(TarWriteOptions {
            variant,
            compression: None,
        })
    };
    vec![
        ("a.zip", CreateFormat::Zip),
        ("pax.tar", tar(TarVariant::Pax)),
        ("gnu.tar", tar(TarVariant::Gnu)),
        ("ustar.tar", tar(TarVariant::Ustar)),
        (
            "a.7z",
            CreateFormat::SevenZip(SevenZipWriteOptions::level(1)),
        ),
        ("a.rar", CreateFormat::Rar(RarWriteOptions::default())),
        (
            "rar4.rar",
            CreateFormat::Rar(RarWriteOptions {
                version: RarVersion::Rar4,
                ..RarWriteOptions::default()
            }),
        ),
        ("a.wim", CreateFormat::Wim(WimWriteOptions::default())),
        ("a.cab", CreateFormat::Cab),
    ]
}

fn open(archive: &Path) -> ArchiveSnapshot {
    open_archive(
        archive,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap()
}

#[cfg(unix)]
fn extract(archive: &Path, output: &Path) -> ExtractionReport {
    extract_archive(
        &open(archive),
        &ExtractionSelection::All,
        output,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap()
}

/// The names of the files of `folder` as bytes, with what is in them.
#[cfg(unix)]
fn files(folder: &Path) -> BTreeMap<Vec<u8>, Vec<u8>> {
    use std::os::unix::ffi::OsStringExt;
    let mut found = BTreeMap::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(next) = folders.pop() {
        for item in fs::read_dir(&next).unwrap() {
            let path = item.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let data = fs::read(&path).unwrap();
                let name = path.strip_prefix(folder).unwrap().to_owned();
                found.insert(name.into_os_string().into_vec(), data);
            }
        }
    }
    found
}

/// Make `names` in `root`. `None` when the disk takes two of them for one.
fn tree(root: &Path, names: &[&str]) -> Option<()> {
    for name in names {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, name).unwrap();
    }
    names
        .iter()
        .all(|name| fs::read(root.join(name)).unwrap() == name.as_bytes())
        .then_some(())
}

const TWINS: [&str; 5] = ["xt_MARK.h", "xt_mark.h", "Dir/one", "dir/two", "alone"];

/// The source of the Linux kernel has such names.
#[test]
fn both_names_that_differ_only_in_case_are_packed() {
    let place = TempArchive::new(b"");
    let root = place.directory.join("in");
    if tree(&root, &TWINS).is_none() {
        return;
    }
    let expected: BTreeSet<String> = TWINS.map(|name| format!("in/{name}")).into();
    let says = |warnings: &[String]| {
        let warnings: Vec<_> = (warnings.iter())
            .filter(|it| it.contains("differ only"))
            .collect();
        assert_eq!(
            warnings,
            [
                "\"in/Dir\" and \"in/dir\" differ only in upper and lower case. On macOS and Windows only one of them can exist in a folder. 1 more file or folder has such a name."
            ]
        );
    };
    says(&plan(std::slice::from_ref(&root)).preview().warnings());
    for (name, format) in formats() {
        let archive = place.directory.join(name);
        let report = create(&root, &archive, format, false)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(report.files, TWINS.len(), "{name}");
        let snapshot = open(&archive);
        let found: BTreeSet<String> = (snapshot.entries.iter())
            .filter(|entry| !entry.is_directory)
            .map(|entry| entry.name.display.replace('\\', "/"))
            .collect();
        assert_eq!(found, expected, "{name}");
        #[cfg(unix)]
        {
            let out = place.directory.join(format!("{name}-out"));
            extract(&archive, &out);
            assert_eq!(files(&out.join("in")), files(&root), "{name}");
        }
    }
    let tar = place.directory.join("cli.tar");
    let (report, warnings) = create_tar_report(
        std::slice::from_ref(&root),
        &tar,
        &TarWriteOptions::default(),
        false,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.files, TWINS.len());
    says(&warnings);
}

/// The program of a self-extracting archive refuses such a pair, so only the
/// first one is in it.
#[cfg(not(arcforge_variant = "unpacker-free"))]
#[test]
fn a_self_extracting_7z_has_one_name_of_each_pair() {
    let place = TempArchive::new(b"");
    let root = place.directory.join("in");
    if tree(&root, &TWINS).is_none() {
        return;
    }
    let format = CreateFormat::SevenZip(SevenZipWriteOptions {
        self_extracting: true,
        ..SevenZipWriteOptions::level(1)
    });
    let inputs = plan(std::slice::from_ref(&root));
    let inputs = inputs.for_format(&format);
    let left_out: Vec<_> = inputs.preview().left_out().map(|item| item.path).collect();
    assert_eq!(left_out, ["in/dir/", "in/dir/two", "in/xt_mark.h"]);
}

/// Two files with one name in different folders cannot both be at the top of
/// the archive.
#[test]
fn two_inputs_with_the_same_name_are_still_a_problem() {
    let place = TempArchive::new(b"");
    let sources = ["one/file", "two/file"].map(|name| {
        let path = place.directory.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, name).unwrap();
        path
    });
    let inputs = plan(&sources);
    let reasons: Vec<_> = inputs
        .preview()
        .left_out()
        .map(|item| item.reason)
        .collect();
    assert_eq!(reasons, [InputSkip::Duplicate, InputSkip::Duplicate]);
}

#[test]
fn accents_keep_their_form_outside_macos() {
    let place = TempArchive::new(b"");
    let root = place.directory.join("in");
    let (composed, decomposed) = ("caf\u{e9}", "cafe\u{301}");
    fs::create_dir_all(root.join("both")).unwrap();
    fs::write(root.join(decomposed), b"decomposed").unwrap();
    let both = [composed, decomposed].map(|name| root.join("both").join(name));
    for (path, data) in both.iter().zip(["composed", "decomposed"]) {
        fs::write(path, data).unwrap();
    }
    let two = fs::read(&both[0]).unwrap() == b"composed";
    if !two {
        fs::remove_dir_all(root.join("both")).unwrap();
    }
    let inputs = plan(std::slice::from_ref(&root));
    let macos = cfg!(target_os = "macos");
    assert_eq!(
        inputs.preview().composed_names().is_some(),
        macos,
        "the plan says when a name changes"
    );
    if two {
        let warnings = inputs.preview().warnings();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(
            warnings[0].contains("differ only in the Unicode form of their accents."),
            "{warnings:?}"
        );
    }
    let stored = if macos { composed } else { decomposed };
    for (name, format) in formats() {
        let archive = place.directory.join(name);
        create(&root, &archive, format, false).unwrap_or_else(|error| panic!("{name}: {error}"));
        let snapshot = open(&archive);
        let names: BTreeSet<_> = (snapshot.entries.iter())
            .filter(|entry| !entry.is_directory)
            .map(|entry| entry.name.display.replace('\\', "/"))
            .collect();
        let mut expected = BTreeSet::from([format!("in/{stored}")]);
        if two {
            expected.extend([composed, decomposed].map(|it| format!("in/both/{it}")));
        }
        assert_eq!(names, expected, "{name}");
    }
}

/// A file that exists in the archive in the other form is that file, so no
/// second entry appears.
#[test]
fn an_update_finds_a_name_in_its_other_form() {
    let mut entry = EntryFixture::stored("caf\u{e9}".as_bytes(), b"old");
    entry.flags = 0x0800;
    let fixture = zip_fixture(&[entry], b"");
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.directory.join("in").join("cafe\u{301}");
    fs::create_dir_all(source.parent().unwrap()).unwrap();
    fs::write(&source, b"new").unwrap();
    let snapshot = open(&archive.path);
    let (nothing, no_files) = (BTreeSet::new(), StagedFiles::default());
    let plan = plan_inputs(
        &snapshot,
        super::add_files::no_edits(&nothing, &no_files),
        &InputRequest {
            sources: &[source],
            destination: "",
            mode: UpdateMode::AddReplace,
            filter: None,
        },
        &InputLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(plan.items.len(), 1);
    assert_eq!(plan.items[0].path, "caf\u{e9}");
    assert!(matches!(plan.items[0].action, InputAction::Replace { .. }));
}

/// Names that are not UTF-8 (#1156).
#[cfg(all(unix, not(target_os = "macos")))]
mod bytes {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    use super::*;
    use crate::archive::NoteKind;

    const LATIN: &[u8] = b"caf\xe9.txt";

    fn raw_tree(root: &Path) {
        let folder = root.join(OsStr::from_bytes(b"d\xe9partement"));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("plain"), b"in a folder").unwrap();
        fs::write(folder.join(OsStr::from_bytes(LATIN)), b"both").unwrap();
        fs::write(root.join(OsStr::from_bytes(LATIN)), b"latin").unwrap();
        fs::write(root.join("caf\u{e9}.txt"), b"utf-8").unwrap();
        fs::write(root.join("ascii"), b"ascii").unwrap();
    }

    #[test]
    fn a_zip_and_a_tar_have_the_bytes_and_give_them_back() {
        let place = TempArchive::new(b"");
        let root = place.directory.join("in");
        raw_tree(&root);
        for (name, format) in formats() {
            let holds_bytes = matches!(format, CreateFormat::Zip | CreateFormat::Tar(_));
            let archive = place.directory.join(name);
            let report = create(&root, &archive, format, false)
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            assert_eq!(report.files, 5, "{name}");
            assert!(report.is_complete(), "{name}");
            let renamed = (report.notes.iter())
                .filter(|item| item.note == NoteKind::NameReadable)
                .map(|item| item.path.as_str())
                .collect::<BTreeSet<_>>();
            let out = place.directory.join(format!("{name}-out"));
            extract(&archive, &out);
            if holds_bytes {
                assert!(renamed.is_empty(), "{name}: {renamed:?}");
                assert_eq!(files(&out.join("in")), files(&root), "{name}");
                continue;
            }
            assert!(renamed.contains("in/caf\u{e9}.txt_"), "{name}: {renamed:?}");
            let found = files(&out.join("in"));
            assert_eq!(found["caf\u{e9}.txt".as_bytes()], b"utf-8", "{name}");
            assert_eq!(found["caf\u{e9}.txt_".as_bytes()], b"latin", "{name}");
            assert_eq!(
                found["d\u{e9}partement/caf\u{e9}.txt".as_bytes()],
                b"both",
                "{name}"
            );
        }
    }

    /// An archive that exists stores text, so there such a name is a problem.
    #[test]
    fn an_update_still_refuses_such_a_name() {
        let archive = TempArchive::new(&zip_fixture(&[], b"").bytes);
        let source = archive.directory.join(OsStr::from_bytes(LATIN));
        fs::write(&source, b"latin").unwrap();
        let snapshot = open(&archive.path);
        let (nothing, no_files) = (BTreeSet::new(), StagedFiles::default());
        let plan = plan_inputs(
            &snapshot,
            super::super::add_files::no_edits(&nothing, &no_files),
            &InputRequest {
                sources: &[source],
                destination: "",
                mode: UpdateMode::AddReplace,
                filter: None,
            },
            &InputLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap();
        let reasons: Vec<_> = plan.left_out().map(|item| item.reason).collect();
        assert_eq!(reasons, [InputSkip::NameNotUnicode]);
    }
}
