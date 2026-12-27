use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::json;

use super::*;
use crate::archive::{ArchiveLimits, NameState, open_archive, reinterpret};

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

struct Fixture {
    root: PathBuf,
    source: PathBuf,
    store: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "arcforge-filename-profile-{}-{}",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        }
        #[cfg(not(unix))]
        fs::create_dir(&root).unwrap();
        let source = root.join("source.zip");
        fs::write(
            &source,
            zip(&[(b"\x9b.txt", b"first"), (b"\xe0.txt", b"second")]),
        )
        .unwrap();
        let store = root.join("preferences").join("filenames.json");
        Self {
            root,
            source,
            store,
        }
    }

    fn open(&self) -> ArchiveSnapshot {
        open(&self.source)
    }

    fn chosen(&self) -> ArchiveSnapshot {
        let original = self.open();
        let policy = FilenamePolicy {
            archive: FilenameChoice {
                encoding: Some(FilenameEncoding::Cp437),
                ..FilenameChoice::default()
            },
            entries: BTreeMap::from([
                (
                    0,
                    FilenameChoice {
                        encoding: Some(FilenameEncoding::Cp850),
                        ..FilenameChoice::default()
                    },
                ),
                (
                    1,
                    FilenameChoice {
                        encoding: Some(FilenameEncoding::Cp866),
                        recovery: true,
                        ..FilenameChoice::default()
                    },
                ),
            ]),
        };
        reinterpret(&original, &policy, &CancellationToken::new()).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn open(path: &Path) -> ArchiveSnapshot {
    open_archive(
        path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap()
}

// Independent byte-level stored ZIP records, not the production ZIP writer.
fn zip(entries: &[(&[u8], &[u8])]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut offsets = Vec::new();
    for &(name, payload) in entries {
        offsets.push(bytes.len() as u32);
        bytes.extend_from_slice(&0x0403_4b50_u32.to_le_bytes());
        for value in [20_u16, 0, 0, 0, 0] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        for value in [
            crc32fast::hash(payload),
            payload.len() as u32,
            payload.len() as u32,
        ] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes.extend_from_slice(&(name.len() as u16).to_le_bytes());
        bytes.extend_from_slice(&0_u16.to_le_bytes());
        bytes.extend_from_slice(name);
        bytes.extend_from_slice(payload);
    }
    let central = bytes.len() as u32;
    for (&(name, payload), offset) in entries.iter().zip(offsets) {
        bytes.extend_from_slice(&0x0201_4b50_u32.to_le_bytes());
        for value in [20_u16, 20, 0, 0, 0, 0] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        for value in [
            crc32fast::hash(payload),
            payload.len() as u32,
            payload.len() as u32,
        ] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        for value in [name.len() as u16, 0, 0, 0, 0] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes.extend_from_slice(&0_u32.to_le_bytes());
        bytes.extend_from_slice(&offset.to_le_bytes());
        bytes.extend_from_slice(name);
    }
    let size = bytes.len() as u32 - central;
    bytes.extend_from_slice(&0x0605_4b50_u32.to_le_bytes());
    for value in [0_u16, 0, entries.len() as u16, entries.len() as u16] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes.extend_from_slice(&size.to_le_bytes());
    bytes.extend_from_slice(&central.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes
}

#[test]
fn reading_is_opt_in_and_reopen_copy_rename_restore_the_same_explicit_policy() {
    let fixture = Fixture::new();
    let cancel = CancellationToken::new();
    let chosen = fixture.chosen();
    let before = fs::read(&fixture.source).unwrap();
    let absent = load_remembered_filename_policy(&fixture.store, &chosen, 100, &cancel);
    assert!(absent.policy.is_none() && absent.diagnostic.is_none());
    assert!(!fixture.store.parent().unwrap().exists());
    remember_filename_policy(&fixture.store, &chosen, 100, &cancel).unwrap();
    let copy = fixture.root.join("copy.zip");
    fs::copy(&fixture.source, &copy).unwrap();
    let renamed = fixture.root.join("renamed.zip");
    fs::rename(copy, &renamed).unwrap();
    for snapshot in [fixture.open(), open(&renamed)] {
        assert_ne!(snapshot.id, chosen.id);
        let loaded = load_remembered_filename_policy(&fixture.store, &snapshot, 101, &cancel);
        assert!(loaded.diagnostic.is_none());
        let policy = loaded.policy.unwrap();
        assert_eq!(policy, chosen.policy);
        let restored = reinterpret(&snapshot, &policy, &cancel).unwrap();
        assert_eq!(restored.entries[0].name.display, "ø.txt");
        assert_eq!(restored.entries[1].name.display, "р.txt");
        assert!(
            restored
                .entries
                .iter()
                .all(|entry| entry.name.state == NameState::Resolved)
        );
    }
    assert_eq!(fs::read(&fixture.source).unwrap(), before);
    let bytes = fs::read(&fixture.store).unwrap();
    let text = String::from_utf8(bytes).unwrap();
    for secret in [
        "source.zip",
        "renamed.zip",
        "\"first\"",
        "\"second\"",
        "ø.txt",
        "р.txt",
        "password",
    ] {
        assert!(!text.contains(secret), "stored more than decision metadata");
    }
}

#[test]
fn explicit_profile_round_trips_candidate_tokens_and_ignores_gui_retention() {
    let fixture = Fixture::new();
    let cancel = CancellationToken::new();
    let mut policy = fixture.chosen().policy;
    policy.entries.insert(
        1,
        FilenameChoice {
            representation: Some(NameCandidateId::LocalRaw(FilenameEncoding::Cp866)),
            ..FilenameChoice::default()
        },
    );
    let chosen = reinterpret(&fixture.open(), &policy, &cancel).unwrap();
    let profile = FilenameProfile::from_snapshot(&chosen, 1).unwrap();
    let destination = fixture.root.join("explicit.json");
    write_filename_profile(&destination, &profile, &cancel).unwrap();
    assert_eq!(
        load_filename_profile(&destination, &fixture.open(), &cancel).unwrap(),
        policy
    );
    assert_eq!(
        write_filename_profile(&destination, &profile, &cancel),
        Err(FilenameProfileError::Exists)
    );
    let raw: serde_json::Value = serde_json::from_slice(&fs::read(destination).unwrap()).unwrap();
    assert_eq!(
        raw["entries"][1]["choice"]["representation"],
        "local-raw:cp866"
    );
}

#[test]
fn same_path_replacement_reordered_duplicates_and_local_only_changes_are_stale() {
    let fixture = Fixture::new();
    let cancel = CancellationToken::new();
    let duplicates = zip(&[(b"\x9b.txt", b"first"), (b"\x9b.txt", b"second")]);
    fs::write(&fixture.source, &duplicates).unwrap();
    let chosen = fixture.chosen();
    let profile = FilenameProfile::from_snapshot(&chosen, 100).unwrap();
    remember_filename_policy(&fixture.store, &chosen, 100, &cancel).unwrap();
    let changed_archives = [
        zip(&[(b"other.txt", b"first"), (b"\x9b.txt", b"second")]),
        zip(&[(b"\x9b.txt", b"second"), (b"\x9b.txt", b"first")]),
        {
            let mut bytes = duplicates.clone();
            bytes[30] = b'X';
            bytes
        },
    ];
    for changed in changed_archives {
        fs::write(&fixture.source, changed).unwrap();
        let current = fixture.open();
        assert_ne!(chosen.metadata_revision, current.metadata_revision);
        assert!(matches!(
            profile.policy_for(&current),
            Err(FilenameProfileError::Stale { .. })
        ));
        let loaded = load_remembered_filename_policy(&fixture.store, &current, 101, &cancel);
        assert!(loaded.policy.is_none() && loaded.diagnostic.is_none());
    }
}

#[test]
fn identity_is_explicitly_metadata_only_and_never_claims_payload_integrity() {
    let fixture = Fixture::new();
    let chosen = fixture.chosen();
    let profile = FilenameProfile::from_snapshot(&chosen, 100).unwrap();
    let mut bytes = fs::read(&fixture.source).unwrap();
    let offset = 30 + b"\x9b.txt".len();
    bytes[offset] ^= 1;
    fs::write(&fixture.source, bytes).unwrap();
    let changed_payload = fixture.open();
    assert_eq!(changed_payload.metadata_revision, chosen.metadata_revision);
    assert_eq!(profile.policy_for(&changed_payload).unwrap(), chosen.policy);
}

#[test]
fn corrupt_unsupported_and_unknown_schema_stores_are_diagnosed_without_overwrite() {
    let fixture = Fixture::new();
    let cancel = CancellationToken::new();
    let chosen = fixture.chosen();
    remember_filename_policy(&fixture.store, &chosen, 100, &cancel).unwrap();
    let valid: serde_json::Value =
        serde_json::from_slice(&fs::read(&fixture.store).unwrap()).unwrap();
    let mut unknown = valid.clone();
    unknown["unexpected"] = json!("not accepted");
    let mut version = valid;
    version["schema_version"] = json!(999);
    for bad in [
        b"{partial".to_vec(),
        serde_json::to_vec(&unknown).unwrap(),
        serde_json::to_vec(&version).unwrap(),
    ] {
        fs::write(&fixture.store, &bad).unwrap();
        let loaded = load_remembered_filename_policy(&fixture.store, &chosen, 101, &cancel);
        assert!(loaded.policy.is_none());
        assert!(loaded.diagnostic.is_some());
        assert!(remember_filename_policy(&fixture.store, &chosen, 101, &cancel).is_err());
        assert_eq!(fs::read(&fixture.store).unwrap(), bad);
    }
}

#[test]
fn explicit_profile_validation_rejects_bad_versions_duplicate_ids_and_unknown_codecs() {
    let fixture = Fixture::new();
    let cancel = CancellationToken::new();
    let profile = FilenameProfile::from_snapshot(&fixture.chosen(), 100).unwrap();
    let original = serde_json::to_value(&profile).unwrap();
    let mut version = original.clone();
    version["schema_version"] = json!(7);
    let mut duplicate = original.clone();
    duplicate["entries"][1]["entry_id"] = json!(0);
    let mut outside = original.clone();
    outside["entries"][1]["entry_id"] = json!(2);
    let mut unknown = original;
    unknown["archive"]["encoding"] = json!("invented-codec");
    let path = fixture.root.join("input.json");
    for (index, value) in [version, duplicate, outside, unknown]
        .into_iter()
        .enumerate()
    {
        fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
        let error = load_filename_profile(&path, &fixture.open(), &cancel).unwrap_err();
        if index == 0 {
            assert_eq!(error, FilenameProfileError::UnsupportedVersion(7));
        } else {
            assert!(matches!(error, FilenameProfileError::Invalid(_)));
        }
    }
}

#[test]
fn byte_budget_applies_during_reading_and_serialization_before_publication() {
    let fixture = Fixture::new();
    let path = fixture.root.join("too-big.json");
    fs::write(&path, vec![b' '; MAX_FILENAME_PROFILE_BYTES + 1]).unwrap();
    assert!(matches!(
        load_filename_profile(&path, &fixture.open(), &CancellationToken::new()),
        Err(FilenameProfileError::LimitExceeded(_))
    ));
    assert!(matches!(
        encode(&"x".repeat(MAX_FILENAME_PROFILE_BYTES)),
        Err(FilenameProfileError::LimitExceeded(_))
    ));
}

#[test]
fn retention_forget_and_maximum_archive_count_bound_history() {
    let fixture = Fixture::new();
    let cancel = CancellationToken::new();
    let chosen = fixture.chosen();
    remember_filename_policy(&fixture.store, &chosen, 100, &cancel).unwrap();
    assert!(
        load_remembered_filename_policy(&fixture.store, &chosen, 99, &cancel)
            .policy
            .is_none()
    );
    assert!(
        load_remembered_filename_policy(
            &fixture.store,
            &chosen,
            101 + FILENAME_PROFILE_RETENTION_SECONDS,
            &cancel
        )
        .policy
        .is_none()
    );
    assert!(forget_filename_policy(&fixture.store, &chosen, 100, &cancel).unwrap());
    assert!(!forget_filename_policy(&fixture.store, &chosen, 100, &cancel).unwrap());
    let template = FilenameProfile::from_snapshot(&chosen, 100).unwrap();
    let mut store = ProfileStore::default();
    for index in 0..MAX_REMEMBERED_FILENAME_PROFILES {
        let mut profile = template.clone();
        profile.identity.metadata_revision = format!("{index:064x}");
        profile.remembered_at_unix_seconds = index as u64;
        store.profiles.push(profile);
    }
    fs::write(&fixture.store, encode(&store).unwrap()).unwrap();
    remember_filename_policy(&fixture.store, &chosen, 100, &cancel).unwrap();
    let result = ProfileStore::parse(&fs::read(&fixture.store).unwrap()).unwrap();
    assert_eq!(result.profiles.len(), MAX_REMEMBERED_FILENAME_PROFILES);
    assert!(
        !result
            .profiles
            .iter()
            .any(|item| item.identity.metadata_revision == "0".repeat(64))
    );
    assert!(
        result
            .profiles
            .iter()
            .any(|item| item.identity == template.identity)
    );
}

#[test]
fn cancellation_changed_target_and_interrupted_pending_file_preserve_valid_preferences() {
    let fixture = Fixture::new();
    let chosen = fixture.chosen();
    let cancel = CancellationToken::new();
    remember_filename_policy(&fixture.store, &chosen, 100, &cancel).unwrap();
    let original = fs::read(&fixture.store).unwrap();
    let target = DestinationParent::open(&fixture.store, "test store").unwrap();
    let _lock = lock_store(&target).unwrap();
    let cancelled = CancellationToken::new();
    assert_eq!(
        atomic_write(&target, b"new", Some(&original), true, &cancelled, || {
            cancelled.cancel()
        }),
        Err(FilenameProfileError::Cancelled)
    );
    assert_eq!(fs::read(&fixture.store).unwrap(), original);
    assert!(
        !fixture
            .store
            .with_file_name("filenames.json.pending")
            .exists()
    );
    assert_eq!(
        atomic_write(&target, b"new", Some(&original), true, &cancel, || {
            fs::write(&fixture.store, b"other writer").unwrap()
        }),
        Err(FilenameProfileError::Changed)
    );
    assert_eq!(fs::read(&fixture.store).unwrap(), b"other writer");
    fs::write(&fixture.store, &original).unwrap();
    drop(_lock);
    fs::write(
        fixture.store.with_file_name("filenames.json.pending"),
        b"{interrupted",
    )
    .unwrap();
    remember_filename_policy(&fixture.store, &chosen, 101, &cancel).unwrap();
    assert!(
        load_remembered_filename_policy(&fixture.store, &chosen, 102, &cancel)
            .policy
            .is_some()
    );
    assert!(
        !fixture
            .store
            .with_file_name("filenames.json.pending")
            .exists()
    );
}

#[test]
fn os_lock_blocks_competing_writers_and_drop_allows_progress() {
    let fixture = Fixture::new();
    let chosen = fixture.chosen();
    let cancel = CancellationToken::new();
    remember_filename_policy(&fixture.store, &chosen, 100, &cancel).unwrap();
    let target = DestinationParent::open(&fixture.store, "test store").unwrap();
    let lock = lock_store(&target).unwrap();
    #[cfg(unix)]
    let inherited = lock.0.try_clone().unwrap();
    assert_eq!(
        remember_filename_policy(&fixture.store, &chosen, 101, &cancel),
        Err(FilenameProfileError::Busy)
    );
    drop(lock);
    remember_filename_policy(&fixture.store, &chosen, 102, &cancel).unwrap();
    #[cfg(unix)]
    drop(inherited);
}

#[test]
fn encrypted_archives_remain_session_only() {
    let fixture = Fixture::new();
    let mut bytes = fs::read(&fixture.source).unwrap();
    bytes[6] |= 1;
    let central = bytes
        .windows(4)
        .position(|value| value == b"PK\x01\x02")
        .unwrap();
    bytes[central + 8] |= 1;
    fs::write(&fixture.source, bytes).unwrap();
    assert_eq!(
        FilenameProfile::from_snapshot(&fixture.open(), 100),
        Err(FilenameProfileError::PrivateArchive)
    );
    assert!(!fixture.store.exists());
}

/// Entry `name` of `parent` opened as an archive (#54).
fn nested(parent: &ArchiveSnapshot, name: &str) -> ArchiveSnapshot {
    use crate::archive::source::{OpenRequest, TraversalBudget, TraversalLimits};
    let entry = parent
        .entries
        .iter()
        .find(|entry| entry.name.display == name)
        .unwrap()
        .id;
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::user_started();
    let budget = TraversalBudget::new(TraversalLimits::default(), &CancellationToken::new());
    crate::archive::builtin_registry()
        .open_nested(parent, entry, &OpenRequest::new(&policy, &limits, &budget))
        .unwrap()
}

/// An archive inside an encrypted one was decrypted to be read, so its
/// filename choices stay in the session as the encrypted archive's do,
/// whether the entry or the list of files was encrypted, at every level
/// below it: nothing is written for it, and nothing is read for it. A
/// plain chain is remembered as before (#54).
#[test]
fn archives_inside_an_encrypted_one_remain_session_only() {
    let fixture = Fixture::new();
    let password = "profile-password";
    let inner = fs::read(&fixture.source).unwrap();
    let deeper = zip(&[(b"deeper.zip", &inner)]);
    let cancel = CancellationToken::new();
    let choice = FilenamePolicy {
        archive: FilenameChoice {
            encoding: Some(FilenameEncoding::Cp437),
            ..FilenameChoice::default()
        },
        entries: BTreeMap::new(),
    };
    for headers in [false, true] {
        let archive = fixture.root.join(format!("locked-{headers}.rar"));
        let mut builder = rars::Builder::new(rars::ArchiveVersion::Rar50)
            .password(Some(password.as_bytes().to_vec()))
            .header_encryption(headers)
            .store(true);
        builder
            .add_bytes(b"inner.zip".to_vec(), inner.clone(), None, Some(0o644))
            .unwrap();
        builder
            .add_bytes(b"outer.zip".to_vec(), deeper.clone(), None, Some(0o644))
            .unwrap();
        fs::write(&archive, builder.to_bytes().unwrap()).unwrap();
        let outer = crate::archive::open_archive_with_password(
            &archive,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &cancel,
            Some(&crate::archive::ArchivePassword::new(password.into()).unwrap()),
        )
        .unwrap();
        let child = nested(&outer, "inner.zip");
        let grandchild = nested(&nested(&outer, "outer.zip"), "deeper.zip");
        for (level, snapshot) in [("child", child), ("grandchild", grandchild)] {
            assert!(snapshot.entries.iter().all(|entry| !entry.encrypted));
            let chosen = reinterpret(&snapshot, &choice, &cancel).unwrap();
            assert_eq!(
                FilenameProfile::from_snapshot(&chosen, 100),
                Err(FilenameProfileError::PrivateArchive),
                "{level}, headers {headers}"
            );
            assert_eq!(
                remember_filename_policy(&fixture.store, &chosen, 100, &cancel),
                Err(FilenameProfileError::PrivateArchive),
                "{level}, headers {headers}"
            );
            assert!(!fixture.store.exists(), "{level}, headers {headers}");
            let remembered = load_remembered_filename_policy(&fixture.store, &chosen, 100, &cancel);
            assert!(remembered.policy.is_none() && remembered.diagnostic.is_none());
        }
    }

    // The same archive inside a plain one is remembered.
    let plain = fixture.root.join("plain.zip");
    fs::write(&plain, zip(&[(b"inner.zip", &inner)])).unwrap();
    let chosen = reinterpret(&nested(&open(&plain), "inner.zip"), &choice, &cancel).unwrap();
    remember_filename_policy(&fixture.store, &chosen, 100, &cancel).unwrap();
    assert!(fixture.store.exists());
}

#[cfg(unix)]
#[test]
fn preference_files_are_private_and_symlinks_cannot_redirect_writes() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let fixture = Fixture::new();
    let chosen = fixture.chosen();
    let cancel = CancellationToken::new();
    remember_filename_policy(&fixture.store, &chosen, 100, &cancel).unwrap();
    assert_eq!(
        fs::metadata(fixture.store.parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    assert_eq!(
        fs::metadata(&fixture.store).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let outside = fixture.root.join("outside");
    fs::write(&outside, b"preserve").unwrap();
    fs::remove_file(&fixture.store).unwrap();
    symlink(&outside, &fixture.store).unwrap();
    assert!(remember_filename_policy(&fixture.store, &chosen, 101, &cancel).is_err());
    assert_eq!(fs::read(&outside).unwrap(), b"preserve");
    assert!(
        load_remembered_filename_policy(&fixture.store, &chosen, 101, &cancel)
            .diagnostic
            .is_some()
    );
}

#[test]
fn a_local_only_unicode_extra_change_cannot_reuse_a_header_candidate_decision() {
    let fixture = Fixture::new();
    let hex: String = include_str!("../../../../../tests/fixtures/zip-name-evidence.hex")
        .split_whitespace()
        .collect();
    let mut bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect();
    fs::write(&fixture.source, &bytes).unwrap();
    let cancel = CancellationToken::new();
    let policy = FilenamePolicy {
        entries: BTreeMap::from([(
            0,
            FilenameChoice {
                representation: Some(NameCandidateId::LocalUnicode(0)),
                ..FilenameChoice::default()
            },
        )]),
        ..FilenamePolicy::default()
    };
    let chosen = reinterpret(&fixture.open(), &policy, &cancel).unwrap();
    assert_eq!(chosen.entries[0].name.display, "Local name.txt");
    let profile = FilenameProfile::from_snapshot(&chosen, 100).unwrap();
    let local_text = bytes
        .windows(b"Local name.txt".len())
        .position(|value| value == b"Local name.txt")
        .unwrap();
    bytes[local_text] = b'X';
    fs::write(&fixture.source, bytes).unwrap();
    let current = fixture.open();
    assert_eq!(
        current.entries[0].raw_name_hex,
        chosen.entries[0].raw_name_hex
    );
    assert_eq!(
        current.entries[0].raw_extra_hex,
        chosen.entries[0].raw_extra_hex
    );
    assert_ne!(
        current.entries[0].raw_local_extra_hex,
        chosen.entries[0].raw_local_extra_hex
    );
    assert!(matches!(
        profile.policy_for(&current),
        Err(FilenameProfileError::Stale { .. })
    ));
}

#[test]
fn staged_profile_content_tampering_is_rejected_before_publication() {
    staging_tamper_is_rejected(false);
}

#[test]
fn staged_profile_path_replacement_is_rejected_even_with_identical_bytes() {
    staging_tamper_is_rejected(true);
}

/// FAT and exFAT have no hard links, and on macOS no rename either that
/// refuses an existing name (#1058).
#[test]
fn a_profile_is_published_where_the_file_system_has_no_hard_links() {
    use crate::archive::provider::test_file_system::{self, Lacks};

    for lacks in [
        Lacks::Nothing,
        Lacks::HardLinks,
        Lacks::HardLinksAndExclusiveRename,
        #[cfg(unix)]
        Lacks::OneNumberForAFile,
    ] {
        let _lacking = test_file_system::lack(lacks);
        let fixture = Fixture::new();
        let destination = fixture.root.join("explicit.json");
        let target = DestinationParent::open(&destination, "test profile output").unwrap();
        let write = |before_publish: &dyn Fn()| {
            atomic_write(
                &target,
                b"profile",
                None,
                false,
                &CancellationToken::new(),
                before_publish,
            )
        };
        assert_eq!(
            write(&|| fs::write(&destination, b"someone else's file").unwrap()),
            Err(FilenameProfileError::Exists),
            "{lacks:?}"
        );
        assert_eq!(
            fs::read(&destination).unwrap(),
            b"someone else's file",
            "{lacks:?}"
        );
        fs::remove_file(&destination).unwrap();
        write(&|| {}).unwrap_or_else(|error| panic!("{lacks:?}: {error}"));
        assert_eq!(fs::read(&destination).unwrap(), b"profile", "{lacks:?}");
        // The archive and the profile, and no staged file.
        assert_eq!(fs::read_dir(&fixture.root).unwrap().count(), 2, "{lacks:?}");
    }
}

fn staging_tamper_is_rejected(replace_stage: bool) {
    for replace_store in [false, true] {
        let fixture = Fixture::new();
        let destination = fixture.root.join("decisions.json");
        if replace_store {
            fs::write(&destination, b"old preferences").unwrap();
        }
        let target = DestinationParent::open(&destination, "test profile output").unwrap();
        let lock = replace_store.then(|| lock_store(&target).unwrap());
        let expected = b"intended profile";
        let result = atomic_write(
            &target,
            expected,
            replace_store.then_some(b"old preferences".as_slice()),
            replace_store,
            &CancellationToken::new(),
            || {
                let staging = if replace_store {
                    destination.with_file_name("decisions.json.pending")
                } else {
                    fs::read_dir(&fixture.root)
                        .unwrap()
                        .map(|entry| entry.unwrap().path())
                        .find(|path| {
                            path.file_name()
                                .unwrap()
                                .to_string_lossy()
                                .starts_with(".arcforge-filename-")
                        })
                        .unwrap()
                };
                if replace_stage {
                    fs::rename(&staging, fixture.root.join("displaced-profile")).unwrap();
                    fs::write(&staging, expected).unwrap();
                } else {
                    fs::write(&staging, b"{corrupt").unwrap();
                }
            },
        );
        assert_eq!(result, Err(FilenameProfileError::Changed));
        if replace_store {
            assert_eq!(fs::read(destination).unwrap(), b"old preferences");
        } else {
            assert!(!destination.exists());
        }
        drop(lock);
        assert!(!fs::read_dir(&fixture.root).unwrap().any(|entry| {
            let name = entry.unwrap().file_name();
            let text = name.to_string_lossy();
            text.starts_with(".arcforge-filename-") || text.ends_with(".pending")
        }));
    }
}
