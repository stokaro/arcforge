//! Symbolic links on disk in a new archive: ZIP and TAR store each one as a
//! link with its target, read without following it; the other formats leave
//! links out and say why.

#![cfg(unix)]

use std::os::unix::fs::symlink;
use std::process::Command;

use super::*;
use crate::archive::sevenz::SevenZipWriteOptions;
use crate::archive::stream::StreamFormat;
use crate::archive::tar::{TarVariant, TarWriteOptions};
use crate::archive::wim::WimWriteOptions;

fn tar(variant: TarVariant, compression: Option<StreamFormat>) -> CreateOptions {
    CreateOptions {
        format: CreateFormat::Tar(TarWriteOptions {
            variant,
            compression: compression.map(|format| crate::archive::stream::StreamWriteOptions {
                format,
                level: format.default_level().unwrap(),
            }),
        }),
        ..CreateOptions::default()
    }
}

/// Every way a new ZIP or TAR stores a link.
fn link_formats() -> Vec<(&'static str, CreateOptions)> {
    vec![
        ("links.zip", CreateOptions::default()),
        (
            "deflated.zip",
            CreateOptions {
                compression: CreateCompression::Deflate { level: 6 },
                ..CreateOptions::default()
            },
        ),
        ("pax.tar", tar(TarVariant::Pax, None)),
        ("gnu.tar", tar(TarVariant::Gnu, None)),
        ("ustar.tar", tar(TarVariant::Ustar, None)),
        ("pax.tar.gz", tar(TarVariant::Pax, Some(StreamFormat::Gzip))),
    ]
}

/// `root/data/file.txt`, `root/data/sub/inner.txt`, and in `root/links` a
/// link to the file and one to the folder, both relative and inside.
pub(super) fn linked_tree(directory: &Path) -> PathBuf {
    let root = directory.join("root");
    fs::create_dir_all(root.join("data/sub")).unwrap();
    fs::create_dir(root.join("links")).unwrap();
    fs::write(root.join("data/file.txt"), b"file").unwrap();
    fs::write(root.join("data/sub/inner.txt"), b"inner").unwrap();
    symlink("../data/file.txt", root.join("links/file")).unwrap();
    symlink("../data/sub", root.join("links/folder")).unwrap();
    root
}

pub(super) fn plan_of(sources: &[PathBuf]) -> NewArchiveInputs {
    plan_new_archive_inputs(sources, &InputLimits::default(), &CancellationToken::new()).unwrap()
}

pub(super) fn create(
    plan: &NewArchiveInputs,
    output: &Path,
    options: &CreateOptions,
) -> Result<CreatedArchive, ArchiveError> {
    create_archive(
        plan,
        output,
        options,
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
}

fn created(
    sources: &[PathBuf],
    output: &Path,
    options: &CreateOptions,
) -> Result<CreatedArchive, ArchiveError> {
    create(&plan_of(sources), output, options)
}

/// The target of the link entry `name`, as the archive stores it.
pub(super) fn link_target(snapshot: &ArchiveSnapshot, name: &str) -> Option<String> {
    let entry = snapshot
        .entries
        .iter()
        .find(|entry| entry.name.display == name)?;
    assert_eq!(entry.kind, EntryKind::Symlink, "{name}");
    match &entry.link {
        Some(EntryLink::Symbolic {
            target: Some(target),
            ..
        }) => Some(target.clone()),
        // A ZIP link stores its target as its data.
        Some(EntryLink::Symbolic { target: None, .. }) => {
            Some(String::from_utf8(preview(snapshot, entry.id).bytes).unwrap())
        }
        other => panic!("{name}: {other:?}"),
    }
}

fn item<'a>(plan: &'a InputPlan, path: &str) -> &'a PlannedInput {
    plan.items
        .iter()
        .find(|item| item.path == path)
        .unwrap_or_else(|| panic!("no {path} in {:?}", plan.items))
}

fn extract(snapshot: &ArchiveSnapshot, output: &Path) -> ExtractionReport {
    extract_archive(
        snapshot,
        &ExtractionSelection::All,
        output,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap()
}

#[test]
fn zip_and_tar_store_links_inside_the_archive_as_links() {
    let archive = TempArchive::new(&[]);
    let root = linked_tree(&archive.directory);
    let plan = plan_of(std::slice::from_ref(&root));
    assert_eq!(
        item(plan.preview(), "root/links/file").link,
        Some(PlannedLink {
            target: "../data/file.txt".into(),
            warning: None,
        })
    );
    assert!(plan.preview().warnings().is_empty());
    assert_eq!(plan.preview().summary().problems, 0);
    // The metadata policies of ZIP and TAR creation say so.
    let zip_policy = plan.preview().metadata_policy.unwrap();
    let tar_policy = TarVariant::Pax.create_policy();
    for policy in [zip_policy, tar_policy] {
        let rule = policy
            .groups
            .iter()
            .flat_map(|group| group.rules)
            .find(|rule| rule.field == MetadataField::LinksAndSpecialFiles)
            .unwrap();
        assert_eq!(rule.action, MetadataAction::Preserve);
        assert!(
            rule.description
                .starts_with("Symbolic links are stored as links")
        );
    }
    for (name, options) in link_formats() {
        let output = archive.directory.join(name);
        let created =
            create(&plan, &output, &options).unwrap_or_else(|error| panic!("{name}: {error}"));
        // The report counts links apart from files.
        let report = &created.report;
        assert_eq!(
            (report.files, report.links, report.folders),
            (2, 2, 4),
            "{name}"
        );
        let snapshot = &created.snapshot;
        assert_eq!(
            link_target(snapshot, "root/links/file").as_deref(),
            Some("../data/file.txt"),
            "{name}"
        );
        assert_eq!(
            link_target(snapshot, "root/links/folder").as_deref(),
            Some("../data/sub"),
            "{name}"
        );
        // The folder link is not descended into.
        assert!(
            !snapshot
                .entries
                .iter()
                .any(|entry| entry.name.display.starts_with("root/links/folder/")),
            "{name}"
        );
        // ArcForge's own extraction makes the links again, as links.
        let extracted = archive.directory.join(format!("{name}-out"));
        let report = extract(snapshot, &extracted);
        assert_eq!(report.status, ExtractionStatus::Completed, "{name}");
        for (link, target) in [("file", "../data/file.txt"), ("folder", "../data/sub")] {
            let path = extracted.join("root/links").join(link);
            assert!(fs::symlink_metadata(&path).unwrap().is_symlink(), "{name}");
            assert_eq!(fs::read_link(&path).unwrap(), Path::new(target), "{name}");
        }
        assert_eq!(
            fs::read(extracted.join("root/links/file")).unwrap(),
            b"file",
            "{name}"
        );
    }
}

/// A ZIP under a password encrypts a link's target as it encrypts a
/// file's data, as `zip -e -y` does.
#[test]
fn an_encrypted_zip_stores_its_links_encrypted() {
    use super::methods::{open_with, password, read};
    let archive = TempArchive::new(&[]);
    let root = linked_tree(&archive.directory);
    let plan = plan_of(std::slice::from_ref(&root));
    let destination = archive.directory.join("secret.zip");
    create_archive_encrypted(
        &plan,
        &destination,
        &CreateOptions::default(),
        Some(&NewArchiveEncryption {
            password: password("sentinel"),
            encrypt_names: false,
        }),
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert!(
        !fs::read(&destination)
            .unwrap()
            .windows(b"../data/file.txt".len())
            .any(|window| window == b"../data/file.txt")
    );
    let written = open_with(&destination, "sentinel").unwrap();
    let link = written
        .entries
        .iter()
        .find(|entry| entry.name.display == "root/links/file")
        .unwrap();
    assert_eq!(link.kind, EntryKind::Symlink);
    assert!(link.encrypted);
    assert_eq!(read(&written, link.id).unwrap(), b"../data/file.txt");
}

#[test]
fn a_selected_link_is_stored_itself_and_not_followed() {
    let archive = TempArchive::new(&[]);
    let root = linked_tree(&archive.directory);
    let selected = root.join("links/folder");
    let plan = plan_of(std::slice::from_ref(&selected));
    let found = &plan.preview().items;
    assert_eq!(found.len(), 1, "{found:?}");
    // At the top of the archive the target leads out of it.
    assert_eq!(
        found[0].link,
        Some(PlannedLink {
            target: "../data/sub".into(),
            warning: Some(LinkWarning::Outside),
        })
    );
    let output = archive.directory.join("selected.tar");
    let created = create(&plan, &output, &tar(TarVariant::Pax, None)).unwrap();
    assert_eq!(created.snapshot.entries.len(), 1);
    assert_eq!(
        link_target(&created.snapshot, "folder").as_deref(),
        Some("../data/sub")
    );
}

#[test]
fn links_out_of_the_archive_are_stored_as_they_are_with_a_warning() {
    let archive = TempArchive::new(&[]);
    let root = archive.directory.join("root");
    fs::create_dir_all(root.join("data")).unwrap();
    fs::write(root.join("data/file.txt"), b"file").unwrap();
    symlink("/etc/hosts", root.join("absolute")).unwrap();
    // Two levels up is the top of the archive; three leave it.
    symlink("../../../outside.txt", root.join("data/escaping")).unwrap();
    symlink("data/../data/file.txt", root.join("after-name")).unwrap();
    // A target that leads out is judged by that alone, as an absolute one
    // is: its names need not be portable.
    symlink("../../../What?.txt", root.join("data/question")).unwrap();
    let plan = plan_of(std::slice::from_ref(&root));
    let preview = plan.preview();
    for (path, target, warning) in [
        ("root/absolute", "/etc/hosts", LinkWarning::Absolute),
        (
            "root/data/escaping",
            "../../../outside.txt",
            LinkWarning::Outside,
        ),
        (
            "root/after-name",
            "data/../data/file.txt",
            LinkWarning::AfterName,
        ),
        (
            "root/data/question",
            "../../../What?.txt",
            LinkWarning::Outside,
        ),
    ] {
        let planned = item(preview, path);
        assert_eq!(planned.action, InputAction::Add, "{path}");
        assert_eq!(
            planned.link,
            Some(PlannedLink {
                target: target.into(),
                warning: Some(warning),
            })
        );
    }
    // They are not problems: the save needs no --skip-problems.
    assert_eq!(preview.summary().problems, 0);
    let warnings = preview.warnings();
    assert_eq!(warnings.len(), 4, "{warnings:#?}");
    assert_eq!(
        warnings[0],
        "\"root/absolute\" is a link to the absolute path \"/etc/hosts\". It is stored as it \
         is, as tar stores it, so the archive shows a path of this computer. ArcForge's \
         extraction does not create it as a link; other tools may, and it then points to that \
         path on their system."
    );
    assert_eq!(
        warnings[1],
        "\"root/after-name\" is a link to \"data/../data/file.txt\", which has `..` after a \
         folder name. It is stored as it is, as tar stores it. ArcForge's extraction does not \
         create it as a link, since another link in that folder's place could lead it \
         elsewhere; other tools may."
    );
    assert_eq!(
        warnings[2],
        "\"root/data/escaping\" is a link to \"../../../outside.txt\", which leads out of the \
         archive. It is stored as it is, as tar stores it. ArcForge's extraction does not \
         create it as a link; other tools may, and it then points outside the folder they \
         extract into."
    );
    assert!(
        warnings[3].starts_with(
            "\"root/data/question\" is a link to \"../../../What?.txt\", which leads out of \
             the archive."
        ),
        "{}",
        warnings[3]
    );
    for (name, options) in link_formats() {
        let output = archive.directory.join(name);
        let created =
            create(&plan, &output, &options).unwrap_or_else(|error| panic!("{name}: {error}"));
        for (path, target) in [
            ("root/absolute", "/etc/hosts"),
            ("root/data/escaping", "../../../outside.txt"),
            ("root/after-name", "data/../data/file.txt"),
            ("root/data/question", "../../../What?.txt"),
        ] {
            assert_eq!(
                link_target(&created.snapshot, path).as_deref(),
                Some(target),
                "{name}"
            );
        }
        // ArcForge's extraction still refuses them, and says so.
        let extracted = archive.directory.join(format!("{name}-out"));
        let report = extract(&created.snapshot, &extracted);
        let skipped: Vec<_> = report
            .skipped
            .iter()
            .map(|skip| (skip.path.as_str(), skip.reason))
            .collect();
        assert_eq!(
            skipped,
            [
                ("root/absolute", SkipReason::LinkTargetOutside),
                ("root/after-name", SkipReason::LinkTargetUnsupported),
                ("root/data/escaping", SkipReason::LinkTargetOutside),
                ("root/data/question", SkipReason::LinkTargetOutside),
            ],
            "{name}"
        );
        assert!(fs::symlink_metadata(extracted.join("root/absolute")).is_err());
    }
}

#[test]
fn a_dangling_link_inside_the_archive_is_stored_and_named() {
    let archive = TempArchive::new(&[]);
    let root = archive.directory.join("root");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("present.txt"), b"here").unwrap();
    symlink("missing.txt", root.join("dangling")).unwrap();
    symlink("present.txt", root.join("present")).unwrap();
    let plan = plan_of(std::slice::from_ref(&root));
    assert_eq!(
        item(plan.preview(), "root/dangling").link,
        Some(PlannedLink {
            target: "missing.txt".into(),
            warning: Some(LinkWarning::NotInArchive),
        })
    );
    assert_eq!(
        item(plan.preview(), "root/present")
            .link
            .as_ref()
            .unwrap()
            .warning,
        None
    );
    assert_eq!(
        plan.preview().warnings(),
        ["\"root/dangling\" is a link to \"missing.txt\", which is not in the archive."]
    );
    let created = created(
        std::slice::from_ref(&root),
        &archive.directory.join("dangling.zip"),
        &CreateOptions::default(),
    )
    .unwrap();
    assert_eq!(
        link_target(&created.snapshot, "root/dangling").as_deref(),
        Some("missing.txt")
    );
}

#[test]
fn a_link_replaced_after_the_plan_stops_the_save() {
    const NOT_A_LINK: &[&str] = &["is no longer a link"];
    // Linux may give the new link the inode the old one had; the target
    // still differs, so the save stops either way.
    const OTHER_LINK: &[&str] = &[
        "was replaced by another link after it was added",
        "changed after it was added; add it again to save its current content",
    ];
    let archive = TempArchive::new(&[]);
    let root = linked_tree(&archive.directory);
    let link = root.join("links/file");
    let plan = plan_of(std::slice::from_ref(&root));
    let replacements: [(&[&str], &dyn Fn()); 3] = [
        (NOT_A_LINK, &|| fs::write(&link, b"a file now").unwrap()),
        (NOT_A_LINK, &|| fs::create_dir(&link).unwrap()),
        (OTHER_LINK, &|| {
            symlink("../data/sub/inner.txt", &link).unwrap()
        }),
    ];
    for (expected, replace) in replacements {
        match fs::symlink_metadata(&link) {
            Ok(found) if found.is_dir() => fs::remove_dir(&link).unwrap(),
            Ok(_) => fs::remove_file(&link).unwrap(),
            Err(_) => {}
        }
        replace();
        for (name, options) in link_formats() {
            let output = archive.directory.join(name);
            let error = create(&plan, &output, &options).unwrap_err();
            assert!(
                matches!(&error, ArchiveError::InputUnavailable { reason, .. }
                    if expected.contains(&reason.as_str())),
                "{name}: {error}"
            );
            assert!(!output.exists(), "{name}");
        }
    }
    // The same link made again is another link. APFS never gives a new
    // item an old identity at once; where a file system does, the link has
    // the reviewed target, which is all that is stored.
    if cfg!(target_os = "macos") {
        fs::remove_file(&link).unwrap();
        symlink("../data/file.txt", &link).unwrap();
        let error = create(
            &plan,
            &archive.directory.join("again.zip"),
            &CreateOptions::default(),
        )
        .unwrap_err();
        assert!(
            matches!(&error, ArchiveError::InputUnavailable { reason, .. }
                if reason == OTHER_LINK[0]),
            "{error}"
        );
    }
}

#[test]
fn a_target_that_is_not_portable_is_a_problem_the_save_can_skip() {
    let archive = TempArchive::new(&[]);
    let root = archive.directory.join("root");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("file.txt"), b"file").unwrap();
    symlink("back\\slash", root.join("odd")).unwrap();
    // Even an absolute target, whose other characters are not checked.
    symlink("/tmp/\u{1b}[31mred", root.join("escape")).unwrap();
    let plan = plan_of(std::slice::from_ref(&root));
    assert_eq!(
        item(plan.preview(), "root/escape").action,
        InputAction::Skip {
            reason: InputSkip::LinkTarget {
                reason: "the target has a control character".into(),
            },
        }
    );
    let odd = item(plan.preview(), "root/odd");
    assert_eq!(
        odd.action,
        InputAction::Skip {
            reason: InputSkip::LinkTarget {
                reason: "the target has characters that are not portable in a path".into(),
            },
        }
    );
    assert_eq!(plan.preview().summary().problems, 2);
    for (name, options) in link_formats() {
        let output = archive.directory.join(name);
        // The first problem stops the save.
        let error = create(&plan, &output, &options).unwrap_err();
        assert!(
            matches!(&error, ArchiveError::InputUnavailable { path, reason }
                if path.ends_with("escape")
                    && reason == "is a link that cannot be stored: the target has a control character"),
            "{name}: {error}"
        );
        assert!(!output.exists());
        let skipping = CreateOptions {
            skip_problems: true,
            ..options
        };
        let created = create(&plan, &output, &skipping).unwrap();
        assert!(
            created
                .snapshot
                .entries
                .iter()
                .all(|entry| !matches!(entry.name.display.as_str(), "root/odd" | "root/escape")),
            "{name}"
        );
        assert_eq!(created.report.skipped, 2, "{name}");
    }
}

#[test]
fn formats_that_do_not_store_links_leave_them_out_and_say_so() {
    let archive = TempArchive::new(&[]);
    let root = linked_tree(&archive.directory);
    // Even a link that would be a problem in a ZIP is only left out.
    symlink("back\\slash", root.join("odd")).unwrap();
    let plan = plan_of(std::slice::from_ref(&root));
    let left_out = |plan: &InputPlan| -> Vec<String> {
        plan.items
            .iter()
            .filter(|item| {
                item.action
                    == InputAction::Skip {
                        reason: InputSkip::Link,
                    }
            })
            .map(|item| item.path.clone())
            .collect()
    };
    assert_eq!(left_out(plan.preview()), Vec::<String>::new());
    for (name, format) in [
        (
            "links.7z",
            CreateFormat::SevenZip(SevenZipWriteOptions::default()),
        ),
        ("links.wim", CreateFormat::Wim(WimWriteOptions::default())),
    ] {
        assert!(!format.stores_links());
        let adapted = plan.for_format(&format);
        assert!(matches!(adapted, std::borrow::Cow::Owned(_)), "{name}");
        assert_eq!(
            left_out(adapted.preview()),
            ["root/links/file", "root/links/folder", "root/odd"],
            "{name}"
        );
        // A plan whose links are already left out is not copied again.
        assert!(
            matches!(adapted.for_format(&format), std::borrow::Cow::Borrowed(_)),
            "{name}"
        );
        assert_eq!(adapted.preview().summary().problems, 0, "{name}");
        assert!(adapted.preview().warnings().is_empty());
        assert_eq!(
            InputSkip::Link.to_string(),
            "is a link; ArcForge stores links only when it creates a ZIP or TAR archive"
        );
        let options = CreateOptions {
            format,
            ..CreateOptions::default()
        };
        let created = create(&plan, &archive.directory.join(name), &options)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(created.report.skipped, 3, "{name}");
        assert_eq!((created.report.files, created.report.links), (2, 0));
        let mut names: Vec<_> = created
            .snapshot
            .entries
            .iter()
            .inspect(|entry| assert_ne!(entry.kind, EntryKind::Symlink, "{name}"))
            .map(|entry| entry.name.display.as_str())
            .collect();
        names.sort_unstable();
        assert_eq!(
            names,
            [
                "root/",
                "root/data/",
                "root/data/file.txt",
                "root/data/sub/",
                "root/data/sub/inner.txt",
                "root/links/",
            ],
            "{name}"
        );
    }
    // A single-file stream of a selected link has nothing to compress.
    let format = CreateFormat::stream(StreamFormat::Gzip).unwrap();
    let selected = plan_of(&[root.join("links/file")]);
    assert_eq!(left_out(selected.for_format(&format).preview()), ["file"]);
    assert!(selected.for_format(&format).single_file().is_none());
    assert!(
        create(
            &selected,
            &archive.directory.join("file.gz"),
            &CreateOptions {
                format,
                ..CreateOptions::default()
            },
        )
        .is_err()
    );
}

#[test]
fn long_and_non_ascii_targets_use_the_records_of_each_variant() {
    let archive = TempArchive::new(&[]);
    let root = archive.directory.join("root");
    fs::create_dir(&root).unwrap();
    // 131 bytes: more than the 100-byte link field of a TAR header.
    let long = format!("{}/target.txt", "folder/".repeat(17) + "end");
    assert!(long.len() > 100);
    symlink(&long, root.join("long")).unwrap();
    symlink("café/naïve.txt", root.join("accented")).unwrap();
    let plan = plan_of(std::slice::from_ref(&root));
    let options = [
        ("links.zip", CreateOptions::default()),
        ("pax.tar", tar(TarVariant::Pax, None)),
        ("gnu.tar", tar(TarVariant::Gnu, None)),
    ];
    for (name, options) in options {
        let output = archive.directory.join(name);
        let created =
            create(&plan, &output, &options).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(
            link_target(&created.snapshot, "root/long").as_deref(),
            Some(long.as_str()),
            "{name}"
        );
        assert_eq!(
            link_target(&created.snapshot, "root/accented").as_deref(),
            Some("café/naïve.txt"),
            "{name}"
        );
        let bytes = fs::read(&output).unwrap();
        let has = |needle: &[u8]| bytes.windows(needle.len()).any(|window| window == needle);
        match name {
            "pax.tar" => assert!(has(format!("linkpath={long}\n").as_bytes())),
            "gnu.tar" => assert!(has(b"././@LongLink")),
            _ => {}
        }
        let python = Command::new("python3").arg("--version").output();
        if name.ends_with(".tar") && python.is_ok_and(|output| output.status.success()) {
            let output = Command::new("python3")
                .args([
                    "-I",
                    "-c",
                    "import sys, tarfile\n\
                     with tarfile.open(sys.argv[1]) as archive:\n\
                     \x20   print(archive.getmember('root/long').linkname)\n\
                     \x20   print(archive.getmember('root/accented').linkname)",
                ])
                .arg(&output)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            assert_eq!(
                String::from_utf8(output.stdout).unwrap(),
                format!("{long}\ncafé/naïve.txt\n"),
                "{name}"
            );
        }
    }
    // USTAR has no record for a long target.
    let output = archive.directory.join("ustar.tar");
    let error = create(&plan, &output, &tar(TarVariant::Ustar, None)).unwrap_err();
    assert!(
        error.to_string().contains(
            "the link root/long has a target longer than USTAR's 100 bytes; choose PAX or GNU"
        ),
        "{error}"
    );
    assert!(!output.exists());
}

/// A target that is not Unicode, possible on Linux, is a problem: an
/// archive stores Unicode names and targets.
#[test]
fn a_target_that_is_not_unicode_is_a_problem() {
    use std::os::unix::ffi::OsStrExt;
    let archive = TempArchive::new(&[]);
    let root = archive.directory.join("root");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("file.txt"), b"file").unwrap();
    let target = std::ffi::OsStr::from_bytes(b"caf\xe9.txt");
    if let Err(error) = symlink(target, root.join("latin1")) {
        eprintln!("skipped: this filesystem refuses the target: {error}");
        return;
    }
    let plan = plan_of(std::slice::from_ref(&root));
    assert_eq!(
        item(plan.preview(), "root/latin1").action,
        InputAction::Skip {
            reason: InputSkip::LinkTarget {
                reason: "its target is not valid Unicode".into(),
            },
        }
    );
    assert_eq!(plan.preview().summary().problems, 1);
}

#[test]
fn separate_outputs_store_links_in_zips_and_leave_them_out_of_streams() {
    let archive = TempArchive::new(&[]);
    let root = linked_tree(&archive.directory);
    let sources = [root.join("data/file.txt"), root.join("links/file")];
    let limits = InputLimits::default();
    let cancel = CancellationToken::new();
    let zips = plan_create_batch(&sources, BatchOutput::Zip, None, &limits, &cancel).unwrap();
    let link = &zips
        .archives()
        .iter()
        .find(|planned| planned.filename.as_deref() == Some("file.zip"))
        .unwrap()
        .inputs;
    assert_eq!(
        link.preview().items[0].link,
        Some(PlannedLink {
            target: "../data/file.txt".into(),
            warning: Some(LinkWarning::Outside),
        })
    );
    assert_eq!(link.preview().warnings().len(), 1);
    let streams = plan_create_batch(
        &sources,
        BatchOutput::Stream(StreamFormat::Gzip),
        None,
        &limits,
        &cancel,
    )
    .unwrap();
    let left_out: Vec<_> = streams
        .archives()
        .iter()
        .flat_map(|planned| &planned.inputs.preview().items)
        .filter(|item| item.is_link())
        .map(|item| &item.action)
        .collect();
    assert_eq!(
        left_out,
        [&InputAction::Skip {
            reason: InputSkip::Link,
        }]
    );
}

/// Other readers find the links of a new archive: Python's tarfile and
/// zipfile read each target, and the system's tar and Info-ZIP's unzip make
/// them again, where installed.
/// macOS's unzip refuses to make a link to an absolute path, so its ZIP has
/// only the links inside the archive.
#[test]
fn other_readers_find_the_links_of_a_new_archive() {
    let archive = TempArchive::new(&[]);
    let root = linked_tree(&archive.directory);
    let inside = archive.directory.join("inside.zip");
    create(
        &plan_of(std::slice::from_ref(&root)),
        &inside,
        &CreateOptions::default(),
    )
    .unwrap();
    symlink("/etc/hosts", root.join("absolute")).unwrap();
    let plan = plan_of(std::slice::from_ref(&root));
    let zip = archive.directory.join("links.zip");
    let tar_path = archive.directory.join("links.tar");
    create(&plan, &zip, &CreateOptions::default()).unwrap();
    create(&plan, &tar_path, &tar(TarVariant::Pax, None)).unwrap();
    let expected = [
        ("root/absolute", "/etc/hosts"),
        ("root/links/file", "../data/file.txt"),
        ("root/links/folder", "../data/sub"),
    ];
    let python = Command::new("python3").arg("--version").output();
    if python.is_ok_and(|output| output.status.success()) {
        const READ: &str = r#"
import json, sys, tarfile, zipfile
links = {}
with tarfile.open(sys.argv[1]) as archive:
    for member in archive.getmembers():
        if member.issym():
            links["tar:" + member.name] = member.linkname
with zipfile.ZipFile(sys.argv[2]) as archive:
    for info in archive.infolist():
        mode = info.external_attr >> 16
        if info.create_system == 3 and mode & 0o170000 == 0o120000:
            links["zip:" + info.filename] = archive.read(info).decode()
print(json.dumps(links, sort_keys=True))
"#;
        let output = Command::new("python3")
            .args(["-I", "-c", READ])
            .arg(&tar_path)
            .arg(&zip)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let found: std::collections::BTreeMap<String, String> =
            serde_json::from_slice(&output.stdout).unwrap();
        let mut wanted = std::collections::BTreeMap::new();
        for (path, target) in expected {
            wanted.insert(format!("tar:{path}"), target.to_owned());
            wanted.insert(format!("zip:{path}"), target.to_owned());
        }
        assert_eq!(found, wanted);
    } else {
        eprintln!("skipped Python's tarfile and zipfile: python3 is not installed");
    }
    type Reader<'a> = (&'a str, &'a Path, &'a [(&'a str, &'a str)]);
    let readers: [Reader<'_>; 2] = [
        ("tar", &tar_path, &expected),
        ("unzip", &inside, &expected[1..]),
    ];
    for (program, input, links) in readers {
        let output = archive.directory.join(format!("{program}-out"));
        fs::create_dir(&output).unwrap();
        let mut command = Command::new(program);
        match program {
            "tar" => command.arg("-xf").arg(input),
            _ => command.arg("-q").arg(input).args(["-d", "."]),
        };
        match command.current_dir(&output).output() {
            Ok(result) if result.status.success() => {
                for &(path, target) in links {
                    let made = output.join(path);
                    assert!(
                        fs::symlink_metadata(&made).unwrap().is_symlink(),
                        "{program}: {path}"
                    );
                    assert_eq!(
                        fs::read_link(&made).unwrap(),
                        Path::new(target),
                        "{program}"
                    );
                }
                assert_eq!(fs::read(output.join("root/links/file")).unwrap(), b"file");
            }
            Ok(result) => panic!(
                "{program} failed: {}",
                String::from_utf8_lossy(&result.stderr)
            ),
            Err(_) => eprintln!("skipped {program}: it is not installed"),
        }
    }
}
