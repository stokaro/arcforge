//! Recovery volumes and recovery records (#83), against sets and archives
//! the official RAR wrote. `tests/fixtures/rar-recovery-volumes.hex` holds a
//! RAR 4 and a RAR 5 set of four volumes with two recovery volumes each;
//! RAR 6.24's own `rar rc` rebuilt a deleted second volume of each from
//! them byte for byte (see THIRD_PARTY_NOTICES.md), so a rebuilt volume
//! must equal the one in the fixture.

use std::fs;
use std::path::{Path, PathBuf};

use super::super::{
    ArchiveCapability, ArchiveError, CancellationToken, RecoveryData, WorkProgressSink,
};
use super::tests::{Scratch, fixture, hex_files, open, sha256};
use super::{VolumeCondition, check_rar_volume_set, rebuild_rar_volume_set, repair_rar};

/// The files of both sets, written into `scratch`.
fn sets(scratch: &Scratch) -> Vec<PathBuf> {
    let files = hex_files(
        scratch,
        include_str!("../../../../../tests/fixtures/rar-recovery-volumes.hex"),
    );
    assert_eq!(files.len(), 12);
    files
}

fn named<'a>(files: &'a [PathBuf], name: &str) -> &'a Path {
    files
        .iter()
        .find(|file| file.file_name().is_some_and(|leaf| leaf == name))
        .unwrap()
}

/// Panics with where `actual` first differs from `expected`, never with
/// the bytes.
#[track_caller]
fn same_bytes(actual: &[u8], expected: &[u8], what: &str) {
    if actual != expected {
        let at = actual
            .iter()
            .zip(expected)
            .position(|(a, b)| a != b)
            .unwrap_or(actual.len().min(expected.len()));
        panic!(
            "{what}: {} bytes, expected {}, first difference at {at}",
            actual.len(),
            expected.len()
        );
    }
}

fn conditions(check: &super::VolumeSetCheck) -> Vec<VolumeCondition> {
    check
        .volumes
        .iter()
        .map(|volume| volume.condition)
        .collect()
}

/// Every file in `folder`, with its SHA-256, so a test can say nothing
/// changed.
fn folder_state(folder: &Path) -> Vec<(String, String)> {
    let mut state: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            let name = entry.file_name().to_string_lossy().into_owned();
            let digest = if entry.file_type().unwrap().is_file() {
                sha256(&fs::read(entry.path()).unwrap())
            } else {
                "folder".into()
            };
            (name, digest)
        })
        .collect();
    state.sort();
    state
}

#[test]
fn an_intact_set_checks_as_intact_from_any_of_its_files() {
    let scratch = Scratch::new();
    let files = sets(&scratch);
    for (format, start) in [
        ("rar3", "rev3.part1.rar"),
        ("rar3", "rev3.part3.rar"),
        ("rar3", "rev3.part2.rev"),
        ("rar5", "rev5.part1.rar"),
        ("rar5", "rev5.part4.rar"),
        ("rar5", "rev5.part1.rev"),
    ] {
        let check = check_rar_volume_set(
            named(&files, start),
            &CancellationToken::new(),
            &WorkProgressSink::default(),
        )
        .unwrap();
        assert_eq!(check.format, format, "{start}");
        assert_eq!(conditions(&check), [VolumeCondition::Intact; 4], "{start}");
        assert_eq!(check.usable_recovery_volumes(), 2, "{start}");
        assert!(check.can_rebuild);
        assert_eq!(check.to_rebuild().count(), 0);
    }
}

#[test]
fn a_missing_volume_is_rebuilt_byte_for_byte_as_rar_rebuilt_it() {
    for set in ["rev3", "rev5"] {
        let scratch = Scratch::new();
        let files = sets(&scratch);
        let second = named(&files, &format!("{set}.part2.rar")).to_path_buf();
        let original = fs::read(&second).unwrap();
        fs::remove_file(&second).unwrap();
        let before = folder_state(&scratch.0);

        let first = named(&files, &format!("{set}.part1.rar"));
        let check = check_rar_volume_set(
            first,
            &CancellationToken::new(),
            &WorkProgressSink::default(),
        )
        .unwrap();
        assert_eq!(
            conditions(&check),
            [
                VolumeCondition::Intact,
                VolumeCondition::Missing,
                VolumeCondition::Intact,
                VolumeCondition::Intact,
            ],
            "{set}"
        );
        assert!(check.can_rebuild, "{set}");
        assert!(check.summary().contains("missing"), "{}", check.summary());
        // A check writes nothing.
        assert_eq!(folder_state(&scratch.0), before);

        // A missing volume is rebuilt beside the others, under its name.
        let report = rebuild_rar_volume_set(
            first,
            &scratch.0,
            &CancellationToken::new(),
            &WorkProgressSink::default(),
        )
        .unwrap();
        assert_eq!(report.written, std::slice::from_ref(&second), "{set}");
        assert_eq!(report.bytes, original.len() as u64);
        assert_eq!(fs::read(&second).unwrap(), original, "{set}");
        // Nothing else appeared or changed: no stage is left.
        let mut expected = before.clone();
        expected.push((format!("{set}.part2.rar"), sha256(&original)));
        expected.sort();
        assert_eq!(folder_state(&scratch.0), expected, "{set}");
        let again = check_rar_volume_set(
            first,
            &CancellationToken::new(),
            &WorkProgressSink::default(),
        )
        .unwrap();
        assert_eq!(conditions(&again), [VolumeCondition::Intact; 4]);
    }
}

#[test]
fn a_damaged_volume_is_rebuilt_into_another_folder_and_never_replaced() {
    for set in ["rev3", "rev5"] {
        let scratch = Scratch::new();
        let files = sets(&scratch);
        let third = named(&files, &format!("{set}.part3.rar")).to_path_buf();
        let original = fs::read(&third).unwrap();
        let mut damaged = original.clone();
        let middle = damaged.len() / 2;
        damaged[middle] ^= 0x5a;
        fs::write(&third, &damaged).unwrap();

        let first = named(&files, &format!("{set}.part1.rar"));
        let check = check_rar_volume_set(
            first,
            &CancellationToken::new(),
            &WorkProgressSink::default(),
        )
        .unwrap();
        assert_eq!(
            check.volumes[2].condition,
            VolumeCondition::Damaged,
            "{set}"
        );
        assert!(check.can_rebuild);

        // The damaged volume is in the set's folder: a rebuild there would
        // replace it, so it is refused and nothing is written.
        let before = folder_state(&scratch.0);
        let error = rebuild_rar_volume_set(
            first,
            &scratch.0,
            &CancellationToken::new(),
            &WorkProgressSink::default(),
        )
        .unwrap_err();
        assert!(
            matches!(error, ArchiveError::DestinationExists(_)),
            "{error:?}"
        );
        assert_eq!(folder_state(&scratch.0), before, "{set}");

        let output = scratch.0.join("rebuilt");
        fs::create_dir(&output).unwrap();
        let report = rebuild_rar_volume_set(
            first,
            &output,
            &CancellationToken::new(),
            &WorkProgressSink::default(),
        )
        .unwrap();
        let rebuilt = output.join(format!("{set}.part3.rar"));
        assert_eq!(report.written, std::slice::from_ref(&rebuilt));
        assert_eq!(fs::read(&rebuilt).unwrap(), original, "{set}");
        assert_eq!(fs::read(&third).unwrap(), damaged, "the damaged one stays");
    }
}

#[test]
fn more_missing_volumes_than_recovery_volumes_are_refused_without_writing() {
    let scratch = Scratch::new();
    let files = sets(&scratch);
    for name in ["rev5.part1.rar", "rev5.part2.rar", "rev5.part4.rar"] {
        fs::remove_file(named(&files, name)).unwrap();
    }
    let start = named(&files, "rev5.part3.rar");
    let check = check_rar_volume_set(
        start,
        &CancellationToken::new(),
        &WorkProgressSink::default(),
    )
    .unwrap();
    assert_eq!(check.to_rebuild().count(), 3);
    assert!(!check.can_rebuild);
    let before = folder_state(&scratch.0);
    let error = rebuild_rar_volume_set(
        start,
        &scratch.0,
        &CancellationToken::new(),
        &WorkProgressSink::default(),
    )
    .unwrap_err();
    assert!(
        matches!(error, ArchiveError::InvalidArchive(_)),
        "{error:?}"
    );
    assert_eq!(folder_state(&scratch.0), before);
}

#[test]
fn a_canceled_rebuild_leaves_nothing_behind() {
    let scratch = Scratch::new();
    let files = sets(&scratch);
    fs::remove_file(named(&files, "rev5.part2.rar")).unwrap();
    let before = folder_state(&scratch.0);
    let cancel = CancellationToken::new();
    cancel.cancel();
    let error = rebuild_rar_volume_set(
        named(&files, "rev5.part1.rar"),
        &scratch.0,
        &cancel,
        &WorkProgressSink::default(),
    )
    .unwrap_err();
    assert!(matches!(error, ArchiveError::Cancelled), "{error:?}");
    assert_eq!(folder_state(&scratch.0), before);
}

/// RAR 7.23 wrote `rar723_unix_qo_rr_comment.rar` with a recovery record:
/// damage in a file's packed data is repaired into a new file equal to the
/// archive before the damage, and the damaged source is not changed.
#[test]
fn a_recovery_record_repairs_damaged_data_into_a_new_file() {
    let scratch = Scratch::new();
    let source = fixture("rar50/rar723_unix_qo_rr_comment.rar");
    let original = fs::read(&source).unwrap();
    let damaged_path = scratch.0.join("damaged.rar");
    let mut damaged = original.clone();
    // Inside the first file's packed data, well clear of the headers.
    let at = original.len() / 3;
    damaged[at] ^= 0xff;
    damaged[at + 1] ^= 0xff;
    fs::write(&damaged_path, &damaged).unwrap();

    let destination = scratch.0.join("repaired.rar");
    let report = repair_rar(
        &damaged_path,
        &destination,
        None,
        &CancellationToken::new(),
        &WorkProgressSink::default(),
    )
    .unwrap();
    assert!(report.data_repaired, "{}", report.summary());
    assert_eq!(fs::read(&destination).unwrap(), original);
    assert_eq!(fs::read(&damaged_path).unwrap(), damaged);

    // An undamaged archive repairs into an identical copy.
    let copy = scratch.0.join("copy.rar");
    let report = repair_rar(
        &source,
        &copy,
        None,
        &CancellationToken::new(),
        &WorkProgressSink::default(),
    )
    .unwrap();
    assert!(!report.data_repaired);
    assert_eq!(fs::read(&copy).unwrap(), original);

    // A file at the destination is never replaced.
    let error = repair_rar(
        &damaged_path,
        &copy,
        None,
        &CancellationToken::new(),
        &WorkProgressSink::default(),
    )
    .unwrap_err();
    assert!(
        matches!(error, ArchiveError::DestinationExists(_)),
        "{error:?}"
    );
    assert_eq!(fs::read(&copy).unwrap(), original);
}

#[test]
fn an_open_archive_says_what_its_recovery_data_can_do() {
    let scratch = Scratch::new();
    let files = sets(&scratch);
    let cases = [
        (
            fixture("rar15_40/rar300/with_recovery_rar300.rar"),
            RecoveryData {
                record: true,
                volume_set: false,
            },
        ),
        (
            named(&files, "rev5.part1.rar").to_path_buf(),
            RecoveryData {
                record: false,
                volume_set: true,
            },
        ),
        (
            named(&files, "rev3.part1.rar").to_path_buf(),
            RecoveryData {
                record: false,
                volume_set: true,
            },
        ),
        (fixture("rar50/multifile.rar"), RecoveryData::default()),
    ];
    for (path, expected) in cases {
        let snapshot = open(&path).unwrap();
        assert_eq!(snapshot.recovery_data(), expected, "{}", path.display());
        let offered = snapshot.capabilities().supports(ArchiveCapability::Repair);
        assert_eq!(
            offered,
            expected != RecoveryData::default(),
            "{}",
            path.display()
        );
        if !offered {
            let reason = snapshot
                .require(ArchiveCapability::Repair)
                .unwrap_err()
                .to_string();
            assert!(reason.contains("no recovery record"), "{reason}");
        }
    }
}

#[test]
fn an_archive_without_a_recovery_record_is_refused_with_the_reason() {
    let scratch = Scratch::new();
    let error = repair_rar(
        &fixture("rar50/multifile.rar"),
        &scratch.0.join("repaired.rar"),
        None,
        &CancellationToken::new(),
        &WorkProgressSink::default(),
    )
    .unwrap_err();
    let text = error.to_string();
    assert!(text.contains("recovery record"), "{text}");
    assert!(!scratch.0.join("repaired.rar").exists());
}

/// Official RAR, when `ARCFORGE_RAR` names it, run in `folder` with
/// `arguments`; `None` without it. UnRAR has no `rc` or `r` command.
fn rar(folder: &Path, arguments: &[&std::ffi::OsStr]) -> Option<bool> {
    let program = std::env::var_os("ARCFORGE_RAR")?;
    let status = std::process::Command::new(program)
        .args(arguments)
        .current_dir(folder)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .expect("run RAR");
    Some(status.success())
}

/// Write noise as a new RAR archive at `destination` with `options`.
fn create(
    destination: &Path,
    options: super::RarWriteOptions,
) -> Result<super::super::CreatedArchive, ArchiveError> {
    create_sized(destination, options, 150_000, None)
}

/// [`create`] with `noise` bytes of noise, encrypted with `encryption`.
fn create_sized(
    destination: &Path,
    options: super::RarWriteOptions,
    noise: usize,
    encryption: Option<&super::super::NewArchiveEncryption>,
) -> Result<super::super::CreatedArchive, ArchiveError> {
    use super::super::{CreateFormat, CreateOptions, StreamLimits, create_archive_encrypted};
    let inputs = destination.parent().unwrap().join("inputs");
    fs::create_dir_all(inputs.join("Field Notes")).unwrap();
    fs::write(
        inputs.join("Field Notes/spread.bin"),
        super::volume_tests::noise(noise, 83),
    )
    .unwrap();
    fs::write(
        inputs.join("Field Notes/notes.txt"),
        b"Recovery data.\n".repeat(200),
    )
    .unwrap();
    create_archive_encrypted(
        &super::tests::plan(&[inputs.join("Field Notes")]),
        destination,
        &CreateOptions {
            format: CreateFormat::Rar(options),
            ..CreateOptions::default()
        },
        encryption,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
}

/// A progress sink that cancels `cancel` at the first report of `phase`,
/// and how many reports of it arrived.
fn cancel_at(
    phase: super::super::WorkPhase,
    cancel: &CancellationToken,
) -> (
    WorkProgressSink,
    std::sync::Arc<std::sync::atomic::AtomicUsize>,
) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let seen = std::sync::Arc::new(AtomicUsize::new(0));
    let (cancel, counted) = (cancel.clone(), seen.clone());
    let sink = WorkProgressSink::new(move |sample| {
        if sample.phase == phase {
            counted.fetch_add(1, Ordering::Relaxed);
            cancel.cancel();
        }
    });
    (sink, seen)
}

/// Repair and rebuild canceled while they write, and the repair while it
/// checks its copy: each stops, and the folder is as it was, with no stage
/// and no partial output.
#[test]
fn a_repair_or_rebuild_canceled_while_it_runs_leaves_nothing_behind() {
    use super::super::WorkPhase;
    use std::sync::atomic::Ordering;
    let scratch = Scratch::new();
    let created = create_sized(
        &scratch.0.join("Large.rar"),
        super::RarWriteOptions {
            version: super::RarVersion::Rar5,
            level: 0,
            solid: false,
            volume_size: Some(8 << 20),
            recovery_record: Some(3),
            recovery_volumes: Some(super::RarRecoveryVolumes::Count(2)),
        },
        20 << 20,
        None,
    )
    .unwrap();
    let volumes = created.report.volumes.clone();
    assert_eq!(volumes.len(), 3, "{volumes:?}");
    fs::remove_dir_all(scratch.0.join("inputs")).unwrap();

    for phase in [WorkPhase::Writing, WorkPhase::CheckingWritten] {
        let before = folder_state(&scratch.0);
        let cancel = CancellationToken::new();
        let (sink, seen) = cancel_at(phase, &cancel);
        let error = repair_rar(
            &volumes[0],
            &scratch.0.join("repaired.rar"),
            None,
            &cancel,
            &sink,
        )
        .unwrap_err();
        assert!(seen.load(Ordering::Relaxed) > 0, "{phase:?}");
        assert!(
            matches!(error, ArchiveError::Cancelled),
            "{phase:?}: {error:?}"
        );
        assert_eq!(folder_state(&scratch.0), before, "{phase:?}");
    }

    let gone = volumes[1].clone();
    fs::remove_file(&gone).unwrap();
    let before = folder_state(&scratch.0);
    let cancel = CancellationToken::new();
    let (sink, seen) = cancel_at(WorkPhase::Writing, &cancel);
    let error = rebuild_rar_volume_set(&volumes[0], &scratch.0, &cancel, &sink).unwrap_err();
    assert!(seen.load(Ordering::Relaxed) > 0);
    assert!(matches!(error, ArchiveError::Cancelled), "{error:?}");
    assert_eq!(folder_state(&scratch.0), before);
    assert!(!gone.exists());
}

#[test]
fn a_new_rar5_set_gets_recovery_volumes_that_rebuild_its_volumes() {
    let scratch = Scratch::new();
    let destination = scratch.0.join("Field Notes.rar");
    let created = create(
        &destination,
        super::RarWriteOptions {
            version: super::RarVersion::Rar5,
            level: 3,
            solid: false,
            volume_size: Some(8 * 1024),
            recovery_record: None,
            recovery_volumes: Some(super::RarRecoveryVolumes::Count(2)),
        },
    )
    .unwrap();
    let volumes = created.report.volumes.clone();
    assert!((4..100).contains(&volumes.len()), "{volumes:?}");
    let recovery = created.report.recovery_volumes.clone();
    let names: Vec<String> = recovery
        .iter()
        .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    // Numbered as wide as the volumes, as RAR names them.
    assert_eq!(names, ["Field Notes.part01.rev", "Field Notes.part02.rev"]);

    let check = check_rar_volume_set(
        &volumes[0],
        &CancellationToken::new(),
        &WorkProgressSink::default(),
    )
    .unwrap();
    assert_eq!(check.format, "rar5");
    assert_eq!(
        conditions(&check),
        vec![VolumeCondition::Intact; volumes.len()]
    );
    assert_eq!(check.usable_recovery_volumes(), 2);

    // Two volumes gone: both rebuilt, byte for byte.
    let gone = [volumes[1].clone(), volumes[volumes.len() - 1].clone()];
    let originals: Vec<Vec<u8>> = gone.iter().map(|path| fs::read(path).unwrap()).collect();
    for path in &gone {
        fs::remove_file(path).unwrap();
    }
    let report = rebuild_rar_volume_set(
        &volumes[0],
        &scratch.0,
        &CancellationToken::new(),
        &WorkProgressSink::default(),
    )
    .unwrap();
    assert_eq!(report.written, gone);
    for (path, original) in gone.iter().zip(&originals) {
        assert_eq!(&fs::read(path).unwrap(), original);
    }

    // RAR itself rebuilds a volume from the recovery volumes ArcForge wrote.
    fs::remove_file(&volumes[2]).unwrap();
    let original = {
        let report = rebuild_rar_volume_set(
            &volumes[0],
            &scratch.0.join("inputs"),
            &CancellationToken::new(),
            &WorkProgressSink::default(),
        )
        .unwrap();
        fs::read(&report.written[0]).unwrap()
    };
    if let Some(rebuilt) = rar(
        &scratch.0,
        &[
            "rc".as_ref(),
            "-idq".as_ref(),
            volumes[0].file_name().unwrap(),
        ],
    ) {
        assert!(
            rebuilt,
            "RAR could not rebuild a volume from the recovery volumes"
        );
        assert_eq!(fs::read(&volumes[2]).unwrap(), original);
    }
}

#[test]
fn a_new_archive_with_a_recovery_record_is_repaired_from_it() {
    for (version, volume_size) in [
        (super::RarVersion::Rar5, None),
        (super::RarVersion::Rar4, None),
        (super::RarVersion::Rar5, Some(64 * 1024)),
    ] {
        let scratch = Scratch::new();
        let destination = scratch.0.join("Field Notes.rar");
        let created = create(
            &destination,
            super::RarWriteOptions {
                version,
                level: 3,
                solid: false,
                volume_size,
                recovery_record: Some(5),
                recovery_volumes: None,
            },
        )
        .unwrap();
        let archive = created
            .report
            .volumes
            .first()
            .cloned()
            .unwrap_or(destination.clone());
        let original = fs::read(&archive).unwrap();
        let damaged_path = scratch.0.join("damaged.rar");
        let mut damaged = original.clone();
        let at = original.len() / 2;
        for byte in &mut damaged[at..at + 64] {
            *byte ^= 0xa5;
        }
        fs::write(&damaged_path, &damaged).unwrap();
        let repaired = scratch.0.join("repaired.rar");
        let report = repair_rar(
            &damaged_path,
            &repaired,
            None,
            &CancellationToken::new(),
            &WorkProgressSink::default(),
        )
        .unwrap();
        assert!(report.data_repaired, "{version:?} {}", report.summary());
        assert_eq!(
            fs::read(&repaired).unwrap(),
            original,
            "{version:?} {volume_size:?}"
        );

        // RAR repairs the damaged copy from the record ArcForge wrote.
        if let Some(fixed) = rar(
            &scratch.0,
            &["r".as_ref(), "-idq".as_ref(), "damaged.rar".as_ref()],
        ) {
            assert!(fixed, "RAR could not repair from the recovery record");
            let by_rar = ["fixed.damaged.rar", "rebuilt.damaged.rar"]
                .iter()
                .map(|name| scratch.0.join(name))
                .find(|path| path.exists())
                .expect("RAR wrote a repaired copy");
            let by_rar = fs::read(&by_rar).unwrap();
            if volume_size.is_none() {
                same_bytes(&by_rar, &original, &format!("{version:?}"));
            } else {
                // RAR repairs a volume as the end of one archive: it writes
                // its end header without the next-volume flag, for its own
                // volumes too. Every byte before that header is kept.
                let end = original.len() - 8;
                same_bytes(&by_rar[..end], &original[..end], "a repaired volume");
                assert_eq!(by_rar.len(), original.len());
            }
        }
    }
}

/// An archive whose headers are encrypted is read with its password to be
/// repaired; without it, the repair asks for it and writes nothing. The
/// password never shows up in the report or an error.
#[test]
fn an_archive_with_encrypted_headers_is_repaired_with_its_password() {
    use super::super::{ArchivePassword, NewArchiveEncryption};
    const SECRET: &str = "repair-sentinel-41c7";
    for version in [super::RarVersion::Rar5, super::RarVersion::Rar4] {
        let scratch = Scratch::new();
        let destination = scratch.0.join("Locked.rar");
        create_sized(
            &destination,
            super::RarWriteOptions {
                version,
                level: 3,
                solid: false,
                volume_size: None,
                recovery_record: Some(5),
                recovery_volumes: None,
            },
            150_000,
            Some(&NewArchiveEncryption {
                password: ArchivePassword::new(SECRET.into()).unwrap(),
                encrypt_names: true,
            }),
        )
        .unwrap();
        let original = fs::read(&destination).unwrap();
        let damaged_path = scratch.0.join("damaged.rar");
        let mut damaged = original.clone();
        let at = original.len() / 2;
        for byte in &mut damaged[at..at + 64] {
            *byte ^= 0xa5;
        }
        fs::write(&damaged_path, &damaged).unwrap();

        let repaired = scratch.0.join("repaired.rar");
        let refused = repair_rar(
            &damaged_path,
            &repaired,
            None,
            &CancellationToken::new(),
            &WorkProgressSink::default(),
        )
        .unwrap_err();
        assert!(
            matches!(refused, ArchiveError::PasswordRequired { .. }),
            "{version:?}: {refused:?}"
        );
        assert!(!repaired.exists());

        let password = ArchivePassword::new(SECRET.into()).unwrap();
        let report = repair_rar(
            &damaged_path,
            &repaired,
            Some(&password),
            &CancellationToken::new(),
            &WorkProgressSink::default(),
        )
        .unwrap();
        assert!(report.data_repaired, "{version:?} {}", report.summary());
        same_bytes(
            &fs::read(&repaired).unwrap(),
            &original,
            &format!("{version:?}"),
        );
        assert_eq!(fs::read(&damaged_path).unwrap(), damaged);
        for text in [
            format!("{report:?}"),
            report.summary(),
            format!("{refused}"),
        ] {
            assert!(!text.contains(SECRET), "{text}");
        }
    }
}

#[test]
fn recovery_volumes_need_a_rar5_set_and_a_rar4_set_gets_no_record() {
    let scratch = Scratch::new();
    for (version, volume_size, record, volumes, reason) in [
        (
            super::RarVersion::Rar5,
            None,
            None,
            Some(super::RarRecoveryVolumes::Count(1)),
            super::RAR_RECOVERY_VOLUMES_NEED_SET,
        ),
        (
            super::RarVersion::Rar4,
            Some(8 * 1024),
            None,
            Some(super::RarRecoveryVolumes::Percent(10)),
            super::RAR_RECOVERY_VOLUMES_NEED_SET,
        ),
        (
            super::RarVersion::Rar4,
            Some(8 * 1024),
            Some(3),
            None,
            super::RAR4_RECOVERY_RECORD_VOLUMES,
        ),
    ] {
        let destination = scratch.0.join("refused.rar");
        let error = create(
            &destination,
            super::RarWriteOptions {
                version,
                level: 3,
                solid: false,
                volume_size,
                recovery_record: record,
                recovery_volumes: volumes,
            },
        )
        .unwrap_err();
        assert_eq!(error, ArchiveError::Unsupported(reason.into()));
        let left: Vec<_> = fs::read_dir(&scratch.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .filter(|name| name != "inputs")
            .collect();
        assert!(left.is_empty(), "{left:?}");
    }
}

/// RAR 2.50 wrote `rar250_protect_head_rr5.rar` with a protect record that
/// covers its data, not its main header. Damage there cannot be repaired,
/// as RAR's own `r` cannot repair it either: the repair says why once and
/// writes nothing.
#[test]
fn damage_the_recovery_record_cannot_cover_is_refused_and_writes_nothing() {
    let scratch = Scratch::new();
    let mut bytes = fs::read(fixture("rar15_40/rar250_protect_head_rr5.rar")).unwrap();
    for byte in &mut bytes[9..24] {
        *byte ^= 0xff;
    }
    let damaged = scratch.0.join("damaged.rar");
    fs::write(&damaged, &bytes).unwrap();
    let error = repair_rar(
        &damaged,
        &scratch.0.join("repaired.rar"),
        None,
        &CancellationToken::new(),
        &WorkProgressSink::default(),
    )
    .unwrap_err();
    let text = error.to_string();
    assert!(text.contains("cannot repair"), "{text}");
    assert_eq!(text.matches("checksum mismatch").count(), 1, "{text}");
    assert_eq!(
        folder_state(&scratch.0),
        [("damaged.rar".to_owned(), sha256(&bytes))]
    );
}
