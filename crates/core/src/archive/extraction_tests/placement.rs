//! Extraction into an existing folder: conflict choices, links, layout.

use super::*;
use std::time::{Duration, UNIX_EPOCH};

#[test]
fn conflicting_metadata_choices_are_refused_before_extraction() {
    for (access, new_times) in [(OutputAccess::Private, false), (OutputAccess::Usual, true)] {
        let fixture = Fixture::new(&[Entry {
            mode: 0o100777,
            ..Entry::file("file", b"data")
        }]);
        let result = fixture.extract_with(&ExtractionOptions {
            access,
            new_times,
            preserve_metadata: true,
            ..ExtractionOptions::default()
        });
        assert!(
            matches!(result, Err(ArchiveError::Unsupported(_))),
            "{result:?}"
        );
        assert!(!fixture.output().exists());
    }
}

fn options(files: ConflictChoice, folders: ConflictChoice) -> ExtractionOptions {
    ExtractionOptions {
        placement: Placement::ExistingDirectory,
        files,
        folders,
        ..ExtractionOptions::default()
    }
}

impl Fixture {
    /// The existing destination, created on first use.
    fn existing_root(&self) -> PathBuf {
        let output = self.output();
        if !output.exists() {
            fs::create_dir(&output).unwrap();
            private_to_owner(&output);
        }
        output
    }

    pub(super) fn extract_with(
        &self,
        options: &ExtractionOptions,
    ) -> Result<ExtractionReport, ArchiveError> {
        let destination = match options.placement {
            Placement::ExistingDirectory => self.existing_root(),
            Placement::NewDirectory => self.output(),
        };
        extract_archive_with(
            &self.snapshot(),
            &ExtractionSelection::All,
            &destination,
            options,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
    }

    fn preview(&self, options: &ExtractionOptions) -> ExtractionPreview {
        preview_extraction(
            &self.snapshot(),
            &ExtractionSelection::All,
            &self.existing_root(),
            options,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap()
    }

    fn existing(&self, relative: &str, data: &[u8]) -> PathBuf {
        let root = self.existing_root();
        let path = root.join(relative);
        let parent = path.parent().unwrap();
        if !parent.exists() {
            fs::create_dir_all(parent).unwrap();
            for folder in parent.ancestors().take_while(|folder| *folder != root) {
                private_to_owner(folder);
            }
        }
        fs::write(&path, data).unwrap();
        path
    }
}

/// Give a folder the test made the usual owner-only write access. A process
/// umask of 0 (common in containers) would otherwise leave it writable by
/// every account, which changes where extraction stages its work.
fn private_to_owner(_folder: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(_folder, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

pub(super) fn completed(report: ExtractionReport) -> ExtractionReport {
    assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
    report
}

#[cfg(target_os = "macos")]
#[test]
fn staging_requires_local_native_permissions_on_darwin() {
    const LOCAL: u32 = 0x0000_1000;
    const IGNORE_OWNERSHIP: u32 = 0x0020_0000;
    for (flags, name, allowed) in [
        (LOCAL, b"apfs\0".as_slice(), true),
        (LOCAL, b"hfs\0", true),
        (LOCAL | IGNORE_OWNERSHIP, b"apfs\0", false),
        (LOCAL | IGNORE_OWNERSHIP, b"hfs\0", false),
        (0, b"apfs\0", false),
        (LOCAL, b"exfat\0", false),
        (LOCAL, b"smbfs\0", false),
    ] {
        let filesystem: Vec<std::ffi::c_char> = name.iter().map(|&byte| byte as _).collect();
        assert_eq!(macos_stage_permissions(flags, &filesystem), allowed);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn staging_requires_a_known_linux_permissions_model() {
    for filesystem in [0xef53, 0x0102_1994, 0x794c_7630] {
        assert!(linux_stage_permissions(filesystem), "{filesystem:#x}");
    }
    for filesystem in [0x6969, 0xff53_4d42, 0x6573_5546, 0x2011_bab0] {
        assert!(!linux_stage_permissions(filesystem), "{filesystem:#x}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn staging_on_procfs_fails_at_the_permissions_check() {
    let Ok(procfs) = Dir::open_ambient_dir("/proc", ambient_authority()) else {
        eprintln!("skipped: /proc is unavailable");
        return;
    };
    if rustix::fs::fstatfs(&procfs).unwrap().f_type != 0x9fa0 {
        eprintln!("skipped: /proc is not procfs");
        return;
    }
    let proc = Path::new("/proc");
    let error = PrivateStage::new(&procfs, proc, ".arcforge-extract-", &StageHomes::new(proc))
        .map(|_| ())
        .map_err(io::Error::from)
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Unsupported);
    let error = ArchiveError::from(error);
    assert!(matches!(
        error,
        ArchiveError::Unsupported(message) if message.contains("privacy")
    ));
}

/// Whether other accounts are kept from renaming entries in `parent`.
#[cfg(unix)]
fn private_cleanup_parent(parent: &Dir) -> io::Result<bool> {
    Ok(stage::exposure(parent)?.is_none())
}

fn action(preview: &ExtractionPreview, path: &str) -> OutputAction {
    preview
        .items
        .iter()
        .find(|item| item.path == path)
        .unwrap_or_else(|| panic!("{path} in {:?}", preview.items))
        .action
        .clone()
}

/// No temporary replacement copy is left anywhere below `directory`.
fn assert_no_temporary_files(directory: &Path) {
    for entry in fs::read_dir(directory).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().to_string_lossy().into_owned();
        assert!(!name.starts_with(".arcforge-extract-"), "{name}");
        if entry.file_type().unwrap().is_dir() {
            assert_no_temporary_files(&entry.path());
        }
    }
}

fn staged_replacement(parent: &Path) -> PathBuf {
    let stage = fs::read_dir(parent)
        .unwrap()
        .map(|entry| entry.unwrap())
        .find(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".arcforge-extract-")
        })
        .expect("one replacement stage");
    #[cfg(unix)]
    {
        assert!(stage.file_type().unwrap().is_dir());
        stage.path().join(stage::PAYLOAD)
    }
    #[cfg(not(unix))]
    {
        stage.path()
    }
}

fn keep_both(name: &str, number: u32) -> String {
    keep_both_name(name, number, false)
}

/// An extended timestamp (0x5455) extra field with a modification time.
pub(super) fn extended_time(seconds: u32) -> Vec<u8> {
    let mut extra = vec![0x55, 0x54, 5, 0, 1];
    extra.extend_from_slice(&seconds.to_le_bytes());
    extra
}

#[test]
fn preserve_metadata_restores_known_times_after_descendants_and_exact_permissions() {
    let date = 1_600_000_000;
    let fixture = Fixture::new(&[
        Entry {
            mode: 0o107777,
            extra: extended_time(date + 2),
            ..Entry::file("new/deep/tool.sh", b"data")
        },
        Entry {
            extra: extended_time(date),
            ..Entry::directory("new/")
        },
        Entry {
            mode: 0o041751,
            extra: extended_time(date + 4),
            ..Entry::directory("new/deep/")
        },
        Entry {
            extra: extended_time(date + 6),
            ..Entry::directory("merged/")
        },
        Entry {
            dos: dos_fields(i64::from(date + 8)),
            ..Entry::file("merged/local.txt", b"local")
        },
        Entry {
            dos: dos_fields(i64::from(date + 8)),
            ..Entry::file("local-only.txt", b"local")
        },
        Entry::file("unknown.txt", b"unknown"),
    ]);
    let source = fs::read(fixture.archive()).unwrap();
    let root = fixture.existing_root();
    let merged = fixture
        .existing("merged/local.txt", b"old")
        .parent()
        .unwrap()
        .to_owned();
    let existing_time = UNIX_EPOCH + Duration::from_secs(u64::from(date - 100));
    let directory = Dir::open_ambient_dir(&merged, ambient_authority()).unwrap();
    directory
        .set_mtime(
            ".",
            cap_fs_ext::SystemTimeSpec::Absolute(cap_std::time::SystemTime::from_std(
                existing_time,
            )),
        )
        .unwrap();
    let options = ExtractionOptions {
        preserve_metadata: true,
        ..options(ConflictChoice::Skip, ConflictChoice::Merge)
    };
    let preview = fixture.preview(&options);
    let metadata = preview.metadata.unwrap();
    // The time that the clock of this computer showed as the archive has it.
    let shown = jiff::civil::date(2020, 9, 13).at(12, 26, 48, 0);
    let zone = crate::archive::clock::local_zone();
    let local_time = zone.to_timestamp(shown).unwrap().as_second();
    let directory_times = cfg!(any(
        target_os = "macos",
        target_os = "linux",
        target_os = "freebsd",
        windows
    ));
    let parent_time = metadata
        .iter()
        .find(|entry| entry.path == "new")
        .unwrap()
        .metadata
        .modification_time;
    assert_eq!(
        parent_time,
        if directory_times {
            ExtractionTimeAction::Restore {
                utc_seconds: i64::from(date),
            }
        } else {
            ExtractionTimeAction::Unsupported {
                utc_seconds: i64::from(date),
            }
        }
    );
    assert!(
        !metadata
            .iter()
            .any(|entry| entry.path.starts_with("merged"))
    );
    assert_eq!(
        metadata
            .iter()
            .find(|entry| entry.path == "local-only.txt")
            .unwrap()
            .metadata
            .modification_time,
        ExtractionTimeAction::RestoreLocal {
            utc_seconds: local_time
        },
    );
    assert_eq!(
        metadata
            .iter()
            .find(|entry| entry.path == "unknown.txt")
            .unwrap()
            .metadata
            .modification_time,
        ExtractionTimeAction::Unknown,
    );
    let report = completed(fixture.extract_with(&options).unwrap());
    let mut exact_times = vec![
        ("new/deep/tool.sh", date + 2),
        ("merged", date - 100),
        ("local-only.txt", local_time as u32),
    ];
    if directory_times {
        exact_times.extend([("new", date), ("new/deep", date + 4)]);
    }
    for (path, seconds) in exact_times {
        let actual = fs::metadata(root.join(path)).unwrap().modified().unwrap();
        assert_eq!(
            actual,
            UNIX_EPOCH + Duration::from_secs(u64::from(seconds)),
            "{path}"
        );
    }
    assert_eq!(fs::read(root.join("merged/local.txt")).unwrap(), b"old");
    assert!(
        fs::metadata(root.join("unknown.txt"))
            .unwrap()
            .modified()
            .unwrap()
            > existing_time
    );
    assert_eq!(fs::read(fixture.archive()).unwrap(), source);
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert_eq!(
        report.metadata.unwrap(),
        ExtractionMetadataReport {
            modification_times_restored: if directory_times { 4 } else { 2 },
            permissions_restored: if cfg!(unix) {
                if directory_times { 5 } else { 3 }
            } else {
                0
            },
            files_without_time: 1,
        }
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(root.join("new/deep/tool.sh"))
                .unwrap()
                .permissions()
                .mode()
                & 0o7777,
            0o777
        );
        assert_eq!(
            fs::metadata(root.join("new/deep"))
                .unwrap()
                .permissions()
                .mode()
                & 0o7777,
            0o751
        );
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn preserve_metadata_refuses_a_replaced_directory_at_finalization() {
    let archive_time = 1_600_000_000;
    let fixture = Fixture::new(&[
        Entry {
            extra: extended_time(archive_time),
            ..Entry::directory("docs/")
        },
        Entry::file("docs/item", b"written"),
    ]);
    let candidate = fixture.0.join("other-directory");
    fs::create_dir(&candidate).unwrap();
    let candidate_time = fs::metadata(&candidate).unwrap().modified().unwrap();
    let mut switched = false;
    let report = extract_archive_with(
        &fixture.snapshot(),
        &ExtractionSelection::All,
        &fixture.output(),
        &ExtractionOptions {
            preserve_metadata: true,
            ..ExtractionOptions::default()
        },
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |progress| {
            if progress.phase == ExtractionPhase::Finalizing && !switched {
                let docs = fixture.output().join("docs");
                fs::rename(&docs, fixture.0.join("moved-docs")).unwrap();
                fs::rename(&candidate, docs).unwrap();
                switched = true;
            }
        },
    )
    .unwrap();
    assert!(switched);
    assert_eq!(report.status, ExtractionStatus::Failed);
    assert_eq!(report.error, Some(ArchiveError::DestinationChanged));
    assert_eq!(
        fs::metadata(fixture.output().join("docs"))
            .unwrap()
            .modified()
            .unwrap(),
        candidate_time
    );
    let written = fixture.0.join("moved-docs/item");
    assert_eq!(fs::read(&written).unwrap(), b"written");
    assert_ne!(
        fs::metadata(written.parent().unwrap())
            .unwrap()
            .modified()
            .unwrap(),
        UNIX_EPOCH + Duration::from_secs(u64::from(archive_time))
    );
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn preserve_metadata_refuses_to_write_into_a_replacement_folder() {
    let fixture = Fixture::new(&[
        Entry {
            extra: extended_time(1_600_000_000),
            ..Entry::directory("docs/")
        },
        Entry::file("docs/nested/item", b"payload"),
    ]);
    let moved = fixture.0.join("moved-docs");
    let mut switched = false;
    let report = extract_archive_with(
        &fixture.snapshot(),
        &ExtractionSelection::All,
        &fixture.output(),
        &ExtractionOptions {
            preserve_metadata: true,
            ..ExtractionOptions::default()
        },
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |progress| {
            if progress.current_entry == Some(1) && !switched {
                let docs = fixture.output().join("docs");
                fs::rename(&docs, &moved).unwrap();
                fs::create_dir(docs).unwrap();
                switched = true;
            }
        },
    )
    .unwrap();
    assert!(switched);
    assert_eq!(report.status, ExtractionStatus::Failed);
    assert_eq!(report.files_written, 0);
    assert_eq!(report.error, Some(ArchiveError::DestinationChanged));
    assert!(!fixture.output().join("docs/nested").exists());
    assert!(!moved.join("nested").exists());
}

#[cfg(windows)]
#[test]
fn preserve_metadata_locks_a_windows_directory_until_its_time_is_restored() {
    let seconds = 1_600_000_000;
    let fixture = Fixture::new(&[
        Entry {
            extra: extended_time(seconds),
            ..Entry::directory("docs/")
        },
        Entry::file("docs/item", b"payload"),
    ]);
    let directory = fixture.output().join("docs");
    let moved = fixture.0.join("moved-docs");
    let mut during_extraction = false;
    let mut during_finalization = false;
    let report = extract_archive_with(
        &fixture.snapshot(),
        &ExtractionSelection::All,
        &fixture.output(),
        &ExtractionOptions {
            preserve_metadata: true,
            ..ExtractionOptions::default()
        },
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |progress| {
            if progress.current_entry == Some(1)
                && progress.phase == ExtractionPhase::Extracting
                && !during_extraction
            {
                assert!(fs::rename(&directory, &moved).is_err());
                during_extraction = true;
            }
            if progress.phase == ExtractionPhase::Finalizing {
                assert!(fs::rename(&directory, &moved).is_err());
                during_finalization = true;
            }
        },
    )
    .unwrap();
    assert!(during_extraction);
    assert!(during_finalization);
    assert!(!moved.exists());
    assert_eq!(fs::read(directory.join("item")).unwrap(), b"payload");
    assert_eq!(
        fs::metadata(directory).unwrap().modified().unwrap(),
        UNIX_EPOCH + Duration::from_secs(u64::from(seconds))
    );
    let report = completed(report);
    assert_eq!(report.metadata.unwrap().modification_times_restored, 1);
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "freebsd"))]
#[test]
fn cancel_after_metadata_keeps_the_written_zip_file_and_cleans_the_stage() {
    let fixture = Fixture::new(&[
        Entry {
            mode: 0o40755,
            extra: extended_time(1_600_000_000),
            ..Entry::directory("folder/")
        },
        Entry {
            mode: 0o100440,
            extra: extended_time(1_600_000_002),
            ..Entry::file("folder/first", b"first")
        },
        Entry::file("folder/later", b"later"),
    ]);
    let output = fixture.output();
    let cancel = CancellationToken::new();
    let report = extract_archive_with(
        &fixture.snapshot(),
        &ExtractionSelection::All,
        &output,
        &ExtractionOptions {
            preserve_metadata: true,
            ..ExtractionOptions::default()
        },
        &ExtractionLimits::default(),
        &cancel,
        &mut |progress| {
            if progress.current_entry == Some(2) {
                cancel.cancel();
            }
        },
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Cancelled);
    assert_eq!(report.files_written, 1);
    let restored = report.metadata.unwrap();
    assert_eq!(restored.modification_times_restored, 1);
    assert_eq!(restored.permissions_restored, 1);
    assert_eq!(fs::read(output.join("folder/first")).unwrap(), b"first");
    assert_eq!(fs::read_dir(output.join("folder")).unwrap().count(), 1);
    assert_eq!(fs::read_dir(&output).unwrap().count(), 1);
}

/// FreeBSD 14 and some file systems have no rename that refuses an existing
/// name. Folders get their names and times there too (#1079).
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "freebsd"))]
#[test]
fn folders_are_placed_without_an_exclusive_rename() {
    use crate::archive::provider::test_file_system::{self, Lacks};

    let folder = |name| Entry {
        mode: 0o40750,
        extra: extended_time(1_600_000_000),
        ..Entry::directory(name)
    };
    let fixture = Fixture::new(&[
        folder("folder/"),
        folder("folder/inner/"),
        Entry::file("folder/inner/file", b"bytes"),
    ]);
    let output = fixture.output();
    let _lacking = test_file_system::lack(Lacks::HardLinksAndExclusiveRename);
    for placement in [Placement::NewDirectory, Placement::ExistingDirectory] {
        let report = completed(
            fixture
                .extract_with(&ExtractionOptions {
                    preserve_metadata: true,
                    placement,
                    ..ExtractionOptions::default()
                })
                .unwrap(),
        );
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
        for name in ["folder", "folder/inner"] {
            let placed = fs::metadata(output.join(name)).unwrap();
            assert_eq!(placed.modified().unwrap(), time, "{placement:?} {name}");
        }
        assert_eq!(
            fs::read(output.join("folder/inner/file")).unwrap(),
            b"bytes"
        );
        assert_eq!(fs::read_dir(&output).unwrap().count(), 1);
        fs::remove_dir_all(&output).unwrap();
    }
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "freebsd"))]
#[test]
fn a_new_tree_reuses_one_locked_stage_and_still_refuses_a_name_collision() {
    let fixture = Fixture::new(&[Entry::file("file", b"bytes")]);
    let output = fixture.existing_root();
    let root = Dir::open_ambient_dir(&output, ambient_authority()).unwrap();
    let homes = StageHomes::new(&output);
    if !homes.new_tree(&root) {
        assert!(
            homes
                .try_shared_directory(&root, ("", "standalone"), 0o700)
                .unwrap()
                .is_none()
        );
        assert_eq!(fs::read_dir(&output).unwrap().count(), 0);
        return;
    }
    let mut warnings = Vec::new();
    let stages = || {
        fs::read_dir(&output)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .filter(|name| name.to_string_lossy().starts_with(".arcforge-folder-"))
            .collect::<Vec<_>>()
    };
    assert!(stages().is_empty());
    let place = |parent: &Dir, path, leaf, warnings: &mut Vec<String>| {
        create_output_directory(parent, (path, leaf), (true, false, 0o700), &homes, warnings)
    };
    let Ok(CreatedDirectory::Pinned(first)) = place(&root, "", "first", &mut warnings) else {
        panic!("missing folder handle");
    };
    let live = stages();
    assert_eq!(live.len(), 1);
    fs::write(output.join("first/proof"), b"keep").unwrap();
    assert_eq!(stage::sweep(&root), 0);
    assert_eq!(stages(), live);
    assert!(matches!(
        place(&first, "first", "child", &mut warnings),
        Ok(CreatedDirectory::Pinned(_))
    ));
    assert!(matches!(
        place(&root, "", "first", &mut warnings),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists
    ));
    assert!(matches!(
        place(&root, "", "last", &mut warnings),
        Ok(CreatedDirectory::Pinned(_))
    ));
    assert_eq!(stages(), live);
    warnings.extend(homes.take_warnings());
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(stages().is_empty());
    assert_eq!(fs::read(output.join("first/proof")).unwrap(), b"keep");
    assert!(output.join("first/child").is_dir());
    assert!(output.join("last").is_dir());
}

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
#[test]
fn preserve_metadata_publishes_folders_exclusively_and_preserves_keep_both_metadata() {
    let seconds = 1_600_000_000;
    let fixture = Fixture::new(&[
        Entry {
            extra: extended_time(seconds),
            ..Entry::directory("docs/")
        },
        Entry::file("docs/item", b"new"),
    ]);
    let existing = fixture.existing("docs/old", b"old");
    let old_dir = existing.parent().unwrap();
    let old_time = fs::metadata(old_dir).unwrap().modified().unwrap();
    let root = Dir::open_ambient_dir(fixture.output(), ambient_authority()).unwrap();
    let mut warnings = Vec::new();
    let homes = StageHomes::new(&fixture.output());
    let error = match create_output_directory(
        &root,
        ("", "docs"),
        (true, false, 0o700),
        &homes,
        &mut warnings,
    ) {
        Ok(_) => panic!("an existing folder was overwritten"),
        Err(error) => error,
    };
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert!(warnings.is_empty());
    assert_eq!(fs::read_dir(fixture.output()).unwrap().count(), 1);
    let report = completed(
        fixture
            .extract_with(&ExtractionOptions {
                preserve_metadata: true,
                ..options(ConflictChoice::Stop, ConflictChoice::KeepBoth)
            })
            .unwrap(),
    );
    let renamed = fixture.output().join(&report.kept_both[0].written);
    assert_eq!(fs::read(renamed.join("item")).unwrap(), b"new");
    assert_eq!(
        fs::metadata(&renamed).unwrap().modified().unwrap(),
        UNIX_EPOCH + Duration::from_secs(u64::from(seconds))
    );
    assert_eq!(fs::metadata(old_dir).unwrap().modified().unwrap(), old_time);
    assert_eq!(fs::read(existing).unwrap(), b"old");
    assert_eq!(fs::read_dir(fixture.output()).unwrap().count(), 2);
}

#[cfg(windows)]
#[test]
fn metadata_directory_creation_refuses_existing_files_and_junctions() {
    let fixture = Fixture::new(&[]);
    let file = fixture.existing("file", b"existing");
    let outside = fixture.0.join("outside");
    fs::create_dir(&outside).unwrap();
    let missing = fixture.0.join("missing");
    fs::create_dir(&missing).unwrap();
    let output = fixture.existing_root();
    let links = ["junction", "dangling"];
    let mut original_targets = Vec::new();
    for (name, target) in links.into_iter().zip([&outside, &missing]) {
        let junction = output.join(name);
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&junction)
            .arg(target)
            .status()
            .unwrap();
        assert!(status.success());
        original_targets.push(fs::read_link(junction).unwrap());
    }
    fs::remove_dir(&missing).unwrap();
    let root = Dir::open_ambient_dir(&output, ambient_authority()).unwrap();
    let mut warnings = Vec::new();
    let homes = StageHomes::new(&output);
    for name in ["file", "junction", "dangling"] {
        let error = create_output_directory(
            &root,
            ("", name),
            (true, false, 0o700),
            &homes,
            &mut warnings,
        )
        .map(|_| ())
        .unwrap_err();
        assert_eq!(
            error.kind(),
            io::ErrorKind::AlreadyExists,
            "{name}: {error}"
        );
    }
    assert_eq!(fs::read(file).unwrap(), b"existing");
    for (name, target) in links.into_iter().zip(original_targets) {
        assert_eq!(fs::read_link(output.join(name)).unwrap(), target);
    }
    assert!(!missing.exists());
    assert_eq!(fs::read_dir(outside).unwrap().count(), 0);
    assert!(warnings.is_empty(), "{warnings:?}");
}

/// MS-DOS time and date fields that hold the civil time of `seconds` in UTC.
fn dos_fields(seconds: i64) -> [u16; 2] {
    let days = seconds.div_euclid(86_400);
    let second_of_day = seconds.rem_euclid(86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    let time = ((second_of_day / 3_600) << 11)
        | ((second_of_day / 60 % 60) << 5)
        | (second_of_day % 60 / 2);
    let date = ((year - 1980) << 9) | (month << 5) | day;
    [time as u16, date as u16]
}

fn set_modified(path: &Path, seconds: i64) {
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_secs(seconds as u64))
        .unwrap();
}

#[test]
fn stop_refuses_before_writing_and_names_the_existing_paths() {
    let fixture = Fixture::new(&[
        Entry::file("a.txt", b"new"),
        Entry::file("b.txt", b"b"),
        Entry::file("docs/c.txt", b"c"),
    ]);
    let existing = fixture.existing("a.txt", b"old");
    let defaults = options(ConflictChoice::Stop, ConflictChoice::Merge);

    let preview = fixture.preview(&defaults);
    assert_eq!(preview.single_top_level, None);
    assert_eq!(preview.created, 3, "b.txt, docs and docs/c.txt");
    assert_eq!(preview.blocked, 1);
    assert_eq!(
        action(&preview, "a.txt"),
        OutputAction::Blocked {
            reason: BlockReason::Exists
        }
    );

    let error = fixture.extract_with(&defaults).unwrap_err();
    assert_eq!(
        error,
        ArchiveError::OutputConflicts {
            count: 1,
            paths: vec!["a.txt".into()]
        }
    );
    assert_eq!(fs::read(existing).unwrap(), b"old");
    assert!(!fixture.output().join("b.txt").exists());
    assert!(!fixture.output().join("docs").exists());
}

#[test]
fn merge_writes_into_existing_folders_and_keeps_their_other_files() {
    let fixture = Fixture::new(&[
        Entry::directory("docs/"),
        Entry::file("docs/new.txt", b"new"),
        Entry::file("docs/sub/deep.txt", b"deep"),
    ]);
    let kept = fixture.existing("docs/keep.txt", b"keep");
    let defaults = options(ConflictChoice::Stop, ConflictChoice::Merge);
    let preview = fixture.preview(&defaults);
    assert_eq!(action(&preview, "docs"), OutputAction::Merge);
    assert_eq!(preview.single_top_level.as_deref(), Some("docs"));

    let report = completed(fixture.extract_with(&defaults).unwrap());
    assert!(!report.destination_created);
    assert_eq!(report.directories_merged, 1);
    assert_eq!(report.directories_created, 1, "docs/sub");
    assert_eq!(report.files_written, 2);
    assert!(report.crc32_verified);
    assert_eq!(fs::read(kept).unwrap(), b"keep");
    assert_eq!(
        fs::read(fixture.output().join("docs/new.txt")).unwrap(),
        b"new"
    );
    assert_eq!(
        fs::read(fixture.output().join("docs/sub/deep.txt")).unwrap(),
        b"deep"
    );
}

#[test]
fn replace_keeps_the_old_file_until_the_new_copy_is_complete() {
    let fixture = Fixture::new(&[Entry::file("docs/a.txt", b"new")]);
    let existing = fixture.existing("docs/a.txt", b"old");
    let replace = options(ConflictChoice::Replace, ConflictChoice::Merge);
    assert_eq!(
        action(&fixture.preview(&replace), "docs/a.txt"),
        OutputAction::Replace
    );
    let checked = std::cell::Cell::new(false);
    let report = extract_impl(
        &fixture.snapshot(),
        &ExtractionSelection::All,
        &fixture.output(),
        &replace,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
        Some(&|stage| {
            if let TestStage::BeforeReplace(_) = stage {
                assert_eq!(fs::read(&existing).unwrap(), b"old");
                let names: Vec<_> = fs::read_dir(existing.parent().unwrap())
                    .unwrap()
                    .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                    .collect();
                assert_eq!(names.len(), 2, "{names:?}");
                checked.set(true);
            }
            Ok(())
        }),
    )
    .unwrap();
    let report = completed(report);
    assert!(checked.get());
    assert_eq!(fs::read(&existing).unwrap(), b"new");
    assert_eq!(report.replaced.len(), 1);
    assert_eq!(report.replaced[0].path, "docs/a.txt");
    assert_eq!(report.files_written, 1);
    assert_no_temporary_files(&fixture.output());
}

#[test]
fn a_damaged_replacement_leaves_the_old_file_and_no_partial_copy() {
    let fixture = Fixture::new(&[
        Entry::file("good.txt", b"good"),
        Entry {
            bad_crc: true,
            ..Entry::file("a.txt", b"corrupt")
        },
    ]);
    let existing = fixture.existing("a.txt", b"old");
    let report = fixture
        .extract_with(&options(ConflictChoice::Replace, ConflictChoice::Merge))
        .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(report.unread(), 1);
    assert_eq!(report.skipped[0].path, "a.txt");
    assert!(report.incomplete.is_none() && report.replaced.is_empty());
    assert_eq!(fs::read(existing).unwrap(), b"old");
    assert_eq!(
        fs::read(fixture.output().join("good.txt")).unwrap(),
        b"good"
    );
    assert_no_temporary_files(&fixture.output());
}

fn storage_full_on_second_write(stage: TestStage) -> io::Result<()> {
    if stage
        == (TestStage::BeforeWrite {
            entry_id: 1,
            number: 2,
        })
    {
        Err(io::Error::new(
            io::ErrorKind::StorageFull,
            "no space left on device (injected)",
        ))
    } else {
        Ok(())
    }
}

fn assert_storage_full_report(report: &ExtractionReport) -> &IncompleteExtractionEntry {
    assert_eq!(report.status, ExtractionStatus::Failed, "{report:?}");
    assert_eq!(
        report.error,
        Some(ArchiveError::Io(
            "destination write failed: no space left on device (injected)".into()
        ))
    );
    assert_eq!(report.entries_planned, 3);
    assert_eq!(report.completed_entries, [0]);
    assert_eq!(report.files_written, 1);
    assert!(!report.crc32_verified);
    assert!(report.kept_both.is_empty());
    assert!(report.skipped.is_empty());
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    let incomplete = report.incomplete.as_ref().expect("partly written entry");
    assert_eq!(incomplete.entry_id, 1);
    assert_eq!(incomplete.path, "docs/partial.bin");
    incomplete
}

fn storage_full_during_new_file(placement: Placement) {
    let data = vec![b'x'; 40_000];
    let fixture = Fixture::new(&[
        Entry::file("docs/complete.txt", b"complete"),
        Entry::file("docs/partial.bin", &data),
        Entry::file("docs/unreached.txt", b"not reached"),
    ]);
    let source = fs::read(fixture.archive()).unwrap();
    if placement == Placement::ExistingDirectory {
        fixture.existing("docs/keep.txt", b"keep");
    }
    let report = extract_impl(
        &fixture.snapshot(),
        &ExtractionSelection::All,
        &fixture.output(),
        &ExtractionOptions {
            placement,
            ..ExtractionOptions::default()
        },
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
        Some(&storage_full_on_second_write),
    )
    .unwrap();

    let incomplete = assert_storage_full_report(&report);
    assert!(!incomplete.replacing);
    let partial = fs::read(fixture.output().join("docs/partial.bin")).unwrap();
    assert!(!partial.is_empty() && partial.len() < data.len());
    assert_eq!(partial, data[..partial.len()]);
    assert_eq!(incomplete.bytes_written, partial.len() as u64);
    assert_eq!(
        report.bytes_written,
        b"complete".len() as u64 + incomplete.bytes_written
    );
    assert!(report.replaced.is_empty());
    assert_eq!(
        report.destination_created,
        placement == Placement::NewDirectory
    );
    assert_eq!(report.destination, fixture.output().to_string_lossy());
    assert!(fixture.output().is_dir(), "the partial destination stays");
    assert_eq!(
        fs::read(fixture.output().join("docs/complete.txt")).unwrap(),
        b"complete"
    );
    assert!(!fixture.output().join("docs/unreached.txt").exists());
    if placement == Placement::ExistingDirectory {
        assert_eq!(report.directories_created, 0);
        assert_eq!(report.directories_merged, 1);
        assert_eq!(
            fs::read(fixture.output().join("docs/keep.txt")).unwrap(),
            b"keep"
        );
    } else {
        assert_eq!(report.directories_created, 1);
        assert_eq!(report.directories_merged, 0);
    }
    assert_eq!(fs::read(fixture.archive()).unwrap(), source);
    assert_no_temporary_files(&fixture.output());
}

#[test]
fn storage_full_keeps_completed_and_partial_files_in_the_new_folder() {
    storage_full_during_new_file(Placement::NewDirectory);
}

#[test]
fn storage_full_keeps_completed_partial_and_existing_files_when_merging() {
    storage_full_during_new_file(Placement::ExistingDirectory);
}

#[test]
fn storage_full_during_replacement_keeps_the_old_file_and_removes_the_partial_copy() {
    let data = vec![b'x'; 40_000];
    let fixture = Fixture::new(&[
        Entry::file("docs/complete.txt", b"complete"),
        Entry::file("docs/partial.bin", &data),
        Entry::file("docs/unreached.txt", b"not reached"),
    ]);
    let source = fs::read(fixture.archive()).unwrap();
    let first = fixture.existing("docs/complete.txt", b"old first file");
    let failed = fixture.existing("docs/partial.bin", b"old second file");
    let kept = fixture.existing("docs/keep.txt", b"keep");
    let partial_bytes = std::cell::Cell::new(0);
    let report = extract_impl(
        &fixture.snapshot(),
        &ExtractionSelection::All,
        &fixture.output(),
        &options(ConflictChoice::Replace, ConflictChoice::Merge),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
        Some(&|stage| {
            if let Err(error) = storage_full_on_second_write(stage) {
                assert_eq!(fs::read(&failed).unwrap(), b"old second file");
                let partial = fs::read(staged_replacement(failed.parent().unwrap())).unwrap();
                assert!(!partial.is_empty() && partial.len() < data.len());
                assert_eq!(partial, data[..partial.len()]);
                partial_bytes.set(partial.len() as u64);
                return Err(error);
            }
            Ok(())
        }),
    )
    .unwrap();

    let incomplete = assert_storage_full_report(&report);
    assert!(incomplete.replacing);
    assert!(partial_bytes.get() > 0);
    assert_eq!(incomplete.bytes_written, partial_bytes.get());
    assert_eq!(
        report.bytes_written,
        b"complete".len() as u64 + partial_bytes.get()
    );
    assert!(!report.destination_created);
    assert_eq!(report.directories_created, 0);
    assert_eq!(report.directories_merged, 1);
    assert_eq!(
        report.replaced,
        [ReplacedOutput {
            entry_id: 0,
            path: "docs/complete.txt".into(),
        }]
    );
    assert_eq!(fs::read(first).unwrap(), b"complete");
    assert_eq!(fs::read(failed).unwrap(), b"old second file");
    assert_eq!(fs::read(kept).unwrap(), b"keep");
    assert!(!fixture.output().join("docs/unreached.txt").exists());
    assert_eq!(fs::read(fixture.archive()).unwrap(), source);
    assert_no_temporary_files(&fixture.output());
}

#[cfg(unix)]
#[test]
fn a_shared_parent_never_holds_a_stage_and_keeps_nothing_behind() {
    use std::os::unix::fs::PermissionsExt;

    // Other accounts can rename entries in a shared folder, so a stage there
    // could not be removed safely by name. The replacement and the folder
    // made with its metadata are both staged elsewhere.
    let mut shares = vec![(0o777, None)];
    if rustix::process::geteuid().is_root() {
        // Runs only as root: a folder another account owns is shared with
        // that account, as when root extracts into a user's folder.
        shares.push((0o755, Some(rustix::fs::Uid::from_raw(65534))));
    }
    for (mode, owner) in shares {
        let fixture = Fixture::new(&[
            Entry::file("target", b"verified replacement"),
            Entry {
                extra: extended_time(1_600_000_000),
                ..Entry::directory("folder/")
            },
        ]);
        let destination = fixture.existing("target", b"old destination");
        let parent = destination.parent().unwrap();
        let unrelated = parent.join("unrelated");
        fs::create_dir(&unrelated).unwrap();
        fs::set_permissions(parent, fs::Permissions::from_mode(mode)).unwrap();
        if owner.is_some() {
            rustix::fs::chown(parent, owner, None).unwrap();
        }
        let staged_here = || {
            fs::read_dir(parent)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .filter(|name| name.starts_with(".arcforge"))
                .collect::<Vec<_>>()
        };
        let inspected = std::cell::Cell::new(false);
        let report = extract_impl(
            &fixture.snapshot(),
            &ExtractionSelection::All,
            parent,
            &ExtractionOptions {
                preserve_metadata: true,
                ..options(ConflictChoice::Replace, ConflictChoice::Merge)
            },
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
            Some(&|stage| {
                if let TestStage::BeforeReplace(_) = stage {
                    assert_eq!(staged_here(), Vec::<String>::new());
                    assert_eq!(fs::read(&destination)?, b"old destination");
                    inspected.set(true);
                }
                Ok(())
            }),
        )
        .unwrap();
        assert!(inspected.get(), "{mode:o} {owner:?}");
        let report = completed(report);
        assert_eq!(report.files_written, 1);
        assert_eq!(fs::read(&destination).unwrap(), b"verified replacement");
        assert_eq!(
            fs::metadata(parent.join("folder"))
                .unwrap()
                .modified()
                .unwrap(),
            UNIX_EPOCH + Duration::from_secs(1_600_000_000)
        );
        assert!(unrelated.is_dir());
        assert_eq!(staged_here(), Vec::<String>::new());
        assert!(
            report.warnings.is_empty(),
            "{mode:o} {owner:?}: {:?}",
            report.warnings
        );
    }
}

#[cfg(unix)]
#[test]
fn failed_staging_setup_reports_the_retained_directory() {
    use std::os::unix::fs::PermissionsExt;

    let fixture = Fixture::new(&[]);
    let root = fixture.existing_root();
    let parent = Dir::open_ambient_dir(&root, ambient_authority()).unwrap();
    let homes = StageHomes::new(&root);
    let stage = PrivateStage::new(&parent, &root, ".arcforge-extract-", &homes).unwrap();
    fs::set_permissions(&root, fs::Permissions::from_mode(0o777)).unwrap();
    let setup = stage.setup_error(&parent, io::Error::other("fixture setup failed"));
    let absolute = root.join(&stage.leaf);
    assert!(
        setup
            .to_string()
            .contains(&format!("{:?}", absolute.to_string_lossy()))
    );
    assert!(setup.to_string().contains("fixture setup failed"));
    assert!(root.join(&stage.leaf).is_dir());
}

#[cfg(target_os = "linux")]
#[test]
fn linux_mount_group_policy_uses_the_exact_mounts_superblock_options() {
    let mounts = b"41 29 8:1 / /mnt/a rw shared:1 - ext4 /dev/vda rw,grpid\n\
                   42 29 8:1 /other /mnt/b rw - ext4 /dev/vda rw,bsdgroups\n\
                   43 29 8:1 / /mnt/c rw - ext4 /dev/vda rw,nogrpid\n\
                   44 29 8:1 / /mnt/d rw";
    assert_eq!(linux_mount_inherits_group(mounts, b"41"), Some(true));
    assert_eq!(linux_mount_inherits_group(mounts, b"42"), Some(true));
    assert_eq!(linux_mount_inherits_group(mounts, b"43"), Some(false));
    assert_eq!(linux_mount_inherits_group(mounts, b"44"), None);
    assert_eq!(linux_mount_inherits_group(mounts, b"45"), None);
}

/// The mount table used to be read whole and refused past 4 MiB (#543); a
/// host with many mounts has a longer one. It is read a line at a time.
#[cfg(target_os = "linux")]
#[test]
fn linux_mount_group_policy_reads_a_long_mount_table_a_line_at_a_time() {
    let mut mounts = Vec::new();
    let mut id = 100_u64;
    while mounts.len() < 6 << 20 {
        mounts.extend_from_slice(
            format!("{id} 29 0:{id} / /run/containers/{id:0>64} rw - overlay overlay rw\n")
                .as_bytes(),
        );
        id += 1;
    }
    mounts.extend_from_slice(b"41 29 8:1 / /mnt/a rw shared:1 - ext4 /dev/vda rw,grpid\n");
    let read = |id: &[u8]| linux_mount_table_inherits_group(std::io::Cursor::new(&mounts), id);
    assert_eq!(read(b"41").unwrap(), Some(true));
    assert_eq!(read(b"100").unwrap(), Some(false));
    assert_eq!(read(b"40").unwrap(), None);
}

#[cfg(target_os = "linux")]
#[test]
fn overlay_group_probe_matches_direct_creation_without_a_public_name() {
    use std::os::unix::fs::MetadataExt as _;

    let fixture = Fixture::new(&[]);
    let root = fixture.existing_root();
    let parent = Dir::open_ambient_dir(&root, ambient_authority()).unwrap();
    if rustix::fs::fstatfs(&parent).unwrap().f_type as u32 != OVERLAYFS_SUPER_MAGIC
        || !rustix::process::geteuid().is_root()
    {
        return;
    }
    let group = if rustix::process::getegid().as_raw() == 65534 {
        65533
    } else {
        65534
    };
    rustix::fs::chown(&root, None, Some(rustix::fs::Gid::from_raw(group))).unwrap();
    let probed = linux_relocated_stage_group(&parent, &parent.dir_metadata().unwrap()).unwrap();
    assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
    let direct = root.join("direct");
    fs::create_dir(&direct).unwrap();
    assert_eq!(probed, fs::metadata(direct).unwrap().gid());
}

#[cfg(target_os = "linux")]
fn linux_test_acl() -> Vec<u8> {
    let mut acl = 2_u32.to_le_bytes().to_vec();
    for (tag, mode, id) in [
        (1_u16, 7_u16, u32::MAX), // user::rwx
        (2, 4, 65534),            // user:65534:r--
        (4, 5, u32::MAX),         // group::r-x
        (16, 5, u32::MAX),        // mask::r-x
        (32, 0, u32::MAX),        // other::---
    ] {
        acl.extend_from_slice(&tag.to_le_bytes());
        acl.extend_from_slice(&mode.to_le_bytes());
        acl.extend_from_slice(&id.to_le_bytes());
    }
    acl
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "freebsd"))]
#[test]
fn a_new_tree_rejects_a_replaced_stage_and_leaves_the_replacement_untouched() {
    let fixture = Fixture::new(&[]);
    let output = fixture.existing_root();
    let root = Dir::open_ambient_dir(&output, ambient_authority()).unwrap();
    let homes = StageHomes::new(&output);
    if !homes.new_tree(&root) {
        assert!(
            homes
                .try_shared_directory(&root, ("", "standalone"), 0o700)
                .unwrap()
                .is_none()
        );
        assert_eq!(fs::read_dir(&output).unwrap().count(), 0);
        return;
    }
    assert!(
        homes
            .try_shared_directory(&root, ("", "first"), 0o700)
            .unwrap()
            .is_some()
    );
    let stage = fs::read_dir(&output)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(".arcforge-folder-")
        })
        .unwrap();
    fs::rename(&stage, output.join("moved")).unwrap();
    std::os::unix::fs::symlink("first", &stage).unwrap();
    fs::write(output.join("first/proof"), b"keep").unwrap();
    assert!(
        homes
            .try_shared_directory(&root, ("", "second"), 0o700)
            .is_err()
    );
    let warnings = homes.take_warnings();
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("Could not confirm cleanup"))
    );
    assert!(!output.join("second").exists());
    assert!(stage.is_symlink());
    assert_eq!(fs::read(output.join("first/proof")).unwrap(), b"keep");
}

#[cfg(target_os = "linux")]
#[test]
fn a_new_tree_keeps_a_local_stage_for_different_group_or_acl_inheritance() {
    use std::os::unix::fs::PermissionsExt as _;
    let fixture = Fixture::new(&[]);
    let output = fixture.existing_root();
    let root = Dir::open_ambient_dir(&output, ambient_authority()).unwrap();
    let homes = StageHomes::new(&output);
    assert!(
        homes
            .try_shared_directory(&root, ("", "old"), 0o700)
            .unwrap()
            .is_none()
    );
    if !homes.new_tree(&root) {
        assert!(
            homes
                .try_shared_directory(&root, ("", "standalone"), 0o700)
                .unwrap()
                .is_none()
        );
        assert_eq!(fs::read_dir(&output).unwrap().count(), 0);
        return;
    }
    let Some(CreatedDirectory::Pinned(parent)) = homes
        .try_shared_directory(&root, ("", "parent"), 0o700)
        .unwrap()
    else {
        panic!("missing folder handle");
    };
    let path = output.join("parent");
    let mode = fs::metadata(&path).unwrap().permissions().mode();
    fs::set_permissions(&path, fs::Permissions::from_mode(mode ^ 0o2000)).unwrap();
    assert!(
        homes
            .try_shared_directory(&parent, ("parent", "sgid"), 0o700)
            .unwrap()
            .is_none()
    );
    fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
    let acl = linux_test_acl();
    rustix::fs::setxattr(
        &path,
        "system.posix_acl_default",
        &acl,
        rustix::fs::XattrFlags::empty(),
    )
    .unwrap();
    assert!(
        homes
            .try_shared_directory(&parent, ("parent", "child"), 0o700)
            .unwrap()
            .is_none()
    );
    let mut warnings = Vec::new();
    let CreatedDirectory::Pinned(child) = create_output_directory(
        &parent,
        ("parent", "child"),
        (true, false, 0o700),
        &homes,
        &mut warnings,
    )
    .unwrap() else {
        panic!("missing child handle");
    };
    assert_eq!(linux_default_acl(&child).unwrap(), Some(acl));
    assert!(warnings.is_empty());
    drop(homes);
    assert_eq!(fs::read_dir(&output).unwrap().count(), 1);
    assert_eq!(fs::read_dir(&path).unwrap().count(), 1);
}

#[cfg(target_os = "linux")]
#[test]
fn a_protected_stage_preserves_inheritance_in_a_shared_linux_parent() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    const DEFAULT_ACL: &str = "system.posix_acl_default";
    let fixture = Fixture::new(&[
        Entry {
            mode: 0o40750,
            extra: extended_time(1_600_000_000),
            ..Entry::directory("folder/")
        },
        Entry::file("folder/child", b"verified contents"),
    ]);
    let root = fixture.existing_root();
    if rustix::process::geteuid().is_root() {
        rustix::fs::chown(&root, None, Some(rustix::fs::Gid::from_raw(65534))).unwrap();
    }
    fs::set_permissions(&root, fs::Permissions::from_mode(0o2777)).unwrap();
    let acl = linux_test_acl();
    rustix::fs::setxattr(&root, DEFAULT_ACL, &acl, rustix::fs::XattrFlags::empty()).unwrap();
    let parent = Dir::open_ambient_dir(&root, ambient_authority()).unwrap();
    assert!(!private_cleanup_parent(&parent).unwrap());
    let direct = root.join("direct");
    fs::create_dir(&direct).unwrap();
    let report = completed(
        fixture
            .extract_with(&ExtractionOptions {
                preserve_metadata: true,
                ..options(ConflictChoice::Stop, ConflictChoice::Merge)
            })
            .unwrap(),
    );
    assert_eq!(report.files_written, 1);
    let placed = root.join("folder");
    assert_eq!(
        fs::read(placed.join("child")).unwrap(),
        b"verified contents"
    );
    assert_eq!(
        fs::metadata(&placed).unwrap().gid(),
        fs::metadata(&direct).unwrap().gid()
    );
    let read_acl = |path: &Path| {
        let length = rustix::fs::getxattr_query(path, DEFAULT_ACL).unwrap();
        let mut bytes = vec![0_u8; length];
        let length = rustix::fs::getxattr(path, DEFAULT_ACL, &mut bytes[..]).unwrap();
        bytes.truncate(length);
        bytes
    };
    assert_eq!(read_acl(&placed), read_acl(&direct));
    assert_eq!(read_acl(&placed), acl);
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    for entry in fs::read_dir(&root).unwrap() {
        let name = entry.unwrap().file_name();
        assert!(!name.to_string_lossy().starts_with(".arcforge"), "{name:?}");
    }
}

#[cfg(unix)]
#[test]
fn replacement_keeps_staged_data_inside_a_private_directory() {
    use std::os::unix::fs::PermissionsExt;

    let fixture = Fixture::new(&[Entry::file("target", b"verified replacement")]);
    let destination = fixture.existing("target", b"old destination");
    let inspected = std::cell::Cell::new(false);
    let report = extract_impl(
        &fixture.snapshot(),
        &ExtractionSelection::All,
        &fixture.output(),
        &options(ConflictChoice::Replace, ConflictChoice::Merge),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
        Some(&|stage| {
            if let TestStage::BeforeReplace(_) = stage {
                let temporary = fs::read_dir(fixture.output())?
                    .map(|entry| entry.unwrap())
                    .find(|entry| entry.path() != destination)
                    .unwrap();
                assert!(temporary.file_type()?.is_dir());
                assert_eq!(temporary.metadata()?.permissions().mode() & 0o077, 0);
                let mut held: Vec<_> = fs::read_dir(temporary.path())?
                    .map(|entry| entry.unwrap().file_name())
                    .collect();
                held.sort();
                // The lock tells a later run that this stage is in use.
                assert_eq!(held, ["lock", stage::PAYLOAD]);
                let staged = temporary.path().join(stage::PAYLOAD);
                assert_eq!(fs::read(staged)?, b"verified replacement");
                assert_eq!(fs::read(&destination)?, b"old destination");
                inspected.set(true);
            }
            Ok(())
        }),
    )
    .unwrap();
    assert!(inspected.get());
    assert_eq!(completed(report).files_written, 1);
    assert_eq!(fs::read(destination).unwrap(), b"verified replacement");
    assert_no_temporary_files(&fixture.output());
}

#[cfg(unix)]
#[test]
fn replacement_refuses_a_swapped_temporary_file() {
    let fixture = Fixture::new(&[Entry::file("target", b"verified replacement")]);
    let destination = fixture.existing("target", b"old destination");
    let moved_stage = fixture.0.join("moved-stage");
    let report = extract_impl(
        &fixture.snapshot(),
        &ExtractionSelection::All,
        &fixture.output(),
        &options(ConflictChoice::Replace, ConflictChoice::Merge),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
        Some(&|stage| {
            if let TestStage::BeforeReplace(_) = stage {
                let staged = staged_replacement(&fixture.output());
                fs::rename(&staged, &moved_stage)?;
                fs::write(staged, b"unrelated file")?;
            }
            Ok(())
        }),
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Failed);
    assert_eq!(report.error, Some(ArchiveError::DestinationChanged));
    assert!(report.replaced.is_empty());
    assert_eq!(fs::read(destination).unwrap(), b"old destination");
    assert_eq!(fs::read(moved_stage).unwrap(), b"verified replacement");
}

#[cfg(unix)]
#[test]
fn replacement_refuses_a_replaced_stage_directory_and_preserves_unrelated_data() {
    let fixture = Fixture::new(&[Entry::file("target", b"verified replacement")]);
    let destination = fixture.existing("target", b"old destination");
    let moved = fixture.0.join("moved-stage");
    let replacement = std::cell::RefCell::new(None);
    let report = extract_impl(
        &fixture.snapshot(),
        &ExtractionSelection::All,
        &fixture.output(),
        &options(ConflictChoice::Replace, ConflictChoice::Merge),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
        Some(&|stage| {
            if let TestStage::BeforeReplace(_) = stage {
                let staged = staged_replacement(&fixture.output());
                let folder = staged.parent().unwrap();
                fs::rename(folder, &moved)?;
                fs::create_dir(folder)?;
                fs::write(&staged, b"unrelated file")?;
                replacement.replace(Some(staged));
            }
            Ok(())
        }),
    )
    .unwrap();
    assert_eq!(report.error, Some(ArchiveError::DestinationChanged));
    assert!(report.replaced.is_empty());
    assert_eq!(fs::read(destination).unwrap(), b"old destination");
    assert_eq!(
        fs::read(replacement.into_inner().unwrap()).unwrap(),
        b"unrelated file"
    );
    assert!(
        report
            .warnings
            .iter()
            .any(|warning| warning.contains("Could not confirm cleanup")
                && warning.contains("another folder")),
        "{:?}",
        report.warnings
    );
    assert!(
        report
            .warnings
            .iter()
            .all(|warning| !warning.contains("Could not remove extraction staging"))
    );
}

#[cfg(windows)]
#[test]
fn replacement_keeps_its_source_handle_locked_and_publishes_that_file() {
    let fixture = Fixture::new(&[Entry::file("target", b"verified replacement")]);
    let destination = fixture.existing("target", b"old destination");
    let displaced = fixture.0.join("displaced");
    let inspected = std::cell::Cell::new(false);
    let report = extract_impl(
        &fixture.snapshot(),
        &ExtractionSelection::All,
        &fixture.output(),
        &options(ConflictChoice::Replace, ConflictChoice::Merge),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
        Some(&|stage| {
            if let TestStage::BeforeReplace(_) = stage {
                let staged = staged_replacement(&fixture.output());
                assert!(fs::rename(&staged, &displaced).is_err());
                assert_eq!(fs::read(&staged)?, b"verified replacement");
                assert_eq!(fs::read(&destination)?, b"old destination");
                inspected.set(true);
            }
            Ok(())
        }),
    )
    .unwrap();
    assert!(inspected.get());
    assert_eq!(completed(report).files_written, 1);
    assert_eq!(fs::read(destination).unwrap(), b"verified replacement");
    assert!(!displaced.exists());
    assert_no_temporary_files(&fixture.output());
}

#[cfg(windows)]
#[test]
fn replacement_keeps_the_download_mark_on_the_published_file() {
    let fixture = Fixture::new(&[Entry::file("target", b"replacement")]);
    let destination = fixture.existing("target", b"old destination");
    if !marks::set(&fixture.archive()) {
        eprintln!("skipped: temporary file system cannot store a download mark");
        return;
    }
    let report = completed(
        fixture
            .extract_with(&options(ConflictChoice::Replace, ConflictChoice::Merge))
            .unwrap(),
    );
    assert_eq!(report.download_mark, DownloadMarkOutcome::Kept);
    assert_eq!(marks::get(&destination).as_deref(), Some(marks::VALUE));
    assert_eq!(fs::read(destination).unwrap(), b"replacement");
    assert_no_temporary_files(&fixture.output());
}

#[cfg(target_os = "macos")]
#[test]
fn an_inherited_delete_grant_disqualifies_a_sticky_stage_parent() {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    let fixture = Fixture::new(&[]);
    let root = fixture.existing_root();
    fs::set_permissions(&root, fs::Permissions::from_mode(0o1777)).unwrap();
    let parent = Dir::open_ambient_dir(&root, ambient_authority()).unwrap();
    assert!(private_cleanup_parent(&parent).unwrap());
    let grant = |entry| {
        let output = Command::new("/bin/chmod")
            .args(["+a", entry])
            .arg(&root)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    grant("everyone allow delete,file_inherit,only_inherit");
    assert!(private_cleanup_parent(&parent).unwrap());
    grant("everyone allow delete,directory_inherit,only_inherit");
    assert!(arcforge_platform_fs::directory_inherits_mutating_grants(&parent).unwrap());
    assert!(!private_cleanup_parent(&parent).unwrap());
}

#[cfg(target_os = "macos")]
#[test]
fn replacement_private_directory_does_not_keep_inherited_acl_grants() {
    use std::process::Command;

    // A read-only grant leaves the destination private, so the stage is made
    // there and must drop what it inherits. A grant that lets others change
    // entries makes the destination shared, and the stage stays out of it.
    for (grant, staged_in_destination) in [
        (
            "everyone allow list,search,readattr,file_inherit,directory_inherit",
            true,
        ),
        (
            "everyone allow list,search,add_file,delete_child,file_inherit,directory_inherit",
            false,
        ),
    ] {
        let fixture = Fixture::new(&[Entry::file("target", b"replacement")]);
        let destination = fixture.existing("target", b"old destination");
        let granted = Command::new("/bin/chmod")
            .args(["+a", grant])
            .arg(fixture.output())
            .output()
            .unwrap();
        assert!(
            granted.status.success(),
            "{}",
            String::from_utf8_lossy(&granted.stderr)
        );
        let inspected = std::cell::Cell::new(false);
        let report = extract_impl(
            &fixture.snapshot(),
            &ExtractionSelection::All,
            &fixture.output(),
            &options(ConflictChoice::Replace, ConflictChoice::Merge),
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
            Some(&|stage| {
                if let TestStage::BeforeReplace(_) = stage {
                    if staged_in_destination {
                        let staged = staged_replacement(&fixture.output());
                        let listing = Command::new("/bin/ls")
                            .arg("-lde")
                            .arg(staged.parent().unwrap())
                            .output()?;
                        assert!(listing.status.success());
                        assert_eq!(String::from_utf8_lossy(&listing.stdout).lines().count(), 1);
                    } else {
                        assert_no_temporary_files(&fixture.output());
                    }
                    inspected.set(true);
                }
                Ok(())
            }),
        )
        .unwrap();
        assert!(inspected.get(), "{grant}");
        let report = completed(report);
        assert_eq!(report.files_written, 1);
        assert_eq!(fs::read(destination).unwrap(), b"replacement");
        assert_no_temporary_files(&fixture.output());
        assert!(report.warnings.is_empty(), "{grant}: {:?}", report.warnings);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn staged_outputs_match_darwin_child_acl_inheritance() {
    use std::process::Command;

    let fixture = Fixture::new(&[
        Entry::file("target", b"replacement"),
        Entry {
            extra: extended_time(1_600_000_000),
            ..Entry::directory("folder/")
        },
        Entry::file("folder/file", b"contents"),
    ]);
    let root = fixture.existing_root();
    let target = fixture.existing("target", b"old destination");
    for ace in [
        "everyone deny execute,file_inherit,only_inherit",
        "everyone allow read,readattr,file_inherit,directory_inherit,only_inherit",
        "everyone allow readextattr,file_inherit,directory_inherit,limit_inherit,only_inherit",
        "everyone allow readsecurity,directory_inherit,only_inherit",
        "everyone allow readattr",
    ] {
        let command = Command::new("/bin/chmod")
            .args(["+a", ace])
            .arg(&root)
            .output()
            .unwrap();
        assert!(
            command.status.success(),
            "{ace}: {}",
            String::from_utf8_lossy(&command.stderr)
        );
    }
    let reference_file = root.join("reference-file");
    fs::write(&reference_file, b"").unwrap();
    let reference_dir = root.join("reference-directory");
    fs::create_dir(&reference_dir).unwrap();
    fs::write(reference_dir.join("file"), b"").unwrap();

    fn entries_at(path: &Path) -> Vec<String> {
        let listing = Command::new("/bin/ls")
            .arg("-lde")
            .arg(path)
            .output()
            .unwrap();
        assert!(listing.status.success());
        String::from_utf8(listing.stdout)
            .unwrap()
            .lines()
            .skip(1)
            .map(str::to_owned)
            .collect()
    }
    let options = ExtractionOptions {
        preserve_metadata: true,
        ..options(ConflictChoice::Replace, ConflictChoice::Merge)
    };
    let report = completed(fixture.extract_with(&options).unwrap());
    assert_eq!(report.files_written, 2);
    let exported = root.join("exported-file");
    let snapshot = fixture.snapshot();
    let mut warnings = Vec::new();
    export_entry(
        &snapshot,
        0,
        &inventory_view_revision(&snapshot),
        &exported,
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut warnings,
    )
    .unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(fs::read(&exported).unwrap(), b"replacement");
    for (placed, direct) in [
        (exported, reference_file.clone()),
        (target.clone(), reference_file),
        (root.join("folder"), reference_dir.clone()),
        (root.join("folder/file"), reference_dir.join("file")),
    ] {
        let expected = entries_at(&direct);
        assert!(!expected.is_empty(), "reference ACL {direct:?}");
        assert_eq!(entries_at(&placed), expected, "{placed:?}");
    }
    assert_eq!(fs::read(target).unwrap(), b"replacement");
}

#[cfg(target_os = "macos")]
#[test]
fn staged_directory_receives_an_inherited_deny_delete_after_publication() {
    use std::process::Command;

    let fixture = Fixture::new(&[Entry {
        extra: extended_time(1_600_000_000),
        ..Entry::directory("folder/")
    }]);
    let parent = fixture.existing_root();
    let rule = Command::new("/bin/chmod")
        .args(["+a", "everyone deny delete,directory_inherit,only_inherit"])
        .arg(&parent)
        .output()
        .unwrap();
    assert!(
        rule.status.success(),
        "{}",
        String::from_utf8_lossy(&rule.stderr)
    );
    let direct = parent.join("direct");
    fs::create_dir(&direct).unwrap();
    assert_eq!(
        fs::remove_dir(&direct).unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    let report = fixture
        .extract_with(&ExtractionOptions {
            preserve_metadata: true,
            ..options(ConflictChoice::Stop, ConflictChoice::Merge)
        })
        .unwrap();
    let output = parent.join("folder");
    let removal = fs::remove_dir(&output);
    // Remove the test-only ACLs so the fixture can clean itself up even if
    // the production path failed and retained its staged directory.
    for path in [direct, output] {
        if let Ok(directory) = Dir::open_ambient_dir(path, ambient_authority()) {
            arcforge_platform_fs::clear_staging_acl(&directory).unwrap();
        }
    }
    for entry in fs::read_dir(&parent).unwrap() {
        let entry = entry.unwrap();
        let staged = entry.path().join("output");
        if entry
            .file_name()
            .to_string_lossy()
            .starts_with(".arcforge-folder-")
            && let Ok(directory) = Dir::open_ambient_dir(staged, ambient_authority())
        {
            arcforge_platform_fs::clear_staging_acl(&directory).unwrap();
        }
    }
    let report = completed(report);
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert_eq!(removal.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
}

#[cfg(target_os = "macos")]
#[test]
fn staged_directory_accepts_children_and_restores_metadata_with_a_deny_list_acl() {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    let fixture = Fixture::new(&[
        Entry {
            mode: 0o40750,
            extra: extended_time(1_600_000_000),
            ..Entry::directory("folder/")
        },
        Entry::file("folder/child", b"verified contents"),
    ]);
    let root = fixture.existing_root();
    let rule = Command::new("/bin/chmod")
        .args(["+a", "everyone deny list,directory_inherit,only_inherit"])
        .arg(&root)
        .output()
        .unwrap();
    assert!(rule.status.success(), "{:?}", rule.stderr);
    let direct = root.join("direct");
    let placed = root.join("folder");
    fs::create_dir(&direct).unwrap();
    let direct_list = fs::read_dir(&direct).err().map(|error| error.kind());
    fs::write(direct.join("child"), b"ordinary creation").unwrap();
    let report = fixture.extract_with(&ExtractionOptions {
        preserve_metadata: true,
        ..options(ConflictChoice::Stop, ConflictChoice::Merge)
    });
    let placed_list = fs::read_dir(&placed).err().map(|error| error.kind());

    // Drop the test-only ACL before deleting these fixtures, including when
    // extraction failed after publishing the directory.
    for path in [&direct, &placed] {
        if path.exists() {
            let result = Command::new("/bin/chmod")
                .arg("-N")
                .arg(path)
                .output()
                .unwrap();
            assert!(result.status.success(), "{:?}", result.stderr);
        }
    }
    assert_eq!(direct_list, Some(io::ErrorKind::PermissionDenied));
    assert_eq!(placed_list, direct_list);
    let report = completed(report.unwrap());
    assert_eq!(report.files_written, 1);
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert_eq!(
        fs::read(placed.join("child")).unwrap(),
        b"verified contents"
    );
    let metadata = fs::metadata(placed).unwrap();
    assert_eq!(metadata.permissions().mode() & 0o777, 0o750);
    assert_eq!(
        metadata.modified().unwrap(),
        std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000)
    );
}

#[cfg(target_os = "macos")]
#[test]
fn darwin_directory_acl_success_keeps_the_masked_mode() {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

    let fixture = Fixture::new(&[Entry {
        mode: 0o40750,
        ..Entry::directory("folder/")
    }]);
    let root = fixture.existing_root();
    let rule = std::process::Command::new("/bin/chmod")
        .args([
            "+a",
            "everyone allow readattr,directory_inherit,only_inherit",
        ])
        .arg(&root)
        .output()
        .unwrap();
    assert!(
        rule.status.success(),
        "{}",
        String::from_utf8_lossy(&rule.stderr)
    );
    fs::DirBuilder::new()
        .mode(0o750)
        .create(root.join("direct"))
        .unwrap();
    let report = completed(
        fixture
            .extract_with(&options(ConflictChoice::Stop, ConflictChoice::Stop))
            .unwrap(),
    );
    assert_eq!(report.directories_created, 1);
    let mode = |name| fs::metadata(root.join(name)).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode("folder"), mode("direct"));
}

#[cfg(target_os = "macos")]
#[test]
fn darwin_directory_acl_failure_stops_before_writing_children() {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    let fixture = Fixture::new(&[
        Entry {
            extra: extended_time(1_600_000_000),
            ..Entry::directory("folder/")
        },
        Entry::file("folder/file", b"contents"),
    ]);
    let root = fixture.existing_root();
    let existing = fixture.existing("folder/keep", b"existing output");
    let source_marked = marks::set(&fixture.archive());
    let rule = Command::new("/bin/chmod")
        .args([
            "+a",
            "everyone allow readattr,directory_inherit,only_inherit",
        ])
        .arg(&root)
        .output()
        .unwrap();
    assert!(
        rule.status.success(),
        "{}",
        String::from_utf8_lossy(&rule.stderr)
    );

    FAIL_PUBLISHED_DIRECTORY_ACL.set(true);
    let report = fixture
        .extract_with(&ExtractionOptions {
            preserve_metadata: true,
            ..options(ConflictChoice::Stop, ConflictChoice::KeepBoth)
        })
        .unwrap();
    assert_eq!(report.status, ExtractionStatus::Failed);
    assert_eq!(report.directories_created, 1);
    assert_eq!(report.files_written, 0);
    assert_eq!(report.kept_both.len(), 1);
    assert_eq!(report.kept_both[0].path, "folder");
    assert_eq!(fs::read(existing).unwrap(), b"existing output");
    let error = report.error.unwrap().to_string();
    assert!(error.contains("fixture ACL write failure"), "{error}");
    assert!(error.contains(&report.kept_both[0].written), "{error}");
    let folder = root.join(&report.kept_both[0].written);
    assert_eq!(
        fs::metadata(&folder).unwrap().permissions().mode() & 0o077,
        0
    );
    if source_marked {
        assert_eq!(report.download_mark, DownloadMarkOutcome::Kept);
        assert_eq!(marks::get(&folder).as_deref(), Some(marks::VALUE));
    }
    assert_eq!(fs::read_dir(folder).unwrap().count(), 0);
    assert_eq!(fs::read_dir(root).unwrap().count(), 2);
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
}

#[cfg(target_os = "macos")]
#[test]
fn rejected_darwin_replacement_discards_a_staged_deny_delete_file() {
    use std::process::Command;

    let fixture = Fixture::new(&[Entry::file("target", b"new payload")]);
    let target = fixture.existing("target", b"old payload");
    let rule = Command::new("/bin/chmod")
        .args(["+a", "everyone deny delete,file_inherit,only_inherit"])
        .arg(fixture.output())
        .output()
        .unwrap();
    assert!(
        rule.status.success(),
        "{}",
        String::from_utf8_lossy(&rule.stderr)
    );
    let report = fixture
        .extract_with(&options(ConflictChoice::Replace, ConflictChoice::Merge))
        .unwrap();
    assert_eq!(report.status, ExtractionStatus::Failed);
    assert!(report.replaced.is_empty());
    assert_eq!(fs::read(target).unwrap(), b"old payload");
    assert_no_temporary_files(&fixture.output());
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
}

#[test]
fn detailed_preview_lists_new_descendants_inside_the_renamed_parent() {
    let fixture = Fixture::new(&[
        Entry::file("docs/sub/one.txt", b"new"),
        Entry::file("docs/two.txt", b"second"),
        Entry::file("top.txt", b"top"),
        Entry::file("leave.txt", b"unused"),
    ]);
    fixture.existing("docs/other.txt", b"untouched");
    fixture.existing("leave.txt", b"existing");
    let mut both = options(ConflictChoice::Skip, ConflictChoice::KeepBoth);
    let ordinary = fixture.preview(&both);
    assert!(ordinary.creations.is_empty());
    both.list_outputs = true;
    let review = fixture.preview(&both);
    let renamed = keep_both_name("docs", 2, true);
    let mut paths: Vec<_> = review
        .creations
        .iter()
        .map(|row| (row.path.clone(), row.directory, row.entry_id))
        .collect();
    paths.sort();
    assert_eq!(review.created, 4);
    assert_eq!(
        paths,
        [
            (format!("{renamed}/sub"), true, None),
            (format!("{renamed}/sub/one.txt"), false, Some(0)),
            (format!("{renamed}/two.txt"), false, Some(1)),
            ("top.txt".into(), false, Some(2)),
        ]
    );
    assert_eq!(review.items, ordinary.items);
    // Each open gets a different snapshot ID.
    let public = |preview: &ExtractionPreview| {
        let mut fields = serde_json::to_value(preview).unwrap();
        fields.as_object_mut().unwrap().remove("snapshot_id");
        fields
    };
    assert_eq!(public(&review), public(&ordinary));
    assert!(!fixture.existing_root().join(&renamed).exists());
    completed(fixture.extract_with(&both).unwrap());
    for (path, directory, _) in paths {
        let target = fixture.existing_root().join(path);
        assert!(target.exists());
        assert_eq!(target.is_dir(), directory);
    }
    assert_eq!(
        fs::read(fixture.existing_root().join("leave.txt")).unwrap(),
        b"existing"
    );
}

#[test]
fn keep_both_writes_the_next_free_name_like_the_file_manager() {
    let fixture = Fixture::new(&[
        Entry::file("a.txt", b"new"),
        Entry::file("docs/b.txt", b"b"),
    ]);
    fixture.existing("a.txt", b"old");
    fixture.existing(&keep_both("a.txt", 2), b"older");
    fixture.existing("docs/other.txt", b"other");
    let both = options(ConflictChoice::KeepBoth, ConflictChoice::KeepBoth);
    let preview = fixture.preview(&both);
    assert_eq!(
        action(&preview, "a.txt"),
        OutputAction::KeepBoth {
            written: keep_both("a.txt", 3)
        }
    );
    let folder = keep_both_name("docs", 2, true);
    assert_eq!(
        action(&preview, "docs"),
        OutputAction::KeepBoth {
            written: folder.clone()
        }
    );

    let report = completed(fixture.extract_with(&both).unwrap());
    let output = fixture.output();
    assert_eq!(fs::read(output.join("a.txt")).unwrap(), b"old");
    assert_eq!(
        fs::read(output.join(keep_both("a.txt", 2))).unwrap(),
        b"older"
    );
    assert_eq!(
        fs::read(output.join(keep_both("a.txt", 3))).unwrap(),
        b"new"
    );
    assert_eq!(fs::read(output.join(&folder).join("b.txt")).unwrap(), b"b");
    assert!(!output.join("docs/b.txt").exists());
    let written: Vec<_> = report
        .kept_both
        .iter()
        .map(|item| (item.path.as_str(), item.written.as_str()))
        .collect();
    assert_eq!(
        written,
        [
            ("a.txt", keep_both("a.txt", 3).as_str()),
            ("docs", folder.as_str()),
        ]
    );
}

#[test]
fn keep_newer_replaces_older_files_and_skips_when_the_time_is_unclear() {
    let now: i64 = 1_790_000_000;
    let day = 86_400;
    let fixture = Fixture::new(&[
        Entry {
            extra: extended_time(now as u32),
            ..Entry::file("newer.txt", b"archive")
        },
        Entry {
            extra: extended_time(now as u32),
            ..Entry::file("older.txt", b"archive")
        },
        Entry {
            dos: dos_fields(now + 2 * day),
            ..Entry::file("dos-newer.txt", b"archive")
        },
        Entry {
            dos: dos_fields(now),
            ..Entry::file("dos-close.txt", b"archive")
        },
        Entry::file("no-time.txt", b"archive"),
    ]);
    for (name, modified) in [
        ("newer.txt", now - 100),
        ("older.txt", now + 100),
        ("dos-newer.txt", now),
        ("dos-close.txt", now),
        ("no-time.txt", now),
    ] {
        set_modified(&fixture.existing(name, b"disk"), modified);
    }
    let newer = options(ConflictChoice::KeepNewer, ConflictChoice::Merge);
    let preview = fixture.preview(&newer);
    let skip = |reason| OutputAction::Skip { reason };
    assert_eq!(action(&preview, "newer.txt"), OutputAction::Replace);
    assert_eq!(action(&preview, "older.txt"), skip(SkipReason::NotNewer));
    assert_eq!(action(&preview, "dos-newer.txt"), OutputAction::Replace);
    assert_eq!(
        action(&preview, "dos-close.txt"),
        skip(SkipReason::TimeUnknown)
    );
    assert_eq!(
        action(&preview, "no-time.txt"),
        skip(SkipReason::TimeUnknown)
    );

    let report = completed(fixture.extract_with(&newer).unwrap());
    let read = |name: &str| fs::read(fixture.output().join(name)).unwrap();
    assert_eq!(read("newer.txt"), b"archive");
    assert_eq!(read("dos-newer.txt"), b"archive");
    for name in ["older.txt", "dos-close.txt", "no-time.txt"] {
        assert_eq!(read(name), b"disk", "{name}");
    }
    assert_eq!(report.replaced.len(), 2);
    assert_eq!(report.skipped.len(), 3);
    assert_eq!(report.completed_entries.len(), 5);
}

#[test]
fn skipping_a_folder_skips_everything_inside_it() {
    let fixture = Fixture::new(&[
        Entry::file("docs/a.txt", b"a"),
        Entry::file("docs/sub/b.txt", b"b"),
        Entry::file("top.txt", b"top"),
    ]);
    fixture.existing("docs/keep.txt", b"keep");
    let skip = options(ConflictChoice::Stop, ConflictChoice::Skip);
    let preview = fixture.preview(&skip);
    assert_eq!(
        action(&preview, "docs"),
        OutputAction::Skip {
            reason: SkipReason::Chosen
        }
    );
    for path in ["docs/a.txt", "docs/sub", "docs/sub/b.txt"] {
        assert_eq!(
            action(&preview, path),
            OutputAction::Skip {
                reason: SkipReason::InSkippedFolder
            },
            "{path}"
        );
    }
    let report = completed(fixture.extract_with(&skip).unwrap());
    assert_eq!(report.files_written, 1);
    assert!(!fixture.output().join("docs/a.txt").exists());
    assert!(!fixture.output().join("docs/sub").exists());
    let skipped: Vec<_> = report
        .skipped
        .iter()
        .map(|item| item.path.as_str())
        .collect();
    assert_eq!(
        skipped,
        ["docs", "docs/a.txt", "docs/sub", "docs/sub/b.txt"]
    );
    assert_eq!(report.completed_entries.len(), 3);
}

#[test]
fn a_folder_is_never_replaced_by_a_file() {
    let fixture = Fixture::new(&[Entry::file("a.txt", b"new")]);
    fs::create_dir_all(fixture.existing_root().join("a.txt")).unwrap();
    fixture.existing("a.txt/inside", b"keep");
    for files in [ConflictChoice::Replace, ConflictChoice::KeepNewer] {
        let choice = options(files, ConflictChoice::Merge);
        assert_eq!(
            action(&fixture.preview(&choice), "a.txt"),
            OutputAction::Blocked {
                reason: BlockReason::FolderInTheWay
            }
        );
        assert!(matches!(
            fixture.extract_with(&choice),
            Err(ArchiveError::OutputConflicts { count: 1, .. })
        ));
        assert_eq!(
            fs::read(fixture.output().join("a.txt/inside")).unwrap(),
            b"keep"
        );
    }
}

#[test]
fn per_path_choices_override_the_defaults_and_must_name_an_output() {
    let fixture = Fixture::new(&[
        Entry::file("a.txt", b"new a"),
        Entry::file("b.txt", b"new b"),
        Entry::file("docs/c.txt", b"c"),
    ]);
    fixture.existing("a.txt", b"old a");
    fixture.existing("b.txt", b"old b");
    let mut choice = options(ConflictChoice::Skip, ConflictChoice::Merge);
    choice
        .choices
        .insert("a.txt".into(), ConflictChoice::Replace);
    let report = completed(fixture.extract_with(&choice).unwrap());
    assert_eq!(fs::read(fixture.output().join("a.txt")).unwrap(), b"new a");
    assert_eq!(fs::read(fixture.output().join("b.txt")).unwrap(), b"old b");
    assert_eq!(report.replaced.len(), 1);

    for (path, action) in [
        ("missing.txt", ConflictChoice::Replace),
        ("docs", ConflictChoice::Replace),
        ("docs/c.txt", ConflictChoice::Merge),
    ] {
        let mut choice = options(ConflictChoice::Skip, ConflictChoice::Merge);
        choice.choices.insert(path.into(), action);
        assert!(
            matches!(
                fixture.extract_with(&choice),
                Err(ArchiveError::Unsupported(_))
            ),
            "{path} {action:?}"
        );
    }
    for (files, folders) in [
        (ConflictChoice::Merge, ConflictChoice::Merge),
        (ConflictChoice::Stop, ConflictChoice::Replace),
        (ConflictChoice::Stop, ConflictChoice::KeepNewer),
    ] {
        assert!(matches!(
            fixture.extract_with(&options(files, folders)),
            Err(ArchiveError::Unsupported(_))
        ));
    }
}

#[test]
fn a_path_created_after_the_check_is_decided_again() {
    let fixture = Fixture::new(&[Entry::file("a.txt", b"a"), Entry::file("b.txt", b"new")]);
    let racer = fixture.existing_root().join("b.txt");
    let report = extract_impl(
        &fixture.snapshot(),
        &ExtractionSelection::All,
        &fixture.output(),
        &options(ConflictChoice::Stop, ConflictChoice::Merge),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
        Some(&|stage| {
            if stage == TestStage::BeforeEntry(1) {
                fs::write(&racer, b"racer").unwrap();
            }
            Ok(())
        }),
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Failed);
    assert_eq!(
        report.error,
        Some(ArchiveError::OutputConflicts {
            count: 1,
            paths: vec!["b.txt".into()]
        })
    );
    assert!(report.incomplete.is_none());
    assert_eq!(fs::read(&racer).unwrap(), b"racer");
    assert_eq!(fs::read(fixture.output().join("a.txt")).unwrap(), b"a");
}

#[test]
fn the_destination_must_be_an_existing_folder() {
    let fixture = Fixture::new(&[Entry::file("a.txt", b"a")]);
    let defaults = options(ConflictChoice::Stop, ConflictChoice::Merge);
    let missing = fixture.0.join("missing");
    let file = fixture.0.join("file");
    fs::write(&file, b"keep").unwrap();
    for destination in [&missing, &file] {
        let result = extract_archive_with(
            &fixture.snapshot(),
            &ExtractionSelection::All,
            destination,
            &defaults,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        );
        assert!(
            matches!(result, Err(ArchiveError::InvalidDestination(_))),
            "{result:?}"
        );
    }
    assert!(!missing.exists());
    assert_eq!(fs::read(&file).unwrap(), b"keep");
}

#[test]
fn flat_extraction_leaves_out_folders_and_resolves_equal_names() {
    let fixture = Fixture::new(&[
        Entry::directory("empty/"),
        Entry::file("x/a.txt", b"first"),
        Entry::file("y/a.txt", b"second"),
    ]);
    let flat = |files| ExtractionOptions {
        flatten: true,
        files,
        ..ExtractionOptions::default()
    };
    let strict = |files| ExtractionOptions {
        names: NameChoice::Stop,
        ..flat(files)
    };
    assert!(matches!(
        fixture.extract_with(&strict(ConflictChoice::Stop)),
        Err(ArchiveError::PathCollision { .. })
    ));
    assert!(!fixture.output().exists());

    // Keep Both chooses the names of the file manager here.
    let report = completed(
        fixture
            .extract_with(&strict(ConflictChoice::KeepBoth))
            .unwrap(),
    );
    let names: BTreeSet<_> = fs::read_dir(fixture.output())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        names,
        BTreeSet::from(["a.txt".into(), keep_both("a.txt", 2)])
    );
    assert_eq!(fs::read(fixture.output().join("a.txt")).unwrap(), b"first");
    assert_eq!(report.directories_created, 0);
    assert_eq!(report.skipped.len(), 1);
    assert_eq!(report.skipped[0].reason, SkipReason::Layout);
    fs::remove_dir_all(fixture.output()).unwrap();

    let report = completed(fixture.extract_with(&flat(ConflictChoice::Skip)).unwrap());
    assert_eq!(report.files_written, 1);
    assert_eq!(
        report
            .skipped
            .iter()
            .map(|item| item.reason)
            .collect::<Vec<_>>(),
        [SkipReason::Layout, SkipReason::Duplicate]
    );
    // Entries the layout leaves out are reported as skipped, not planned.
    assert_eq!(report.entries_planned, 1);
    assert_eq!(report.completed_entries.len(), 1);
}

#[test]
fn empty_folders_can_be_left_out() {
    let fixture = Fixture::new(&[
        Entry::directory("empty/"),
        Entry::directory("docs/"),
        Entry::file("docs/a.txt", b"a"),
        Entry::directory("docs/sub/"),
        Entry::directory("docs/sub/deeper/"),
    ]);
    let report = completed(
        fixture
            .extract_with(&ExtractionOptions {
                skip_empty_folders: true,
                ..ExtractionOptions::default()
            })
            .unwrap(),
    );
    assert_eq!(fs::read(fixture.output().join("docs/a.txt")).unwrap(), b"a");
    assert!(!fixture.output().join("empty").exists());
    assert!(!fixture.output().join("docs/sub").exists());
    let skipped: BTreeSet<_> = report
        .skipped
        .iter()
        .map(|item| item.path.as_str())
        .collect();
    assert_eq!(
        skipped,
        BTreeSet::from(["empty", "docs/sub", "docs/sub/deeper"])
    );
    assert_eq!(report.completed_entries.len(), 2);
}

#[cfg(unix)]
#[test]
fn links_in_the_destination_are_replaced_or_refused_but_never_followed() {
    use std::os::unix::fs::symlink;
    let fixture = Fixture::new(&[
        Entry::file("a.txt", b"new"),
        Entry::file("docs/c.txt", b"c"),
    ]);
    let outside = fixture.0.join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("target.txt"), b"outside").unwrap();
    symlink(
        outside.join("target.txt"),
        fixture.existing_root().join("a.txt"),
    )
    .unwrap();
    symlink(&outside, fixture.existing_root().join("docs")).unwrap();

    // Merge does not enter a linked folder.
    let merge = options(ConflictChoice::Replace, ConflictChoice::Merge);
    assert_eq!(
        action(&fixture.preview(&merge), "docs"),
        OutputAction::Blocked {
            reason: BlockReason::NotAFolder
        }
    );
    assert!(matches!(
        fixture.extract_with(&merge),
        Err(ArchiveError::OutputConflicts { count: 1, .. })
    ));

    // Replace swaps the link itself; Keep Both makes a real folder beside it.
    let report = completed(
        fixture
            .extract_with(&options(ConflictChoice::Replace, ConflictChoice::KeepBoth))
            .unwrap(),
    );
    let link = fixture.output().join("a.txt");
    assert!(fs::symlink_metadata(&link).unwrap().file_type().is_file());
    assert_eq!(fs::read(&link).unwrap(), b"new");
    let folder = keep_both_name("docs", 2, true);
    assert_eq!(
        fs::read(fixture.output().join(folder).join("c.txt")).unwrap(),
        b"c"
    );
    assert_eq!(fs::read(outside.join("target.txt")).unwrap(), b"outside");
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);
    assert_eq!(report.replaced.len(), 1);
}

#[cfg(windows)]
#[test]
fn a_junction_in_the_destination_is_never_entered() {
    let fixture = Fixture::new(&[Entry::file("docs/c.txt", b"c"), Entry::file("a.txt", b"a")]);
    let outside = fixture.0.join("outside");
    fs::create_dir(&outside).unwrap();
    let status = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(fixture.existing_root().join("docs"))
        .arg(&outside)
        .status()
        .unwrap();
    assert!(status.success());
    let status = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(fixture.existing_root().join("a.txt"))
        .arg(&outside)
        .status()
        .unwrap();
    assert!(status.success());
    let merge = options(ConflictChoice::Replace, ConflictChoice::Merge);
    let preview = fixture.preview(&merge);
    assert_eq!(
        action(&preview, "docs"),
        OutputAction::Blocked {
            reason: BlockReason::NotAFolder
        }
    );
    assert!(fixture.extract_with(&merge).is_err());
    // A file never replaces a junction either: the rename fails or the
    // junction is replaced, but nothing is written through it.
    let _ = fixture.extract_with(&options(ConflictChoice::Replace, ConflictChoice::Skip));
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
}

#[test]
fn the_archive_being_extracted_is_never_replaced() {
    // Newer than the hard link's real modification time, so Keep Newer
    // would replace it if it were not the source.
    let fixture = Fixture::new(&[
        Entry::file("source.zip", b"inner"),
        Entry {
            extra: extended_time(2_100_000_000),
            ..Entry::file("alias.zip", b"inner")
        },
        Entry::file("z.txt", b"z"),
    ]);
    let source = fs::read(fixture.archive()).unwrap();
    #[cfg(unix)]
    fs::hard_link(fixture.archive(), fixture.0.join("alias.zip")).unwrap();
    #[cfg(not(unix))]
    fs::write(fixture.0.join("alias.zip"), b"not the source").unwrap();
    let extract = |files| {
        extract_archive_with(
            &fixture.snapshot(),
            &ExtractionSelection::All,
            &fixture.0,
            &options(files, ConflictChoice::Merge),
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
    };
    let preview = preview_extraction(
        &fixture.snapshot(),
        &ExtractionSelection::All,
        &fixture.0,
        &options(ConflictChoice::KeepNewer, ConflictChoice::Merge),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let blocked = OutputAction::Blocked {
        reason: BlockReason::SourceArchive,
    };
    // With Stop the archive is reported as itself, not as a file that
    // Replace could resolve.
    let asking = preview_extraction(
        &fixture.snapshot(),
        &ExtractionSelection::All,
        &fixture.0,
        &options(ConflictChoice::Stop, ConflictChoice::Merge),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(action(&asking, "source.zip"), blocked);
    if cfg!(unix) {
        assert_eq!(action(&asking, "alias.zip"), blocked);
    }
    // Keep Newer falls back to the MS-DOS window for source.zip, whose time
    // is unknown, so only the newer alias would be replaced.
    assert_eq!(
        action(&preview, "source.zip"),
        OutputAction::Skip {
            reason: SkipReason::TimeUnknown
        }
    );
    if cfg!(unix) {
        assert_eq!(action(&preview, "alias.zip"), blocked);
    }
    for files in [ConflictChoice::Replace, ConflictChoice::KeepNewer] {
        let result = extract(files);
        if files == ConflictChoice::Replace || cfg!(unix) {
            assert!(
                matches!(result, Err(ArchiveError::OutputConflicts { .. })),
                "{files:?} {result:?}"
            );
            assert!(!fixture.0.join("z.txt").exists());
        }
        assert_eq!(fs::read(fixture.archive()).unwrap(), source);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_reviewed_replacement_detects_a_new_owner_while_staging_the_copy() {
    let fixture = Fixture::new(&[Entry::file("a.txt", b"archive")]);
    let target = fixture.existing("a.txt", b"disk");
    let mut chosen = options(ConflictChoice::Replace, ConflictChoice::Merge);
    let preview = fixture.preview(&chosen);
    let row = &preview.items[0];
    std::sync::Arc::make_mut(&mut chosen.reviewed_targets)
        .insert(row.path.clone(), (row.entry_id, row.observed.unwrap()));
    let result = extract_impl(
        &fixture.snapshot(),
        &ExtractionSelection::All,
        &fixture.output(),
        &chosen,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
        Some(&|stage| {
            if let TestStage::BeforeReplace(_) = stage {
                fs::write(&target, b"other editor").unwrap();
            }
            Ok(())
        }),
    );
    assert_eq!(fs::read(&target).unwrap(), b"other editor");
    let report = result.unwrap();
    assert_eq!(report.status, ExtractionStatus::Failed);
    assert!(report.replaced.is_empty());
    assert_eq!(report.files_written, 0);
    assert_no_temporary_files(&fixture.output());
}

#[cfg(target_os = "macos")]
#[test]
fn a_reviewed_link_cannot_replace_a_file_changed_after_preflight() {
    let fixture = Fixture::new(&[
        Entry::file("file", b"bytes"),
        Entry {
            mode: 0o120777,
            ..Entry::file("shortcut", b"file")
        },
    ]);
    let target = fixture.existing("shortcut", b"disk");
    let mut chosen = options(ConflictChoice::Replace, ConflictChoice::Merge);
    let preview = fixture.preview(&chosen);
    let row = preview
        .items
        .iter()
        .find(|row| row.path == "shortcut")
        .unwrap();
    assert_eq!(row.action, OutputAction::Replace);
    std::sync::Arc::make_mut(&mut chosen.reviewed_targets)
        .insert(row.path.clone(), (row.entry_id, row.observed.unwrap()));
    let report = extract_impl(
        &fixture.snapshot(),
        &ExtractionSelection::All,
        &fixture.output(),
        &chosen,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
        Some(&|stage| {
            if let TestStage::DestinationOpened = stage {
                fs::write(&target, b"other editor")?;
            }
            Ok(())
        }),
    )
    .unwrap();
    assert!(target.symlink_metadata().unwrap().is_file());
    assert_eq!(fs::read(&target).unwrap(), b"other editor");
    assert_eq!(report.links_created, 0);
    assert!(report.replaced.is_empty());
    assert_no_temporary_files(&fixture.output());
}

#[test]
fn keep_newer_keeps_a_file_that_became_newer_during_the_copy() {
    let now: i64 = 1_790_000_000;
    let fixture = Fixture::new(&[Entry {
        extra: extended_time(now as u32),
        ..Entry::file("a.txt", b"archive")
    }]);
    let existing = fixture.existing("a.txt", b"disk");
    set_modified(&existing, now - 100);
    let report = extract_impl(
        &fixture.snapshot(),
        &ExtractionSelection::All,
        &fixture.output(),
        &options(ConflictChoice::KeepNewer, ConflictChoice::Merge),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
        Some(&|stage| {
            if let TestStage::BeforeReplace(_) = stage {
                fs::write(&existing, b"user edit").unwrap();
                set_modified(&existing, now + 100);
            }
            Ok(())
        }),
    )
    .unwrap();
    let report = completed(report);
    assert_eq!(fs::read(&existing).unwrap(), b"user edit");
    assert!(report.replaced.is_empty());
    assert_eq!(report.files_written, 0);
    assert_eq!(report.skipped.len(), 1);
    assert_eq!(report.skipped[0].reason, SkipReason::NotNewer);
    assert_eq!(report.completed_entries, [0]);
    assert_no_temporary_files(&fixture.output());
}

#[test]
fn an_extended_timestamp_with_the_high_bit_set_is_not_trusted() {
    let fixture = Fixture::new(&[Entry {
        extra: extended_time(0xffff_ff00),
        ..Entry::file("a.txt", b"archive")
    }]);
    let existing = fixture.existing("a.txt", b"disk");
    set_modified(&existing, 1_790_000_000);
    let newer = options(ConflictChoice::KeepNewer, ConflictChoice::Merge);
    assert_eq!(
        action(&fixture.preview(&newer), "a.txt"),
        OutputAction::Skip {
            reason: SkipReason::TimeUnknown
        }
    );
    completed(fixture.extract_with(&newer).unwrap());
    assert_eq!(fs::read(&existing).unwrap(), b"disk");
}

#[test]
fn a_mark_set_by_path_gets_the_staged_copy_below_the_destination() {
    let fixture = Fixture::new(&[]);
    fixture.existing("sub/a.txt", b"old");
    let root = fixture.existing_root();
    let homes = StageHomes::new(&root);
    let dir = Dir::open_ambient_dir(root.join("sub"), ambient_authority()).unwrap();
    assert_eq!(
        WriteKind::New.marked_path("sub", "a.txt").as_deref(),
        Some("sub/a.txt")
    );
    let (stage, file) =
        ReplacementStage::new(&dir, &homes.absolute("sub"), &homes, (false, 0o600)).unwrap();
    let how = WriteKind::Replace {
        stage,
        choice: ConflictChoice::Replace,
        time: ModifiedTime::default(),
    };
    let marked = how.marked_path("sub", "a.txt");
    // Unix stages a replacement outside the destination and marks it
    // through the open file.
    assert_eq!(marked.is_none(), cfg!(unix), "{marked:?}");
    // Windows marks by path: a path below the root, never one that starts
    // again at a drive or the file system's root.
    if let Some(relative) = marked {
        let leaf = relative.strip_prefix("sub/").expect(&relative);
        assert!(leaf.starts_with(".arcforge-extract-"), "{relative}");
        assert!(!leaf.contains(['/', '\\', ':']), "{relative}");
        assert!(root.join("sub").join(leaf).is_file(), "{relative}");
    }
    let WriteKind::Replace { stage, .. } = &how else {
        unreachable!();
    };
    let mut warnings = Vec::new();
    finish_replacement_stage(stage, &dir, &file, true, &mut warnings);
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn a_replacement_from_a_marked_archive_is_marked() {
    let fixture = Fixture::new(&[Entry::file("folder/top.txt", b"new")]);
    if !marks::set(&fixture.archive()) {
        eprintln!("skipped: no download mark on this system or temporary file system");
        return;
    }
    let existing = fixture.existing("folder/top.txt", b"old");
    let replace = options(ConflictChoice::Replace, ConflictChoice::Merge);
    let report = completed(fixture.extract_with(&replace).unwrap());
    assert_eq!(report.replaced.len(), 1, "{report:?}");
    assert_eq!(report.download_mark, DownloadMarkOutcome::Kept);
    assert_eq!(fs::read(&existing).unwrap(), b"new");
    assert_eq!(marks::get(&existing).as_deref(), Some(marks::VALUE));
}

/// A destination typed with forward slashes, such as `C:/Users/me/dest`,
/// once sent the mark of a replacement to a drive-relative path.
#[cfg(windows)]
#[test]
fn a_marked_replacement_works_in_a_destination_written_with_forward_slashes() {
    let fixture = Fixture::new(&[Entry::file("folder/top.txt", b"new")]);
    if !marks::set(&fixture.archive()) {
        eprintln!("skipped: the temporary file system has no streams");
        return;
    }
    let existing = fixture.existing("folder/top.txt", b"old");
    let typed = fixture.existing_root().to_string_lossy().replace('\\', "/");
    assert!(typed.contains(":/"), "{typed}");
    let report = extract_archive_with(
        &fixture.snapshot(),
        &ExtractionSelection::All,
        Path::new(&typed),
        &options(ConflictChoice::Replace, ConflictChoice::Merge),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    let report = completed(report);
    assert_eq!(report.replaced.len(), 1, "{report:?}");
    assert_eq!(fs::read(&existing).unwrap(), b"new");
    assert_eq!(marks::get(&existing).as_deref(), Some(marks::VALUE));
}

/// A later run removes a folder that looks like a stage a crash left, so an
/// archive must not be able to write one.
#[test]
fn an_archive_cannot_write_a_folder_named_like_a_stage() {
    let random = "0123456789abcdef0123456789abcdef";
    let stage = format!(".arcforge-extract-{random}");
    let (folder, lock, payload) = (
        format!("{stage}/"),
        format!("{stage}/lock"),
        format!("{stage}/payload.part"),
    );
    let fixture = Fixture::new(&[
        Entry::directory(&folder),
        Entry::file(&lock, b"archive content\n"),
        Entry::file(&payload, b"data the user wanted\n"),
        Entry::file("target", b"new"),
    ]);
    let existing = fixture.existing("target", b"old");
    let mut replace = options(ConflictChoice::Replace, ConflictChoice::Merge);
    let report = completed(fixture.extract_with(&replace).unwrap());
    assert_eq!(report.changed_names.len(), 1, "{report:?}");
    assert_eq!(fs::read(&existing).unwrap(), b"new");
    assert!(!fixture.output().join(&stage).exists());
    let other = fixture.output().join(format!("_{}", &stage[1..]));
    assert_eq!(
        fs::read(other.join("payload.part")).unwrap(),
        b"data the user wanted\n"
    );
    fs::write(&existing, b"old").unwrap();
    replace.names = NameChoice::Stop;
    let error = fixture.extract_with(&replace).unwrap_err();
    assert!(
        matches!(&error, ArchiveError::UnsafeEntryPath { .. }),
        "{error:?}"
    );
    assert_eq!(fs::read(&existing).unwrap(), b"old");

    for (name, written) in [
        (
            format!(".arcforge-folder-{random}/output/file"),
            format!("_arcforge-folder-{random}/output/file"),
        ),
        (
            format!("deep/.arcforge-link-{random}"),
            format!("deep/_arcforge-link-{random}"),
        ),
        (
            format!(".arcforge-extract-{random}.part"),
            format!("_arcforge-extract-{random}.part"),
        ),
    ] {
        let fixture = Fixture::new(&[Entry::file(&name, b"data")]);
        fixture.extract(ExtractionSelection::All).unwrap();
        assert_eq!(fs::read(fixture.output().join(written)).unwrap(), b"data");
        assert!(!fixture.output().join(name).exists());
    }
    // Names that only resemble a stage's are ordinary.
    for name in [
        format!(".arcforge-extract-{}", &random[1..]),
        format!(".arcforge-extract-{}", random.to_uppercase()),
        format!(".arcforge-extract-{random}.txt"),
    ] {
        let fixture = Fixture::new(&[Entry::file(&name, b"data")]);
        let report = completed(fixture.extract(ExtractionSelection::All).unwrap());
        assert_eq!(report.files_written, 1, "{name}");
    }
}

/// A TAR goes through the same planning: a member named like a stage gets
/// another name, as in a ZIP.
#[test]
fn a_tar_member_named_like_a_stage_gets_another_name() {
    let stage = ".arcforge-extract-0123456789abcdef0123456789abcdef";
    let payload = format!("{stage}/payload.part");
    let fixture = Fixture::tar(&[(&payload, b"data the user wanted\n"), ("target", b"new")]);
    assert_eq!(fixture.snapshot().capabilities().format.id, "tar-ustar");
    let existing = fixture.existing("target", b"old");
    let replace = options(ConflictChoice::Replace, ConflictChoice::Merge);
    completed(fixture.extract_with(&replace).unwrap());
    assert_eq!(fs::read(&existing).unwrap(), b"new");
    assert!(!fixture.output().join(stage).exists());
    let other = fixture.output().join(format!("_{}", &stage[1..]));
    assert!(other.join("payload.part").is_file());
}
