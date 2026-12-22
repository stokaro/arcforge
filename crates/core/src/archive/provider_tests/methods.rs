//! ZIP methods and encryption read from archives other programs wrote (#77):
//! `tests/fixtures/zip-method-corpus.hex`, whose first lines name them.

use super::*;

pub(super) use crate::archive::zip_method_corpus::{corpus, payload};

pub(super) const PASSWORD: &str = "arcforge-77";

pub(super) fn password(text: &str) -> ArchivePassword {
    ArchivePassword::new(text.to_owned()).unwrap()
}

pub(super) fn open_with(path: &Path, text: &str) -> Result<ArchiveSnapshot, ArchiveError> {
    open_archive_with_password(
        path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
        Some(&password(text)),
    )
}

pub(super) fn read(snapshot: &ArchiveSnapshot, id: EntryId) -> Result<Vec<u8>, ArchiveError> {
    preview_entry(
        snapshot,
        id,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .map(|preview| {
        assert!(preview.crc32_verified);
        preview.bytes
    })
}

pub(super) fn test(snapshot: &ArchiveSnapshot) -> Vec<EntryVerdict> {
    test_archive(
        snapshot,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap()
    .entries
    .into_iter()
    .map(|entry| entry.verdict)
    .collect()
}

pub(super) fn id(snapshot: &ArchiveSnapshot, name: &str) -> EntryId {
    snapshot
        .entries
        .iter()
        .find(|entry| entry.name.display == name)
        .unwrap_or_else(|| panic!("no {name}"))
        .id
}

/// Every file reads through Preview, Test and extraction, and the codec the
/// listing names is the one the name does.
fn reads_everywhere(name: &str, given: Option<&str>, codecs: &[&str]) {
    let bytes = corpus(name);
    let file = TempArchive::new(&bytes);
    let snapshot = match given {
        Some(text) => open_with(&file.path, text).unwrap(),
        None => file.open(),
    };
    let found: Vec<_> = snapshot
        .entries
        .iter()
        .map(|entry| entry.container.codec.clone().unwrap())
        .collect();
    assert_eq!(found, codecs, "{name}");
    for entry in &snapshot.entries {
        assert_eq!(entry.encrypted, given.is_some(), "{name}");
        assert_eq!(
            read(&snapshot, entry.id).unwrap(),
            payload(&entry.name.display),
            "{name} {}",
            entry.name.display
        );
    }
    assert!(
        test(&snapshot)
            .iter()
            .all(|verdict| matches!(verdict, EntryVerdict::Verified { .. })),
        "{name}"
    );
    let destination = file.directory.join("out");
    let report = extract_archive(
        &snapshot,
        &ExtractionSelection::All,
        &destination,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed, "{name}");
    assert!(report.crc32_verified);
    for entry in &snapshot.entries {
        assert_eq!(
            fs::read(destination.join(&entry.name.display)).unwrap(),
            payload(&entry.name.display)
        );
    }
    assert_eq!(fs::read(&file.path).unwrap(), bytes, "{name} is unchanged");
}

const SEVEN_ZIP_METHODS: &[&str] = &[
    "bzip2",
    "stored",
    "deflate",
    "deflate64",
    "lzma",
    "ppmd",
    "xz",
];

#[test]
fn every_method_of_7_zip_reads_plain_and_under_both_ciphers() {
    for (name, given) in [
        ("7zip-plain.zip", None),
        ("7zip-zipcrypto.zip", Some(PASSWORD)),
        ("7zip-aes256.zip", Some(PASSWORD)),
    ] {
        reads_everywhere(name, given, SEVEN_ZIP_METHODS);
    }
}

#[test]
fn zstandard_and_the_methods_of_cpython_and_libarchive_read() {
    reads_everywhere("cpython-plain.zip", None, &["bzip2", "lzma", "zstd"]);
    reads_everywhere("libarchive-zstd.zip", None, &["zstd"]);
    reads_everywhere("libarchive-zstd-zipcrypt.zip", Some(PASSWORD), &["zstd"]);
    reads_everywhere("libarchive-zstd-aes256.zip", Some(PASSWORD), &["zstd"]);
    reads_everywhere("libarchive-xz-aes128.zip", Some(PASSWORD), &["xz"]);
}

#[test]
fn every_aes_key_length_reads() {
    reads_everywhere("7zip-aes128.zip", Some(PASSWORD), &["stored", "deflate"]);
    reads_everywhere("7zip-aes192.zip", Some(PASSWORD), &["stored", "deflate"]);
}

#[test]
fn a_password_is_its_utf8_bytes() {
    reads_everywhere(
        "libarchive-aes256-utf8-password.zip",
        Some("пароль-77"),
        &["deflate"],
    );
}

/// AE-1 records the CRC-32 of the plain data and AE-2 records zero, with
/// each key length, Stored and Deflate, and an empty file.
#[test]
fn both_versions_of_winzip_aes_read() {
    for (name, crc) in [("pyzipper-ae1.zip", true), ("pyzipper-ae2.zip", false)] {
        let file = TempArchive::new(&corpus(name));
        let snapshot = open_with(&file.path, PASSWORD).unwrap();
        assert_eq!(snapshot.entries.len(), 7);
        for entry in &snapshot.entries {
            let empty = entry.name.display == "empty.txt";
            let expected = if empty {
                Vec::new()
            } else {
                payload(&entry.name.display)
            };
            assert_eq!(read(&snapshot, entry.id).unwrap(), expected, "{name}");
            assert_eq!(entry.compression_method, 99);
            assert_eq!(
                !entry.container.checksums.is_empty(),
                crc,
                "{name}: an AE-2 entry records no CRC-32 to show"
            );
        }
        assert!(
            test(&snapshot)
                .iter()
                .all(|verdict| matches!(verdict, EntryVerdict::Verified { .. }))
        );
    }
}

/// Info-ZIP's check byte is one of the time, since its entries have
/// descriptors.
#[test]
fn info_zip_encryption_reads_with_descriptors() {
    let file = TempArchive::new(&corpus("infozip-zipcrypto.zip"));
    let snapshot = open_with(&file.path, PASSWORD).unwrap();
    assert_eq!(
        read(&snapshot, id(&snapshot, "deflate.txt")).unwrap(),
        payload("deflate.txt")
    );
    assert_eq!(
        read(&snapshot, id(&snapshot, "stored.bin")).unwrap(),
        b"not compressible: \x00\xff\x10"
    );
    assert!(
        test(&snapshot)
            .iter()
            .all(|verdict| matches!(verdict, EntryVerdict::Verified { .. }))
    );
    assert_eq!(snapshot.password_status(), PasswordStatus::Checked);
}

#[test]
fn encrypted_preview_uses_the_in_memory_path_after_unlock() {
    let file = TempArchive::new(&corpus("7zip-aes256.zip"));
    let snapshot = open_with(&file.path, PASSWORD).unwrap();
    let entry = snapshot.entries[0].id;
    let cancel = CancellationToken::new();
    assert!(preview_entry_payload(&snapshot, entry, &ArchiveLimits::default(), &cancel).is_ok());
    assert!(!snapshot.supports_spooled_preview(entry));
    assert!(matches!(
        prepare_entry_preview_range(
            &snapshot,
            entry,
            &StreamLimits::user_started(),
            &cancel,
            &OpenProgressSink::default(),
        ),
        Err(ArchiveError::Unsupported(_))
    ));
}

#[test]
fn an_encrypted_entry_without_a_password_asks_for_it() {
    for name in ["7zip-aes256.zip", "7zip-zipcrypto.zip"] {
        let file = TempArchive::new(&corpus(name));
        let snapshot = file.open();
        assert_eq!(snapshot.password_status(), PasswordStatus::Missing);
        assert_eq!(
            read(&snapshot, 0).unwrap_err(),
            ArchiveError::PasswordRequired { entry_id: Some(0) }
        );
        assert!(
            test(&snapshot)
                .iter()
                .all(|verdict| *verdict == EntryVerdict::Encrypted)
        );
        let destination = file.directory.join("out");
        let error = extract_archive(
            &snapshot,
            &ExtractionSelection::All,
            &destination,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap_err();
        assert!(matches!(error, ArchiveError::PasswordRequired { .. }));
        assert!(!destination.exists());
        // The password given later opens the same document.
        snapshot
            .unlock(&password(PASSWORD), Some(0), &CancellationToken::new())
            .unwrap();
        assert_eq!(
            read(&snapshot, 0).unwrap(),
            payload(&snapshot.entries[0].name.display)
        );
        snapshot.forget_password();
        assert_eq!(snapshot.password_status(), PasswordStatus::Missing);
    }
}

#[test]
fn a_wrong_aes_password_is_refused_by_the_verifier() {
    let file = TempArchive::new(&corpus("7zip-aes256.zip"));
    assert_eq!(
        open_with(&file.path, "wrong").unwrap_err(),
        ArchiveError::WrongPassword {
            entry_id: None,
            evidence: PasswordEvidence::CheckValue
        }
    );
    let snapshot = file.open();
    assert_eq!(
        snapshot
            .unlock(&password("wrong"), Some(2), &CancellationToken::new())
            .unwrap_err(),
        ArchiveError::WrongPassword {
            entry_id: Some(2),
            evidence: PasswordEvidence::CheckValue
        }
    );
    // The refused password was not kept.
    assert_eq!(snapshot.password_status(), PasswordStatus::Missing);
}

/// ZipCrypto checks one byte, so one wrong password in 256 passes it. Then
/// the data shows that the password does not open it, and the answer names
/// both causes.
#[test]
fn a_wrong_zipcrypto_password_never_gives_data() {
    let file = TempArchive::new(&corpus("7zip-zipcrypto.zip"));
    let mut refused = 0;
    let mut passed = 0;
    for number in 0..1200 {
        let snapshot = file.open();
        let text = format!("wrong-{number}");
        match snapshot.unlock(&password(&text), Some(0), &CancellationToken::new()) {
            Err(error) => {
                assert_eq!(
                    error,
                    ArchiveError::WrongPassword {
                        entry_id: Some(0),
                        evidence: PasswordEvidence::CheckValue
                    }
                );
                refused += 1;
            }
            Ok(()) => {
                passed += 1;
                assert_eq!(snapshot.password_status(), PasswordStatus::Unchecked);
                assert_eq!(
                    read(&snapshot, 0).unwrap_err(),
                    ArchiveError::WrongPassword {
                        entry_id: Some(0),
                        evidence: PasswordEvidence::Checksum
                    }
                );
                assert_eq!(snapshot.password_status(), PasswordStatus::Unchecked);
            }
        }
    }
    assert!(refused > 1000 && passed > 0, "{refused} {passed}");
}

/// Where entry `id`'s data is in the file.
pub(super) fn data_range(
    bytes: &[u8],
    snapshot: &ArchiveSnapshot,
    id: EntryId,
) -> std::ops::Range<usize> {
    let entry = &snapshot.entries[usize::try_from(id).unwrap()];
    let start = usize::try_from(entry.local_header_offset).unwrap();
    let name = u16::from_le_bytes([bytes[start + 26], bytes[start + 27]]);
    let extra = u16::from_le_bytes([bytes[start + 28], bytes[start + 29]]);
    let data = start + 30 + usize::from(name) + usize::from(extra);
    data..data + usize::try_from(entry.compressed_size).unwrap()
}

/// The authentication code covers every byte of the encrypted data, so a
/// change anywhere is damage, and never a wrong password, whatever the
/// method.
#[test]
fn a_changed_aes_entry_is_damage_and_is_never_verified() {
    for name in ["7zip-aes256.zip", "pyzipper-ae1.zip", "pyzipper-ae2.zip"] {
        let bytes = corpus(name);
        let original = TempArchive::new(&bytes);
        let listing = original.open();
        for entry in &listing.entries {
            let range = data_range(&bytes, &listing, entry.id);
            let mut places = vec![range.end - 1, range.end - 10];
            if entry.size != 0 {
                places.push(range.end - 11);
                places.push(range.end - 40);
            }
            for place in places {
                let mut changed = bytes.clone();
                changed[place] ^= 0x40;
                let file = TempArchive::new(&changed);
                let snapshot = open_with(&file.path, PASSWORD).unwrap();
                let error = read(&snapshot, entry.id).unwrap_err();
                let ArchiveError::InvalidArchive(reason) = &error else {
                    panic!("{name} {}: {error:?}", entry.name.display);
                };
                assert!(reason.contains("is damaged"), "{reason}");
                let verdicts = test(&snapshot);
                for (index, verdict) in verdicts.iter().enumerate() {
                    assert_eq!(
                        matches!(verdict, EntryVerdict::Damaged { .. }),
                        index as u64 == entry.id,
                        "{name} {index}: {verdict:?}"
                    );
                }
            }
        }
    }
}

/// Damage in a ZipCrypto entry and a wrong password look the same, until
/// the password has opened another entry.
#[test]
fn zipcrypto_damage_is_told_once_the_password_is_proven() {
    let bytes = corpus("7zip-zipcrypto.zip");
    let listing = TempArchive::new(&bytes).open();
    let deflate = id(&listing, "deflate.txt");
    let mut changed = bytes.clone();
    changed[data_range(&bytes, &listing, deflate).end - 5] ^= 0x10;
    let file = TempArchive::new(&changed);
    let snapshot = open_with(&file.path, PASSWORD).unwrap();
    assert_eq!(
        read(&snapshot, deflate).unwrap_err(),
        ArchiveError::WrongPassword {
            entry_id: Some(deflate),
            evidence: PasswordEvidence::Checksum
        }
    );
    read(&snapshot, id(&snapshot, "copy.txt")).unwrap();
    assert!(matches!(
        read(&snapshot, deflate).unwrap_err(),
        ArchiveError::InvalidArchive(_)
    ));
}

#[test]
fn damaged_data_of_every_plain_method_is_refused() {
    for name in ["7zip-plain.zip", "cpython-plain.zip", "libarchive-zstd.zip"] {
        let bytes = corpus(name);
        let listing = TempArchive::new(&bytes).open();
        for entry in &listing.entries {
            let range = data_range(&bytes, &listing, entry.id);
            for place in [range.start + 14, range.start + range.len() / 2] {
                let mut changed = bytes.clone();
                changed[place] ^= 0x55;
                let file = TempArchive::new(&changed);
                let snapshot = file.open();
                let error = read(&snapshot, entry.id).unwrap_err();
                assert!(
                    matches!(
                        error,
                        ArchiveError::InvalidArchive(_)
                            | ArchiveError::Unsupported(_)
                            | ArchiveError::MemoryNeeded { .. }
                    ),
                    "{name} {}: {error:?}",
                    entry.name.display
                );
            }
        }
    }
}

/// An entry under another password is the only one that fails.
#[test]
fn entries_under_two_passwords_fail_by_themselves() {
    let file = TempArchive::new(&corpus("7zip-mixed-passwords.zip"));
    let snapshot = open_with(&file.path, PASSWORD).unwrap();
    let second = id(&snapshot, "second.txt");
    let wrong = EntryVerdict::WrongPassword {
        evidence: PasswordEvidence::CheckValue,
    };
    for (entry, verdict) in snapshot.entries.iter().zip(test(&snapshot)) {
        if entry.id == second {
            assert_eq!(verdict, wrong);
        } else {
            assert!(matches!(verdict, EntryVerdict::Verified { .. }));
        }
    }
    snapshot
        .unlock(
            &password("another-77"),
            Some(second),
            &CancellationToken::new(),
        )
        .unwrap();
    assert_eq!(read(&snapshot, second).unwrap(), payload("second.txt"));
}

/// The bytes of the AES extra field in both headers of an archive of one
/// entry, at `at` in the field.
fn set_aes_field(bytes: &mut [u8], at: usize, value: &[u8]) {
    let tag = [0x01, 0x99, 0x07, 0x00];
    let places: Vec<_> = bytes
        .windows(4)
        .enumerate()
        .filter(|(_, window)| *window == tag)
        .map(|(place, _)| place)
        .collect();
    assert_eq!(places.len(), 2);
    for place in places {
        bytes[place + at..place + at + value.len()].copy_from_slice(value);
    }
}

/// An AES header ArcForge does not know leaves the archive listed, and the
/// entry is refused as unsupported: with or without a password, never as a
/// missing password, a wrong one or damage.
#[test]
fn unknown_encryption_is_its_own_outcome() {
    let mut cases = Vec::new();
    for (at, value) in [
        (4, &[3, 0][..]),
        (6, b"XX"),
        (8, &[4]),
        (8, &[0]),
        // Another tag leaves method 99 without its field.
        (0, &[0xfe, 0xca]),
    ] {
        let mut bytes = corpus("libarchive-zstd-aes256.zip");
        set_aes_field(&mut bytes, at, value);
        cases.push(bytes);
    }
    let mut strong = EntryFixture::stored(b"strong.txt", b"certificate encrypted");
    strong.flags = 0x41;
    cases.push(zip_fixture(&[strong], b"").bytes);
    for bytes in cases {
        let file = TempArchive::new(&bytes);
        for snapshot in [file.open(), open_with(&file.path, PASSWORD).unwrap()] {
            assert_eq!(snapshot.entries.len(), 1);
            assert!(snapshot.entries[0].encrypted);
            let error = read(&snapshot, 0).unwrap_err();
            assert!(matches!(error, ArchiveError::Unsupported(_)), "{error:?}");
            let verdicts = test(&snapshot);
            assert!(
                matches!(&verdicts[..], [EntryVerdict::Unsupported { .. }]),
                "{verdicts:?}"
            );
        }
    }
}

#[test]
fn an_unknown_method_names_the_methods_that_read() {
    let mut entry = EntryFixture::stored(b"wavpack.wv", b"payload");
    entry.method = 97;
    let file = TempArchive::new(&zip_fixture(&[entry], b"").bytes);
    let ArchiveError::Unsupported(reason) = read(&file.open(), 0).unwrap_err() else {
        panic!("an unknown method is unsupported");
    };
    assert!(
        reason.contains("method 97") && reason.contains("zstd"),
        "{reason}"
    );
}

/// A dictionary larger than the work may take is refused with the amount
/// before anything is decoded: PPMd's memory is in its header.
#[test]
fn a_decoder_that_needs_more_memory_than_allowed_says_how_much() {
    let file = TempArchive::new(&corpus("7zip-plain.zip"));
    let snapshot = file.open();
    let limits = ArchiveLimits {
        decoder_memory: DecoderMemory::Allowed(1024 * 1024),
        ..ArchiveLimits::default()
    };
    let error = preview_entry(
        &snapshot,
        id(&snapshot, "ppmd.txt"),
        &limits,
        &CancellationToken::new(),
    )
    .unwrap_err();
    assert!(
        matches!(error, ArchiveError::MemoryNeeded { needed, .. } if needed > 1024 * 1024),
        "{error:?}"
    );
}

#[test]
fn no_error_or_report_holds_the_password() {
    let sentinel = "sentinel-Пароль-9f2c";
    for name in ["7zip-aes256.zip", "7zip-zipcrypto.zip", "pyzipper-ae1.zip"] {
        let file = TempArchive::new(&corpus(name));
        let snapshot = file.open();
        let mut seen = format!("{:?}", open_with(&file.path, sentinel));
        for entry in &snapshot.entries {
            let result = snapshot.unlock(
                &password(sentinel),
                Some(entry.id),
                &CancellationToken::new(),
            );
            seen.push_str(&format!("{result:?} {:?}", read(&snapshot, entry.id)));
            if let Err(error) = result {
                seen.push_str(&error.to_string());
                seen.push_str(&serde_json::to_string(&error).unwrap());
            }
        }
        seen.push_str(&format!("{:?} {snapshot:?}", test(&snapshot)));
        assert!(!seen.contains("sentinel"), "{name}");
    }
}

#[test]
fn protected_folder_probes_a_supported_file_even_when_a_smaller_one_is_unsupported() {
    // Both headers of the first member describe a vendor we cannot read.
    let mut bytes = corpus("7zip-aes128.zip");
    let tags: Vec<_> = bytes
        .windows(4)
        .enumerate()
        .filter_map(|(at, tag)| (tag == [1, 0x99, 7, 0]).then_some(at))
        .collect();
    assert_eq!(tags.len(), 4);
    for at in [tags[0], tags[2]] {
        bytes[at + 6..at + 8].copy_from_slice(b"XX");
    }
    let file = TempArchive::new(&bytes);
    let snapshot = open_with(&file.path, PASSWORD).unwrap();
    let [small, larger] = &snapshot.entries[..] else {
        panic!()
    };
    assert!(small.recorded_size() < larger.recorded_size());
    let cancel = CancellationToken::new();
    let folder = snapshot
        .protected_folder_reads(&ArchiveLimits::default(), &cancel)
        .unwrap();
    let read = |file: &ArchiveEntry| {
        let size = file.recorded_size().unwrap();
        folder.read_at(file.id, size, 0, size as usize, &cancel)
    };
    assert!(matches!(read(small), Err(ArchiveError::Unsupported(_))));
    assert_eq!(read(larger).unwrap(), payload(&larger.name.display));
}
