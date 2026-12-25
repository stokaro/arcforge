//! Encrypted RAR archives with a session password (#49): rars's fixtures,
//! whose password `tests/fixtures/rars/README.md` gives, and archives rars
//! writes here with a sentinel password that must never appear in a report,
//! error or log.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use rars::{ArchiveVersion, Builder};

use super::super::members::test_support::leaves_out;
use super::super::{
    ArchiveError, ArchiveLimits, ArchivePassword, ArchiveSnapshot, CancellationToken, EntryAccess,
    EntryVerdict, ExtractionLimits, ExtractionSelection, ExtractionStatus, FilenamePolicy,
    IntegrityMode, OpenFailure, PasswordEvidence, PasswordStatus, StreamLimits, archive_properties,
    diagnose_open, entry_properties, extract_archive, open_archive_with_password, preview_entry,
    test_archive,
};
use super::tests::{Scratch, fixture, open};

/// The password of the archives written here. A test fails if it shows up
/// in anything ArcForge reports.
const SENTINEL: &str = "sentinel-7f3a-Пароль";

fn password(text: &str) -> ArchivePassword {
    ArchivePassword::new(text.to_owned()).expect("a non-empty password")
}

fn open_with(path: &Path, text: &str) -> Result<ArchiveSnapshot, ArchiveError> {
    open_archive_with_password(
        path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
        Some(&password(text)),
    )
}

fn preview(snapshot: &ArchiveSnapshot, entry: u64) -> Result<Vec<u8>, ArchiveError> {
    preview_entry(
        snapshot,
        entry,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .map(|preview| preview.bytes)
}

fn test(snapshot: &ArchiveSnapshot) -> super::super::TestReport {
    test_archive(
        snapshot,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap()
}

fn properties(snapshot: &ArchiveSnapshot) -> super::super::ArchiveProperties {
    archive_properties(
        snapshot,
        &BTreeSet::new(),
        &BTreeSet::new(),
        &CancellationToken::new(),
    )
    .unwrap()
}

fn detail(snapshot: &ArchiveSnapshot, label: &str) -> Option<String> {
    properties(snapshot)
        .format_details
        .into_iter()
        .find(|detail| detail.label == label)
        .map(|detail| detail.value)
}

/// A RAR archive rars writes with the sentinel password.
fn written(version: ArchiveVersion, headers: bool, files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut builder = Builder::new(version)
        .password(Some(SENTINEL.as_bytes().to_vec()))
        .header_encryption(headers)
        .store(true);
    for (name, data) in files {
        builder
            .add_bytes(name.as_bytes().to_vec(), data.to_vec(), None, Some(0o644))
            .unwrap();
    }
    builder.to_bytes().unwrap()
}

#[test]
fn rar5_encrypted_headers_open_with_the_password_and_say_so_in_info() {
    let path = fixture("rar50/header_encrypted.rar");
    assert_eq!(
        open(&path).unwrap_err(),
        ArchiveError::PasswordRequired { entry_id: None }
    );
    let wrong = open_with(&path, "wrong").unwrap_err();
    assert!(
        matches!(
            wrong,
            ArchiveError::WrongPassword {
                entry_id: None,
                evidence: PasswordEvidence::CheckValue
            }
        ),
        "{wrong:?}"
    );
    assert_eq!(
        diagnose_open(&path, &wrong).failure,
        OpenFailure::WrongPassword {
            evidence: PasswordEvidence::CheckValue
        }
    );
    assert_eq!(diagnose_open(&path, &wrong).failure.exit_code(), 14);

    let snapshot = open_with(&path, "password").unwrap();
    assert!(!snapshot.entries.is_empty());
    assert_eq!(snapshot.password_status(), PasswordStatus::Checked);
    // The password that opened the headers is right, so it is not forgotten.
    snapshot.forget_password();
    assert_eq!(snapshot.password_status(), PasswordStatus::Checked);
    assert_eq!(
        detail(&snapshot, "Header encryption").as_deref(),
        Some("Yes; names and the list of entries are encrypted")
    );
    assert!(
        detail(&snapshot, "Content encryption")
            .unwrap()
            .ends_with("AES-256")
    );
    let report = test(&snapshot);
    assert!(
        report.entries.iter().all(|entry| entry.verdict.verified()
            || entry.verdict == EntryVerdict::Verified { bytes: 0 }),
        "{report:?}"
    );
}

#[test]
fn rar4_encrypted_headers_open_with_the_password_and_a_wrong_one_is_not_called_certain() {
    let path = fixture("rar15_40/encrypted/rar4_header_encrypted.rar");
    assert_eq!(
        open(&path).unwrap_err(),
        ArchiveError::PasswordRequired { entry_id: None }
    );
    // RAR 4 has no password check value: a wrong password shows only as
    // headers that fail their checksum, which damage would also cause.
    let wrong = open_with(&path, "wrong").unwrap_err();
    assert!(
        matches!(
            wrong,
            ArchiveError::WrongPassword {
                entry_id: None,
                evidence: PasswordEvidence::Checksum
            }
        ),
        "{wrong:?}"
    );
    let snapshot = open_with(&path, "password").unwrap();
    assert_eq!(snapshot.entries[0].name.display, "file1.txt");
    // The headers decrypted, which does not prove the files use the same
    // password; a file that decrypts with it does.
    assert_eq!(snapshot.password_status(), PasswordStatus::Unchecked);
    assert_eq!(preview(&snapshot, 0).unwrap(), b"file1\n");
    assert_eq!(snapshot.password_status(), PasswordStatus::Checked);
}

#[test]
fn rar5_encrypted_files_ask_for_the_password_and_the_check_value_refuses_a_wrong_one() {
    let snapshot = open(&fixture("rar50/password_aes.rar")).unwrap();
    assert_eq!(snapshot.password_status(), PasswordStatus::Missing);
    assert_eq!(
        snapshot.check_entry(EntryAccess::Preview, 0),
        Err(ArchiveError::PasswordRequired { entry_id: Some(0) })
    );
    assert_eq!(
        preview(&snapshot, 0).unwrap_err(),
        ArchiveError::PasswordRequired { entry_id: Some(0) }
    );
    assert_eq!(
        snapshot.unlock(&password("wrong"), Some(0), &CancellationToken::new()),
        Err(ArchiveError::WrongPassword {
            entry_id: Some(0),
            evidence: PasswordEvidence::CheckValue
        })
    );
    // A refused password is not kept.
    assert_eq!(snapshot.password_status(), PasswordStatus::Missing);
    snapshot
        .unlock(&password("password"), Some(0), &CancellationToken::new())
        .unwrap();
    assert_eq!(snapshot.password_status(), PasswordStatus::Checked);
    snapshot.check_entry(EntryAccess::Preview, 0).unwrap();
    assert_eq!(
        preview(&snapshot, 0).unwrap(),
        b"Hello, RAR 5.0 fixture world.\n"
    );
    assert!(test(&snapshot).entries[0].verdict.verified());
    assert_eq!(
        detail(&snapshot, "Password").as_deref(),
        Some("Given for this session; the archive's check values accept it")
    );
    assert_eq!(
        detail(&snapshot, "Header encryption").as_deref(),
        Some("No")
    );
}

#[test]
fn a_rar4_file_password_is_tried_when_read_and_a_wrong_one_names_both_causes() {
    let path = fixture("rar15_40/encrypted/rar4_password.rar");
    let snapshot = open(&path).unwrap();
    assert_eq!(
        snapshot.check_entry(EntryAccess::Preview, 0),
        Err(ArchiveError::PasswordRequired { entry_id: Some(0) })
    );
    // Nothing checks a RAR 4 password before its data is decrypted.
    snapshot
        .unlock(&password("wrong"), Some(0), &CancellationToken::new())
        .unwrap();
    assert_eq!(snapshot.password_status(), PasswordStatus::Unchecked);
    assert_eq!(
        preview(&snapshot, 0).unwrap_err(),
        ArchiveError::WrongPassword {
            entry_id: Some(0),
            evidence: PasswordEvidence::Checksum
        }
    );
    assert_eq!(
        test(&snapshot).entries[0].verdict,
        EntryVerdict::WrongPassword {
            evidence: PasswordEvidence::Checksum
        }
    );
    // A desktop shell forgets the refused password, so the next read asks
    // again rather than trying it once more.
    snapshot.forget_password();
    assert_eq!(snapshot.password_status(), PasswordStatus::Missing);
    assert!(snapshot.password_for_reopen().is_none());
    // Entering it again replaces the password the session tries.
    snapshot
        .unlock(&password("password"), Some(0), &CancellationToken::new())
        .unwrap();
    assert_eq!(preview(&snapshot, 0).unwrap(), b"file1\n");
    assert!(
        snapshot
            .password_for_reopen()
            .is_some_and(|kept| kept.matches(b"password"))
    );
    assert!(
        detail(&snapshot, "Content encryption")
            .unwrap()
            .ends_with("AES-128")
    );
}

#[test]
fn a_rar4_password_is_checked_once_an_encrypted_file_decrypts_with_it() {
    // A file read whole, as a preview reads it.
    let path = fixture("rar15_40/encrypted/rar4_password.rar");
    let snapshot = open(&path).unwrap();
    snapshot
        .unlock(&password("password"), Some(0), &CancellationToken::new())
        .unwrap();
    assert_eq!(snapshot.password_status(), PasswordStatus::Unchecked);
    assert_eq!(preview(&snapshot, 0).unwrap(), b"file1\n");
    assert_eq!(snapshot.password_status(), PasswordStatus::Checked);

    // A file streamed, as Test, Extract and Open With stream them. An
    // empty encrypted file decrypts nothing and proves nothing.
    let scratch = Scratch::new();
    let path = scratch.0.join("files.rar");
    fs::write(
        &path,
        written(
            ArchiveVersion::Rar29,
            false,
            &[("empty.txt", b""), ("full.txt", b"some data\n")],
        ),
    )
    .unwrap();
    let snapshot = open(&path).unwrap();
    snapshot
        .unlock(&password("not it"), None, &CancellationToken::new())
        .unwrap();
    let report = test(&snapshot);
    assert!(report.entries[0].verdict.verified(), "{report:?}");
    assert_eq!(snapshot.password_status(), PasswordStatus::Unchecked);
    snapshot.forget_password();
    snapshot
        .unlock(&password(SENTINEL), None, &CancellationToken::new())
        .unwrap();
    let only_empty = test_archive(
        &snapshot,
        &BTreeSet::from([0]),
        IntegrityMode::Test,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert!(only_empty.entries[0].verdict.verified(), "{only_empty:?}");
    assert_eq!(snapshot.password_status(), PasswordStatus::Unchecked);
    let report = test(&snapshot);
    assert!(
        report.entries.iter().all(|entry| entry.verdict.verified()),
        "{report:?}"
    );
    assert_eq!(snapshot.password_status(), PasswordStatus::Checked);
}

#[test]
fn a_rar5_file_with_a_right_password_and_damaged_data_is_reported_as_damage() {
    let scratch = Scratch::new();
    let data: Vec<u8> = (0..64 * 1024u32).map(|value| (value % 251) as u8).collect();
    let mut bytes = written(ArchiveVersion::Rar50, false, &[("data.bin", &data)]);
    let middle = bytes.len() / 2;
    bytes[middle] ^= 0x55;
    let path = scratch.0.join("damaged.rar");
    fs::write(&path, &bytes).unwrap();
    let snapshot = open(&path).unwrap();
    snapshot
        .unlock(&password(SENTINEL), Some(0), &CancellationToken::new())
        .unwrap();
    assert_eq!(snapshot.password_status(), PasswordStatus::Checked);
    // The check value accepted the password, so the failure is damage.
    let error = preview(&snapshot, 0).unwrap_err();
    assert!(
        matches!(&error, ArchiveError::InvalidArchive(message) if message.contains("checksum")),
        "{error:?}"
    );
    assert!(matches!(
        test(&snapshot).entries[0].verdict,
        EntryVerdict::Damaged { .. }
    ));
    leaves_out(&snapshot, &[0]);
}

#[test]
fn extraction_writes_decrypted_files_and_a_wrong_password_writes_nothing() {
    let scratch = Scratch::new();
    let path = scratch.0.join("two.rar");
    fs::write(
        &path,
        written(
            ArchiveVersion::Rar50,
            true,
            &[("a.txt", b"first file\n"), ("b.txt", b"second file\n")],
        ),
    )
    .unwrap();
    let snapshot = open_with(&path, SENTINEL).unwrap();
    let out = scratch.0.join("out");
    let report = extract_archive(
        &snapshot,
        &ExtractionSelection::All,
        &out,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
    assert_eq!(fs::read(out.join("a.txt")).unwrap(), b"first file\n");
    assert_eq!(fs::read(out.join("b.txt")).unwrap(), b"second file\n");

    // Encrypted files, open headers: the check value refuses a wrong
    // password before extraction plans anything.
    let files_only = scratch.0.join("files.rar");
    fs::write(
        &files_only,
        written(ArchiveVersion::Rar50, false, &[("c.txt", b"third\n")]),
    )
    .unwrap();
    let snapshot = open(&files_only).unwrap();
    let refused = extract_archive(
        &snapshot,
        &ExtractionSelection::All,
        &scratch.0.join("refused"),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    assert_eq!(
        refused,
        ArchiveError::PasswordRequired { entry_id: Some(0) }
    );
    assert!(!scratch.0.join("refused").exists());
    assert!(matches!(
        open_with(&files_only, "not it").unwrap_err(),
        ArchiveError::WrongPassword {
            evidence: PasswordEvidence::CheckValue,
            ..
        }
    ));
}

#[test]
fn rar4_written_with_encrypted_headers_reads_back_with_the_password() {
    let scratch = Scratch::new();
    let path = scratch.0.join("old.rar");
    fs::write(
        &path,
        written(ArchiveVersion::Rar29, true, &[("old.txt", b"legacy\n")]),
    )
    .unwrap();
    assert_eq!(
        open(&path).unwrap_err(),
        ArchiveError::PasswordRequired { entry_id: None }
    );
    let snapshot = open_with(&path, SENTINEL).unwrap();
    assert_eq!(snapshot.entries[0].name.display, "old.txt");
    assert_eq!(preview(&snapshot, 0).unwrap(), b"legacy\n");
}

/// Nothing ArcForge reports, logs or serializes about an encrypted archive
/// carries the password: not the snapshot, its properties, a test report,
/// an extraction report, nor an error after a wrong password.
#[test]
fn no_report_error_or_debug_output_contains_the_password() {
    let scratch = Scratch::new();
    let path = scratch.0.join("sentinel.rar");
    fs::write(
        &path,
        written(
            ArchiveVersion::Rar50,
            true,
            &[("note.txt", b"payload\n"), ("other.txt", b"more\n")],
        ),
    )
    .unwrap();
    let mut seen = Vec::new();
    let snapshot = open_with(&path, SENTINEL).unwrap();
    seen.push(format!("{snapshot:?}"));
    seen.push(serde_json::to_string(&snapshot.entries).unwrap());
    seen.push(serde_json::to_string(&properties(&snapshot)).unwrap());
    seen.push(serde_json::to_string(&entry_properties(&snapshot, &snapshot.entries[0])).unwrap());
    seen.push(serde_json::to_string(&test(&snapshot)).unwrap());
    let report = extract_archive(
        &snapshot,
        &ExtractionSelection::All,
        &scratch.0.join("out"),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    seen.push(serde_json::to_string(&report).unwrap());
    seen.push(format!("{report:?}"));

    let unchecked = scratch.0.join("unchecked.rar");
    fs::write(
        &unchecked,
        written(ArchiveVersion::Rar29, false, &[("x.txt", b"x\n")]),
    )
    .unwrap();
    let wrong_typed = format!("{SENTINEL}-typo");
    for (path, text) in [
        (&path, wrong_typed.as_str()),
        (&unchecked, wrong_typed.as_str()),
    ] {
        match open_with(path, text) {
            Err(error) => {
                seen.push(error.to_string());
                seen.push(format!("{error:?}"));
                seen.push(serde_json::to_string(&error).unwrap());
                seen.push(serde_json::to_string(&diagnose_open(path, &error)).unwrap());
            }
            Ok(snapshot) => {
                let error = preview(&snapshot, 0).unwrap_err();
                seen.push(error.to_string());
                seen.push(serde_json::to_string(&error).unwrap());
                seen.push(serde_json::to_string(&test(&snapshot)).unwrap());
                seen.push(format!("{snapshot:?}"));
            }
        }
    }
    for text in &seen {
        assert!(!text.contains(SENTINEL), "the password leaked: {text}");
        assert!(
            !text.contains("sentinel-7f3a"),
            "the password leaked: {text}"
        );
    }
}

/// Whether official UnRAR, when `ARCFORGE_UNRAR` names it, tests `path`
/// with `password` given on its standard input, never on its command line.
fn unrar_accepts_with(path: &Path, password: &str) -> Option<bool> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let unrar = std::env::var_os("ARCFORGE_UNRAR")?;
    let mut command = Command::new(unrar);
    command.args(["t", "-idq"]);
    // On Windows UnRAR reads a password from a pipe in the console code
    // page, so a non-ASCII password arrives changed; the command line is
    // UTF-16 and keeps it. Elsewhere `-p` without a value makes UnRAR ask,
    // and it reads the answer from its standard input as UTF-8.
    if cfg!(windows) {
        command.arg(format!("-p{password}"));
    } else {
        command.arg("-p");
    }
    let mut child = command
        .arg(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("run UnRAR");
    let mut stdin = child.stdin.take().unwrap();
    if !cfg!(windows) {
        stdin.write_all(format!("{password}\n").as_bytes()).unwrap();
    }
    drop(stdin);
    Some(child.wait().unwrap().success())
}

#[test]
fn new_rar5_and_rar4_archives_take_a_password_and_reopen_with_it() {
    use super::super::{CreateOptions, NewArchiveEncryption, create_archive_encrypted};
    use super::RarVersion;
    use super::tests::{plan, rar_options, sample_folder};

    for (version, encrypt_names) in [
        (RarVersion::Rar5, false),
        (RarVersion::Rar5, true),
        (RarVersion::Rar4, false),
        (RarVersion::Rar4, true),
    ] {
        let scratch = Scratch::new();
        let (root, files) = sample_folder(&scratch, true);
        let destination = scratch.0.join("secret.rar");
        let options: CreateOptions = rar_options(version, 3, false);
        let created = create_archive_encrypted(
            &plan(&[root]),
            &destination,
            &options,
            Some(&NewArchiveEncryption {
                password: password(SENTINEL),
                encrypt_names,
            }),
            &StreamLimits::user_started(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap_or_else(|error| panic!("{version:?} {encrypt_names}: {error}"));
        let report = serde_json::to_string(&created.report).unwrap();
        assert!(!report.contains(SENTINEL), "{report}");
        // The new document keeps the password, so it does not ask again.
        assert_ne!(created.snapshot.password_status(), PasswordStatus::Missing);
        assert!(test(&created.snapshot).entries.iter().all(|entry| {
            entry.verdict.verified() || !matches!(entry.verdict, EntryVerdict::Damaged { .. })
        }));

        let label = format!("{version:?} encrypt_names={encrypt_names}");
        if encrypt_names {
            assert_eq!(
                open(&destination).unwrap_err(),
                ArchiveError::PasswordRequired { entry_id: None },
                "{label}"
            );
        } else {
            let plain = open(&destination).unwrap();
            assert!(
                plain
                    .entries
                    .iter()
                    .filter(|entry| entry.kind == super::super::EntryKind::File && entry.size > 0)
                    .all(|entry| entry.encrypted),
                "{label}"
            );
        }
        let reopened = open_with(&destination, SENTINEL).unwrap();
        for (name, data) in &files {
            let entry = reopened
                .entries
                .iter()
                .find(|entry| &entry.name.display == name)
                .unwrap_or_else(|| panic!("{label}: {name} is missing"));
            assert_eq!(
                &preview(&reopened, entry.id).unwrap(),
                data,
                "{label}: {name}"
            );
        }
        assert_ne!(
            unrar_accepts_with(&destination, SENTINEL),
            Some(false),
            "{label}: unrar t"
        );
        assert_ne!(
            unrar_accepts_with(&destination, "not the password"),
            Some(true),
            "{label}: unrar accepted a wrong password"
        );
    }
}

/// RAR 7.23 stores a file's checksums as MACs keyed by the password with
/// `-p`, where its headers are readable, and as plain checksums with
/// `-hp`, where the encrypted headers hide them (#505). A part of a split
/// file that continues in the next volume checks only its own packed data,
/// with a plain CRC32 under `-p` too, as RAR writes it. ArcForge writes
/// the same forms, in one archive and in each volume of a set, and UnRAR
/// tests both with the password.
#[test]
fn new_rar5_archives_store_checksums_in_the_form_rar_does() {
    use super::super::{
        CreateFormat, CreateOptions, NewArchiveEncryption, create_archive_encrypted,
    };
    use super::tests::{plan, rar_options, sample_folder};
    use super::{RarVersion, RarWriteOptions};

    for (encrypt_names, volume_size) in [
        (false, None),
        (true, None),
        (false, Some(32 * 1024)),
        (true, Some(32 * 1024)),
    ] {
        let label = format!("encrypt_names={encrypt_names} volume_size={volume_size:?}");
        let scratch = Scratch::new();
        let (root, mut files) = sample_folder(&scratch, true);
        // Data that does not compress, to fill more than two volumes.
        let spread = super::volume_tests::noise(100_000, 505);
        fs::write(root.join("spread.bin"), &spread).unwrap();
        files.push(("Field Notes/spread.bin".to_owned(), spread));
        let destination = scratch.0.join("forms.rar");
        let mut options: CreateOptions = rar_options(RarVersion::Rar5, 3, false);
        if let CreateFormat::Rar(RarWriteOptions {
            volume_size: size, ..
        }) = &mut options.format
        {
            *size = volume_size;
        }
        let created = create_archive_encrypted(
            &plan(&[root]),
            &destination,
            &options,
            Some(&NewArchiveEncryption {
                password: password(SENTINEL),
                encrypt_names,
            }),
            &StreamLimits::user_started(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap_or_else(|error| panic!("{label}: {error}"));
        let volumes = if volume_size.is_some() {
            created.report.volumes.clone()
        } else {
            vec![destination.clone()]
        };
        assert!(
            volume_size.is_none() || volumes.len() > 2,
            "{label}: {volumes:?}"
        );

        let mut checked = 0;
        for volume in &volumes {
            let bytes = fs::read(volume).unwrap();
            let parsed = rars::rar50::Archive::parse_with_options(
                &bytes,
                rars::ArchiveReadOptions::with_password(SENTINEL.as_bytes()),
            )
            .unwrap_or_else(|error| panic!("{label}: {error}"));
            for file in parsed.files().filter(|file| !file.is_directory()) {
                let name = String::from_utf8_lossy(&file.name).into_owned();
                let Some(encryption) = file.encryption.as_ref() else {
                    continue;
                };
                // Bit 2 of the encryption record: checksums are MACs.
                let keyed = encryption.flags & 0x0002 != 0;
                assert_eq!(
                    keyed,
                    !encrypt_names && !file.is_split_after(),
                    "{label}: {name}"
                );
                checked += 1;
                // In one archive a file's checksum covers its whole data.
                if volume_size.is_none()
                    && let (Some(stored), Some((_, data))) = (
                        file.data_crc32,
                        files.iter().find(|(path, _)| *path == name),
                    )
                {
                    assert_eq!(
                        stored == crc32fast::hash(data),
                        encrypt_names,
                        "{label}: {name}"
                    );
                }
            }
        }
        assert!(checked >= files.len() - 1, "{label}: {checked}");
        assert_ne!(
            unrar_accepts_with(&volumes[0], SENTINEL),
            Some(false),
            "{label}: unrar t"
        );
    }
}

#[test]
fn a_format_without_encryption_takes_no_password() {
    use super::super::tar::TarWriteOptions;
    use super::super::{
        CreateFormat, CreateOptions, NewArchiveEncryption, create_archive_encrypted,
    };
    use super::tests::{plan, sample_folder};

    let scratch = Scratch::new();
    let (root, _) = sample_folder(&scratch, false);
    let error = create_archive_encrypted(
        &plan(&[root]),
        &scratch.0.join("secret.tar"),
        &CreateOptions {
            format: CreateFormat::Tar(TarWriteOptions::default()),
            ..CreateOptions::default()
        },
        Some(&NewArchiveEncryption {
            password: password(SENTINEL),
            encrypt_names: false,
        }),
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(matches!(error, ArchiveError::Unsupported(_)), "{error:?}");
    assert!(!scratch.0.join("secret.tar").exists());
}
