//! Saving on a volume that keeps no owners and permissions: FAT, exFAT, most
//! network volumes and a macOS volume with Ignore Ownership (#1058). No
//! private folder can be made there, so an unfinished file waits under a
//! hidden name beside the one it is for. The tests take the volume of the
//! temporary folder for such a one; `volume_without_owners_takes_every_save`
//! runs on a real one.

use std::cell::Cell;
#[cfg(unix)]
use std::cell::RefCell;

use super::placement::completed;
use super::*;
#[cfg(any(target_os = "macos", target_os = "linux"))]
use crate::archive::provider::INTRUDE_BEFORE_RENAME;
use crate::archive::provider::test_file_system::{self, Lacks};

const OLD: &[u8] = b"the user's own file";

/// On this thread no volume keeps owners, until the value drops. Windows
/// never asks: it always stages beside the target.
pub(in crate::archive::extraction) struct WithoutOwners;

impl WithoutOwners {
    pub(in crate::archive::extraction) fn everywhere() -> Self {
        #[cfg(unix)]
        stage::TEST_WITHOUT_OWNERS.with(|slot| slot.set(true));
        Self
    }
}

impl Drop for WithoutOwners {
    fn drop(&mut self) {
        #[cfg(unix)]
        stage::TEST_WITHOUT_OWNERS.with(|slot| slot.set(false));
    }
}

fn noise(length: usize) -> Vec<u8> {
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    (0..length)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 32) as u8
        })
        .collect()
}

/// What `folder` holds. On FAT and exFAT macOS keeps a file's extended
/// attributes in a `._` file beside it, which is not ArcForge's.
fn listed(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| !name.starts_with("._"))
        .collect();
    names.sort();
    names
}

/// The only hidden name in `folder`, which must be one of ArcForge's.
fn hidden(folder: &Path) -> PathBuf {
    let names = listed(folder);
    let mut found = names.iter().filter(|name| name.starts_with('.'));
    let name = found.next().unwrap_or_else(|| panic!("{names:?}"));
    assert!(found.next().is_none(), "{names:?}");
    let random = name
        .strip_prefix(".arcforge-extract-")
        .and_then(|name| name.strip_suffix(".part"))
        .unwrap_or_else(|| panic!("{name}"));
    assert_eq!(random.len(), 32, "{name}");
    folder.join(name)
}

impl Fixture {
    fn folder(&self) -> PathBuf {
        let folder = self.output();
        if !folder.exists() {
            fs::create_dir(&folder).unwrap();
        }
        folder
    }
}

/// Export the first entry to `chosen`; `during` runs while it is copied.
fn export(
    fixture: &Fixture,
    chosen: ChosenFile,
    cancel: &CancellationToken,
    during: &mut dyn FnMut(),
) -> (Result<StreamedEntry, ArchiveError>, Vec<String>) {
    let snapshot = fixture.snapshot();
    let mut warnings = Vec::new();
    let written = export_entry_to_chosen(
        &snapshot,
        0,
        &inventory_view_revision(&snapshot),
        chosen,
        &StreamLimits::default(),
        cancel,
        &mut |_| during(),
        &mut warnings,
    );
    (written, warnings)
}

/// [`export`] with something that happens once in the middle of the copy.
fn export_once(
    fixture: &Fixture,
    chosen: ChosenFile,
    once: impl FnOnce(),
) -> (Result<StreamedEntry, ArchiveError>, Vec<String>) {
    let mut once = Some(once);
    let result = export(fixture, chosen, &CancellationToken::new(), &mut || {
        if let Some(once) = once.take() {
            once();
        }
    });
    assert!(once.is_none(), "the copy reported no progress");
    result
}

#[test]
fn a_new_file_waits_under_a_hidden_name_beside_its_own() {
    let data = noise(300_000);
    let fixture = Fixture::new(&[Entry::file("file", &data)]);
    let folder = fixture.folder();
    let _volume = WithoutOwners::everywhere();
    let looked = Cell::new(0);
    let chosen = ChosenFile::new(folder.join("copy"));
    let (written, warnings) = export(&fixture, chosen, &CancellationToken::new(), &mut || {
        let staged = hidden(&folder);
        assert_eq!(listed(&folder).len(), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = fs::symlink_metadata(&staged).unwrap().permissions().mode();
            let new = folder.with_file_name("any-new-file");
            fs::write(&new, b"").unwrap();
            let new = fs::metadata(new).unwrap().permissions().mode();
            assert_eq!(mode, new);
        }
        let _ = staged;
        looked.set(looked.get() + 1);
    });
    assert_eq!(written.unwrap().bytes_written, data.len() as u64);
    assert!(looked.get() > 0);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(listed(&folder), ["copy"]);
    assert_eq!(fs::read(folder.join("copy")).unwrap(), data);
}

#[test]
fn a_chosen_file_is_replaced_only_by_the_complete_one() {
    let data = noise(300_000);
    let fixture = Fixture::new(&[Entry::file("file", &data)]);
    let copy = fixture.folder().join("copy");
    fs::write(&copy, OLD).unwrap();
    let _volume = WithoutOwners::everywhere();

    let (written, warnings) = export_once(
        &fixture,
        ChosenFile::after_panel(copy.clone()).unwrap(),
        || {
            hidden(&fixture.folder());
            assert_eq!(fs::read(&copy).unwrap(), OLD);
        },
    );
    written.unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(listed(&fixture.folder()), ["copy"]);
    assert_eq!(fs::read(&copy).unwrap(), data);

    // Another file under the name is not the one the user agreed to lose.
    let (written, _) = export_once(
        &fixture,
        ChosenFile::after_panel(copy.clone()).unwrap(),
        || {
            fs::rename(&copy, copy.with_file_name("moved")).unwrap();
            fs::write(&copy, OLD).unwrap();
        },
    );
    assert_eq!(written.unwrap_err(), ArchiveError::DestinationChanged);
    assert_eq!(listed(&fixture.folder()), ["copy", "moved"]);
    assert_eq!(fs::read(&copy).unwrap(), OLD);
}

#[test]
fn a_file_that_took_the_name_meanwhile_is_kept() {
    let data = noise(300_000);
    let fixture = Fixture::new(&[Entry::file("file", &data)]);
    let folder = fixture.folder();
    let _volume = WithoutOwners::everywhere();
    for lacks in [
        Lacks::Nothing,
        Lacks::HardLinks,
        Lacks::HardLinksAndExclusiveRename,
    ] {
        let _lacking = test_file_system::lack(lacks);
        let copy = folder.join(format!("{lacks:?}"));
        let (written, warnings) = export_once(&fixture, ChosenFile::new(copy.clone()), || {
            fs::write(&copy, OLD).unwrap();
        });
        let error = written.unwrap_err();
        assert!(
            matches!(&error, ArchiveError::DestinationExists(path) if path.ends_with(&format!("{lacks:?}"))),
            "{lacks:?}: {error:?}"
        );
        assert!(warnings.is_empty(), "{lacks:?}: {warnings:?}");
        assert_eq!(fs::read(&copy).unwrap(), OLD, "{lacks:?}");
        assert_eq!(listed(&folder), [format!("{lacks:?}")]);
        fs::remove_file(&copy).unwrap();

        // A free name works on each of them.
        let (written, warnings) = export_once(&fixture, ChosenFile::new(copy.clone()), || {});
        written.unwrap_or_else(|error| panic!("{lacks:?}: {error}"));
        assert!(warnings.is_empty(), "{lacks:?}: {warnings:?}");
        assert_eq!(fs::read(&copy).unwrap(), data, "{lacks:?}");
        assert_eq!(listed(&folder), [format!("{lacks:?}")]);
        fs::remove_file(&copy).unwrap();
    }
}

/// The file system has no rename that refuses an existing name, and another
/// program takes the name in the last moment.
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_file_put_in_place_of_the_placeholder_is_kept() {
    let fixture = Fixture::new(&[Entry::file("file", b"bytes")]);
    let copy = fixture.folder().join("copy");
    let _volume = WithoutOwners::everywhere();
    let _lacking = test_file_system::lack(Lacks::HardLinksAndExclusiveRename);
    INTRUDE_BEFORE_RENAME.with(|hook| {
        hook.set(Some(|path| {
            assert_eq!(fs::metadata(path).unwrap().len(), 0);
            fs::remove_file(path).unwrap();
            fs::write(path, OLD).unwrap();
        }));
    });
    let (written, warnings) = export_once(&fixture, ChosenFile::new(copy.clone()), || {});
    assert_eq!(written.unwrap_err(), ArchiveError::DestinationChanged);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(listed(&fixture.folder()), ["copy"]);
    assert_eq!(fs::read(&copy).unwrap(), OLD);
}

#[test]
fn a_canceled_or_damaged_export_leaves_no_hidden_file() {
    let data = noise(300_000);
    let whole = Fixture::new(&[Entry::file("file", &data)]);
    let damaged = Fixture::new(&[Entry {
        bad_crc: true,
        ..Entry::file("file", &data)
    }]);
    let _volume = WithoutOwners::everywhere();
    for (fixture, stop) in [(&whole, true), (&damaged, false)] {
        for replaced in [false, true] {
            let copy = fixture.folder().join("copy");
            if replaced {
                fs::write(&copy, OLD).unwrap();
            }
            let cancel = CancellationToken::new();
            let chosen = ChosenFile::after_panel(copy.clone()).unwrap();
            let (written, warnings) = export(fixture, chosen, &cancel, &mut || {
                hidden(&fixture.folder());
                if stop {
                    cancel.cancel();
                }
            });
            let error = written.unwrap_err();
            assert_eq!(error == ArchiveError::Cancelled, stop, "{error:?}");
            assert!(warnings.is_empty(), "{warnings:?}");
            if replaced {
                assert_eq!(listed(&fixture.folder()), ["copy"]);
                assert_eq!(fs::read(&copy).unwrap(), OLD);
            } else {
                assert!(listed(&fixture.folder()).is_empty());
            }
        }
    }
}

/// Another program puts its own file under the hidden name. It gets neither
/// the chosen name nor removed. Windows does not let the name be taken.
#[cfg(unix)]
#[test]
fn a_file_put_in_place_of_the_hidden_one_is_not_published() {
    let fixture = Fixture::new(&[Entry::file("file", &noise(300_000))]);
    let folder = fixture.folder();
    let _volume = WithoutOwners::everywhere();
    let staged = RefCell::new(PathBuf::new());
    let (written, warnings) = export_once(&fixture, ChosenFile::new(folder.join("copy")), || {
        let name = hidden(&folder);
        fs::rename(&name, folder.join("taken away")).unwrap();
        fs::write(&name, OLD).unwrap();
        staged.replace(name);
    });
    assert_eq!(written.unwrap_err(), ArchiveError::DestinationChanged);
    assert!(!folder.join("copy").exists());
    assert_eq!(fs::read(&*staged.borrow()).unwrap(), OLD);
    let name = staged.borrow().to_string_lossy().into_owned();
    assert!(
        matches!(&warnings[..], [warning] if warning.contains(&name)),
        "{warnings:?}"
    );
}

#[cfg(any(target_os = "macos", windows))]
#[test]
fn the_hidden_file_carries_the_download_mark() {
    let fixture = Fixture::new(&[Entry::file("file", b"bytes")]);
    if !marks::set(&fixture.archive()) {
        eprintln!("skipped: the fixture filesystem cannot store a download mark");
        return;
    }
    let copy = fixture.folder().join("copy");
    let _volume = WithoutOwners::everywhere();
    let (written, warnings) = export_once(&fixture, ChosenFile::new(copy.clone()), || {
        assert_eq!(
            marks::get(&hidden(&fixture.folder())).as_deref(),
            Some(marks::VALUE)
        );
    });
    written.unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(marks::get(&copy).as_deref(), Some(marks::VALUE));
}

/// Extract everything of `fixture` into its folder, with Replace for what
/// is there; `before` runs before each complete file takes its name.
fn replace_all(fixture: &Fixture, before: impl Fn() -> io::Result<()>) -> ExtractionReport {
    extract_impl(
        &fixture.snapshot(),
        &ExtractionSelection::All,
        &fixture.folder(),
        &replacing(false),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
        Some(&|stage| match stage {
            TestStage::BeforeReplace(_) => before(),
            _ => Ok(()),
        }),
    )
    .unwrap()
}

fn replacing(preserve_metadata: bool) -> ExtractionOptions {
    ExtractionOptions {
        placement: Placement::ExistingDirectory,
        files: ConflictChoice::Replace,
        folders: ConflictChoice::Merge,
        preserve_metadata,
        ..ExtractionOptions::default()
    }
}

fn review(fixture: &Fixture, options: &ExtractionOptions) -> ExtractionPreview {
    preview_extraction(
        &fixture.snapshot(),
        &ExtractionSelection::All,
        &fixture.folder(),
        options,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap()
}

#[test]
fn extraction_replaces_a_file_with_the_complete_new_one() {
    let data = noise(300_000);
    let fixture = Fixture::new(&[Entry::file("target", &data), Entry::file("fresh", b"new")]);
    let folder = fixture.folder();
    let target = folder.join("target");
    fs::write(&target, OLD).unwrap();
    let _volume = WithoutOwners::everywhere();

    let preview = review(&fixture, &replacing(false));
    assert_eq!(preview.blocked, 0);
    assert!(preview.warnings.is_empty(), "{:?}", preview.warnings);
    let item = preview.items.iter().find(|item| item.path == "target");
    assert_eq!(item.unwrap().action, OutputAction::Replace);

    // Stopped just before the rename, the old file is still there and the
    // new one is gone.
    let stopped = replace_all(&fixture, || {
        #[cfg(unix)]
        assert_eq!(fs::read(hidden(&folder)).unwrap(), data);
        Err(io::Error::other("stopped by the test"))
    });
    assert_eq!(stopped.status, ExtractionStatus::Failed, "{stopped:?}");
    assert_eq!(listed(&folder), ["target"]);
    assert_eq!(fs::read(&target).unwrap(), OLD);

    let report = completed(replace_all(&fixture, || {
        assert_eq!(fs::read(&target).unwrap(), OLD);
        Ok(())
    }));
    assert_eq!(report.replaced.len(), 1);
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert_eq!(fs::read(&target).unwrap(), data);
    assert_eq!(fs::read(folder.join("fresh")).unwrap(), b"new");
    assert_eq!(listed(&folder), ["fresh", "target"]);
}

#[cfg(unix)]
#[test]
fn extraction_replaces_files_and_links_with_links() {
    use std::os::unix::fs::symlink;
    let link = |name| Entry {
        mode: 0o120777,
        ..Entry::file(name, b"file")
    };
    let fixture = Fixture::new(&[
        Entry::file("file", b"bytes"),
        link("was a file"),
        link("was a link"),
    ]);
    let folder = fixture.folder();
    fs::write(folder.join("was a file"), OLD).unwrap();
    let outside = fixture.0.join("outside");
    fs::write(&outside, OLD).unwrap();
    symlink(&outside, folder.join("was a link")).unwrap();
    let _volume = WithoutOwners::everywhere();

    assert_eq!(review(&fixture, &replacing(false)).blocked, 0);
    let report = completed(replace_all(&fixture, || Ok(())));
    assert_eq!(report.links_created, 2, "{report:?}");
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    for name in ["was a file", "was a link"] {
        assert_eq!(
            fs::read_link(folder.join(name)).unwrap(),
            Path::new("file"),
            "{name}"
        );
    }
    assert_eq!(fs::read(&outside).unwrap(), OLD);
    assert_eq!(listed(&folder), ["file", "was a file", "was a link"]);
}

/// A folder's time and permissions still need a private folder there, and
/// the warning says so without a word about files that can be replaced.
#[cfg(unix)]
#[test]
fn only_the_metadata_of_folders_is_left_out() {
    let fixture = Fixture::new(&[
        Entry::file("target", b"replacement"),
        Entry {
            extra: super::placement::extended_time(1_600_000_000),
            ..Entry::directory("folder/")
        },
    ]);
    let folder = fixture.folder();
    fs::write(folder.join("target"), OLD).unwrap();
    let _volume = WithoutOwners::everywhere();
    let options = replacing(true);
    let told = |warnings: &[String]| {
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(
            warnings[0].contains("Folders created there"),
            "{warnings:?}"
        );
        assert!(!warnings[0].contains("replaced"), "{warnings:?}");
    };
    let preview = review(&fixture, &options);
    assert_eq!(preview.blocked, 0);
    told(&preview.warnings);
    let report = completed(
        extract_archive_with(
            &fixture.snapshot(),
            &ExtractionSelection::All,
            &folder,
            &options,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap(),
    );
    told(&report.warnings);
    assert_eq!(fs::read(folder.join("target")).unwrap(), b"replacement");
    assert_eq!(listed(&folder), ["folder", "target"]);
}

/// Save one file in every way on a real volume that keeps no owners: set
/// `ARCFORGE_FAT_TEST_DIR` to an empty folder on it and run the ignored
/// tests. Besides FAT and exFAT, a network volume, an NTFS or FUSE mount
/// on Linux, or on macOS an APFS image attached with `-owners off` will do.
#[test]
#[ignore = "needs ARCFORGE_FAT_TEST_DIR, a folder on a volume that keeps no owners"]
fn volume_without_owners_takes_every_save() {
    let root = PathBuf::from(
        std::env::var_os("ARCFORGE_FAT_TEST_DIR").expect("ARCFORGE_FAT_TEST_DIR is set"),
    );
    let folder = root.join(format!("arcforge-saves-{}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    #[cfg(unix)]
    assert!(
        !private_stage_volume(&Dir::open_ambient_dir(&folder, ambient_authority()).unwrap())
            .unwrap(),
        "the volume keeps owners"
    );
    let data = noise(300_000);
    let fixture = Fixture::new(&[
        Entry::file("target", &data),
        Entry::file("empty", b""),
        Entry::file("folder/inner", b"inner"),
    ]);
    let marked = marks::set(&fixture.archive());
    let copy = folder.join("copy");

    // New, then with the name taken, then the user's own file replaced.
    let (written, warnings) = export_once(&fixture, ChosenFile::new(copy.clone()), || {
        hidden(&folder);
    });
    written.unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(fs::read(&copy).unwrap(), data);
    if marked {
        assert_eq!(marks::get(&copy).as_deref(), Some(marks::VALUE));
    }
    fs::remove_file(&copy).unwrap();
    let (written, warnings) = export_once(&fixture, ChosenFile::new(copy.clone()), || {
        fs::write(&copy, OLD).unwrap();
    });
    assert!(matches!(
        written.unwrap_err(),
        ArchiveError::DestinationExists(_)
    ));
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(fs::read(&copy).unwrap(), OLD);
    let cancel = CancellationToken::new();
    let chosen = ChosenFile::after_panel(copy.clone()).unwrap();
    let (written, warnings) = export(&fixture, chosen, &cancel, &mut || cancel.cancel());
    assert_eq!(written.unwrap_err(), ArchiveError::Cancelled);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(fs::read(&copy).unwrap(), OLD);
    let chosen = ChosenFile::after_panel(copy.clone()).unwrap();
    let (written, warnings) = export_once(&fixture, chosen, || {});
    written.unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(fs::read(&copy).unwrap(), data);
    assert_eq!(listed(&folder), ["copy"]);

    // An empty file, which FAT gives another number once it has data.
    let snapshot = fixture.snapshot();
    let mut warnings = Vec::new();
    export_entry(
        &snapshot,
        1,
        &inventory_view_revision(&snapshot),
        &folder.join("empty"),
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut warnings,
    )
    .unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(fs::read(folder.join("empty")).unwrap(), b"");

    // A list of the entries and a value of a file's attributes.
    let list = folder.join("list.csv");
    let listing = || {
        crate::archive::export_listing(
            &snapshot,
            &crate::archive::ListingRequest::all(&snapshot),
            crate::archive::ListingFormat::Csv,
            &list,
            &crate::archive::ListingLimits::default(),
            &CancellationToken::new(),
        )
    };
    listing().unwrap();
    let first = fs::read(&list).unwrap();
    assert!(!first.is_empty());
    assert!(matches!(
        listing().unwrap_err(),
        ArchiveError::DestinationExists(_)
    ));
    let value = folder.join("value");
    for bytes in [OLD, b"another value"] {
        crate::archive::write_apple_double_value(&snapshot, &value, bytes).unwrap();
        assert_eq!(fs::read(&value).unwrap(), bytes);
    }

    // Keep… from the temporary folder's volume, new and over a file.
    let kept = folder.join("kept");
    for bytes in [OLD, &data[..]] {
        let source = fixture.0.join("kept source");
        fs::write(&source, bytes).unwrap();
        crate::archive::temporary::copy_into_place(&source, &kept).unwrap();
        assert_eq!(fs::read(&kept).unwrap(), bytes);
    }
    assert_eq!(
        listed(&folder),
        ["copy", "empty", "kept", "list.csv", "value"]
    );

    // Everything again into a folder that has it.
    let into = folder.join("into");
    fs::create_dir(&into).unwrap();
    fs::write(into.join("target"), OLD).unwrap();
    fs::write(into.join("empty"), OLD).unwrap();
    let report = completed(
        extract_archive_with(
            &snapshot,
            &ExtractionSelection::All,
            &into,
            &replacing(false),
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap(),
    );
    assert_eq!(report.replaced.len(), 2, "{report:?}");
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert_eq!(fs::read(into.join("target")).unwrap(), data);
    assert_eq!(fs::read(into.join("empty")).unwrap(), b"");
    assert_eq!(listed(&into), ["empty", "folder", "target"]);
    fs::remove_dir_all(&folder).unwrap();
}
