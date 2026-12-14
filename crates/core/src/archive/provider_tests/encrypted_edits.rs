//! Saving ZIPs with encrypted files (#77): what a save keeps as it is, what
//! it encrypts, and a change of the password.

use super::add_files::{no_edits, write_file};
use super::methods::{PASSWORD, corpus, id, open_with, password, payload, read, test};
use super::*;

const NEW: &str = "another sentinel-ß-9f2c";

fn save(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    target: SaveTarget<'_>,
) -> Result<SavedArchive, ArchiveError> {
    save_archive(
        snapshot,
        edits,
        target,
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
}

fn staged(path: &Path, data: &[u8]) -> StagedInput {
    write_file(path, data, Some(1_700_000_000));
    StagedInput::new_for_test(path.to_path_buf())
}

fn set(text: &str) -> StagedFiles {
    StagedFiles {
        password: Some(PasswordChange::Set(password(text))),
        ..StagedFiles::new()
    }
}

/// The stored bytes of an entry, as the archive has them.
fn stored(path: &Path, snapshot: &ArchiveSnapshot, name: &str) -> Vec<u8> {
    let bytes = fs::read(path).unwrap();
    bytes[super::methods::data_range(&bytes, snapshot, id(snapshot, name))].to_vec()
}

fn assert_verified(snapshot: &ArchiveSnapshot) {
    for (entry, verdict) in snapshot.entries.iter().zip(test(snapshot)) {
        assert!(
            matches!(verdict, EntryVerdict::Verified { .. }),
            "{}: {verdict:?}",
            entry.name.display
        );
    }
}

fn only_source_left(file: &TempArchive) {
    let names: Vec<_> = fs::read_dir(&file.directory)
        .unwrap()
        .map(|item| item.unwrap().file_name())
        .filter(|name| name != "disk")
        .collect();
    assert_eq!(names, ["fixture.zip"], "nothing is left beside the source");
}

/// Every kind of edit of an encrypted archive: what stays is the same bytes,
/// and what is new is encrypted with the same password.
#[test]
fn edits_keep_encrypted_files_as_they_are_and_encrypt_new_ones() {
    for name in [
        "7zip-aes256.zip",
        "7zip-aes128.zip",
        "7zip-zipcrypto.zip",
        "libarchive-xz-aes128.zip",
    ] {
        let original = corpus(name);
        let file = TempArchive::new(&original);
        let snapshot = open_with(&file.path, PASSWORD).unwrap();
        let disk = file.directory.join("disk");
        let names: Vec<_> = snapshot
            .entries
            .iter()
            .map(|entry| entry.name.display.clone())
            .collect();
        let first = names[0].clone();
        let mut files = StagedFiles::new();
        files.added.insert(
            Arc::from("added/new.txt"),
            staged(&disk.join("new.txt"), &payload("new.txt")),
        );
        files
            .added
            .insert(Arc::from("added/empty"), staged(&disk.join("empty"), b""));
        files.copied.insert(Arc::from("copy of it.txt"), 0);
        let mut removed = BTreeSet::new();
        let mut renamed = Renames::new();
        renamed.insert(0, Arc::from("renamed.txt"));
        if names.len() > 1 {
            removed.insert(1);
        }
        if names.len() > 2 {
            files.replaced.insert(
                2,
                staged(
                    &disk.join("replacement"),
                    b"a replacement that does not deflate",
                ),
            );
        }
        let destination = file.directory.join("saved.zip");
        let saved = save(
            &snapshot,
            ArchiveEdits {
                renamed: &renamed,
                ..no_edits(&removed, &files)
            },
            SaveTarget::NewFile(&destination),
        )
        .unwrap();
        assert_eq!(fs::read(&file.path).unwrap(), original, "{name}");
        let replaced = u64::from(names.len() > 2);
        assert_eq!(
            saved.report.encryption,
            Some(RewriteEncryption {
                password: RewritePassword::Kept,
                files_encrypted: 2 + replaced,
                files_decrypted: 0,
                names_encrypted: None,
            })
        );
        // The saved document needs no password again.
        assert_verified(&saved.snapshot);
        assert_eq!(saved.snapshot.password_status(), PasswordStatus::Checked);

        let written = open_with(&destination, PASSWORD).unwrap();
        assert!(
            written.entries.iter().all(|entry| entry.encrypted),
            "{name}"
        );
        assert_verified(&written);
        for copied in ["renamed.txt", "copy of it.txt"] {
            assert_eq!(
                read(&written, id(&written, copied)).unwrap(),
                payload(&first)
            );
            assert_eq!(
                stored(&destination, &written, copied),
                stored(&file.path, &snapshot, &first),
                "{name}: the encrypted bytes are the same"
            );
        }
        for (added, data) in [
            ("added/new.txt", payload("new.txt")),
            ("added/empty", Vec::new()),
        ] {
            let entry = &written.entries[usize::try_from(id(&written, added)).unwrap()];
            assert_eq!(read(&written, entry.id).unwrap(), data);
            assert_eq!(entry.compression_method, 99);
            assert!(
                entry.raw_extra_hex.contains("0199070002004145030"),
                "AE-2 with a 256-bit key: {}",
                entry.raw_extra_hex
            );
            assert_eq!(entry.crc32, 0);
            assert!(entry.container.checksums.is_empty());
        }
        if names.len() > 2 {
            let entry = &written.entries[usize::try_from(id(&written, &names[2])).unwrap()];
            assert_eq!(entry.compression_method, 99);
            assert_eq!(
                read(&written, entry.id).unwrap(),
                b"a replacement that does not deflate"
            );
            for kept in &names[3..] {
                assert_eq!(
                    stored(&destination, &written, kept),
                    stored(&file.path, &snapshot, kept)
                );
            }
        }
        assert!(matches!(
            open_with(&destination, "wrong").unwrap_err(),
            ArchiveError::WrongPassword { .. }
        ));
    }
}

/// A new password writes every file again, from any encryption and from
/// none, and the old one no longer opens anything.
#[test]
fn a_new_password_encrypts_every_file() {
    for (name, old) in [
        ("7zip-plain.zip", None),
        ("cpython-plain.zip", None),
        ("7zip-aes256.zip", Some(PASSWORD)),
        ("7zip-aes192.zip", Some(PASSWORD)),
        ("7zip-zipcrypto.zip", Some(PASSWORD)),
        ("pyzipper-ae1.zip", Some(PASSWORD)),
        ("pyzipper-ae2.zip", Some(PASSWORD)),
        ("infozip-zipcrypto.zip", Some(PASSWORD)),
        ("libarchive-zstd-zipcrypt.zip", Some(PASSWORD)),
        ("libarchive-aes256-utf8-password.zip", Some("пароль-77")),
    ] {
        let original = corpus(name);
        let file = TempArchive::new(&original);
        let snapshot = match old {
            Some(old) => open_with(&file.path, old).unwrap(),
            None => file.open(),
        };
        let contents: Vec<_> = snapshot
            .entries
            .iter()
            .filter(|entry| !entry.is_directory)
            .map(|entry| {
                (
                    entry.name.display.clone(),
                    entry.container.codec.clone(),
                    read(&snapshot, entry.id).unwrap(),
                )
            })
            .collect();
        let destination = file.directory.join("saved.zip");
        let removed = BTreeSet::new();
        let saved = save(
            &snapshot,
            no_edits(&removed, &set(NEW)),
            SaveTarget::NewFile(&destination),
        )
        .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(fs::read(&file.path).unwrap(), original);
        assert_eq!(
            saved.report.encryption,
            Some(RewriteEncryption {
                password: if old.is_some() {
                    RewritePassword::Changed
                } else {
                    RewritePassword::Set
                },
                files_encrypted: contents.len() as u64,
                files_decrypted: 0,
                names_encrypted: None,
            })
        );
        assert_verified(&saved.snapshot);
        let written = open_with(&destination, NEW).unwrap();
        assert_verified(&written);
        assert_eq!(written.entries.len(), snapshot.entries.len());
        for (path, codec, data) in &contents {
            let entry = &written.entries[usize::try_from(id(&written, path)).unwrap()];
            assert_eq!(read(&written, entry.id).unwrap(), *data, "{name} {path}");
            assert_eq!(entry.container.codec, *codec, "the method stays");
            assert_eq!((entry.compression_method, entry.crc32), (99, 0));
        }
        assert!(
            !written
                .entries
                .iter()
                .any(|entry| entry.is_directory && entry.encrypted)
        );
        if let Some(old) = old {
            match open_with(&destination, old) {
                Err(ArchiveError::WrongPassword {
                    evidence: PasswordEvidence::CheckValue,
                    ..
                }) => {}
                Ok(unverified) => {
                    // The preliminary AES password check can match by chance.
                    // A complete read must reject the old password for every file.
                    for (path, _, _) in &contents {
                        let error = read(&unverified, id(&unverified, path))
                            .expect_err("the previous password opened a rewritten entry");
                        assert!(
                            matches!(
                                error,
                                ArchiveError::WrongPassword { .. }
                                    | ArchiveError::InvalidArchive(_)
                            ),
                            "{name} {path}: {error}"
                        );
                    }
                }
                Err(error) => panic!("{name}: {error}"),
            }
        }
    }
}

/// The same password with the same content gives other bytes each time: the
/// salt is random.
#[test]
fn each_encryption_has_its_own_salt() {
    let file = TempArchive::new(&corpus("7zip-plain.zip"));
    let snapshot = file.open();
    let removed = BTreeSet::new();
    let mut seen = BTreeSet::new();
    for attempt in 0..3 {
        let destination = file.directory.join(format!("{attempt}.zip"));
        save(
            &snapshot,
            no_edits(&removed, &set(NEW)),
            SaveTarget::NewFile(&destination),
        )
        .unwrap();
        let written = open_with(&destination, NEW).unwrap();
        for entry in &written.entries {
            let data = stored(&destination, &written, &entry.name.display);
            assert!(seen.insert(data[..16].to_vec()), "a salt was used twice");
        }
    }
}

#[test]
fn removing_the_password_writes_plain_files() {
    for name in [
        "7zip-aes256.zip",
        "7zip-zipcrypto.zip",
        "pyzipper-ae1.zip",
        "pyzipper-ae2.zip",
        "infozip-zipcrypto.zip",
        "libarchive-zstd-aes256.zip",
    ] {
        let file = TempArchive::new(&corpus(name));
        let snapshot = open_with(&file.path, PASSWORD).unwrap();
        let disk = file.directory.join("disk");
        let mut files = StagedFiles {
            password: Some(PasswordChange::Remove),
            ..StagedFiles::new()
        };
        files.added.insert(
            Arc::from("new.txt"),
            staged(&disk.join("new.txt"), &payload("new.txt")),
        );
        let destination = file.directory.join("saved.zip");
        let removed = BTreeSet::new();
        let saved = save(
            &snapshot,
            no_edits(&removed, &files),
            SaveTarget::NewFile(&destination),
        )
        .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(
            saved.report.encryption.unwrap().password,
            RewritePassword::Removed
        );
        assert_eq!(saved.snapshot.password_status(), PasswordStatus::NotNeeded);
        let written = open_archive(
            &destination,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap();
        assert_verified(&written);
        for entry in &snapshot.entries {
            let plain =
                &written.entries[usize::try_from(id(&written, &entry.name.display)).unwrap()];
            assert!(!plain.encrypted);
            assert!(!plain.raw_extra_hex.contains("0199070"));
            assert!(!plain.raw_local_extra_hex.contains("0199070"));
            if entry.is_directory {
                continue;
            }
            let data = read(&snapshot, entry.id).unwrap();
            assert_eq!(read(&written, plain.id).unwrap(), data);
            assert_eq!(plain.crc32, crc32fast::hash(&data), "{name}");
        }
    }
}

#[test]
fn a_save_over_the_archive_itself_keeps_the_new_password() {
    let file = TempArchive::new(&corpus("7zip-zipcrypto.zip"));
    let snapshot = open_with(&file.path, PASSWORD).unwrap();
    let removed = BTreeSet::new();
    let saved = save(
        &snapshot,
        no_edits(&removed, &set(NEW)),
        SaveTarget::ReplaceSource,
    )
    .unwrap();
    assert_verified(&saved.snapshot);
    // And again, from the saved document.
    let again = save(
        &saved.snapshot,
        no_edits(&BTreeSet::from([0]), &StagedFiles::new()),
        SaveTarget::ReplaceSource,
    )
    .unwrap();
    assert_verified(&again.snapshot);
    assert_verified(&open_with(&file.path, NEW).unwrap());
}

#[test]
fn a_save_asks_for_the_password_before_it_writes() {
    for name in ["7zip-aes256.zip", "7zip-zipcrypto.zip"] {
        let original = corpus(name);
        let file = TempArchive::new(&original);
        let snapshot = file.open();
        let disk = file.directory.join("disk");
        let mut added = StagedFiles::new();
        added
            .added
            .insert(Arc::from("new.txt"), staged(&disk.join("new.txt"), b"new"));
        let everything: BTreeSet<_> = (0..snapshot.entries.len() as u64).collect();
        for (removed, files) in [
            (BTreeSet::from([0]), StagedFiles::new()),
            (BTreeSet::new(), set(NEW)),
            (BTreeSet::new(), added.clone()),
            // A new file beside encrypted ones needs it too, even when none
            // of them stays.
            (everything, added),
        ] {
            let destination = file.directory.join("saved.zip");
            let error = save(
                &snapshot,
                no_edits(&removed, &files),
                SaveTarget::NewFile(&destination),
            )
            .unwrap_err();
            assert!(
                matches!(error, ArchiveError::PasswordRequired { entry_id: Some(_) }),
                "{error:?}"
            );
            only_source_left(&file);
        }
        assert_eq!(fs::read(&file.path).unwrap(), original);
    }
}

#[test]
fn a_file_under_another_password_is_named_and_can_be_deleted() {
    let file = TempArchive::new(&corpus("7zip-mixed-passwords.zip"));
    let snapshot = open_with(&file.path, PASSWORD).unwrap();
    let destination = file.directory.join("saved.zip");
    let plain = id(&snapshot, "plain.txt");
    for files in [StagedFiles::new(), set(NEW)] {
        let error = save(
            &snapshot,
            no_edits(&BTreeSet::from([plain]), &files),
            SaveTarget::NewFile(&destination),
        )
        .unwrap_err();
        let ArchiveError::Unsupported(reason) = error else {
            panic!("{error:?}");
        };
        assert!(
            reason.starts_with("second.txt has another password"),
            "{reason}"
        );
        only_source_left(&file);
    }
    let removed = BTreeSet::from([id(&snapshot, "second.txt")]);
    let saved = save(
        &snapshot,
        no_edits(&removed, &StagedFiles::new()),
        SaveTarget::NewFile(&destination),
    )
    .unwrap();
    assert_verified(&saved.snapshot);
    for entry in &saved.snapshot.entries {
        // A plain file stays plain.
        assert_eq!(entry.encrypted, entry.name.display != "plain.txt");
    }
}

/// A password that only passed ZipCrypto's one check byte does not lock new
/// files in the archive.
#[test]
fn a_password_nothing_proved_encrypts_nothing() {
    let file = TempArchive::new(&corpus("libarchive-zstd-zipcrypt.zip"));
    let snapshot = file.open();
    let cancel = CancellationToken::new();
    let passed = (0..5000)
        .map(|number| password(&format!("wrong-{number}")))
        .find(|wrong| snapshot.unlock(wrong, Some(0), &cancel).is_ok());
    assert!(passed.is_some(), "one of them passes the check byte");
    let disk = file.directory.join("disk");
    let mut files = StagedFiles::new();
    files
        .added
        .insert(Arc::from("new.txt"), staged(&disk.join("new.txt"), b"new"));
    for removed in [BTreeSet::new(), BTreeSet::from([0])] {
        let error = save(
            &snapshot,
            no_edits(&removed, &files),
            SaveTarget::NewFile(&file.directory.join("saved.zip")),
        )
        .unwrap_err();
        assert_eq!(
            error,
            ArchiveError::WrongPassword {
                entry_id: Some(0),
                evidence: PasswordEvidence::Checksum
            }
        );
        only_source_left(&file);
    }
}

/// Damage in a file the save keeps stops it, and the message names the file
/// of the source.
#[test]
fn damaged_encrypted_data_is_never_saved() {
    for (name, entry) in [
        ("7zip-aes256.zip", "lzma.txt"),
        ("pyzipper-ae2.zip", "stored-256.txt"),
        ("7zip-zipcrypto.zip", "lzma.txt"),
    ] {
        let bytes = corpus(name);
        let listing = TempArchive::new(&bytes).open();
        let damaged = id(&listing, entry);
        let mut changed = bytes.clone();
        changed[super::methods::data_range(&bytes, &listing, damaged).end - 3] ^= 1;
        let file = TempArchive::new(&changed);
        let snapshot = open_with(&file.path, PASSWORD).unwrap();
        for files in [
            StagedFiles::new(),
            set(NEW),
            StagedFiles {
                password: Some(PasswordChange::Remove),
                ..StagedFiles::new()
            },
        ] {
            let error = save(
                &snapshot,
                no_edits(&BTreeSet::from([0]), &files),
                SaveTarget::NewFile(&file.directory.join("saved.zip")),
            )
            .unwrap_err();
            match &error {
                ArchiveError::InvalidArchive(reason) => {
                    assert!(reason.contains(&format!("entry {damaged} ")), "{reason}");
                }
                ArchiveError::WrongPassword {
                    entry_id,
                    evidence: PasswordEvidence::Checksum,
                } => assert_eq!(*entry_id, Some(damaged)),
                other => panic!("{name}: {other:?}"),
            }
            only_source_left(&file);
        }
        assert_eq!(fs::read(&file.path).unwrap(), changed);
    }
}

#[test]
fn there_is_no_password_to_remove_from_a_plain_archive() {
    let file = TempArchive::new(&corpus("7zip-plain.zip"));
    let files = StagedFiles {
        password: Some(PasswordChange::Remove),
        ..StagedFiles::new()
    };
    let error = save(
        &file.open(),
        no_edits(&BTreeSet::new(), &files),
        SaveTarget::NewFile(&file.directory.join("saved.zip")),
    )
    .unwrap_err();
    assert!(matches!(error, ArchiveError::Unsupported(_)), "{error:?}");
    only_source_left(&file);
}

#[test]
fn the_review_and_the_report_never_hold_a_password() {
    let file = TempArchive::new(&corpus("7zip-zipcrypto.zip"));
    let snapshot = open_with(&file.path, PASSWORD).unwrap();
    let files = set(NEW);
    let destination = file.directory.join("saved.zip");
    let removed = BTreeSet::new();
    let edits = no_edits(&removed, &files);
    let review = preview_archive_rewrite(
        &snapshot,
        edits,
        SaveTarget::NewFile(&destination),
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(
        review.encryption.unwrap().password,
        RewritePassword::Changed
    );
    let mut seen = format!("{review:?}{}", serde_json::to_string(&review).unwrap());
    let saved = save(&snapshot, edits, SaveTarget::NewFile(&destination)).unwrap();
    seen.push_str(&format!(
        "{files:?}{:?}{}{:?}",
        saved.report,
        serde_json::to_string(&saved.report).unwrap(),
        saved.snapshot
    ));
    assert!(!seen.contains("sentinel") && !seen.contains(PASSWORD));
    let digest = format!(
        "{:x}",
        sha2::Digest::finalize(sha2::Digest::chain_update(
            <sha2::Sha256 as sha2::Digest>::new(),
            NEW
        ))
    );
    assert!(!seen.contains(&digest));
}

/// A full disk, Stop and a source that changes under the save: each leaves
/// the original as it was and nothing beside it.
#[test]
fn a_password_change_that_fails_leaves_the_original() {
    let original = corpus("7zip-aes256.zip");
    let file = TempArchive::new(&original);
    let snapshot = open_with(&file.path, PASSWORD).unwrap();
    let destination = file.directory.join("saved.zip");
    let removed = BTreeSet::new();
    let files = set(NEW);
    {
        let _space =
            crate::archive::free_space::test_space::set(crate::archive::FREE_SPACE_RESERVE);
        for target in [SaveTarget::NewFile(&destination), SaveTarget::ReplaceSource] {
            let error = save(&snapshot, no_edits(&removed, &files), target).unwrap_err();
            assert!(
                matches!(error, ArchiveError::InsufficientSpace { .. }),
                "{error:?}"
            );
            only_source_left(&file);
        }
    }
    // Stop at each step the save reports, from the first to the last.
    for stop_at in 0.. {
        let cancel = CancellationToken::new();
        let seen = std::sync::Arc::new(AtomicU64::new(0));
        let progress = {
            let (cancel, seen) = (cancel.clone(), Arc::clone(&seen));
            WorkProgressSink::new(move |_| {
                if seen.fetch_add(1, Ordering::Relaxed) == stop_at {
                    cancel.cancel();
                }
            })
        };
        let result = save_archive_with_progress(
            &snapshot,
            no_edits(&removed, &files),
            SaveTarget::NewFile(&destination),
            &StreamLimits::default(),
            &cancel,
            &progress,
        );
        match result {
            Err(error) => {
                assert_eq!(error, ArchiveError::Cancelled, "step {stop_at}");
                only_source_left(&file);
            }
            Ok(_) => {
                assert!(stop_at > 2, "the save reports only {stop_at} steps");
                fs::remove_file(&destination).unwrap();
                break;
            }
        }
    }
    assert_eq!(fs::read(&file.path).unwrap(), original);
    let mut other = original.clone();
    let last = other.len() - 1;
    other[last / 2] ^= 1;
    fs::write(&file.path, &other).unwrap();
    let error = save(
        &snapshot,
        no_edits(&removed, &files),
        SaveTarget::ReplaceSource,
    )
    .unwrap_err();
    assert!(
        matches!(
            error,
            ArchiveError::SourceChanged | ArchiveError::InvalidArchive(_)
        ),
        "{error:?}"
    );
    assert_eq!(fs::read(&file.path).unwrap(), other);
    only_source_left(&file);
}

/// A signed package is refused while its signature stays, whatever the
/// change is, and saved when the same save deletes the signature.
#[test]
fn a_change_that_breaks_a_signature_is_refused() {
    let cases: [(&[&str], &[&str], &str); 5] = [
        (
            &["META-INF/MANIFEST.MF", "com/Example.class"],
            &["META-INF/CERT.SF", "META-INF/CERT.RSA"],
            "JAR signature",
        ),
        (
            &["AndroidManifest.xml"],
            &["META-INF/cert.sf", "META-INF/cert.EC"],
            "JAR signature",
        ),
        (
            &["[Content_Types].xml", "word/document.xml"],
            &["_xmlsignatures/origin.sigs", "_xmlsignatures/sig1.xml"],
            "Office Open XML package signature",
        ),
        (
            &["content.xml"],
            &["META-INF/documentsignatures.xml"],
            "document signature",
        ),
        (
            &["package.nuspec"],
            &[".signature.p7s"],
            "NuGet package signature",
        ),
    ];
    for (parts, signature, label) in cases {
        let entries: Vec<_> = parts
            .iter()
            .chain(signature)
            .map(|name| EntryFixture::stored(name.as_bytes(), name.as_bytes()))
            .collect();
        let bytes = zip_fixture(&entries, b"").bytes;
        let file = TempArchive::new(&bytes);
        let snapshot = file.open();
        let signed = archive_properties(
            &snapshot,
            &BTreeSet::new(),
            &BTreeSet::new(),
            &CancellationToken::new(),
        )
        .unwrap()
        .format_details
        .into_iter()
        .find(|detail| detail.label == "Signed")
        .expect("Info says that the package is signed");
        assert!(signed.value.contains(label), "{}", signed.value);

        let disk = file.directory.join("disk");
        let mut added = StagedFiles::new();
        added
            .added
            .insert(Arc::from("new.txt"), staged(&disk.join("new.txt"), b"new"));
        let first = BTreeSet::from([0]);
        let only_one = BTreeSet::from([parts.len() as u64]);
        let none = BTreeSet::new();
        let plain = StagedFiles::new();
        let password = set(NEW);
        let mut refused = vec![(&first, &plain), (&none, &added), (&none, &password)];
        if signature.len() > 1 {
            refused.push((&only_one, &plain));
        }
        for (removed, files) in refused {
            let error = save(
                &snapshot,
                no_edits(removed, files),
                SaveTarget::ReplaceSource,
            )
            .unwrap_err();
            let ArchiveError::Unsupported(reason) = error else {
                panic!("{error:?}");
            };
            assert!(
                reason.contains(label) && reason.contains(signature[signature.len() - 1]),
                "{reason}"
            );
            assert_eq!(fs::read(&file.path).unwrap(), bytes);
            only_source_left(&file);
        }
        // The comment is outside what these signatures cover.
        let commented = save(
            &snapshot,
            ArchiveEdits {
                archive_comment: Some("a comment"),
                ..no_edits(&none, &plain)
            },
            SaveTarget::NewFile(&file.directory.join("commented.zip")),
        );
        assert!(commented.is_ok(), "{commented:?}");
        let all: BTreeSet<_> = (parts.len()..entries.len()).map(|id| id as u64).collect();
        let unsigned = save(
            &snapshot,
            no_edits(&all, &added),
            SaveTarget::NewFile(&file.directory.join("unsigned.zip")),
        )
        .unwrap();
        assert_eq!(unsigned.snapshot.entries.len(), parts.len() + 1);
    }
}

/// The block of an APK signed with scheme 2 or later is outside every entry,
/// and covers them all.
#[test]
fn an_android_package_with_a_signing_block_is_read_only() {
    let plain = zip_fixture(&[EntryFixture::stored(b"classes.dex", b"dex")], b"").bytes;
    let directory = plain
        .windows(4)
        .position(|window| window == b"PK\x01\x02")
        .unwrap();
    let mut block = Vec::new();
    block.extend_from_slice(&24_u64.to_le_bytes());
    block.extend_from_slice(&24_u64.to_le_bytes());
    block.extend_from_slice(b"APK Sig Block 42");
    let mut bytes = plain[..directory].to_vec();
    bytes.extend_from_slice(&block);
    bytes.extend_from_slice(&plain[directory..]);
    let offset = bytes.len() - 6;
    bytes[offset..offset + 4].copy_from_slice(&((directory + block.len()) as u32).to_le_bytes());
    let file = TempArchive::new(&bytes);
    let snapshot = file.open();
    assert_eq!(preview(&snapshot, 0).bytes, b"dex");
    for capability in [ArchiveCapability::Delete, ArchiveCapability::ChangePassword] {
        assert!(!snapshot.capabilities.supports(capability));
        let reason = snapshot.session.disabled_reason(capability).unwrap();
        assert!(reason.contains("Android package is signed"), "{reason}");
    }
    let error = save(
        &snapshot,
        no_edits(&BTreeSet::from([0]), &StagedFiles::new()),
        SaveTarget::ReplaceSource,
    )
    .unwrap_err();
    assert!(error.to_string().contains("Android package"), "{error}");
    assert_eq!(fs::read(&file.path).unwrap(), bytes);
}

/// EPUB asks for a first entry named mimetype that is stored, plain and has
/// no extra field. A save keeps it there.
#[test]
fn an_epub_keeps_its_first_entry() {
    const TYPE: &[u8] = b"application/epub+zip";
    let entries = [
        EntryFixture::stored(b"mimetype", TYPE),
        EntryFixture::stored(b"META-INF/container.xml", b"<container/>"),
        EntryFixture::deflated(b"chapter.xhtml", b"<html>a chapter a chapter</html>"),
    ];
    let bytes = zip_fixture(&entries, b"").bytes;
    let file = TempArchive::new(&bytes);
    let snapshot = file.open();
    let disk = file.directory.join("disk");
    let mut files = StagedFiles::new();
    files
        .replaced
        .insert(0, staged(&disk.join("mimetype"), TYPE));
    files
        .replaced
        .insert(2, staged(&disk.join("chapter"), &payload("chapter")));
    files
        .added
        .insert(Arc::from("a.xhtml"), staged(&disk.join("a"), b"a"));
    let destination = file.directory.join("saved.epub");
    let none = BTreeSet::new();
    save(
        &snapshot,
        no_edits(&none, &files),
        SaveTarget::NewFile(&destination),
    )
    .unwrap();
    let written = fs::read(&destination).unwrap();
    assert_eq!(&written[..4], b"PK\x03\x04");
    assert_eq!(&written[8..10], [0, 0], "stored");
    assert_eq!(&written[28..30], [0, 0], "no extra field");
    assert_eq!(&written[30..38], b"mimetype");
    assert_eq!(&written[38..58], TYPE);

    let mut renamed = Renames::new();
    renamed.insert(0, Arc::from("type"));
    let (plain, password) = (StagedFiles::new(), set(NEW));
    let first = BTreeSet::from([0]);
    for (edits, change) in [
        (no_edits(&first, &plain), "deleted"),
        (
            ArchiveEdits {
                renamed: &renamed,
                ..no_edits(&none, &plain)
            },
            "renamed",
        ),
        (no_edits(&none, &password), "encrypted"),
    ] {
        let error = save(&snapshot, edits, SaveTarget::ReplaceSource).unwrap_err();
        let ArchiveError::Unsupported(reason) = error else {
            panic!("{error:?}");
        };
        assert!(reason.contains(change), "{reason}");
        assert_eq!(fs::read(&file.path).unwrap(), bytes);
    }
}
