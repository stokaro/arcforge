//! Saves that end at each step of their publication, as when ArcForge is
//! killed there, and what the next start makes of what they left (#39 with
//! #34): the archive as it was, the new archive in place, or the checked
//! new archive offered for recovery. No step loses the only good copy.

use std::sync::Arc;

use super::super::provider::test_file_system::{self, Lacks};
use super::super::provider::{self, INTRUDE_AFTER_LINK};
use super::super::rar::{RarVersion, RarWriteOptions};
use super::super::sevenz::SevenZipWriteOptions;
use super::super::tar::{TarVariant, TarWriteOptions};
use super::super::temporary::crash::{self, Step};
use super::super::temporary::{RecoveryScan, ScanLimits, Session, end_session, journal_into};
use super::*;

#[cfg(target_os = "macos")]
mod file_grants;

const STAGE_PREFIX: &str = ".arcforge-save-";

/// A folder of its own for one test: the recovery root, the folder the
/// archives are in, and a folder to recover into.
struct Place(PathBuf);

mod restart;

impl Place {
    fn new() -> Self {
        let path = fs::canonicalize(std::env::temp_dir())
            .unwrap()
            .join(format!(
                "arcforge-interrupted-{}-{}",
                std::process::id(),
                NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
            ));
        fs::create_dir_all(path.join("archives")).unwrap();
        fs::create_dir_all(path.join("rescued")).unwrap();
        Self(path)
    }

    fn root(&self) -> PathBuf {
        self.0.join("root")
    }

    fn archives(&self) -> PathBuf {
        self.0.join("archives")
    }

    fn rescued(&self) -> PathBuf {
        self.0.join("rescued")
    }

    /// A folder with a few files to archive.
    fn inputs(&self) -> NewArchiveInputs {
        let folder = self.0.join("input");
        if !folder.exists() {
            fs::create_dir_all(folder.join("docs")).unwrap();
            fs::write(folder.join("docs/readme.txt"), b"plain text\n".repeat(400)).unwrap();
            let mut state = 0x9e37_79b9_7f4a_7c15_u64;
            let noise: Vec<u8> = (0..40_000)
                .map(|_| {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    (state >> 32) as u8
                })
                .collect();
            fs::write(folder.join("noise.bin"), noise).unwrap();
        }
        plan_new_archive_inputs(
            &[folder],
            &InputLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap()
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn zip() -> CreateFormat {
    CreateFormat::Zip
}

fn tar() -> CreateFormat {
    CreateFormat::Tar(TarWriteOptions {
        variant: TarVariant::Pax,
        compression: None,
    })
}

fn tar_gz() -> CreateFormat {
    CreateFormat::Tar(TarWriteOptions::default())
}

fn rar(volume_size: Option<u64>) -> CreateFormat {
    CreateFormat::Rar(RarWriteOptions {
        version: RarVersion::Rar5,
        level: 1,
        solid: false,
        volume_size,
        recovery_record: None,
        recovery_volumes: None,
    })
}

fn sevenz() -> CreateFormat {
    CreateFormat::SevenZip(SevenZipWriteOptions::level(1))
}

fn create(
    inputs: &NewArchiveInputs,
    destination: &Path,
    format: CreateFormat,
) -> Result<CreatedArchive, ArchiveError> {
    create_archive(
        inputs,
        destination,
        &CreateOptions {
            format,
            ..CreateOptions::default()
        },
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
}

fn open_path(path: &Path) -> ArchiveSnapshot {
    open_archive(
        path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn entry_names(snapshot: &ArchiveSnapshot) -> Vec<String> {
    let mut names: Vec<String> = snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.clone())
        .collect();
    names.sort();
    names
}

/// The names in `folder`, without the `._` files macOS makes on FAT.
fn listed(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| !name.starts_with("._"))
        .collect();
    names.sort();
    names
}

fn stages(folder: &Path) -> Vec<PathBuf> {
    listed(folder)
        .into_iter()
        .filter(|name| name.starts_with(STAGE_PREFIX))
        .map(|name| folder.join(name))
        .collect()
}

/// Remove `noise.bin` from `snapshot`: the edit every in-place save here
/// makes. Returns the entries the saved archive has.
fn without_noise(snapshot: &ArchiveSnapshot) -> (BTreeSet<EntryId>, Vec<String>) {
    let noise = snapshot
        .entries
        .iter()
        .find(|entry| entry.name.display.ends_with("noise.bin"))
        .unwrap();
    let mut kept = entry_names(snapshot);
    kept.retain(|name| *name != noise.name.display);
    (BTreeSet::from([noise.id]), kept)
}

fn save(
    snapshot: &ArchiveSnapshot,
    removed: &BTreeSet<EntryId>,
    target: SaveTarget<'_>,
) -> Result<SavedArchive, ArchiveError> {
    save_archive(
        snapshot,
        ArchiveEdits {
            removed,
            renamed: &Renames::new(),
            utf8: &Utf8Conversions::new(),
            archive_comment: None,
            new_folders: &crate::archive::editing::NO_NEW_FOLDERS,
            files: &crate::archive::NO_STAGED_FILES,
        },
        target,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
    )
}

/// Run `work` in a session of its own under `root`, ending it at `step` as
/// a killed process would: nothing it made is cleaned up, and the session
/// keeps what the save recorded. Returns whether the step was reached.
fn interrupted<T>(root: &Path, step: Step, work: impl FnOnce() -> Result<T, ArchiveError>) -> bool {
    let session = Session::start(root).unwrap();
    let journal = journal_into(&session);
    let crash = crash::at(step);
    let result = work();
    let crashed = crash.crashed();
    // A step after publication ends the process while the save returns.
    match (&result, step) {
        (Err(error), _) => assert!(crashed, "{step:?}: {error}"),
        (Ok(_), Step::Finished) => {}
        (Ok(_), _) => assert!(!crashed, "{step:?}"),
    }
    drop((result, crash, journal));
    end_session(session);
    crashed
}

/// What the next start finds.
fn next_start(root: &Path) -> (Arc<Session>, RecoveryScan) {
    let session = Session::start(root).unwrap();
    let scan = session.scan(&ScanLimits::default(), &CancellationToken::new());
    (session, scan)
}

/// What to expect at `target` after a save that wrote `expected` there
/// stopped at `step`, and what the next start must do; with `recover`, an
/// offered save is recovered, otherwise discarded.
#[derive(Clone, Copy)]
enum Before<'a> {
    /// The archive the save replaces, with these bytes.
    Original(&'a [u8]),
    /// Nothing: the save makes a new file.
    Nothing,
}

/// How a save ran: the step it stopped at, whether it was stopped there,
/// and whether the next start recovers what it offers or discards it.
#[derive(Clone, Copy)]
struct Run {
    step: Step,
    crashed: bool,
    recover: bool,
}

fn check_after(
    place: &Place,
    target: &Path,
    before: Before<'_>,
    expected: &[String],
    run: Run,
    case: &str,
) {
    let Run {
        step,
        crashed,
        recover,
    } = run;
    let folder = target.parent().unwrap();
    let new_in_place = || {
        assert_eq!(entry_names(&open_path(target)), expected, "{case}");
    };
    let as_before = || match before {
        Before::Original(bytes) => assert_eq!(fs::read(target).unwrap(), bytes, "{case}"),
        Before::Nothing => assert!(!target.exists(), "{case}"),
    };
    let (_session, mut scan) = next_start(&place.root());
    assert!(scan.problems.is_empty(), "{case}: {:?}", scan.problems);
    if !crashed {
        // The save finished normally and left nothing.
        assert!(scan.sessions.is_empty(), "{case}");
        new_in_place();
        assert!(stages(folder).is_empty(), "{case}");
        return;
    }
    match step {
        Step::Written => {
            // Never checked: partial output, removed. The archive is as
            // it was.
            assert!(scan.sessions.is_empty(), "{case}: {scan:?}");
            assert_eq!(scan.cleared, 1, "{case}: {scan:?}");
            as_before();
            assert!(stages(folder).is_empty(), "{case}");
        }
        Step::Placed | Step::Finished => {
            // Published: only the stage's own names go, the archive keeps
            // its data.
            assert!(scan.sessions.is_empty(), "{case}: {scan:?}");
            assert_eq!(scan.cleared, 1, "{case}: {scan:?}");
            new_in_place();
            assert!(stages(folder).is_empty(), "{case}");
        }
        Step::Verified | Step::Placeholder => {
            assert_eq!(scan.sessions.len(), 1, "{case}: {scan:?}");
            let session = scan.sessions.pop().unwrap();
            assert!(session.copies.is_empty(), "{case}");
            let [found] = session.saves.as_slice() else {
                panic!("{case}: one save is offered: {session:?}");
            };
            assert_eq!(found.target, target, "{case}");
            assert_eq!(
                found.target_present,
                matches!(before, Before::Original(_)),
                "{case}"
            );
            assert!(!found.retained, "{case}");
            assert_eq!(found.files, 1, "{case}");
            assert!(found.size > 0, "{case}");
            // The archive is as it was; a placeholder is empty.
            if step == Step::Placeholder {
                assert_eq!(fs::metadata(target).unwrap().len(), 0, "{case}");
            } else {
                as_before();
            }
            assert_eq!(stages(folder).len(), 1, "{case}");
            if recover {
                let recovered = session.recover_into(&place.rescued());
                assert!(recovered.failed.is_empty(), "{case}: {recovered:?}");
                let [moved] = recovered.moved.as_slice() else {
                    panic!("{case}: {recovered:?}");
                };
                assert_eq!(moved.parent().unwrap(), place.rescued(), "{case}");
                assert_eq!(entry_names(&open_path(moved)), expected, "{case}");
                fs::remove_file(moved).unwrap();
            } else {
                session.discard().unwrap();
            }
            assert!(stages(folder).is_empty(), "{case}");
            if step == Step::Placeholder {
                // Nothing tells an empty file ArcForge made from one
                // another program put there: it stays.
                assert_eq!(fs::metadata(target).unwrap().len(), 0, "{case}");
                fs::remove_file(target).unwrap();
            } else {
                as_before();
            }
            // Nothing is left to find.
            let (_again, again) = next_start(&place.root());
            assert!(again.sessions.is_empty(), "{case}: {again:?}");
        }
    }
}

const REPLACE_STEPS: [Step; 4] = [Step::Written, Step::Verified, Step::Placed, Step::Finished];
const NEW_FILE_STEPS: [Step; 5] = [
    Step::Written,
    Step::Verified,
    Step::Placeholder,
    Step::Placed,
    Step::Finished,
];
const MODES: [Lacks; 3] = [
    Lacks::Nothing,
    Lacks::HardLinks,
    Lacks::HardLinksAndExclusiveRename,
];

/// Save `format` in place, stopping at each step.
fn in_place(format: CreateFormat, name: &str) {
    for (index, step) in REPLACE_STEPS.into_iter().enumerate() {
        let place = Place::new();
        let target = place.archives().join(name);
        create(&place.inputs(), &target, format).unwrap();
        let original = fs::read(&target).unwrap();
        let snapshot = open_path(&target);
        let (removed, expected) = without_noise(&snapshot);
        let crashed = interrupted(&place.root(), step, || {
            save(&snapshot, &removed, SaveTarget::ReplaceSource)
        });
        drop(snapshot);
        let case = format!("{name} {step:?}");
        assert!(crashed || step == Step::Finished, "{case}");
        check_after(
            &place,
            &target,
            Before::Original(&original),
            &expected,
            Run {
                step,
                crashed,
                recover: index % 2 == 1,
            },
            &case,
        );
    }
}

#[test]
fn an_interrupted_zip_save_leaves_the_original_or_its_checked_output() {
    in_place(zip(), "report.zip");
}

#[test]
fn interrupted_tar_and_rar_saves_leave_the_original_or_their_checked_output() {
    in_place(tar(), "report.tar");
    in_place(tar_gz(), "report.tar.gz");
    in_place(rar(None), "report.rar");
}

#[test]
fn an_interrupted_zip_save_as_never_loses_the_new_file() {
    for lacks in MODES {
        for (index, step) in NEW_FILE_STEPS.into_iter().enumerate() {
            let place = Place::new();
            let source = place.archives().join("report.zip");
            create(&place.inputs(), &source, zip()).unwrap();
            let snapshot = open_path(&source);
            let (removed, expected) = without_noise(&snapshot);
            let target = place.archives().join("saved.zip");
            let crashed = {
                let _lacking = test_file_system::lack(lacks);
                interrupted(&place.root(), step, || {
                    save(&snapshot, &removed, SaveTarget::NewFile(&target))
                })
            };
            drop(snapshot);
            let case = format!("{lacks:?} {step:?}");
            // Only a file system without both has placeholders.
            let placeholder = match lacks {
                Lacks::Nothing => false,
                Lacks::HardLinks => {
                    !test_file_system::system_renames_exclusively(&place.archives())
                }
                _ => true,
            };
            assert_eq!(crashed, step != Step::Placeholder || placeholder, "{case}");
            check_after(
                &place,
                &target,
                Before::Nothing,
                &expected,
                Run {
                    step,
                    crashed,
                    recover: index % 2 == 0,
                },
                &case,
            );
        }
    }
}

#[test]
fn interrupted_creations_of_every_format_never_lose_the_new_file() {
    for (format, name) in [
        (zip(), "new.zip"),
        (tar_gz(), "new.tar.gz"),
        (rar(None), "new.rar"),
        (sevenz(), "new.7z"),
    ] {
        for lacks in [Lacks::Nothing, Lacks::HardLinks] {
            for (index, step) in REPLACE_STEPS.into_iter().enumerate() {
                let place = Place::new();
                let target = place.archives().join(name);
                let inputs = place.inputs();
                let crashed = {
                    let _lacking = test_file_system::lack(lacks);
                    interrupted(&place.root(), step, || create(&inputs, &target, format))
                };
                let expected = {
                    let reference = place.0.join(name);
                    entry_names(&create(&inputs, &reference, format).unwrap().snapshot)
                };
                let case = format!("{name} {lacks:?} {step:?}");
                check_after(
                    &place,
                    &target,
                    Before::Nothing,
                    &expected,
                    Run {
                        step,
                        crashed,
                        recover: index % 2 == 0,
                    },
                    &case,
                );
            }
        }
    }
}

/// A RAR volume set of more than two volumes, created in `place` as
/// `set.rar` while the test file system lacks `lacks`, stopping at `step`.
fn volume_set(place: &Place, lacks: Lacks, step: Step) -> bool {
    let inputs = place.inputs();
    let target = place.archives().join("set.rar");
    let _lacking = test_file_system::lack(lacks);
    interrupted(&place.root(), step, || {
        let created = create(&inputs, &target, rar(Some(16 * 1024)))?;
        assert!(created.report.volumes.len() > 2);
        Ok(created)
    })
}

#[test]
fn a_set_of_hundreds_of_volumes_is_offered_whole() {
    let place = Place::new();
    let folder = place.0.join("input");
    fs::create_dir_all(&folder).unwrap();
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let noise: Vec<u8> = (0..10 << 20)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 32) as u8
        })
        .collect();
    fs::write(folder.join("noise.bin"), noise).unwrap();
    let inputs = place.inputs();
    let target = place.archives().join("set.rar");
    let stored = CreateFormat::Rar(RarWriteOptions {
        version: RarVersion::Rar5,
        level: 0,
        solid: false,
        volume_size: Some(16 * 1024),
        recovery_record: None,
        recovery_volumes: None,
    });
    assert!(interrupted(&place.root(), Step::Placed, || {
        create(&inputs, &target, stored)
    }));
    // The save's record lists every volume and is larger than a copy's
    // record may be.
    let records: Vec<u64> = walk(&place.root())
        .into_iter()
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("save-") && name.ends_with(".json"))
        })
        .map(|path| fs::metadata(path).unwrap().len())
        .collect();
    assert!(
        records
            .iter()
            .any(|&size| size > ScanLimits::default().record_bytes),
        "{records:?}"
    );

    let (_session, mut scan) = next_start(&place.root());
    assert!(!scan.incomplete, "{scan:?}");
    let session = scan.sessions.pop().expect("the set is offered");
    let [found] = session.saves.as_slice() else {
        panic!("{session:?}");
    };
    assert!(found.files > 600, "{found:?}");
    let files = found.files;
    let recovered = session.recover_into(&place.rescued());
    assert!(recovered.failed.is_empty(), "{recovered:?}");
    let [folder] = recovered.moved.as_slice() else {
        panic!("{recovered:?}");
    };
    assert_eq!(listed(folder).len(), files);
    assert!(stages(&place.archives()).is_empty());
}

/// Every file below `folder`.
fn walk(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(walk(&path));
        } else {
            found.push(path);
        }
    }
    found
}

#[test]
fn a_volume_set_interrupted_between_volumes_is_offered_whole() {
    for lacks in [Lacks::Nothing, Lacks::HardLinks] {
        let place = Place::new();
        // The first volume is published, the others are not.
        assert!(volume_set(&place, lacks, Step::Placed));
        let published: Vec<String> = listed(&place.archives())
            .into_iter()
            .filter(|name| !name.starts_with(STAGE_PREFIX))
            .collect();
        assert_eq!(published.len(), 1, "{lacks:?}: {published:?}");
        let (_session, mut scan) = next_start(&place.root());
        let session = scan.sessions.pop().expect("the set is offered");
        let [found] = session.saves.as_slice() else {
            panic!("{lacks:?}: {session:?}");
        };
        assert!(found.files > 2, "{lacks:?}: {found:?}");
        assert!(!found.target_present, "{lacks:?}");
        let files = found.files;
        let recovered = session.recover_into(&place.rescued());
        assert!(recovered.failed.is_empty(), "{recovered:?}");
        let [folder] = recovered.moved.as_slice() else {
            panic!("{recovered:?}");
        };
        assert_eq!(folder, &place.rescued().join("set (recovered)"));
        let volumes = listed(folder);
        assert_eq!(volumes.len(), files, "{volumes:?}");
        // The whole set is there and opens from its first volume.
        let first = folder.join(&volumes[0]);
        assert!(!entry_names(&open_path(&first)).is_empty());
        assert!(stages(&place.archives()).is_empty());
        // The volume published before the crash is left where it was.
        assert_eq!(
            listed(&place.archives()),
            published,
            "{lacks:?}: a published name is never removed"
        );

        // A set whose volumes were all published is left as it is, and
        // only the stage goes.
        let place = Place::new();
        assert!(volume_set(&place, lacks, Step::Finished));
        let (_session, scan) = next_start(&place.root());
        assert!(scan.sessions.is_empty(), "{scan:?}");
        assert!(stages(&place.archives()).is_empty());
        let volumes = listed(&place.archives());
        assert!(volumes.len() > 2);
        assert!(!entry_names(&open_path(&place.archives().join(&volumes[0]))).is_empty());
    }
}

/// The save records of `place`'s sessions.
fn save_records(place: &Place) -> Vec<PathBuf> {
    walk(&place.root())
        .into_iter()
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("save-") && name.ends_with(".json"))
        })
        .collect()
}

#[cfg(target_os = "macos")]
#[test]
fn an_incomplete_offer_does_not_add_a_volume_that_returned_after_review() {
    // Without hard links the first volume is published by rename, so it
    // leaves the stage; the user then moves it before the next start.
    let place = Place::new();
    assert!(volume_set(&place, Lacks::HardLinks, Step::Placed));
    let published: Vec<String> = listed(&place.archives())
        .into_iter()
        .filter(|name| !name.starts_with(STAGE_PREFIX))
        .collect();
    let [first] = published.as_slice() else {
        panic!("{published:?}");
    };
    let moved = place.0.join("moved.rar");
    fs::rename(place.archives().join(first), &moved).unwrap();
    let [stage] = stages(&place.archives()).try_into().unwrap();
    let staged = listed(&stage);

    let (_session, mut scan) = next_start(&place.root());
    let session = scan.sessions.pop().expect("the other volumes are offered");
    let [found] = session.saves.as_slice() else {
        panic!("{session:?}");
    };
    assert!(found.incomplete, "{found:?}");
    assert_eq!(found.files, staged.len(), "{found:?}");
    fs::write(&moved, b"edited outside the stage").unwrap();
    fs::rename(moved, place.archives().join(first)).unwrap();
    let recovered = session.recover_into(&place.rescued());
    assert_eq!(recovered.failed.len(), 1);
    assert!(recovered.moved.is_empty());
    assert!(listed(&place.rescued()).is_empty());
    assert_eq!(listed(&stage), staged);
    assert_eq!(
        fs::read(place.archives().join(first)).unwrap(),
        b"edited outside the stage"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn discard_of_an_offer_on_a_disconnected_drive_keeps_the_record() {
    let place = Place::new();
    let target = place.archives().join("report.zip");
    create(&place.inputs(), &target, zip()).unwrap();
    let original = fs::read(&target).unwrap();
    let snapshot = open_path(&target);
    let (removed, _) = without_noise(&snapshot);
    assert!(interrupted(&place.root(), Step::Verified, || {
        save(&snapshot, &removed, SaveTarget::ReplaceSource)
    }));
    drop(snapshot);

    // The drive goes away only after startup presented the offer.
    let (_session, mut scan) = next_start(&place.root());
    let session = scan.sessions.pop().unwrap();
    let unplugged = place.0.join("unplugged");
    fs::rename(place.archives(), &unplugged).unwrap();
    assert!(session.discard().is_err());
    fs::rename(&unplugged, place.archives()).unwrap();
    let (_another, mut scan) = next_start(&place.root());
    let reoffered = scan
        .sessions
        .pop()
        .expect("retain the decision after a failed discard");
    assert_eq!(reoffered.saves.len(), 1);
    assert_eq!(fs::read(target).unwrap(), original);
    reoffered.discard().unwrap();
}

#[test]
fn volumes_left_after_a_published_one_was_moved_are_offered_not_deleted() {
    // Without hard links the first volume is published by rename, so it
    // leaves the stage; the user then moves it before the next start.
    let place = Place::new();
    assert!(volume_set(&place, Lacks::HardLinks, Step::Placed));
    let published: Vec<String> = listed(&place.archives())
        .into_iter()
        .filter(|name| !name.starts_with(STAGE_PREFIX))
        .collect();
    let [first] = published.as_slice() else {
        panic!("{published:?}");
    };
    let moved = place.0.join("moved.rar");
    let first_bytes = fs::read(place.archives().join(first)).unwrap();
    fs::rename(place.archives().join(first), &moved).unwrap();
    let [stage] = stages(&place.archives()).try_into().unwrap();
    let staged = listed(&stage);

    let (_session, mut scan) = next_start(&place.root());
    let session = scan.sessions.pop().expect("the other volumes are offered");
    let [found] = session.saves.as_slice() else {
        panic!("{session:?}");
    };
    assert!(found.incomplete, "{found:?}");
    assert_eq!(found.files, staged.len(), "{found:?}");
    let recovered = session.recover_into(&place.rescued());
    assert!(recovered.failed.is_empty(), "{recovered:?}");
    let [folder] = recovered.moved.as_slice() else {
        panic!("{recovered:?}");
    };
    assert_eq!(listed(folder).len(), staged.len());
    assert!(stages(&place.archives()).is_empty());
    assert_eq!(fs::read(&moved).unwrap(), first_bytes);
}

#[test]
fn a_stage_recorded_as_being_removed_is_removed_without_an_offer() {
    let place = Place::new();
    assert!(volume_set(&place, Lacks::Nothing, Step::Verified));
    let [stage] = stages(&place.archives()).try_into().unwrap();
    // The process ended while it removed the stage of a save that did not
    // finish: the record says so, and one volume is gone already.
    let [record] = save_records(&place).try_into().unwrap();
    let mut saved: serde_json::Value = serde_json::from_slice(&fs::read(&record).unwrap()).unwrap();
    saved["state"] = "discarding".into();
    fs::write(&record, serde_json::to_vec(&saved).unwrap()).unwrap();
    let staged = listed(&stage);
    assert!(staged.len() > 2, "{staged:?}");
    fs::remove_file(stage.join(&staged[0])).unwrap();

    let (_session, scan) = next_start(&place.root());
    assert!(scan.sessions.is_empty(), "{scan:?}");
    assert!(stages(&place.archives()).is_empty());
    assert!(save_records(&place).is_empty());
}

#[test]
fn a_save_that_could_not_publish_is_offered_after_a_normal_exit() {
    let place = Place::new();
    let target = place.archives().join("report.zip");
    create(&place.inputs(), &target, zip()).unwrap();
    let original = fs::read(&target).unwrap();
    let snapshot = open_path(&target);
    let (removed, expected) = without_noise(&snapshot);
    {
        let session = Session::start(&place.root()).unwrap();
        let _journal = journal_into(&session);
        provider::fail_next_replace(std::io::ErrorKind::PermissionDenied);
        let error = save(&snapshot, &removed, SaveTarget::ReplaceSource).unwrap_err();
        let ArchiveError::SaveNotPublished { recovery_path, .. } = &error else {
            panic!("{error:?}");
        };
        assert!(Path::new(recovery_path).is_file());
        // The session ends normally, and keeps the record.
        assert!(!session.end());
        drop(_journal);
        end_session(session);
    }
    drop(snapshot);
    assert_eq!(fs::read(&target).unwrap(), original);
    let (_session, mut scan) = next_start(&place.root());
    let session = scan.sessions.pop().expect("the kept output is offered");
    let [found] = session.saves.as_slice() else {
        panic!("{session:?}");
    };
    assert!(found.retained);
    assert!(found.target_present);
    let recovered = session.recover_into(&place.rescued());
    let [moved] = recovered.moved.as_slice() else {
        panic!("{recovered:?}");
    };
    assert_eq!(moved, &place.rescued().join("report.zip"));
    assert_eq!(entry_names(&open_path(moved)), expected);
    assert!(stages(&place.archives()).is_empty());
    assert_eq!(fs::read(&target).unwrap(), original);
}

#[test]
fn a_save_whose_folder_is_missing_at_startup_is_kept_until_it_returns() {
    let place = Place::new();
    let target = place.archives().join("report.zip");
    create(&place.inputs(), &target, zip()).unwrap();
    let original = fs::read(&target).unwrap();
    let snapshot = open_path(&target);
    let (removed, expected) = without_noise(&snapshot);
    assert!(interrupted(&place.root(), Step::Verified, || {
        save(&snapshot, &removed, SaveTarget::ReplaceSource)
    }));
    drop(snapshot);

    // The archive's folder is gone, as on a drive that is not connected:
    // the save is neither offered nor forgotten, and the scan is complete.
    let unplugged = place.0.join("unplugged");
    fs::rename(place.archives(), &unplugged).unwrap();
    for _ in 0..2 {
        let (_session, scan) = next_start(&place.root());
        assert!(scan.sessions.is_empty(), "{scan:?}");
        assert!(!scan.incomplete, "{scan:?}");
    }

    // Back again, its checked archive is offered and recovered.
    fs::rename(&unplugged, place.archives()).unwrap();
    let (_session, mut scan) = next_start(&place.root());
    let session = scan.sessions.pop().expect("the checked save is offered");
    assert_eq!(session.saves.len(), 1, "{session:?}");
    let recovered = session.recover_into(&place.rescued());
    let [moved] = recovered.moved.as_slice() else {
        panic!("{recovered:?}");
    };
    assert_eq!(entry_names(&open_path(moved)), expected);
    assert!(stages(&place.archives()).is_empty());
    assert_eq!(fs::read(&target).unwrap(), original);
}

#[test]
fn a_recovered_save_never_replaces_a_file_where_it_goes() {
    let place = Place::new();
    let target = place.archives().join("report.zip");
    create(&place.inputs(), &target, zip()).unwrap();
    let snapshot = open_path(&target);
    let (removed, expected) = without_noise(&snapshot);
    assert!(interrupted(&place.root(), Step::Verified, || {
        save(&snapshot, &removed, SaveTarget::ReplaceSource)
    }));
    drop(snapshot);
    fs::write(place.rescued().join("report.zip"), b"mine").unwrap();
    let (_session, mut scan) = next_start(&place.root());
    let recovered = scan.sessions.pop().unwrap().recover_into(&place.rescued());
    let [moved] = recovered.moved.as_slice() else {
        panic!("{recovered:?}");
    };
    assert_eq!(moved, &place.rescued().join("report (recovered).zip"));
    assert_eq!(entry_names(&open_path(moved)), expected);
    assert_eq!(
        fs::read(place.rescued().join("report.zip")).unwrap(),
        b"mine"
    );
}

#[test]
fn cleanup_never_removes_a_checked_save() {
    let place = Place::new();
    let target = place.archives().join("report.zip");
    create(&place.inputs(), &target, zip()).unwrap();
    let original = fs::read(&target).unwrap();
    let snapshot = open_path(&target);
    let (removed, _) = without_noise(&snapshot);

    // While the save's process runs, its stage is not looked at.
    let running = Session::start(&place.root()).unwrap();
    {
        let _journal = journal_into(&running);
        let _crash = crash::at(Step::Verified);
        save(&snapshot, &removed, SaveTarget::ReplaceSource).unwrap_err();
    }
    let (other, scan) = next_start(&place.root());
    assert!(scan.sessions.is_empty(), "{scan:?}");
    assert_eq!(scan.active, 1);
    assert_eq!(other.clear_abandoned_work(), 0);
    assert_eq!(stages(&place.archives()).len(), 1);
    drop(scan);

    // Once it has ended, the cleanup of private work at the first
    // extraction leaves the save for the recovery offer.
    end_session(running);
    assert_eq!(other.clear_abandoned_work(), 0);
    let [stage] = stages(&place.archives()).try_into().unwrap();
    assert!(stage.join("archive.zip").is_file());
    assert_eq!(fs::read(&target).unwrap(), original);
    let scan = other.scan(&ScanLimits::default(), &CancellationToken::new());
    assert_eq!(scan.sessions[0].saves.len(), 1);
    drop(snapshot);
}

#[test]
fn a_scan_never_touches_a_folder_that_is_not_the_saves_stage() {
    let place = Place::new();
    let target = place.archives().join("report.zip");
    create(&place.inputs(), &target, zip()).unwrap();
    let snapshot = open_path(&target);
    let (removed, _) = without_noise(&snapshot);
    let crash_once = |step| {
        assert!(interrupted(&place.root(), step, || {
            save(&snapshot, &removed, SaveTarget::ReplaceSource)
        }));
        let [stage] = stages(&place.archives()).try_into().unwrap();
        stage
    };

    // The stage was replaced by another folder of the same name: the
    // record no longer describes it, and it is left alone.
    let stage = crash_once(Step::Written);
    fs::remove_dir_all(&stage).unwrap();
    fs::create_dir(&stage).unwrap();
    fs::write(stage.join("archive.zip"), b"another program's").unwrap();
    let (_session, scan) = next_start(&place.root());
    assert!(scan.sessions.is_empty(), "{scan:?}");
    assert_eq!(
        fs::read(stage.join("archive.zip")).unwrap(),
        b"another program's"
    );
    fs::remove_dir_all(&stage).unwrap();

    // A link in its place is never followed.
    #[cfg(unix)]
    {
        let stage = crash_once(Step::Verified);
        let outside = place.0.join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("archive.zip"), b"user data").unwrap();
        fs::remove_dir_all(&stage).unwrap();
        std::os::unix::fs::symlink(&outside, &stage).unwrap();
        let (_session, scan) = next_start(&place.root());
        assert!(scan.sessions.is_empty(), "{scan:?}");
        assert_eq!(fs::read(outside.join("archive.zip")).unwrap(), b"user data");
        assert!(
            fs::symlink_metadata(&stage)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        fs::remove_file(&stage).unwrap();
    }

    // Partial output is removed file by file; a folder in the stage is
    // not ArcForge's, and keeps the stage and the record for next time.
    let stage = crash_once(Step::Written);
    fs::create_dir(stage.join("nested")).unwrap();
    fs::write(stage.join("nested").join("keep.txt"), b"user data").unwrap();
    let (session, scan) = next_start(&place.root());
    assert!(scan.sessions.is_empty(), "{scan:?}");
    assert!(!scan.problems.is_empty());
    assert!(!stage.join("archive.zip").exists());
    assert_eq!(
        fs::read(stage.join("nested/keep.txt")).unwrap(),
        b"user data"
    );
    drop((session, scan));
    fs::remove_dir_all(stage.join("nested")).unwrap();
    let (_session, scan) = next_start(&place.root());
    assert!(scan.problems.is_empty(), "{:?}", scan.problems);
    assert!(stages(&place.archives()).is_empty());
    drop(snapshot);
}

#[test]
fn a_published_name_another_program_took_keeps_the_new_archive() {
    let place = Place::new();
    let source = place.archives().join("report.zip");
    create(&place.inputs(), &source, zip()).unwrap();
    let snapshot = open_path(&source);
    let (removed, expected) = without_noise(&snapshot);
    let target = place.archives().join("saved.zip");
    {
        let session = Session::start(&place.root()).unwrap();
        let _journal = journal_into(&session);
        let _lacking = test_file_system::lack(Lacks::Nothing);
        // Another program replaces the new name right after the link.
        INTRUDE_AFTER_LINK.with(|hook| {
            hook.set(Some(|published: &Path| {
                let other = published.with_file_name("other.tmp");
                fs::write(&other, b"another program's").unwrap();
                fs::rename(&other, published).unwrap();
            }));
        });
        let saved = save(&snapshot, &removed, SaveTarget::NewFile(&target));
        // The save is reported with a warning that names where the new
        // archive is kept; the stage's name is the only one it has.
        let saved = match saved {
            Ok(saved) => saved,
            // The check after the link may see the name change first.
            Err(error) => panic!("{error:?}"),
        };
        assert!(
            saved
                .report
                .post_commit_warnings
                .iter()
                .any(|warning| warning.contains("no longer holds it")),
            "{:?}",
            saved.report.post_commit_warnings
        );
        drop(saved);
        assert!(!session.end());
    }
    drop(snapshot);
    assert_eq!(fs::read(&target).unwrap(), b"another program's");
    let [stage] = stages(&place.archives()).try_into().unwrap();
    assert!(stage.join("archive.zip").is_file());
    let (_session, mut scan) = next_start(&place.root());
    let session = scan.sessions.pop().expect("the kept archive is offered");
    let [found] = session.saves.as_slice() else {
        panic!("{session:?}");
    };
    assert!(found.retained);
    assert!(found.target_present);
    let recovered = session.recover_into(&place.rescued());
    let [moved] = recovered.moved.as_slice() else {
        panic!("{recovered:?}");
    };
    assert_eq!(entry_names(&open_path(moved)), expected);
    assert_eq!(fs::read(&target).unwrap(), b"another program's");
}

#[test]
fn a_save_record_names_only_the_archive_and_its_stage() {
    let place = Place::new();
    let secret = "plaintext-secret-Ωmega.txt";
    let inputs = place.0.join("secret-input");
    fs::create_dir(&inputs).unwrap();
    fs::write(inputs.join(secret), b"decrypted").unwrap();
    fs::write(inputs.join("noise.bin"), b"noise").unwrap();
    let plan = plan_new_archive_inputs(
        &[inputs],
        &InputLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let target = place.archives().join("report.zip");
    create(&plan, &target, zip()).unwrap();
    let snapshot = open_path(&target);
    let (removed, _) = without_noise(&snapshot);
    let session = Session::start(&place.root()).unwrap();
    let session_path = session.path().to_path_buf();
    {
        let _journal = journal_into(&session);
        let _crash = crash::at(Step::Verified);
        save(&snapshot, &removed, SaveTarget::ReplaceSource).unwrap_err();
    }
    end_session(session);
    let records: Vec<PathBuf> = fs::read_dir(&session_path)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("save-")
        })
        .collect();
    let [record] = records.as_slice() else {
        panic!("{records:?}");
    };
    let text = fs::read_to_string(record).unwrap();
    // Paths are kept in the settings file's hexadecimal form.
    let encoded = |name: &str| {
        crate::settings::encode_native_path(Path::new(name))["value"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    for name in [secret, "noise.bin"] {
        assert!(!text.contains(name), "{text}");
        assert!(!text.contains(&encoded(name)), "{text}");
    }
    assert!(text.contains(&encoded("report.zip")), "{text}");
    assert!(text.contains(STAGE_PREFIX), "{text}");
    // It is in the session's private folder.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&session_path).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "{mode:o}");
    }
    let (_session, scan) = next_start(&place.root());
    assert!(!format!("{scan:?}").contains(secret));
    drop(snapshot);
}

/// Run in a child process by the tests below: save in a session under
/// the given root and wait to be killed, while the user reviews the stage
/// or right after the new file got its name.
#[test]
fn helper_save_process() {
    let (Some(root), Some(archive), Some(mode)) = (
        std::env::var_os("ARCFORGE_SAVE_HELPER_ROOT"),
        std::env::var_os("ARCFORGE_SAVE_HELPER_ARCHIVE"),
        std::env::var_os("ARCFORGE_SAVE_HELPER_MODE"),
    ) else {
        return;
    };
    let mode = mode.to_str().unwrap();
    if let Some(step) = mode.strip_prefix("inspect-") {
        restart::inspect(Path::new(&root), Path::new(&archive), step);
        return;
    }
    let session = Session::start(Path::new(&root)).unwrap();
    let _journal = journal_into(&session);
    let snapshot = open_path(Path::new(&archive));
    let (removed, _) = without_noise(&snapshot);
    let edits = ArchiveEdits {
        removed: &removed,
        renamed: &Renames::new(),
        utf8: &Utf8Conversions::new(),
        archive_comment: None,
        new_folders: &crate::archive::editing::NO_NEW_FOLDERS,
        files: &crate::archive::NO_STAGED_FILES,
    };
    let limits = StreamLimits::user_started();
    let cancel = CancellationToken::new();
    if mode == "review" {
        let _ = save_archive_reviewed(
            &snapshot,
            edits,
            SaveTarget::ReplaceSource,
            &limits,
            &cancel,
            &|_| {
                println!("PAUSED review");
                std::io::stdout().flush().unwrap();
                std::thread::sleep(Duration::from_secs(120));
                Ok(RewriteReviewDecision::Approved)
            },
        );
    } else if let Some(step) = mode.strip_prefix("replace-") {
        crash::pause_at(restart::step(step));
        let result = save_archive(
            &snapshot,
            edits,
            SaveTarget::ReplaceSource,
            &limits,
            &cancel,
        );
        panic!("writer did not stop at {step}: {:?}", result.err());
    } else {
        assert_eq!(mode, "placed");
        let _lacking = test_file_system::lack(Lacks::Nothing);
        crash::pause_at(Step::Placed);
        let target = Path::new(&archive).with_file_name("saved.zip");
        let _ = save_archive(
            &snapshot,
            edits,
            SaveTarget::NewFile(&target),
            &limits,
            &cancel,
        );
    }
}

fn save_helper(place: &Place, archive: &Path, mode: &str) -> std::process::Command {
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--exact",
            "archive::provider_tests::interrupted_saves::helper_save_process",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("ARCFORGE_SAVE_HELPER_ROOT", place.root())
        .env("ARCFORGE_SAVE_HELPER_ARCHIVE", archive)
        .env("ARCFORGE_SAVE_HELPER_MODE", mode);
    command
}

/// Start `helper_save_process` in `mode` and kill it once it is paused.
fn kill_save_helper(place: &Place, archive: &Path, mode: &str) {
    crate::archive::interrupted_writer::kill_at(
        &mut save_helper(place, archive, mode),
        "PAUSED ",
        |at| {
            let expected = match mode {
                "review" => "review".to_owned(),
                "placed" => "Placed".to_owned(),
                _ => format!(
                    "{:?}",
                    restart::step(mode.strip_prefix("replace-").unwrap())
                ),
            };
            assert_eq!(at, expected);
            // While it runs, its session and its stage are left alone.
            let (_observer, scan) = next_start(&place.root());
            assert!(scan.sessions.is_empty(), "{scan:?}");
            assert_eq!(stages(&place.archives()).len(), 1);
        },
    );
}

#[test]
fn a_save_killed_while_the_user_reviews_it_is_offered_next_start() {
    let place = Place::new();
    let target = place.archives().join("report.zip");
    create(&place.inputs(), &target, zip()).unwrap();
    let original = fs::read(&target).unwrap();
    let (_, expected) = without_noise(&open_path(&target));
    kill_save_helper(&place, &target, "review");
    assert_eq!(fs::read(&target).unwrap(), original);
    let (_session, mut scan) = next_start(&place.root());
    let session = scan.sessions.pop().expect("the checked stage is offered");
    let [found] = session.saves.as_slice() else {
        panic!("{session:?}");
    };
    assert!(found.target_present && !found.retained);
    let recovered = session.recover_into(&place.rescued());
    let [moved] = recovered.moved.as_slice() else {
        panic!("{recovered:?}");
    };
    assert_eq!(entry_names(&open_path(moved)), expected);
    assert!(stages(&place.archives()).is_empty());
    assert_eq!(fs::read(&target).unwrap(), original);
}

#[test]
fn a_save_killed_after_publishing_leaves_the_new_archive_in_place() {
    let place = Place::new();
    let source = place.archives().join("report.zip");
    create(&place.inputs(), &source, zip()).unwrap();
    let (_, expected) = without_noise(&open_path(&source));
    kill_save_helper(&place, &source, "placed");
    let target = place.archives().join("saved.zip");
    let (_session, scan) = next_start(&place.root());
    assert!(scan.sessions.is_empty(), "{scan:?}");
    assert_eq!(scan.cleared, 1, "{scan:?}");
    assert!(stages(&place.archives()).is_empty());
    assert_eq!(entry_names(&open_path(&target)), expected);
}
