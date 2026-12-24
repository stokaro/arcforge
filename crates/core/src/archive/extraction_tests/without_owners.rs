//! Saving on a volume that keeps no owners and permissions: FAT, exFAT, most
//! network volumes and a macOS volume with Ignore Ownership (#1058). No
//! private folder can be made there, so an unfinished file waits under a
//! hidden name beside the one it is for. The tests take the volume of the
//! temporary folder for such a one.

use std::cell::Cell;
#[cfg(unix)]
use std::cell::RefCell;

use super::*;
#[cfg(any(target_os = "macos", target_os = "linux"))]
use crate::archive::provider::INTRUDE_BEFORE_RENAME;
use crate::archive::provider::test_file_system::{self, Lacks};

const OLD: &[u8] = b"the user's own file";

/// On this thread no volume keeps owners, until the value drops. Windows
/// never asks: it always stages beside the target.
struct WithoutOwners;

impl WithoutOwners {
    fn everywhere() -> Self {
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
            assert_eq!(mode & 0o777, 0o600);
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
