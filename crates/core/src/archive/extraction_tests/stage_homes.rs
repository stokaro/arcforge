//! Where an extraction stages its work when a destination folder cannot hold
//! a stage, and what a later run removes after a crash.

use super::placement::{completed, extended_time};
use super::*;
use std::cell::{Cell, RefCell};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::time::{Duration, UNIX_EPOCH};

const OLD: &[u8] = b"old destination";

fn replace(preserve_metadata: bool) -> ExtractionOptions {
    ExtractionOptions {
        placement: Placement::ExistingDirectory,
        files: ConflictChoice::Replace,
        folders: ConflictChoice::Merge,
        preserve_metadata,
        ..ExtractionOptions::default()
    }
}

/// Stage homes from the given sources instead of the system's, on this
/// thread, until the value drops.
struct Homes;

impl Homes {
    fn only(sources: stage::Sources) -> Self {
        stage::TEST_SOURCES.with(|slot| slot.replace(Some(sources)));
        Self
    }
}

impl Drop for Homes {
    fn drop(&mut self) {
        stage::TEST_SOURCES.with(|slot| slot.replace(None));
    }
}

fn chmod(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

/// A destination folder with `mode` that holds `target`, in a fixture
/// folder closed to other accounts.
fn destination(fixture: &Fixture, mode: u32) -> PathBuf {
    chmod(&fixture.0, 0o700);
    let folder = fixture.output();
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("target"), OLD).unwrap();
    chmod(&folder, mode);
    folder
}

/// The stages in `folder`.
fn stages(folder: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    entries
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".arcforge"))
        .collect()
}

/// Replace `target` in `folder`; `staged` looks at the stages just before
/// the rename.
fn replace_target(fixture: &Fixture, folder: &Path, staged: impl Fn()) -> ExtractionReport {
    let inspected = Cell::new(false);
    let report = extract_impl(
        &fixture.snapshot(),
        &ExtractionSelection::All,
        folder,
        &replace(false),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
        Some(&|stage| {
            if let TestStage::BeforeReplace(_) = stage {
                staged();
                inspected.set(true);
            }
            Ok(())
        }),
    )
    .unwrap();
    assert!(inspected.get());
    completed(report)
}

#[test]
fn a_shared_destination_stages_in_a_protected_folder_above_it() {
    let _homes = Homes::only(stage::Sources {
        ancestors: true,
        ..stage::Sources::default()
    });
    // 0775 is how a folder of a user-private group looks under umask 002.
    // Whether another account is in that group cannot be established, so
    // the folder counts as shared.
    for mode in [0o775, 0o777] {
        let fixture = Fixture::new(&[Entry::file("target", b"verified replacement")]);
        let folder = destination(&fixture, mode);
        let report = replace_target(&fixture, &folder, || {
            assert_eq!(stages(&folder), Vec::<String>::new(), "{mode:o}");
            assert_eq!(stages(&fixture.0).len(), 1, "{mode:o}");
        });
        assert_eq!(
            fs::read(folder.join("target")).unwrap(),
            b"verified replacement"
        );
        assert_eq!(stages(&fixture.0), Vec::<String>::new());
        assert_eq!(stages(&folder), Vec::<String>::new());
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    }
}

/// What is above a folder of another account belongs to others, who could
/// at least see a stage's name there.
#[test]
fn the_folders_above_a_destination_are_tried_only_up_to_another_accounts() {
    let _homes = Homes::only(stage::Sources {
        ancestors: true,
        ..stage::Sources::default()
    });
    // Only root can give a folder to another account; another account can
    // check that its own folder ends no walk.
    let root = rustix::process::geteuid().is_root();
    let review = |fixture: &Fixture, folder: &Path| {
        preview_extraction(
            &fixture.snapshot(),
            &ExtractionSelection::All,
            folder,
            &replace(false),
            &ExtractionLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap()
    };

    let fixture = Fixture::new(&[Entry::file("target", b"verified replacement")]);
    chmod(&fixture.0, 0o700);
    let middle = fixture.0.join("middle");
    fs::create_dir(&middle).unwrap();
    let folder = middle.join("shared");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("target"), OLD).unwrap();
    chmod(&folder, 0o777);
    chmod(&middle, 0o755);
    if root {
        std::os::unix::fs::chown(&middle, Some(65534), None).unwrap();
        let preview = review(&fixture, &folder);
        assert_eq!(preview.blocked, 1);
        let expected = format!("up to {middle:?}, which is not this account's");
        assert!(
            preview
                .warnings
                .iter()
                .any(|warning| warning.contains(&expected)),
            "{:?}",
            preview.warnings
        );
    } else {
        assert_eq!(review(&fixture, &folder).blocked, 0);
        replace_target(&fixture, &folder, || {
            assert_eq!(stages(&middle).len(), 1);
            assert_eq!(stages(&fixture.0), Vec::<String>::new());
        });
    }

    // Root extracting into a folder another account owns stages nothing in
    // the folders above it, such as the root-owned folder of a volume.
    if root {
        let fixture = Fixture::new(&[Entry::file("target", b"verified replacement")]);
        let folder = destination(&fixture, 0o755);
        std::os::unix::fs::chown(&folder, Some(65534), None).unwrap();
        let preview = review(&fixture, &folder);
        assert_eq!(preview.blocked, 1);
        assert!(
            preview
                .warnings
                .iter()
                .any(|warning| warning.contains("the folders above it are not tried")),
            "{:?}",
            preview.warnings
        );
    }
}

#[test]
fn a_sticky_destination_of_this_account_holds_its_own_stage() {
    let _homes = Homes::only(stage::Sources::default());
    let fixture = Fixture::new(&[Entry::file("target", b"verified replacement")]);
    let folder = destination(&fixture, 0o1777);
    let report = replace_target(&fixture, &folder, || {
        assert_eq!(stages(&folder).len(), 1);
    });
    assert_eq!(stages(&folder), Vec::<String>::new());
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
}

#[test]
fn var_tmp_comes_before_the_user_cache_and_a_shared_one_is_passed_over() {
    let fixture = Fixture::new(&[Entry::file("target", b"verified replacement")]);
    let folder = destination(&fixture, 0o777);
    let var_tmp = fixture.0.join("var-tmp");
    let cache = fixture.0.join("cache");
    let cache_stages = cache.join("ArcForge");
    fs::create_dir(&var_tmp).unwrap();
    fs::create_dir(&cache).unwrap();
    chmod(&var_tmp, 0o1777);
    chmod(&cache, 0o700);
    let _homes = Homes::only(stage::Sources {
        var_tmp: Some(var_tmp.clone()),
        cache: Some(cache.clone()),
        ..stage::Sources::default()
    });
    replace_target(&fixture, &folder, || {
        assert_eq!(stages(&var_tmp).len(), 1);
        assert!(!cache_stages.exists());
    });
    assert_eq!(stages(&var_tmp), Vec::<String>::new());

    // Without the sticky bit other accounts can rename entries in it.
    chmod(&var_tmp, 0o777);
    fs::write(folder.join("target"), OLD).unwrap();
    let report = replace_target(&fixture, &folder, || {
        assert_eq!(stages(&var_tmp), Vec::<String>::new());
        assert_eq!(stages(&cache_stages).len(), 1);
    });
    assert_eq!(
        fs::metadata(&cache_stages).unwrap().permissions().mode() & 0o7777,
        0o700
    );
    assert_eq!(stages(&cache_stages), Vec::<String>::new());
    assert_eq!(
        fs::read(folder.join("target")).unwrap(),
        b"verified replacement"
    );
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
}

/// The work folders of this process's session that hold a stage with
/// `contents`. Other tests of this process may stage in the same session.
fn session_stages_holding(contents: &[u8]) -> Vec<PathBuf> {
    let session = crate::archive::temporary::process_session().unwrap();
    fs::read_dir(session.path())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("work-")
        })
        .filter(|path| {
            stages(path).iter().any(|name| {
                fs::read(path.join(name).join(stage::PAYLOAD)).is_ok_and(|data| data == contents)
            })
        })
        .collect()
}

#[test]
fn the_session_folder_holds_stages_and_goes_with_the_operation() {
    let contents = b"staged in the session folder";
    let fixture = Fixture::new(&[Entry::file("target", contents)]);
    let folder = destination(&fixture, 0o777);
    let _homes = Homes::only(stage::Sources {
        session: true,
        temporary: Some(std::env::temp_dir()),
        ..stage::Sources::default()
    });
    let work = RefCell::new(None);
    replace_target(&fixture, &folder, || {
        assert_eq!(stages(&folder), Vec::<String>::new());
        let found = session_stages_holding(contents);
        assert_eq!(found.len(), 1, "{found:?}");
        // Ending the session, as a command that ends and a desktop that
        // quits do, keeps a session that holds a live stage, and the stage.
        let session = crate::archive::temporary::process_session().unwrap();
        assert!(!session.end());
        assert!(!session.has_ended());
        assert!(found[0].is_dir());
        work.replace(found.into_iter().next());
    });
    let work = work.into_inner().expect("the stage is in a session folder");
    assert!(!work.exists(), "{work:?}");
    assert_eq!(fs::read(folder.join("target")).unwrap(), contents);
}

/// A TAR replacement takes the same stage home as a ZIP one: none when no
/// folder qualifies, so it is blocked, and otherwise a protected folder
/// outside the shared destination.
#[test]
fn a_tar_replacement_takes_the_same_stage_home() {
    let contents = b"replacement from a TAR";
    let fixture = Fixture::tar(&[("target", contents)]);
    assert_eq!(fixture.snapshot().capabilities().format.id, "tar-ustar");
    let folder = destination(&fixture, 0o777);
    {
        let _homes = Homes::only(stage::Sources::default());
        let preview = preview_extraction(
            &fixture.snapshot(),
            &ExtractionSelection::All,
            &folder,
            &replace(false),
            &ExtractionLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap();
        assert_eq!(preview.blocked, 1);
        assert!(
            matches!(
                preview.items[..],
                [PreviewItem {
                    action: OutputAction::Blocked {
                        reason: BlockReason::StageUnavailable
                    },
                    ..
                }]
            ),
            "{:?}",
            preview.items
        );
        let result = extract_archive_with(
            &fixture.snapshot(),
            &ExtractionSelection::All,
            &folder,
            &replace(false),
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        );
        assert!(
            matches!(result, Err(ArchiveError::OutputConflicts { .. })),
            "{result:?}"
        );
        assert_eq!(fs::read(folder.join("target")).unwrap(), OLD);
    }
    let _homes = Homes::only(stage::Sources {
        session: true,
        temporary: Some(std::env::temp_dir()),
        ..stage::Sources::default()
    });
    let staged = RefCell::new(Vec::new());
    replace_target(&fixture, &folder, || {
        assert_eq!(stages(&folder), Vec::<String>::new());
        staged.replace(session_stages_holding(contents));
    });
    assert_eq!(staged.borrow().len(), 1);
    assert_eq!(fs::read(folder.join("target")).unwrap(), contents);
    assert_eq!(stages(&folder), Vec::<String>::new());
}

/// A CLI that ends on Ctrl+C removes the private copies it lists before it
/// ends its session. A stage in the session folder is listed with them, so
/// it goes too and does not keep the session folder.
#[test]
fn a_stage_in_the_session_folder_is_removed_with_the_private_copies() {
    let contents = b"staged when the signal came";
    let fixture = Fixture::new(&[Entry::file("target", contents)]);
    let folder = destination(&fixture, 0o777);
    let _homes = Homes::only(stage::Sources {
        session: true,
        temporary: Some(std::env::temp_dir()),
        ..stage::Sources::default()
    });
    let removed = RefCell::new(Vec::new());
    let result = extract_impl(
        &fixture.snapshot(),
        &ExtractionSelection::All,
        &folder,
        &replace(false),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
        Some(&|stage| {
            if let TestStage::BeforeReplace(_) = stage {
                for work in session_stages_holding(contents) {
                    // What remove_private_copies does, limited to this
                    // test's folder.
                    let listed = crate::archive::source::remove_listed_at(&work);
                    removed.borrow_mut().push((listed, work.exists()));
                }
            }
            Ok(())
        }),
    );
    let report = result.unwrap();
    assert_eq!(*removed.borrow(), [(true, false)], "{report:?}");
    // The replacement went with its stage; the old file stays.
    assert_eq!(report.status, ExtractionStatus::Failed);
    assert_eq!(report.error, Some(ArchiveError::DestinationChanged));
    assert_eq!(fs::read(folder.join("target")).unwrap(), OLD);
    assert_eq!(stages(&folder), Vec::<String>::new());
}

#[test]
fn without_a_stage_home_only_the_entries_that_need_one_are_held_back() {
    let fixture = Fixture::new(&[
        Entry::file("target", b"verified replacement"),
        Entry::file("fresh", b"new file"),
        Entry {
            extra: extended_time(1_600_000_000),
            ..Entry::directory("folder/")
        },
        Entry::file("folder/inner", b"inner"),
    ]);
    let folder = destination(&fixture, 0o777);
    let _homes = Homes::only(stage::Sources::default());
    let options = replace(true);
    let named = |warnings: &[String]| {
        warnings
            .iter()
            .filter(|warning| warning.starts_with("No protected folder for extraction staging"))
            .inspect(|warning| {
                assert!(warning.contains(&format!("{folder:?}")), "{warning}");
                assert!(warning.contains("mode 0700 less the umask"), "{warning}");
            })
            .count()
    };
    let preview = |options: &ExtractionOptions| {
        preview_extraction(
            &fixture.snapshot(),
            &ExtractionSelection::All,
            &folder,
            options,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap()
    };
    let extract = |options: &ExtractionOptions| {
        extract_archive_with(
            &fixture.snapshot(),
            &ExtractionSelection::All,
            &folder,
            options,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
    };

    // A requested replacement that cannot be staged is blocked, not
    // silently skipped, and the folder made without a stage is not listed
    // with metadata it will not get.
    let review = preview(&options);
    assert_eq!(review.blocked, 1);
    let target = review
        .items
        .iter()
        .find(|item| item.path == "target")
        .unwrap();
    assert_eq!(
        target.action,
        OutputAction::Blocked {
            reason: BlockReason::StageUnavailable
        }
    );
    assert_eq!(named(&review.warnings), 1, "{:?}", review.warnings);
    let listed: Vec<_> = review
        .metadata
        .as_ref()
        .unwrap()
        .iter()
        .map(|item| item.path.as_str())
        .collect();
    assert_eq!(listed, ["fresh", "folder/inner"]);

    // The extraction refuses it before writing anything.
    let error = extract(&options).unwrap_err();
    assert!(
        matches!(&error, ArchiveError::OutputConflicts { count: 1, paths } if paths == &["target"]),
        "{error:?}"
    );
    assert_eq!(fs::read(folder.join("target")).unwrap(), OLD);
    assert!(!folder.join("fresh").exists());

    // Another choice for it lets the rest go ahead.
    let mut skip = options.clone();
    skip.choices.insert("target".into(), ConflictChoice::Skip);
    assert_eq!(preview(&skip).blocked, 0);
    let report = completed(extract(&skip).unwrap());
    assert_eq!(fs::read(folder.join("target")).unwrap(), OLD);
    assert_eq!(fs::read(folder.join("fresh")).unwrap(), b"new file");
    assert_eq!(fs::read(folder.join("folder/inner")).unwrap(), b"inner");
    // Without a stage another account could swap the folder before its
    // metadata is set, so it keeps what an extraction without metadata
    // gives a folder.
    let made = fs::metadata(folder.join("folder")).unwrap();
    assert_ne!(
        made.modified().unwrap(),
        UNIX_EPOCH + Duration::from_secs(1_600_000_000)
    );
    let ordinary = fixture.0.join("ordinary");
    fs::DirBuilder::new().mode(0o700).create(&ordinary).unwrap();
    assert_eq!(
        made.permissions().mode() & 0o7777,
        fs::metadata(&ordinary).unwrap().permissions().mode() & 0o7777
    );
    assert!(
        report
            .skipped
            .iter()
            .any(|skipped| skipped.path == "target" && skipped.reason == SkipReason::Chosen),
        "{:?}",
        report.skipped
    );
    assert_eq!(named(&report.warnings), 1, "{:?}", report.warnings);
    assert_eq!(stages(&folder), Vec::<String>::new());
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn an_export_without_a_stage_home_names_the_folder() {
    let fixture = Fixture::new(&[Entry::file("file", b"bytes")]);
    chmod(&fixture.0, 0o700);
    let folder = fixture.0.join("shared");
    fs::create_dir(&folder).unwrap();
    chmod(&folder, 0o777);
    let _homes = Homes::only(stage::Sources::default());
    let snapshot = fixture.snapshot();
    let mut warnings = Vec::new();
    let error = export_entry(
        &snapshot,
        0,
        &inventory_view_revision(&snapshot),
        &folder.join("copy"),
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut warnings,
    )
    .unwrap_err();
    assert!(
        matches!(&error, ArchiveError::Unsupported(message) if message.contains(&format!("{folder:?}"))),
        "{error:?}"
    );
    assert!(fs::read_dir(&folder).unwrap().next().is_none());
}

#[test]
fn a_later_run_removes_only_stages_that_ended_runs_left() {
    let fixture = Fixture::new(&[]);
    chmod(&fixture.0, 0o700);
    let holder = fixture.0.clone();
    let make = |name: String, mode: u32, lock: bool, held: &[&str]| {
        let stage = holder.join(name);
        fs::create_dir(&stage).unwrap();
        if lock {
            fs::write(stage.join("lock"), b"").unwrap();
        }
        for &name in held {
            match name {
                stage::OUTPUT => fs::create_dir(stage.join(name)).unwrap(),
                stage::LINK => std::os::unix::fs::symlink("target", stage.join(name)).unwrap(),
                _ => fs::write(stage.join(name), b"partial").unwrap(),
            }
        }
        chmod(&stage, mode);
        stage
    };
    let name = |prefix: &str, number: u32| format!("{prefix}{number:032x}");
    let ended = make(
        name(".arcforge-extract-", 1),
        0o700,
        true,
        &[stage::PAYLOAD],
    );
    let ended_folder = make(name(".arcforge-folder-", 2), 0o700, true, &[stage::OUTPUT]);
    let live = make(name(".arcforge-link-", 3), 0o700, true, &[stage::LINK]);
    let held = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(live.join("lock"))
        .unwrap();
    held.try_lock().unwrap();
    // Older versions made stages without a lock; their owner is unknown.
    let unlocked = make(
        name(".arcforge-extract-", 4),
        0o700,
        false,
        &[stage::PAYLOAD],
    );
    let foreign = make(name(".arcforge-extract-", 5), 0o700, true, &["notes.txt"]);
    let open = make(name(".arcforge-extract-", 6), 0o755, true, &[]);
    let odd = make(".arcforge-extract-unfinished".into(), 0o700, true, &[]);
    let filled = make(name(".arcforge-folder-", 7), 0o700, true, &[stage::OUTPUT]);
    fs::write(filled.join(stage::OUTPUT).join("child"), b"").unwrap();
    // A save's stage may hold the only good copy of an archive (#39): only
    // the startup scan, from the save's record, decides about it.
    let save = make(name(".arcforge-save-", 10), 0o700, false, &["archive.zip"]);

    let dir = Dir::open_ambient_dir(&holder, ambient_authority()).unwrap();
    assert_eq!(stage::sweep(&dir), 2);
    assert!(!ended.exists() && !ended_folder.exists());
    for kept in [&live, &unlocked, &foreign, &open, &odd, &filled, &save] {
        assert!(kept.exists(), "{kept:?}");
    }
    // Its process has let go of it now. A child that another test of this
    // process forked meanwhile shares the lock until it runs its program,
    // so allow for that; the sweep leaves a held stage alone either way.
    drop(held);
    let mut removed = 0;
    for _ in 0..100 {
        removed = stage::sweep(&dir);
        if removed != 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(removed, 1);
    assert!(!live.exists());
    assert!(save.join("archive.zip").is_file());

    // A folder other accounts can change is never searched.
    let exposed = make(
        name(".arcforge-extract-", 8),
        0o700,
        true,
        &[stage::PAYLOAD],
    );
    chmod(&holder, 0o777);
    assert_eq!(stage::sweep(&dir), 0);
    assert!(exposed.exists());
    chmod(&holder, 0o700);
}

#[test]
fn an_extraction_removes_a_stage_an_ended_run_left_where_it_stages() {
    let fixture = Fixture::new(&[Entry::file("target", b"verified replacement")]);
    let folder = destination(&fixture, 0o755);
    let crashed = folder.join(format!(".arcforge-extract-{:032x}", 9));
    fs::create_dir(&crashed).unwrap();
    fs::write(crashed.join("lock"), b"").unwrap();
    fs::write(crashed.join(stage::PAYLOAD), b"partial").unwrap();
    chmod(&crashed, 0o700);
    let _homes = Homes::only(stage::Sources::default());
    replace_target(&fixture, &folder, || {
        assert!(!crashed.exists());
        assert_eq!(stages(&folder).len(), 1);
    });
    assert_eq!(stages(&folder), Vec::<String>::new());
}
