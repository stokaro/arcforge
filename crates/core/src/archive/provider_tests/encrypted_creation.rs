//! New ZIPs with a password (#77): AES-256 for every file.

use super::add_files::write_file;
use super::methods::{id, open_with, password, read, test};
use super::*;
use crate::archive::tar::TarWriteOptions;

const SENTINEL: &str = "creation sentinel-Пароль";

fn encryption(encrypt_names: bool) -> NewArchiveEncryption {
    NewArchiveEncryption {
        password: password(SENTINEL),
        encrypt_names,
    }
}

/// A folder with a file that deflates, one that does not, an empty one and
/// an empty folder, and the plan that archives it.
fn inputs(file: &TempArchive) -> (NewArchiveInputs, Vec<(&'static str, Vec<u8>)>) {
    let root = file.directory.join("in");
    let noise: Vec<u8> = (0..40_000_u32)
        .map(|number| (number.wrapping_mul(2_654_435_761) >> 23) as u8)
        .collect();
    let files = vec![
        ("in/empty", Vec::new()),
        ("in/noise.bin", noise),
        ("in/one byte", vec![7]),
        ("in/text.txt", b"the same words ".repeat(4000)),
    ];
    for (name, data) in &files {
        write_file(&file.directory.join(name), data, Some(1_700_000_000));
    }
    fs::create_dir(root.join("folder")).unwrap();
    let plan = plan_new_archive_inputs(&[root], &InputLimits::default(), &CancellationToken::new())
        .unwrap();
    (plan, files)
}

#[test]
fn a_new_zip_encrypts_every_file_with_aes_256() {
    for compression in [
        CreateCompression::Stored,
        CreateCompression::Deflate { level: 1 },
        CreateCompression::Deflate { level: 9 },
    ] {
        for size_mode in [ZipSizeMode::Classic, ZipSizeMode::AllowZip64] {
            let file = TempArchive::new(b"");
            let (plan, files) = inputs(&file);
            let destination = file.directory.join("new.zip");
            let created = create_archive_encrypted(
                &plan,
                &destination,
                &CreateOptions {
                    compression,
                    size_mode,
                    ..CreateOptions::default()
                },
                Some(&encryption(false)),
                &StreamLimits::default(),
                &CancellationToken::new(),
                &mut |_| {},
            )
            .unwrap();
            // The new document reads without asking again.
            assert_eq!(created.snapshot.password_status(), PasswordStatus::Checked);
            read(&created.snapshot, 1).unwrap();
            let report = format!(
                "{:?}{}",
                created.report,
                serde_json::to_string(&created.report).unwrap()
            );
            assert!(!report.contains("sentinel"));

            assert!(matches!(
                open_with(&destination, "wrong").unwrap_err(),
                ArchiveError::WrongPassword {
                    evidence: PasswordEvidence::CheckValue,
                    ..
                }
            ));
            let written = open_with(&destination, SENTINEL).unwrap();
            assert!(
                test(&written)
                    .iter()
                    .all(|verdict| matches!(verdict, EntryVerdict::Verified { .. }))
            );
            for (name, data) in &files {
                let entry = &written.entries[usize::try_from(id(&written, name)).unwrap()];
                assert_eq!(read(&written, entry.id).unwrap(), *data);
                assert!(entry.encrypted);
                assert_eq!((entry.compression_method, entry.crc32), (99, 0));
                // AE-2, strength 3: a 256-bit key.
                assert!(
                    entry.raw_extra_hex.contains("019907000200414503"),
                    "{}",
                    entry.raw_extra_hex
                );
                assert_eq!(entry.raw_extra_hex, entry.raw_local_extra_hex);
            }
            for entry in written.entries.iter().filter(|entry| entry.is_directory) {
                assert!(!entry.encrypted && entry.size == 0);
            }
        }
    }
}

#[test]
fn a_zip_cannot_hide_names_and_other_formats_take_no_password() {
    let file = TempArchive::new(b"");
    let (plan, _) = inputs(&file);
    let destination = file.directory.join("new.zip");
    let create = |options: &CreateOptions, encrypt_names| {
        create_archive_encrypted(
            &plan,
            &destination,
            options,
            Some(&encryption(encrypt_names)),
            &StreamLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap_err()
        .to_string()
    };
    let names = create(&CreateOptions::default(), true);
    assert!(names.contains("cannot hide the names"), "{names}");
    let tar = CreateOptions {
        format: CreateFormat::Tar(TarWriteOptions::default()),
        ..CreateOptions::default()
    };
    let other = create(&tar, false);
    assert!(
        other.contains("only into ZIP, RAR and 7z archives"),
        "{other}"
    );
    assert!(!destination.exists());
    assert!(CreateFormat::Zip.encrypts() && !CreateFormat::Zip.encrypts_names());
}

#[test]
fn separate_outputs_share_one_password() {
    let file = TempArchive::new(b"");
    inputs(&file);
    let sources = [
        file.directory.join("in/text.txt"),
        file.directory.join("in/noise.bin"),
    ];
    let cancel = CancellationToken::new();
    let plan = plan_create_batch(
        &sources,
        BatchOutput::Zip,
        None,
        &InputLimits::default(),
        &cancel,
    )
    .unwrap();
    let out = file.directory.join("out");
    fs::create_dir(&out).unwrap();
    let created = create_archive_batch_encrypted(
        &plan,
        &out,
        &CreateOptions::default(),
        Some(&encryption(false)),
        &StreamLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(created.archives.len(), 2);
    for report in &created.archives {
        let written = open_with(Path::new(&report.destination), SENTINEL).unwrap();
        assert!(written.entries.iter().all(|entry| entry.encrypted));
        assert!(matches!(test(&written)[0], EntryVerdict::Verified { .. }));
    }
}

#[test]
fn a_stopped_or_failed_encrypted_create_leaves_nothing() {
    let file = TempArchive::new(b"");
    let (plan, _) = inputs(&file);
    let destination = file.directory.join("new.zip");
    let create = |cancel: &CancellationToken, progress: &mut dyn FnMut(CreateProgress)| {
        create_archive_encrypted(
            &plan,
            &destination,
            &CreateOptions::default(),
            Some(&encryption(false)),
            &StreamLimits::default(),
            cancel,
            progress,
        )
    };
    let left = || {
        let mut names: Vec<_> = fs::read_dir(&file.directory)
            .unwrap()
            .map(|item| item.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort_unstable();
        names
    };
    for stop_in in [CreatePhase::Writing, CreatePhase::Verifying] {
        let cancel = CancellationToken::new();
        let error = create(&cancel, &mut |sample| {
            if sample.phase == stop_in && sample.entries_done == 2 {
                cancel.cancel();
            }
        })
        .unwrap_err();
        assert_eq!(error, ArchiveError::Cancelled);
        assert_eq!(left(), ["fixture.zip", "in"]);
    }
    let _space = crate::archive::free_space::test_space::set(crate::archive::FREE_SPACE_RESERVE);
    let error = create(&CancellationToken::new(), &mut |_| {}).unwrap_err();
    assert!(
        matches!(error, ArchiveError::InsufficientSpace { .. }),
        "{error:?}"
    );
    assert_eq!(left(), ["fixture.zip", "in"]);
}
