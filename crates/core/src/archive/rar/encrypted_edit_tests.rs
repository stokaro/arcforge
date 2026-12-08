//! Editing RAR archives whose files are encrypted behind readable headers,
//! and RAR 2.9 to 4 archives with encrypted files or headers (#507): a
//! save writes everything encrypted again with the session's password, and
//! refuses a file that password does not open before writing anything.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::sync::Arc;

use super::super::{
    ArchiveCapability, ArchiveEdits, ArchiveError, ArchiveLimits, ArchivePassword, ArchiveSnapshot,
    CancellationToken, EntryKind, FilenamePolicy, NO_STAGED_FILES, NewArchiveEncryption,
    PasswordEvidence, Renames, SaveTarget, SavedArchive, StreamLimits, Utf8Conversions,
    create_archive_encrypted, open_archive_with_password, preview_entry, save_archive,
};
use super::RarVersion;
use super::tests::{Scratch, fixture, plan, rar_options, sample_folder};

const PASSWORD: &str = "edit-sentinel-507-Пароль";

static NO_CONVERSIONS: Utf8Conversions = Utf8Conversions::new();

fn password(text: &str) -> ArchivePassword {
    ArchivePassword::new(text.to_owned()).unwrap()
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

fn save(
    snapshot: &ArchiveSnapshot,
    removed: &BTreeSet<u64>,
    renamed: &Renames,
    target: SaveTarget<'_>,
) -> Result<SavedArchive, ArchiveError> {
    save_archive(
        snapshot,
        ArchiveEdits {
            removed,
            renamed,
            utf8: &NO_CONVERSIONS,
            archive_comment: None,
            new_folders: &super::super::editing::NO_NEW_FOLDERS,
            files: &NO_STAGED_FILES,
        },
        target,
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
}

fn id(snapshot: &ArchiveSnapshot, name: &str) -> u64 {
    snapshot
        .entries
        .iter()
        .find(|entry| entry.name.display == name)
        .unwrap_or_else(|| panic!("{name}"))
        .id
}

/// A new encrypted archive of the sample folder at `destination`.
fn encrypted(
    scratch: &Scratch,
    destination: &Path,
    version: RarVersion,
    solid: bool,
    encrypt_names: bool,
) -> Vec<(String, Vec<u8>)> {
    let (root, files) = sample_folder(scratch, true);
    create_archive_encrypted(
        &plan(&[root]),
        destination,
        &rar_options(version, 3, solid),
        Some(&NewArchiveEncryption {
            password: password(PASSWORD),
            encrypt_names,
        }),
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    files
}

/// UnRAR, when `ARCFORGE_UNRAR` names it, tests `path` with `text`.
fn unrar_tests(path: &Path, text: &str) -> Option<bool> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let unrar = std::env::var_os("ARCFORGE_UNRAR")?;
    let mut command = Command::new(unrar);
    command.args(["t", "-idq"]);
    if cfg!(windows) {
        command.arg(format!("-p{text}"));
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
        stdin.write_all(format!("{text}\n").as_bytes()).unwrap();
    }
    drop(stdin);
    Some(child.wait().unwrap().success())
}

#[test]
fn encrypted_rar5_and_rar4_archives_save_with_the_session_password() {
    for (version, solid, encrypt_names) in [
        (RarVersion::Rar5, false, false),
        (RarVersion::Rar5, true, false),
        (RarVersion::Rar4, false, false),
        (RarVersion::Rar4, true, false),
        (RarVersion::Rar4, false, true),
        (RarVersion::Rar4, true, true),
    ] {
        let label = format!("{version:?} solid={solid} encrypt_names={encrypt_names}");
        let scratch = Scratch::new();
        let path = scratch.0.join("locked.rar");
        let files = encrypted(&scratch, &path, version, solid, encrypt_names);
        let source = open_with(&path, PASSWORD).unwrap();
        assert!(
            source.capabilities().supports(ArchiveCapability::Delete),
            "{label}: {:?}",
            source.warnings
        );
        let removed = BTreeSet::from([id(&source, "Field Notes/readings.csv")]);
        let renamed = Renames::from([(
            id(&source, "Field Notes/days/late/README.txt"),
            Arc::from("Field Notes/days/late/READ ME.txt"),
        )]);
        let output = scratch.0.join("saved.rar");
        save(&source, &removed, &renamed, SaveTarget::NewFile(&output))
            .unwrap_or_else(|error| panic!("{label}: {error}"));

        let saved = open_with(&output, PASSWORD).unwrap();
        let expected: BTreeMap<String, Vec<u8>> = files
            .iter()
            .filter(|(name, _)| name != "Field Notes/readings.csv")
            .map(|(name, data)| {
                let name = name.replace("README.txt", "READ ME.txt");
                (name, data.clone())
            })
            .collect();
        for (name, data) in &expected {
            let entry = saved
                .entries
                .iter()
                .find(|entry| &entry.name.display == name)
                .unwrap_or_else(|| panic!("{label}: {name} is missing"));
            let original = source
                .entries
                .iter()
                .find(|entry| entry.name.display == name.replace("READ ME.txt", "README.txt"))
                .unwrap();
            assert_eq!(entry.encrypted, original.encrypted, "{label}: {name}");
            assert!(
                entry.encrypted || data.is_empty(),
                "{label}: {name} is not encrypted"
            );
            let preview = preview_entry(
                &saved,
                entry.id,
                &ArchiveLimits::default(),
                &CancellationToken::new(),
            )
            .unwrap_or_else(|error| panic!("{label}: {name}: {error}"));
            assert_eq!(&preview.bytes, data, "{label}: {name}");
        }
        assert_eq!(
            saved
                .entries
                .iter()
                .filter(|entry| entry.kind == EntryKind::File)
                .count(),
            expected.len(),
            "{label}"
        );
        assert_ne!(unrar_tests(&output, PASSWORD), Some(false), "{label}");
        assert_ne!(unrar_tests(&output, "not it"), Some(true), "{label}");
    }
}

/// Every file of `snapshot`, by name: whether it is encrypted, and its data.
fn contents(snapshot: &ArchiveSnapshot) -> BTreeMap<String, (bool, Vec<u8>)> {
    snapshot
        .entries
        .iter()
        .filter(|entry| entry.kind == EntryKind::File)
        .map(|entry| {
            let preview = preview_entry(
                snapshot,
                entry.id,
                &ArchiveLimits::default(),
                &CancellationToken::new(),
            )
            .unwrap_or_else(|error| panic!("{}: {error}", entry.name.display));
            (entry.name.display.clone(), (entry.encrypted, preview.bytes))
        })
        .collect()
}

#[test]
fn official_archives_keep_each_files_cipher_through_a_save() {
    // RAR 2.9 to 4 AES with readable and with encrypted headers, the RAR
    // 1.5 and 2.0 ciphers, plain and encrypted files side by side, and RAR 5
    // AES. RAR itself writes none of the old ciphers any more; a save keeps
    // the one each file has.
    for (name, text) in [
        ("rar15_40/encrypted/rar4_password.rar", "password"),
        ("rar15_40/encrypted/rar4_header_encrypted.rar", "password"),
        ("rar15_40/rar154/readme_154_password.rar", "password"),
        ("rar15_40/rar202/comment_psw.rar", "password"),
        (
            "rar15_40/encrypted/rar4_mixed_visible_names_password.rar",
            "known-pass",
        ),
        ("rar50/password_aes.rar", "password"),
    ] {
        let scratch = Scratch::new();
        let path = scratch.0.join("source.rar");
        fs::copy(fixture(name), &path).unwrap();
        let source = open_with(&path, text).unwrap();
        assert!(
            source.capabilities().supports(ArchiveCapability::Delete),
            "{name}: {:?}",
            source.warnings
        );
        let before = contents(&source);
        let first = before.keys().next().unwrap().clone();
        let renamed = Renames::from([(id(&source, &first), Arc::from("renamed.bin"))]);
        let output = scratch.0.join("saved.rar");
        save(
            &source,
            &BTreeSet::new(),
            &renamed,
            SaveTarget::NewFile(&output),
        )
        .unwrap_or_else(|error| panic!("{name}: {error}"));
        let mut after = contents(&open_with(&output, text).unwrap());
        let moved = after.remove("renamed.bin").expect("the renamed file");
        assert_eq!(before.get(&first), Some(&moved), "{name}");
        let mut expected = before.clone();
        expected.remove(&first);
        assert_eq!(after, expected, "{name}");
        // UnRAR finds the same in the saved archive as in the source; the
        // RAR 2.0 sample has a comment UnRAR 7 calls corrupt in both.
        assert_eq!(
            unrar_tests(&output, text),
            unrar_tests(&path, text),
            "{name}"
        );
    }
}

#[test]
fn a_save_without_the_password_asks_for_it_and_writes_nothing() {
    for version in [RarVersion::Rar5, RarVersion::Rar4] {
        let scratch = Scratch::new();
        let path = scratch.0.join("locked.rar");
        encrypted(&scratch, &path, version, false, false);
        let bytes = fs::read(&path).unwrap();
        let source = super::tests::open(&path).unwrap();
        assert!(source.capabilities().supports(ArchiveCapability::Delete));
        let removed = BTreeSet::from([id(&source, "Field Notes/readings.csv")]);
        let output = scratch.0.join("saved.rar");
        for target in [SaveTarget::NewFile(&output), SaveTarget::ReplaceSource] {
            let error = save(&source, &removed, &Renames::new(), target).unwrap_err();
            assert!(
                matches!(error, ArchiveError::PasswordRequired { entry_id: Some(id) }
                    if source.entries.iter().any(|entry| entry.id == id && entry.kind == EntryKind::File && entry.encrypted)),
                "{version:?}: {error:?}"
            );
        }
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 2, "{version:?}");
    }
}

#[test]
fn a_wrong_password_is_refused_before_anything_is_written() {
    // A RAR 5 file's check value refuses a wrong password when it is given,
    // so the session never holds one that opens no file.
    let scratch = Scratch::new();
    let path = scratch.0.join("locked.rar");
    encrypted(&scratch, &path, RarVersion::Rar5, false, false);
    assert!(matches!(
        open_with(&path, "not the password"),
        Err(ArchiveError::WrongPassword {
            evidence: PasswordEvidence::CheckValue,
            ..
        })
    ));
    // RAR 1.5 to 4 files have no check value: a save decodes them and
    // checks them against their CRC32 first.
    for solid in [false, true] {
        let label = format!("solid={solid}");
        let scratch = Scratch::new();
        let path = scratch.0.join("locked.rar");
        encrypted(&scratch, &path, RarVersion::Rar4, solid, false);
        let bytes = fs::read(&path).unwrap();
        let source = open_with(&path, "not the password").unwrap();
        let removed = BTreeSet::from([id(&source, "Field Notes/readings.csv")]);
        let output = scratch.0.join("saved.rar");
        for target in [SaveTarget::NewFile(&output), SaveTarget::ReplaceSource] {
            let error = save(&source, &removed, &Renames::new(), target).unwrap_err();
            assert!(
                matches!(
                    error,
                    ArchiveError::WrongPassword {
                        entry_id: Some(_),
                        ..
                    }
                ),
                "{label}: {error:?}"
            );
        }
        assert_eq!(fs::read(&path).unwrap(), bytes, "{label}");
        assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 2, "{label}");
    }
}

/// A non-solid archive with `a.txt` under `first`, `b.txt` under `second`
/// and a plain `c.txt`.
fn two_passwords(path: &Path, version: rars::ArchiveVersion, first: &str, second: &str) {
    let mut builder = rars::Builder::new(version);
    for name in ["a.txt", "b.txt", "c.txt"] {
        // A Unix mode, as ArcForge's own archives carry. Without one, rars
        // records an MS-DOS host in RAR 4, and UnRAR for Windows then turns
        // the password into the OEM code page, where it has no Cyrillic.
        builder
            .add_bytes(
                name.as_bytes().to_vec(),
                format!("the text of {name}\n").repeat(40).into_bytes(),
                None,
                Some(0o100_644),
            )
            .unwrap();
    }
    builder
        .set_entry_encryption(b"a.txt", Some(first.as_bytes().to_vec()), None)
        .unwrap();
    builder
        .set_entry_encryption(b"b.txt", Some(second.as_bytes().to_vec()), None)
        .unwrap();
    builder.write_to_path(path, None).unwrap();
}

#[test]
fn files_under_another_password_are_refused_by_name_until_deleted() {
    for version in [rars::ArchiveVersion::Rar50, rars::ArchiveVersion::Rar40] {
        let scratch = Scratch::new();
        let path = scratch.0.join("two.rar");
        two_passwords(&path, version, PASSWORD, "another one");
        let bytes = fs::read(&path).unwrap();
        let source = open_with(&path, PASSWORD).unwrap();
        let renamed = Renames::from([(id(&source, "c.txt"), Arc::from("plain.txt"))]);
        let output = scratch.0.join("saved.rar");
        let error = save(
            &source,
            &BTreeSet::new(),
            &renamed,
            SaveTarget::NewFile(&output),
        )
        .unwrap_err();
        let ArchiveError::Unsupported(message) = &error else {
            panic!("{version:?}: {error:?}");
        };
        assert!(message.starts_with("b.txt "), "{version:?}: {message}");
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert!(!output.exists());

        // Without b.txt, the one password opens every file the save keeps.
        let removed = BTreeSet::from([id(&source, "b.txt")]);
        save(&source, &removed, &renamed, SaveTarget::NewFile(&output))
            .unwrap_or_else(|error| panic!("{version:?}: {error}"));
        let saved = contents(&open_with(&output, PASSWORD).unwrap());
        assert_eq!(
            saved.keys().map(String::as_str).collect::<Vec<_>>(),
            ["a.txt", "plain.txt"],
            "{version:?}"
        );
        assert!(saved["a.txt"].0 && !saved["plain.txt"].0, "{version:?}");
        assert_ne!(unrar_tests(&output, PASSWORD), Some(false), "{version:?}");
    }
}

#[test]
fn a_file_the_password_does_not_decrypt_in_a_wild_archive_is_named() {
    // libarchive's sample: b.txt decrypts with `password`; RAR itself
    // rejects d.txt with a checksum or password error.
    let scratch = Scratch::new();
    let path = scratch.0.join("mixed.rar");
    fs::copy(
        fixture("rar15_40/encrypted/per_file_rar4_libarchive_mixed.rar"),
        &path,
    )
    .unwrap();
    let source = open_with(&path, "password").unwrap();
    let output = scratch.0.join("saved.rar");
    let renamed = Renames::from([(id(&source, "a.txt"), Arc::from("first.txt"))]);
    let error = save(
        &source,
        &BTreeSet::new(),
        &renamed,
        SaveTarget::NewFile(&output),
    )
    .unwrap_err();
    let ArchiveError::Unsupported(message) = &error else {
        panic!("{error:?}");
    };
    assert!(message.starts_with("d.txt does not decrypt"), "{message}");
    assert!(!output.exists());
}

/// RAR draws a salt for each password it encrypts with, so a save checks a
/// RAR 4 password by decoding one file of each salt, the smallest, and copies
/// the others as they are, as it copies the files of an archive without
/// encryption: a damaged large file does not stop it, and the save says the
/// copies were not checked.
#[test]
fn a_rar4_password_is_checked_by_one_file_of_each_salt() {
    let scratch = Scratch::new();
    let path = scratch.0.join("locked.rar");
    let files = encrypted(&scratch, &path, RarVersion::Rar4, false, false);
    let largest = &files.iter().max_by_key(|(_, data)| data.len()).unwrap().0;
    super::rewrite_tests::damage(&path, largest.as_bytes());
    let source = open_with(&path, PASSWORD).unwrap();
    let renamed = Renames::from([(
        id(&source, "Field Notes/days/late/README.txt"),
        Arc::from("Field Notes/days/late/READ ME.txt"),
    )]);
    let output = scratch.0.join("saved.rar");
    let saved = save(
        &source,
        &BTreeSet::new(),
        &renamed,
        SaveTarget::NewFile(&output),
    )
    .unwrap();
    assert!(saved.report.retained_unverified > 0, "{:?}", saved.report);
}

/// A RAR 5 archive of two files whose comment is encrypted, which UnRAR 7.23
/// shows only with the password; the files are encrypted too when `files`
/// is set.
fn encrypted_comment(path: &Path, files: bool) {
    let mut builder = rars::Builder::new(rars::ArchiveVersion::Rar50)
        .comment(Some(COMMENT.as_bytes().to_vec()))
        .archive_comment_password(Some(PASSWORD.as_bytes().to_vec()))
        .password(files.then(|| PASSWORD.as_bytes().to_vec()));
    for name in ["a.txt", "b.txt"] {
        builder
            .add_bytes(
                name.as_bytes().to_vec(),
                format!("the text of {name}\n").repeat(40).into_bytes(),
                None,
                None,
            )
            .unwrap();
    }
    builder.write_to_path(path, None).unwrap();
}

const COMMENT: &str = "The comment is only for those with the password.";

/// The archive comment `path` shows with the password, and whether its data
/// is encrypted.
fn saved_comment(path: &Path) -> (Option<String>, bool) {
    let archive = rars::rar50::Archive::parse_with_options(
        &fs::read(path).unwrap(),
        rars::ArchiveReadOptions::with_password(PASSWORD.as_bytes()),
    )
    .unwrap();
    let encrypted = archive.blocks.iter().any(|block| {
        matches!(block, rars::rar50::Block::Service(service)
            if service.name == b"CMT" && service.encrypted)
    });
    let snapshot = open_with(path, PASSWORD).unwrap();
    let text = super::super::archive_properties(
        &snapshot,
        &BTreeSet::new(),
        &BTreeSet::new(),
        &CancellationToken::new(),
    )
    .unwrap()
    .comment
    .text;
    (text, encrypted)
}

#[test]
fn an_encrypted_comment_behind_readable_headers_is_kept_encrypted() {
    for files in [false, true] {
        let scratch = Scratch::new();
        let path = scratch.0.join("comment.rar");
        encrypted_comment(&path, files);
        let bytes = fs::read(&path).unwrap();
        // Opened with the password, as the CLI does and as the desktop
        // reopens what it saved; and opened without it, then unlocked, as
        // the desktop opens readable headers.
        let unlocked = super::tests::open(&path).unwrap();
        assert_eq!(
            unlocked.password_status(),
            super::super::PasswordStatus::Missing,
            "files {files}"
        );
        unlocked
            .unlock(&password(PASSWORD), None, &CancellationToken::new())
            .unwrap();
        for (how, source) in [
            ("opened", open_with(&path, PASSWORD).unwrap()),
            ("unlocked", unlocked),
        ] {
            let renamed = Renames::from([(id(&source, "a.txt"), Arc::from("renamed.txt"))]);
            let output = scratch.0.join(format!("{how}.rar"));
            save(
                &source,
                &BTreeSet::new(),
                &renamed,
                SaveTarget::NewFile(&output),
            )
            .unwrap_or_else(|error| panic!("files {files}, {how}: {error}"));
            assert_eq!(
                saved_comment(&output),
                (Some(COMMENT.to_owned()), true),
                "files {files}, {how}"
            );
        }
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
}

#[test]
fn a_wrong_password_for_an_encrypted_comment_writes_nothing() {
    // Only the comment is encrypted, so no file's check value refuses the
    // password when it is given; the save reads the comment first.
    let scratch = Scratch::new();
    let path = scratch.0.join("comment.rar");
    encrypted_comment(&path, false);
    let bytes = fs::read(&path).unwrap();
    let source = super::tests::open(&path).unwrap();
    source
        .unlock(
            &password("not the password"),
            None,
            &CancellationToken::new(),
        )
        .unwrap();
    let removed = BTreeSet::from([id(&source, "a.txt")]);
    let output = scratch.0.join("saved.rar");
    let error = save(
        &source,
        &removed,
        &Renames::new(),
        SaveTarget::NewFile(&output),
    )
    .unwrap_err();
    assert!(
        matches!(error, ArchiveError::WrongPassword { .. }),
        "{error:?}"
    );
    assert!(!output.exists());
    assert_eq!(fs::read(&path).unwrap(), bytes);
}
