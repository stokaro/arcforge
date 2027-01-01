//! Private session folders, temporary copies and the recovery scan (#39).

use std::fs;
use std::io::{BufRead as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use cap_std::ambient_authority;
use cap_std::fs::Dir;

use super::copy::{CopyRecord, PAYLOAD_DIR, RECORD_FILE, observe};
use super::session::{LOCK_FILE, MARKER_FILE, Marker};
use super::*;
use crate::archive::{
    ArchiveError, ArchiveLimits, ArchivePassword, ArchiveSnapshot, CancellationToken,
    DownloadMarkOutcome, FilenamePolicy, open_archive, open_archive_with_password,
};

/// The password of the encrypted archives here, and a name inside them.
/// Neither may appear in a record, a marker or a debug string.
const SENTINEL: &str = "sentinel-39c1-Пароль";
const SECRET_NAME: &str = "plaintext-secret-Ωmega.txt";

static NEXT: AtomicU64 = AtomicU64::new(0);

/// A folder of its own for one test, removed afterwards.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        Self::inside(&std::env::temp_dir())
    }

    fn inside(parent: &Path) -> Self {
        let path = std::fs::canonicalize(parent).unwrap().join(format!(
            "arcforge-temporary-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn root(&self) -> PathBuf {
        self.0.join("root")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn zip_with(path: &Path, files: &[(&str, &[u8])]) {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, data) in files {
        writer.start_file(*name, options).unwrap();
        writer.write_all(data).unwrap();
    }
    fs::write(path, writer.finish().unwrap().into_inner()).unwrap();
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

/// A RAR 5 archive with the sentinel password; `headers` also encrypts
/// the names. The first file is encrypted, the second is not.
fn encrypted_rar(path: &Path, headers: bool) -> ArchiveSnapshot {
    let mut builder = rars::Builder::new(rars::ArchiveVersion::Rar50)
        .password(Some(SENTINEL.as_bytes().to_vec()))
        .header_encryption(headers)
        .store(true);
    builder
        .add_bytes(
            SECRET_NAME.as_bytes().to_vec(),
            b"decrypted payload".to_vec(),
            None,
            Some(0o644),
        )
        .unwrap();
    fs::write(path, builder.to_bytes().unwrap()).unwrap();
    open_archive_with_password(
        path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
        Some(&ArchivePassword::new(SENTINEL.into()).unwrap()),
    )
    .unwrap()
}

fn copy_of(session: &Arc<Session>, snapshot: &ArchiveSnapshot, entry: u64) -> TemporaryCopy {
    let (copy, mark) = session
        .copy_entry(
            snapshot,
            entry,
            CopyOrigin {
                document: 7,
                generation: 3,
            },
            &CancellationToken::new(),
            |_| Ok(()),
        )
        .unwrap();
    assert_ne!(mark, DownloadMarkOutcome::NotStored);
    copy
}

#[test]
fn speculative_copy_budgets_source_reads_output_and_decoder_memory() {
    use crate::archive::DecoderMemory;
    use std::time::{Duration, Instant};

    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    zip_with(&archive, &[("notes.txt", b"original")]);
    let snapshot = open(&archive);
    let options = CopyOptions {
        prepare_until: Some(Instant::now() + Duration::from_secs(2)),
        ..CopyOptions::default()
    };
    let stream = options.limits(&snapshot, 0).unwrap().stream;
    assert!(matches!(
        stream.decoder_memory,
        DecoderMemory::Background(_)
    ));
    assert_eq!(stream.max_entry_bytes, 8);
    assert_eq!(stream.max_total_bytes, 8);
    assert_eq!(
        stream.max_read_bytes,
        snapshot.entries[0].recorded_packed_size().unwrap() + 1024 * 1024
    );
    assert!(stream.operation_timeout <= Duration::from_secs(2));
    let explicit = CopyOptions::default().limits(&snapshot, 0).unwrap().stream;
    assert_eq!(explicit.max_read_bytes, u64::MAX);
    assert_eq!(explicit.operation_timeout, Duration::MAX);
}

/// The memory that the user agreed to for the archive holds for its copies.
#[test]
fn a_copy_takes_the_decoder_memory_it_is_given() {
    use crate::archive::DecoderMemory;

    let scratch = Scratch::new();
    let archive = scratch.0.join("wide.txt.zst");
    // One raw block in a frame with a 512 MiB window and no content size:
    // its decoder needs the whole window.
    let mut frame = vec![0x28, 0xb5, 0x2f, 0xfd, 0x00, 19 << 3];
    frame.extend_from_slice(&(1_u32 | 5 << 3).to_le_bytes()[..3]);
    frame.extend_from_slice(b"notes");
    fs::write(&archive, frame).unwrap();
    let snapshot = open_archive(
        &archive,
        &FilenamePolicy::default(),
        &ArchiveLimits {
            decoder_memory: DecoderMemory::Allowed(1 << 30),
            ..ArchiveLimits::user_started()
        },
        &CancellationToken::new(),
    )
    .unwrap();
    let session = Session::start(&scratch.root()).unwrap();
    let copy = |memory| {
        let options = CopyOptions {
            decoder_memory: Some(DecoderMemory::Allowed(memory)),
            ..CopyOptions::default()
        };
        let cancel = CancellationToken::new();
        session.copy_entry_in(
            session.reserve(),
            &snapshot,
            0,
            options,
            &cancel,
            |_| Ok(()),
        )
    };
    let refused = copy(64 << 20);
    assert!(
        matches!(refused, Err(ArchiveError::MemoryNeeded { needed, .. }) if needed > 512 << 20),
        "{refused:?}"
    );
    let (copy, _) = copy(1 << 30).unwrap();
    assert_eq!(fs::read(copy.path()).unwrap(), b"notes");
}

/// An archive that opens from a copy without its download mark still has
/// the mark of the file it came from, which its own files then carry.
#[cfg(any(target_os = "macos", windows))]
#[test]
fn an_archive_opened_from_a_copy_without_its_mark_keeps_the_mark() {
    use crate::archive::source::{OpenRequest, TraversalBudget, TraversalLimits};

    let scratch = Scratch::new();
    let inner = scratch.0.join("inner.zip");
    zip_with(&inner, &[("notes.txt", b"notes")]);
    let archive = scratch.0.join("outer.zip");
    zip_with(&archive, &[("game.xapk", &fs::read(&inner).unwrap())]);
    #[cfg(target_os = "macos")]
    rustix::fs::setxattr(
        &archive,
        "com.apple.quarantine",
        b"0081;00000000;ArcForge test;",
        rustix::fs::XattrFlags::empty(),
    )
    .unwrap();
    #[cfg(windows)]
    fs::write(zone_stream(&archive), b"[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
    let parent = open(&archive);
    let session = Session::start(&scratch.root()).unwrap();
    let mut copy = copy_of(&session, &parent, 0);
    assert!(copy.download_mark().is_some());
    copy.lose_download_mark();

    let cancel = CancellationToken::new();
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::default();
    let budget = TraversalBudget::new(TraversalLimits::default(), &cancel);
    let mut request = OpenRequest::new(&policy, &limits, &budget);
    request.copied = Some(&copy);
    let child = crate::archive::builtin_registry()
        .open_nested(&parent, 0, &request)
        .unwrap();
    let limits = crate::archive::StreamLimits::default();
    let stream = crate::archive::begin_stream(&child, &limits, &cancel).unwrap();
    assert!(stream.download_mark().unwrap().is_some());
}

#[test]
fn speculative_copy_stops_at_its_deadline_before_admitting_a_path() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    zip_with(&archive, &[("notes.txt", b"original")]);
    let snapshot = open(&archive);
    let session = Session::start(&scratch.root()).unwrap();
    let cancel = CancellationToken::new();
    let expired = CopyOptions {
        prepare_until: Some(std::time::Instant::now()),
        ..CopyOptions::default()
    };
    let before = fs::read_dir(session.path()).unwrap().count();
    let planned = session.planned_copy(&session.reserve(), &snapshot, 0, expired, &cancel, |_| {
        Ok(())
    });
    assert!(matches!(planned, Err(ArchiveError::LimitExceeded(_))));
    let result = session.copy_entry_in(session.reserve(), &snapshot, 0, expired, &cancel, |_| {
        panic!("an expired background request cannot reach the name check")
    });
    assert!(matches!(result, Err(ArchiveError::LimitExceeded(_))));
    assert_eq!(fs::read_dir(session.path()).unwrap().count(), before);
    let requested = copy_of(&session, &snapshot, 0);
    assert_eq!(fs::read(requested.path()).unwrap(), b"original");
}

#[test]
fn a_reserved_copy_and_folder_are_written_where_they_were_planned_and_not_before() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    zip_with(&archive, &[("Docs/notes café.txt", b"original")]);
    let snapshot = open(&archive);
    let session = Session::start(&scratch.root()).unwrap();
    let cancel = CancellationToken::new();
    let origin = CopyOrigin {
        document: 7,
        generation: 3,
    };

    let file = session.reserve();
    let folder = session.reserve();
    let planned = session
        .planned_copy(&file, &snapshot, 0, CopyOptions::default(), &cancel, |_| {
            Ok(())
        })
        .unwrap();
    let planned_folder = session.planned_folder(&folder);
    assert!(planned.starts_with(session.path()));
    assert!(planned.ends_with("Docs/notes café.txt"));
    assert_ne!(planned.parent(), Some(planned_folder.as_path()));
    // Planning wrote nothing: the session folder holds only its own files.
    let mut names = fs::read_dir(session.path())
        .unwrap()
        .map(|item| item.unwrap().file_name().into_string().unwrap())
        .collect::<Vec<_>>();
    names.sort();
    assert_eq!(names, [MARKER_FILE, LOCK_FILE]);

    // A copy made without a reservation takes a number of its own.
    let other = copy_of(&session, &snapshot, 0);
    assert_ne!(other.path(), planned);
    let (copy, _) = session
        .copy_entry_in(
            file,
            &snapshot,
            0,
            CopyOptions {
                origin,
                ..CopyOptions::default()
            },
            &cancel,
            |_| Ok(()),
        )
        .unwrap();
    assert_eq!(copy.path(), planned);
    assert_eq!(fs::read(&planned).unwrap(), b"original");
    let made = session
        .private_folder_in(folder, "archive-drop", Sensitivity::Sensitive)
        .unwrap();
    assert_eq!(made.path(), planned_folder);

    // The check refuses before a path is given out.
    let refused = session.planned_copy(
        &session.reserve(),
        &snapshot,
        0,
        CopyOptions::default(),
        &cancel,
        |_| Err(ArchiveError::Unsupported("no".into())),
    );
    assert!(matches!(refused, Err(ArchiveError::Unsupported(_))));
}

#[test]
fn an_editor_replacing_the_file_with_identical_bytes_has_no_edit_to_import() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    zip_with(&archive, &[("notes.txt", b"original")]);
    let snapshot = open(&archive);
    let session = Session::start(&scratch.root()).unwrap();
    let copy = copy_of(&session, &snapshot, 0);
    let editor = copy.editor_copy();
    let cancel = CancellationToken::new();

    assert_eq!(
        editor.observe(&cancel).unwrap().unwrap().matches_original(),
        Some(true)
    );
    let replacement = copy.path().with_extension("replacement");
    fs::write(&replacement, b"original").unwrap();
    fs::rename(&replacement, copy.path()).unwrap();

    assert_eq!(copy.state().unwrap(), CopyState::Modified);
    assert_eq!(
        editor.observe(&cancel).unwrap().unwrap().matches_original(),
        Some(true)
    );
}

#[test]
fn editor_poll_observes_new_bytes_when_a_quick_rewrite_reuses_the_stamp() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    zip_with(&archive, &[("notes.txt", b"original")]);
    let snapshot = open(&archive);
    let session = Session::start(&scratch.root()).unwrap();
    let copy = copy_of(&session, &snapshot, 0);
    let editor = copy.editor_copy();
    let cancel = CancellationToken::new();

    use std::time::Duration;

    for (size, digest_age) in [(8, Duration::ZERO), (65_537, Duration::from_secs(5))] {
        fs::write(copy.path(), vec![b'a'; size]).unwrap();
        let earlier = editor.observe(&cancel).unwrap().unwrap();
        fs::write(copy.path(), vec![b'b'; size]).unwrap();
        let actual = editor.observe(&cancel).unwrap().unwrap();

        // File identity, size and timestamps can all match across quick rewrites.
        let cached = earlier.with_stamp_of(&actual, digest_age);
        let observed = editor
            .observe_after(Some(&cached), &cancel)
            .unwrap()
            .unwrap();
        assert!(actual.same_contents(&observed), "file size {size}");
        assert!(!cached.same_contents(&observed));
    }
}

#[test]
fn an_unchanged_stale_editor_receipt_does_not_repeat_the_hash() {
    use sha2::{Digest as _, Sha256};

    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    zip_with(&archive, &[("notes.txt", b"original")]);
    let snapshot = open(&archive);
    let session = Session::start(&scratch.root()).unwrap();
    let copy = copy_of(&session, &snapshot, 0);
    let editor = copy.editor_copy();
    let cancel = CancellationToken::new();

    let saved = vec![b'b'; 65_537];
    fs::write(copy.path(), &saved).unwrap();
    assert!(
        session
            .record_editor_save(copy.path(), Sha256::digest(&saved).into(), &cancel)
            .unwrap()
    );
    let receipt = copy
        .path()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("editor-saved.json");
    // Simulate a same-size rewrite that kept the exact file stamp in a
    // real receipt. Only the earlier version's digest differs.
    let mut stale: serde_json::Value =
        serde_json::from_slice(&fs::read(&receipt).unwrap()).unwrap();
    stale["digest"] = serde_json::json!(&Sha256::digest(vec![b'a'; saved.len()])[..]);
    fs::write(&receipt, serde_json::to_vec(&stale).unwrap()).unwrap();

    let checked = editor.observe(&cancel).unwrap().unwrap();
    assert!(!checked.completed());
    let checked = checked
        .clone()
        .with_stamp_of(&checked, std::time::Duration::from_secs(1));
    let next = editor
        .observe_after(Some(&checked), &cancel)
        .unwrap()
        .unwrap();
    assert!(next.same_version(&checked));
    assert!(!next.completed());
    assert_eq!(
        next.digest_checked_at(),
        checked.digest_checked_at(),
        "the same stale receipt should leave the checked fingerprint cached"
    );

    assert!(
        session
            .record_editor_save(copy.path(), Sha256::digest(&saved).into(), &cancel)
            .unwrap()
    );
    let completed = editor.observe_after(Some(&next), &cancel).unwrap().unwrap();
    assert!(completed.completed());
    assert!(completed.digest_checked_at() > next.digest_checked_at());
}

#[test]
fn an_editor_repeating_an_atomic_save_keeps_the_same_content_version() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    zip_with(&archive, &[("notes.txt", b"original")]);
    let snapshot = open(&archive);
    let session = Session::start(&scratch.root()).unwrap();
    let copy = copy_of(&session, &snapshot, 0);
    let editor = copy.editor_copy();
    let cancel = CancellationToken::new();

    fs::write(copy.path(), b"new text").unwrap();
    let first = editor.observe(&cancel).unwrap().unwrap();
    assert_eq!(first.matches_original(), Some(false));
    let replacement = copy.path().with_extension("replacement");
    fs::write(&replacement, b"new text").unwrap();
    fs::rename(&replacement, copy.path()).unwrap();
    let repeated = editor
        .observe_after(Some(&first), &cancel)
        .unwrap()
        .unwrap();
    assert!(first.same_contents(&repeated));
    assert!(!first.same_version(&repeated));

    fs::write(copy.path(), b"new edit").unwrap();
    let latest = editor
        .observe_after(Some(&repeated), &cancel)
        .unwrap()
        .unwrap();
    assert!(!first.same_contents(&latest));

    // An editor can move the file away while leaving a backup beside it.
    fs::rename(copy.path(), &replacement).unwrap();
    assert!(editor.observe(&cancel).unwrap().is_none());
    assert_eq!(fs::read(&replacement).unwrap(), b"new edit");
    cancel.cancel();
    assert!(matches!(
        editor.observe(&cancel),
        Err(ArchiveError::Cancelled)
    ));
}

#[test]
fn editor_completion_is_bound_to_the_exact_owned_version() {
    use sha2::{Digest as _, Sha256};

    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    zip_with(&archive, &[("notes.txt", b"original")]);
    let snapshot = open(&archive);
    let session = Session::start(&scratch.root()).unwrap();
    let copy = copy_of(&session, &snapshot, 0);
    let editor = copy.editor_copy();
    let cancel = CancellationToken::new();
    let peer = copy.path().with_file_name("other.txt");
    fs::write(&peer, b"unrelated file beside the live copy").unwrap();
    let first = Sha256::digest(b"first save").into();
    assert!(!session.record_editor_save(&peer, first, &cancel).unwrap());
    assert!(
        !session
            .record_editor_save(&archive, first, &cancel)
            .unwrap()
    );

    fs::write(copy.path(), b"first save").unwrap();
    let unchecked = editor.observe(&cancel).unwrap().unwrap();
    assert!(!unchecked.completed());
    assert!(
        session
            .record_editor_save(copy.path(), first, &cancel)
            .unwrap()
    );
    let completed = editor
        .observe_after(Some(&unchecked), &cancel)
        .unwrap()
        .unwrap();
    assert!(completed.completed());
    assert!(completed.same_version(&unchecked));

    // A delayed callback from the first save meets a paused second write.
    fs::write(copy.path(), b"second").unwrap();
    assert!(
        !session
            .record_editor_save(copy.path(), first, &cancel)
            .unwrap()
    );
    assert!(
        !editor
            .observe_after(Some(&completed), &cancel)
            .unwrap()
            .unwrap()
            .completed()
    );
    assert!(
        editor
            .stage_version(&completed, &cancel, &mut |_| {})
            .unwrap()
            .is_none()
    );
    fs::write(copy.path(), b"second save").unwrap();
    let second = Sha256::digest(b"second save").into();
    assert!(
        session
            .record_editor_save(copy.path(), second, &cancel)
            .unwrap()
    );
    assert!(
        !session
            .record_editor_save(copy.path(), first, &cancel)
            .unwrap()
    );
    assert!(editor.observe(&cancel).unwrap().unwrap().completed());
}

#[test]
fn saving_an_editor_copy_refuses_stale_versions_and_existing_destinations() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    zip_with(&archive, &[("notes.txt", b"original")]);
    let snapshot = open(&archive);
    let session = Session::start(&scratch.root()).unwrap();
    let copy = copy_of(&session, &snapshot, 0);
    let editor = copy.editor_copy();
    let cancel = CancellationToken::new();
    let saved = scratch.0.join("edited.txt");

    fs::write(copy.path(), b"first save").unwrap();
    let stale = editor.observe(&cancel).unwrap().unwrap();
    fs::write(copy.path(), b"second save").unwrap();
    assert!(!editor.export_version(&stale, &saved, &cancel).unwrap());
    assert!(!saved.exists());

    let latest = editor.observe(&cancel).unwrap().unwrap();
    fs::write(&saved, b"existing destination").unwrap();
    assert!(matches!(
        editor.export_version(&latest, &saved, &cancel),
        Err(ArchiveError::DestinationExists(_))
    ));
    assert_eq!(fs::read(&saved).unwrap(), b"existing destination");
    fs::remove_file(&saved).unwrap();
    assert!(editor.export_version(&latest, &saved, &cancel).unwrap());
    assert_eq!(fs::read(&saved).unwrap(), b"second save");
    assert_eq!(fs::read(copy.path()).unwrap(), b"second save");
}

#[test]
fn an_unverified_large_editor_save_cannot_be_approved() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    zip_with(&archive, &[("notes.txt", b"original")]);
    let snapshot = open(&archive);
    let session = Session::start(&scratch.root()).unwrap();
    let copy = copy_of(&session, &snapshot, 0);
    let editor = copy.editor_copy();
    let cancel = CancellationToken::new();
    let file = fs::OpenOptions::new()
        .write(true)
        .open(copy.path())
        .unwrap();
    file.set_len(512 * 1024 * 1024 + 1).unwrap();
    drop(file);

    let pending = editor.observe(&cancel).unwrap().unwrap();
    let result = editor.stage_version(&pending, &cancel, &mut |_| cancel.cancel());
    assert!(
        matches!(result, Ok(None)),
        "stage read an unchecked version: {result:?}"
    );
    assert!(!cancel.is_cancelled());
    let destination = scratch.0.join("unchecked.txt");
    assert!(
        !editor
            .export_version(&pending, &destination, &cancel)
            .unwrap()
    );
    assert!(!destination.exists());
}

#[test]
fn a_large_editor_save_restarts_its_fingerprint_after_replacement() {
    use std::io::{Read as _, Seek as _, SeekFrom};

    fn write_copy(path: &Path, first: u8, last: u8) {
        let mut file = fs::File::create(path).unwrap();
        file.write_all(&[first]).unwrap();
        file.seek(SeekFrom::Start(32 * 1024 * 1024)).unwrap();
        file.write_all(&[last]).unwrap();
    }

    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    zip_with(&archive, &[("notes.txt", b"original")]);
    let original = fs::read(&archive).unwrap();
    let snapshot = open(&archive);
    let session = Session::start(&scratch.root()).unwrap();
    let copy = copy_of(&session, &snapshot, 0);
    let editor = copy.editor_copy();
    let cancel = CancellationToken::new();
    write_copy(copy.path(), b'a', b'b');
    let pending = editor.observe(&cancel).unwrap().unwrap();
    assert!(!pending.has_fingerprint());
    assert!(!pending.same_version(&pending));

    let replacement = copy.path().with_extension("replacement");
    write_copy(&replacement, b'c', b'd');
    fs::rename(&replacement, copy.path()).unwrap();
    let restarted = editor
        .observe_after(Some(&pending), &cancel)
        .unwrap()
        .unwrap();
    assert!(!restarted.has_fingerprint());
    let approved = editor
        .observe_after(Some(&restarted), &cancel)
        .unwrap()
        .unwrap();
    assert!(approved.has_fingerprint());
    assert_eq!(approved.matches_original(), Some(false));
    let pinned = editor
        .stage_version(&approved, &cancel, &mut |_| {})
        .unwrap()
        .unwrap();

    // Both ends must come from the replacement, not the interrupted read.
    let mut file = fs::File::open(&pinned.source).unwrap();
    let mut byte = [0];
    file.read_exact(&mut byte).unwrap();
    assert_eq!(byte, [b'c']);
    file.seek(SeekFrom::End(-1)).unwrap();
    file.read_exact(&mut byte).unwrap();
    assert_eq!(byte, [b'd']);

    let mut changed = fs::OpenOptions::new()
        .write(true)
        .open(copy.path())
        .unwrap();
    changed.seek(SeekFrom::End(-1)).unwrap();
    changed.write_all(b"e").unwrap();
    drop(changed);
    let current_stamp = editor.observe(&cancel).unwrap().unwrap();
    let stale_at_current_stamp = approved
        .clone()
        .with_stamp_of(&current_stamp, std::time::Duration::ZERO);
    assert!(
        editor
            .stage_version(&stale_at_current_stamp, &cancel, &mut |_| {})
            .unwrap()
            .is_none()
    );
    let destination = scratch.0.join("stale.txt");
    assert!(
        !editor
            .export_version(&stale_at_current_stamp, &destination, &cancel)
            .unwrap()
    );
    assert!(!destination.exists());
    assert_eq!(fs::read(&archive).unwrap(), original);

    use sha2::{Digest as _, Sha256};
    let mut digest = Sha256::new();
    std::io::copy(&mut fs::File::open(copy.path()).unwrap(), &mut digest).unwrap();
    assert!(
        session
            .record_editor_save(copy.path(), digest.finalize().into(), &cancel)
            .unwrap()
    );
    let first_with_receipt = editor
        .observe_after(Some(&approved), &cancel)
        .unwrap()
        .unwrap();
    assert!(!first_with_receipt.has_fingerprint());
    assert!(!first_with_receipt.completed());
    let checked = editor
        .observe_after(Some(&first_with_receipt), &cancel)
        .unwrap()
        .unwrap();
    assert!(checked.completed());
}

#[cfg(unix)]
#[test]
fn the_approved_editor_bytes_survive_a_file_status_change_before_update() {
    use std::os::unix::fs::PermissionsExt as _;

    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    zip_with(&archive, &[("notes.txt", b"original")]);
    let original = fs::read(&archive).unwrap();
    let snapshot = open(&archive);
    let session = Session::start(&scratch.root()).unwrap();
    let copy = copy_of(&session, &snapshot, 0);
    let editor = copy.editor_copy();
    let cancel = CancellationToken::new();

    fs::write(copy.path(), b"approved edit").unwrap();
    let modified = fs::metadata(copy.path()).unwrap().modified().unwrap();
    let approved = editor.observe(&cancel).unwrap().unwrap();
    fs::set_permissions(copy.path(), fs::Permissions::from_mode(0o400)).unwrap();
    let current = editor.observe(&cancel).unwrap().unwrap();
    assert!(approved.same_contents(&current));
    assert!(!approved.same_version(&current));

    let staged = editor
        .stage_version(&approved, &cancel, &mut |_| {})
        .unwrap()
        .expect("an unchanged file and approved payload remain valid");
    assert_eq!(fs::read(&staged.source).unwrap(), b"approved edit");

    let export = scratch.0.join("kept.txt");
    assert!(editor.export_version(&approved, &export, &cancel).unwrap());
    assert_eq!(fs::read(&export).unwrap(), b"approved edit");

    let while_reading = editor.stage_version(&approved, &cancel, &mut |_| {
        fs::set_permissions(copy.path(), fs::Permissions::from_mode(0o600)).unwrap();
    });
    assert!(while_reading.unwrap().is_none());

    let mut rewritten = fs::OpenOptions::new()
        .write(true)
        .open(copy.path())
        .unwrap();
    rewritten.write_all(b"changed bytes").unwrap();
    rewritten.set_modified(modified).unwrap();
    drop(rewritten);
    assert!(
        editor
            .stage_version(&approved, &cancel, &mut |_| {})
            .unwrap()
            .is_none()
    );
    let refused = scratch.0.join("refused.txt");
    assert!(!editor.export_version(&approved, &refused, &cancel).unwrap());
    assert!(!refused.exists());
    assert_eq!(fs::read(archive).unwrap(), original);
}

#[test]
fn an_approved_editor_save_is_frozen_until_the_staged_archive_is_written() {
    use std::collections::BTreeSet;
    use std::io::Read as _;

    use crate::archive::{
        ArchiveEdits, Renames, StagedFiles, StreamLimits, Utf8Conversions, save_archive_copy,
    };

    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    zip_with(
        &archive,
        &[
            ("one/notes.txt", b"original"),
            ("two/notes.txt", b"leave alone"),
        ],
    );
    let original_archive = fs::read(&archive).unwrap();
    let snapshot = open(&archive);
    let session = Session::start(&scratch.root()).unwrap();
    let copy = copy_of(&session, &snapshot, 0);
    let editor = copy.editor_copy();
    let cancel = CancellationToken::new();

    fs::write(copy.path(), b"first save").unwrap();
    let stale = editor.observe(&cancel).unwrap().unwrap();
    fs::write(copy.path(), b"second save").unwrap();
    assert!(
        editor
            .stage_version(&stale, &cancel, &mut |_| {})
            .unwrap()
            .is_none()
    );

    let approved = editor.observe(&cancel).unwrap().unwrap();
    let interrupted = CancellationToken::new();
    assert!(matches!(
        editor.stage_version(&approved, &interrupted, &mut |_| interrupted.cancel()),
        Err(ArchiveError::Cancelled)
    ));
    assert_eq!(fs::read(copy.path()).unwrap(), b"second save");
    let input = editor
        .stage_version(&approved, &cancel, &mut |_| {})
        .unwrap()
        .unwrap();
    let private_file = input.source.clone();
    let mut files = StagedFiles::new();
    files.replaced.insert(copy.entry(), input.clone());
    drop(input);
    fs::write(copy.path(), b"new work from the editor").unwrap();
    assert_eq!(fs::read(&private_file).unwrap(), b"second save");
    assert_eq!(fs::read(&archive).unwrap(), original_archive);

    let destination = scratch.0.join("updated.zip");
    save_archive_copy(
        &snapshot,
        ArchiveEdits {
            removed: &BTreeSet::new(),
            renamed: &Renames::new(),
            utf8: &Utf8Conversions::new(),
            archive_comment: None,
            new_folders: &crate::archive::editing::NO_NEW_FOLDERS,
            files: &files,
        },
        &destination,
        &StreamLimits::default(),
        &cancel,
    )
    .unwrap();
    let mut saved = zip::ZipArchive::new(fs::File::open(destination).unwrap()).unwrap();
    for (name, expected) in [
        ("one/notes.txt", &b"second save"[..]),
        ("two/notes.txt", &b"leave alone"[..]),
    ] {
        let mut bytes = Vec::new();
        saved
            .by_name(name)
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        assert_eq!(bytes, expected);
    }
    assert_eq!(fs::read(&archive).unwrap(), original_archive);
    assert_eq!(fs::read(copy.path()).unwrap(), b"new work from the editor");
    drop(files);
    assert!(!private_file.exists());
}

#[test]
fn release_leaves_a_copy_intact_when_its_batch_check_has_expired() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    zip_with(&archive, &[("notes.txt", b"original")]);
    let session = Session::start(&scratch.root()).unwrap();
    let mut copy = copy_of(&session, &open(&archive), 0);
    copy.mark_handed_off();
    let started = std::time::Instant::now() - std::time::Duration::from_secs(11);
    let Released::Unremoved(Unremoved {
        copy,
        reason: RemoveFailure::Failed(reason),
    }) = copy.release(started)
    else {
        panic!("expired checks must keep the copy");
    };
    assert!(reason.contains("checking the temporary copy"));
    assert_eq!(fs::read(copy.path()).unwrap(), b"original");
    assert!(matches!(
        copy.release(std::time::Instant::now()),
        Released::Removed
    ));
}

#[test]
fn a_handed_off_copy_is_checked_by_recovery_if_dropped_without_release() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    zip_with(&archive, &[("notes.txt", b"original")]);
    let session = Session::start(&scratch.root()).unwrap();
    let mut copy = copy_of(&session, &open(&archive), 0);
    let path = copy.path().to_owned();
    copy.mark_handed_off();
    drop(copy);
    assert_eq!(fs::read(&path).unwrap(), b"original");
    end_session(session);

    let next = Session::start(&scratch.root()).unwrap();
    assert!(
        next.scan(&ScanLimits::default(), &CancellationToken::new())
            .sessions
            .is_empty()
    );
    assert!(!path.exists());
}

#[test]
fn dragged_out_copies_survive_release_and_a_new_process_during_the_grace_period() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    zip_with(&archive, &[("notes.txt", b"original")]);
    let session = Session::start(&scratch.root()).unwrap();
    let snapshot = open(&archive);
    let mut copy = copy_of(&session, &snapshot, 0);
    let path = copy.path().to_owned();

    copy.mark_dragged_out(&snapshot).unwrap();
    assert!(matches!(
        copy.release(std::time::Instant::now()),
        Released::Retained
    ));
    let record_path = path.parent().unwrap().parent().unwrap().join(RECORD_FILE);
    let record: CopyRecord = serde_json::from_slice(&fs::read(record_path).unwrap()).unwrap();
    assert!(record.retained);
    let session_path = session.path().to_owned();
    end_session(session);

    let next = Session::start(&scratch.root()).unwrap();
    let scan = next.scan(&ScanLimits::default(), &CancellationToken::new());
    assert!(scan.sessions.is_empty());
    assert_eq!(scan.cleared, 0);
    // Each scan locks the old session. A concurrent spawn may keep
    // that lock alive briefly, even after the scan has returned. Both
    // cleanup checks must reach the record instead of skipping a busy lock.
    session::wait_for_unlock(&session_path);
    assert_eq!(next.clear_abandoned_work(), 0);
    assert_eq!(fs::read(&path).unwrap(), b"original");

    session::wait_for_unlock(&session_path);
    age_dragged_copy(&path);

    let scan = next.scan(&ScanLimits::default(), &CancellationToken::new());
    assert!(scan.sessions.is_empty());
    assert_eq!(scan.cleared, 1);
    assert!(!path.exists());
}

/// Model a fresh launch after each recovery decision. A concurrent spawn
/// can briefly retain the previous offer's session lock, just as it can
/// retain the original process lock in end_session. Wait only for that
/// lock. The editor may still hold the payload throughout the next scan.
#[cfg(target_os = "macos")]
fn drag_recovery_offers(next: &Session) -> impl Fn() -> AbandonedSession + '_ {
    let previous = std::cell::OnceCell::<PathBuf>::new();
    move || {
        if let Some(path) = previous.get() {
            session::wait_for_unlock(path);
        }
        let mut scan = next.scan(&ScanLimits::default(), &CancellationToken::new());
        assert_eq!(scan.sessions.len(), 1, "{scan:?}");
        let offer = scan.sessions.pop().unwrap();
        let path = next.root().join(offer.name());
        assert_eq!(previous.get_or_init(|| path.clone()), &path);
        offer
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_locked_drag_edit_waits_for_the_editor_and_recovers_the_last_write() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    zip_with(&archive, &[("notes.txt", b"original")]);
    let original = fs::read(&archive).unwrap();
    let session = Session::start(&scratch.root()).unwrap();
    let snapshot = open(&archive);
    let mut copy = copy_of(&session, &snapshot, 0);
    copy.mark_dragged_out(&snapshot).unwrap();
    let path = copy.path().to_owned();
    let mut editor = fs::File::create(&path).unwrap();
    editor.try_lock().unwrap();
    editor.write_all(b"first").unwrap();
    let Released::Unremoved(blocked) = copy.release(std::time::Instant::now()) else {
        panic!("offered a decision while the editor held a lock")
    };
    assert_eq!(blocked.reason, RemoveFailure::Locked);
    let Released::Unremoved(retry) = blocked.copy.release(std::time::Instant::now()) else {
        panic!("Try Again forgot the lock")
    };
    assert_eq!(retry.reason, RemoveFailure::Locked);
    drop(retry); // Quit Anyway, even before the editor finishes writing.
    end_session(session);
    let next = Session::start(&scratch.root()).unwrap();
    let offered = drag_recovery_offers(&next);
    assert!(offered().discard().is_err());
    let out = scratch.0.join("recovered");
    fs::create_dir(&out).unwrap();
    let result = offered().recover_into(&out);
    assert!(result.moved.is_empty());
    assert_eq!(result.failed.len(), 1);
    assert!(fs::read_dir(&out).unwrap().next().is_none());
    let old_offer = offered();
    editor.write_all(b" and last").unwrap();
    editor.unlock().unwrap();
    drop(editor);
    assert!(old_offer.discard().is_err(), "cannot discard a later edit");
    let latest = offered();
    assert_eq!(latest.copies.len(), 1);
    assert_eq!(fs::read(&path).unwrap(), b"first and last");
    let result = latest.recover_into(&out);
    assert!(result.failed.is_empty());
    assert_eq!(result.moved.len(), 1);
    assert_eq!(fs::read(&result.moved[0]).unwrap(), b"first and last");
    assert_eq!(fs::read(archive).unwrap(), original);
}

#[cfg(target_os = "macos")]
#[test]
fn a_new_save_as_file_invalidates_the_quit_and_recovery_decisions() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    zip_with(&archive, &[("notes.txt", b"original")]);
    let session = Session::start(&scratch.root()).unwrap();
    let snapshot = open(&archive);
    let mut copy = copy_of(&session, &snapshot, 0);
    copy.mark_dragged_out(&snapshot).unwrap();
    let path = copy.path().to_owned();
    fs::write(&path, b"changed").unwrap();
    let Released::Changed(copy) = copy.release(std::time::Instant::now()) else {
        panic!("no decision for the changed file")
    };
    let first = path.with_file_name("first.txt");
    fs::write(&first, b"first").unwrap();
    assert!(copy.check_drag_edit(std::time::Instant::now()).is_err());
    copy.retain().unwrap();
    end_session(session);

    let next = Session::start(&scratch.root()).unwrap();
    let offered = drag_recovery_offers(&next);
    let old = offered();
    let last = path.with_file_name("last.txt");
    fs::write(&last, b"last").unwrap();
    assert!(old.discard().is_err());
    for (file, bytes) in [(&path, "changed"), (&first, "first"), (&last, "last")] {
        assert_eq!(fs::read_to_string(file).unwrap(), bytes);
    }
    let out = scratch.0.join("recovered");
    fs::create_dir(&out).unwrap();
    let result = offered().recover_into(&out);
    assert!(result.failed.is_empty(), "{:?}", result.failed);
    assert_eq!(result.moved.len(), 3);
    assert_eq!(fs::read(out.join("last.txt")).unwrap(), b"last");
}

#[cfg(target_os = "macos")]
#[test]
fn recovery_checks_the_whole_set_of_dragged_save_as_files_together() {
    if crate::BuildVariant::CURRENT.is_sandboxed() {
        return;
    }
    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    zip_with(&archive, &[("notes.txt", b"original")]);
    let session = Session::start(&scratch.root()).unwrap();
    let snapshot = open(&archive);
    let mut copy = copy_of(&session, &snapshot, 0);
    copy.mark_dragged_out(&snapshot).unwrap();
    let path = copy.path().to_owned();
    fs::write(&path, b"changed").unwrap();
    for i in 0..32_u8 {
        fs::write(path.with_file_name(format!("{i}.txt")), [i]).unwrap();
    }
    copy.retain().unwrap();
    end_session(session);
    let next = Session::start(&scratch.root()).unwrap();
    let offered = drag_recovery_offers(&next);
    let out = scratch.0.join("recovered");
    fs::create_dir(&out).unwrap();
    let mut editor = std::process::Command::new("/bin/sleep")
        .arg("30")
        .stdin(fs::File::open(path.with_file_name("29.txt")).unwrap())
        .spawn()
        .unwrap();
    let blocked = offered().recover_into(&out);
    let _ = editor.kill();
    editor.wait().unwrap();
    assert!(blocked.moved.is_empty());
    assert_eq!(blocked.failed.len(), 1);
    assert!(fs::read_dir(&out).unwrap().next().is_none());
    let result = offered().recover_into(&out);
    assert!(result.failed.is_empty(), "{:?}", result.failed);
    assert_eq!(result.moved.len(), 33);
    assert_eq!(fs::read(out.join("notes.txt")).unwrap(), b"changed");
    for i in 0..32_u8 {
        assert_eq!(fs::read(out.join(format!("{i}.txt"))).unwrap(), [i]);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_late_save_as_after_the_first_move_survives_recovery_cleanup() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    let path = dragged_copy_edited_after_quit(&scratch, &archive);
    fs::write(path.with_file_name("other.txt"), b"other").unwrap();
    let next = Session::start(&scratch.root()).unwrap();
    let offered = drag_recovery_offers(&next);
    let out = scratch.0.join("recovered");
    fs::create_dir(&out).unwrap();
    let session = offered();
    super::scan::AFTER_RECOVER.set(Some(|dir, source| {
        assert!(!dir.exists(source));
        dir.write(source.with_file_name("late.txt"), b"last save")
            .unwrap();
    }));
    let first = session.recover_into(&out);
    assert_eq!(first.moved.len(), 2, "{first:?}");
    let late = path.with_file_name("late.txt");
    assert_eq!(fs::read(&late).unwrap(), b"last save");
    assert!(!first.removed);
    assert_eq!(first.failed.len(), 1);
    let second = offered().recover_into(&out);
    assert!(second.failed.is_empty() && second.removed, "{second:?}");
    assert_eq!(second.moved, [out.join("late.txt")]);
    assert_eq!(fs::read(&second.moved[0]).unwrap(), b"last save");
    assert_eq!(fs::read(out.join("other.txt")).unwrap(), b"other");
    assert_eq!(
        fs::read(out.join(path.file_name().unwrap())).unwrap(),
        b"editor saved after quit"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn a_replacement_of_an_offered_sibling_survives_the_first_move() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    let path = dragged_copy_edited_after_quit(&scratch, &archive);
    let other = path.with_file_name("other.txt");
    fs::write(&other, b"version shown").unwrap();
    let next = Session::start(&scratch.root()).unwrap();
    let offered = drag_recovery_offers(&next);
    let out = scratch.0.join("recovered");
    fs::create_dir(&out).unwrap();
    super::scan::AFTER_RECOVER.set(Some(|dir, source| {
        let changed = source.with_file_name("replacement");
        dir.write(&changed, b"new editor version").unwrap();
        dir.rename(&changed, dir, source.with_file_name("other.txt"))
            .unwrap();
    }));
    let first = offered().recover_into(&out);
    assert_eq!(fs::read(&other).unwrap(), b"new editor version");
    assert!(!first.removed && !first.failed.is_empty(), "{first:?}");
    assert_eq!(fs::read(out.join("other.txt")).unwrap(), b"version shown");
    let second = offered().recover_into(&out);
    assert!(second.failed.is_empty() && second.removed, "{second:?}");
    assert_eq!(second.moved, [out.join("other (recovered).txt")]);
    assert_eq!(fs::read(&second.moved[0]).unwrap(), b"new editor version");
}

#[cfg(target_os = "macos")]
#[test]
fn reopening_an_unmodified_sibling_during_cleanup_keeps_later_writes() {
    if crate::BuildVariant::CURRENT.is_sandboxed() {
        return;
    }
    thread_local! {
        static EDITOR: std::cell::Cell<Option<std::process::Child>> = const { std::cell::Cell::new(None) };
    }
    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    let path = dragged_copy_edited_after_quit(&scratch, &archive);
    let other = path.with_file_name("other.txt");
    fs::write(&other, b"version shown").unwrap();
    let next = Session::start(&scratch.root()).unwrap();
    let offered = drag_recovery_offers(&next);
    let out = scratch.0.join("recovered");
    fs::create_dir(&out).unwrap();
    super::scan::AFTER_RECOVER.set(Some(|dir, source| {
        let held = dir
            .open_with(
                source.with_file_name("other.txt"),
                cap_std::fs::OpenOptions::new().append(true),
            )
            .unwrap()
            .into_std();
        EDITOR.set(Some(
            std::process::Command::new("/bin/cat")
                .stdin(std::process::Stdio::piped())
                .stdout(held)
                .spawn()
                .unwrap(),
        ));
    }));
    let first = offered().recover_into(&out);
    let mut editor = EDITOR.take().unwrap();
    editor
        .stdin
        .take()
        .unwrap()
        .write_all(b" and a late write")
        .unwrap();
    assert!(editor.wait().unwrap().success());
    assert_eq!(fs::read(&other).unwrap(), b"version shown and a late write");
    assert!(!first.removed && !first.failed.is_empty(), "{first:?}");
    assert_eq!(fs::read(out.join("other.txt")).unwrap(), b"version shown");
    let second = offered().recover_into(&out);
    assert!(second.failed.is_empty() && second.removed, "{second:?}");
    assert_eq!(second.moved, [out.join("other (recovered).txt")]);
    assert_eq!(
        fs::read(&second.moved[0]).unwrap(),
        b"version shown and a late write"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn a_drag_edit_cannot_be_offered_after_the_owner_check_budget_expires() {
    if crate::BuildVariant::CURRENT.is_sandboxed() {
        return;
    }
    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    zip_with(&archive, &[("notes.txt", b"original")]);
    let session = Session::start(&scratch.root()).unwrap();
    let snapshot = open(&archive);
    let mut copy = copy_of(&session, &snapshot, 0);
    copy.mark_dragged_out(&snapshot).unwrap();
    fs::write(copy.path(), b"changed").unwrap();
    let earlier = std::time::Instant::now() - std::time::Duration::from_secs(9);
    let Released::Unremoved(blocked) = copy.release(earlier) else {
        panic!("no time left for a direct check")
    };
    assert!(matches!(blocked.reason, RemoveFailure::Failed(_)));
    assert_eq!(fs::read(blocked.copy.path()).unwrap(), b"changed");
    assert!(matches!(
        blocked.copy.release(std::time::Instant::now()),
        Released::Changed(_)
    ));
}

#[cfg(target_os = "macos")]
#[test]
fn a_drag_edit_open_in_another_process_can_be_reviewed_after_it_closes() {
    if crate::BuildVariant::CURRENT.is_sandboxed() {
        return;
    }
    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    zip_with(&archive, &[("notes.txt", b"original")]);
    let session = Session::start(&scratch.root()).unwrap();
    let snapshot = open(&archive);
    let mut copy = copy_of(&session, &snapshot, 0);
    copy.mark_dragged_out(&snapshot).unwrap();
    fs::write(copy.path(), b"changed").unwrap();
    let mut editor = std::process::Command::new("/bin/sleep")
        .arg("10")
        .stdin(fs::File::open(copy.path()).unwrap())
        .spawn()
        .unwrap();
    let release = copy.release(std::time::Instant::now());
    let _ = editor.kill();
    editor.wait().unwrap();
    let Released::Unremoved(blocked) = release else {
        panic!("another process still has the dragged copy open")
    };
    assert_eq!(blocked.reason, RemoveFailure::Locked);
    assert!(matches!(
        blocked.copy.release(std::time::Instant::now()),
        Released::Changed(_)
    ));
}

#[test]
fn a_live_dragged_editor_save_acknowledges_only_the_published_version() {
    use std::collections::BTreeSet;

    use sha2::Digest as _;

    use crate::archive::{
        ArchiveEdits, Renames, SaveTarget, StagedFiles, StreamLimits, Utf8Conversions, save_archive,
    };

    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    zip_with(
        &archive,
        &[("notes.txt", b"original"), ("other.txt", b"keep")],
    );
    let snapshot = open(&archive);
    let session = Session::start(&scratch.root()).unwrap();
    let mut copy = copy_of(&session, &snapshot, 0);
    copy.mark_dragged_out(&snapshot).unwrap();
    let path = copy.path().to_owned();
    let record_path = path.parent().unwrap().parent().unwrap().join(RECORD_FILE);
    let record =
        || -> CopyRecord { serde_json::from_slice(&fs::read(&record_path).unwrap()).unwrap() };
    let cancel = CancellationToken::new();
    let editor = copy.editor_copy();
    let published = b"first editor save";
    fs::write(&path, published).unwrap();
    let version = editor.observe(&cancel).unwrap().unwrap();
    let input = editor
        .stage_version(&version, &cancel, &mut |_| {})
        .unwrap()
        .unwrap();
    let mut files = StagedFiles::new();
    files.replaced.insert(copy.entry(), input);
    let saved = |target| {
        save_archive(
            &snapshot,
            ArchiveEdits {
                removed: &BTreeSet::new(),
                renamed: &Renames::new(),
                utf8: &Utf8Conversions::new(),
                archive_comment: None,
                new_folders: &crate::archive::editing::NO_NEW_FOLDERS,
                files: &files,
            },
            target,
            &StreamLimits::default(),
            &cancel,
        )
        .unwrap()
    };
    let separate = scratch.0.join("separate.zip");
    saved(SaveTarget::NewFile(&separate));
    assert!(record().saved_recovery.is_none());
    saved(SaveTarget::ReplaceSource);
    let marker = record()
        .saved_recovery
        .expect("the in-place Save acknowledges the copy");
    assert_eq!(marker.written.size, published.len() as u64);
    assert_eq!(
        marker.written.sha256,
        Some(hex(&sha2::Sha256::digest(published)))
    );

    drop(files);
    drop(editor);
    assert!(matches!(
        copy.release(std::time::Instant::now()),
        Released::Retained
    ));
    end_session(session);
    let next = Session::start(&scratch.root()).unwrap();
    let unchanged = next.scan(&ScanLimits::default(), &cancel);
    assert!(unchanged.sessions.is_empty());
    assert_eq!(fs::read(&path).unwrap(), published);
    fs::write(&path, b"new work after publication").unwrap();
    let changed = next.scan(&ScanLimits::default(), &cancel);
    assert_eq!(changed.sessions[0].copies[0].state, FoundState::Changed);
    assert_eq!(fs::read(&path).unwrap(), b"new work after publication");
}

#[test]
fn discarding_a_changed_drag_copy_leaves_its_unchanged_sibling_in_use() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    zip_with(
        &archive,
        &[("keep.txt", b"unchanged"), ("edit.txt", b"original")],
    );
    let snapshot = open(&archive);
    let session = Session::start(&scratch.root()).unwrap();
    let mut keep = copy_of(&session, &snapshot, 0);
    let mut edit = copy_of(&session, &snapshot, 1);
    let keep_path = keep.path().to_owned();
    let edit_path = edit.path().to_owned();
    keep.mark_dragged_out(&snapshot).unwrap();
    edit.mark_dragged_out(&snapshot).unwrap();
    fs::write(&edit_path, b"saved by the editor").unwrap();

    assert!(matches!(
        keep.release(std::time::Instant::now()),
        Released::Retained
    ));
    let Released::Changed(edit) = edit.release(std::time::Instant::now()) else {
        panic!("a changed file must still be offered for a decision");
    };
    drop(edit);
    end_session(session);

    let next = Session::start(&scratch.root()).unwrap();
    // macOS may still report a reader after the first process exits.
    // Exercise that refusal deliberately, then make a new decision on
    // a fresh scan. A busy file must never count as a successful discard.
    #[cfg(target_os = "macos")]
    if !crate::BuildVariant::CURRENT.is_sandboxed() {
        let offered = drag_recovery_offers(&next);
        let mut reader = std::process::Command::new("/bin/sleep")
            .arg("30")
            .stdin(fs::File::open(&edit_path).unwrap())
            .spawn()
            .unwrap();
        let busy = offered().discard();
        let _ = reader.kill();
        reader.wait().unwrap();
        let locked = "1 item(s) of an abandoned session could not be removed: another app still has the file open";
        assert_eq!(busy.unwrap_err(), locked);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            assert_eq!(fs::read(&edit_path).unwrap(), b"saved by the editor");
            assert_eq!(fs::read(&keep_path).unwrap(), b"unchanged");
            let found = offered();
            assert_eq!(found.copies.len(), 1);
            assert_eq!(found.copies[0].file_name(), edit_path.file_name());
            match found.discard() {
                Ok(()) => break,
                Err(reason) => {
                    assert_eq!(reason, locked);
                    assert!(std::time::Instant::now() < deadline, "{reason}");
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
            }
        }
        assert!(!edit_path.exists());
        assert_eq!(fs::read(keep_path).unwrap(), b"unchanged");
        return;
    }
    let mut scan = next.scan(&ScanLimits::default(), &CancellationToken::new());
    let found = scan.sessions.pop().unwrap();
    assert_eq!(found.copies.len(), 1);
    assert_eq!(found.copies[0].file_name(), edit_path.file_name());
    found.discard().unwrap();
    assert!(!edit_path.exists());
    assert_eq!(fs::read(keep_path).unwrap(), b"unchanged");
}

fn dragged_copy_edited_after_quit(scratch: &Scratch, archive: &Path) -> PathBuf {
    zip_with(
        archive,
        &[("notes.txt", b"original"), ("other.txt", b"leave alone")],
    );
    let snapshot = open(archive);
    let session = Session::start(&scratch.root()).unwrap();
    let mut copy = copy_of(&session, &snapshot, 0);
    let path = copy.path().to_owned();
    copy.mark_dragged_out(&snapshot).unwrap();
    assert!(matches!(
        copy.release(std::time::Instant::now()),
        Released::Retained
    ));
    end_session(session);
    fs::write(&path, b"editor saved after quit").unwrap();
    path
}

#[test]
fn a_recovered_editor_copy_can_stage_only_its_original_entry() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    let path = dragged_copy_edited_after_quit(&scratch, &archive);
    let original = fs::read(&archive).unwrap();
    fs::write(path.with_file_name("other.txt"), b"unrelated sidecar").unwrap();
    let next = Session::start(&scratch.root()).unwrap();
    let cancel = CancellationToken::new();
    let scan = next.scan(&ScanLimits::default(), &cancel);
    let recovered = &scan.sessions[0];
    assert_eq!(
        recovered.copies[0].editor_update_source(),
        Some(archive.as_path())
    );

    let staged = recovered
        .stage_editor_update(0, &open(&archive), &next, &cancel, &mut |_| {})
        .unwrap()
        .unwrap();
    assert_eq!(staged.entry, 0);
    assert_ne!(staged.input.source, path);
    assert_eq!(
        fs::read(&staged.input.source).unwrap(),
        b"editor saved after quit"
    );
    assert_eq!(fs::read(&archive).unwrap(), original);
    assert_eq!(fs::read(&path).unwrap(), b"editor saved after quit");
    let moved = scratch.0.join("moved.zip");
    fs::rename(&archive, &moved).unwrap();
    fs::copy(&moved, &archive).unwrap();
    assert!(matches!(
        staged.check_archive(&open(&archive)),
        Err(ArchiveError::SourceChanged)
    ));
}

#[test]
fn a_new_editor_save_after_recovery_scan_must_not_use_the_old_offer() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    let path = dragged_copy_edited_after_quit(&scratch, &archive);
    let next = Session::start(&scratch.root()).unwrap();
    let cancel = CancellationToken::new();
    let scan = next.scan(&ScanLimits::default(), &cancel);
    let recovered = &scan.sessions[0];
    assert!(recovered.copies[0].editor_update_source().is_some());

    fs::write(&path, b"later save while the question is open").unwrap();
    let staged = recovered
        .stage_editor_update(0, &open(&archive), &next, &cancel, &mut |_| {})
        .unwrap();
    assert!(staged.is_none());
    assert_eq!(
        fs::read(&path).unwrap(),
        b"later save while the question is open"
    );
}

#[test]
fn replacing_the_archive_after_recovery_scan_invalidates_the_update() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    let path = dragged_copy_edited_after_quit(&scratch, &archive);
    let next = Session::start(&scratch.root()).unwrap();
    let cancel = CancellationToken::new();
    let scan = next.scan(&ScanLimits::default(), &cancel);
    let recovered = &scan.sessions[0];
    assert!(recovered.copies[0].editor_update_source().is_some());

    // Even a byte-identical archive now belongs to a different file.
    let moved = scratch.0.join("moved.zip");
    fs::rename(&archive, &moved).unwrap();
    fs::copy(&moved, &archive).unwrap();
    let staged = recovered.stage_editor_update(0, &open(&archive), &next, &cancel, &mut |_| {});
    assert!(matches!(staged, Err(ArchiveError::SourceChanged)));
    assert_eq!(fs::read(&path).unwrap(), b"editor saved after quit");
}

#[test]
fn a_recovery_sidecar_without_the_handed_off_payload_cannot_update_the_archive() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    let path = dragged_copy_edited_after_quit(&scratch, &archive);
    let backup = path.with_file_name("notes-backup.txt");
    fs::rename(&path, &backup).unwrap();
    let next = Session::start(&scratch.root()).unwrap();
    let cancel = CancellationToken::new();
    let scan = next.scan(&ScanLimits::default(), &cancel);
    let recovered = &scan.sessions[0];
    assert!(recovered.copies[0].editor_update_source().is_none());
    assert_eq!(recovered.copies[0].file_name(), backup.file_name());
    assert!(
        recovered
            .stage_editor_update(0, &open(&archive), &next, &cancel, &mut |_| {})
            .unwrap()
            .is_none()
    );
    assert_eq!(fs::read(backup).unwrap(), b"editor saved after quit");
}

#[test]
fn a_recovered_version_that_exceeds_the_scan_budget_stays_available_as_a_file() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    let path = dragged_copy_edited_after_quit(&scratch, &archive);
    let next = Session::start(&scratch.root()).unwrap();
    let cancel = CancellationToken::new();
    let limits = ScanLimits {
        hash_bytes: 1,
        ..ScanLimits::default()
    };
    let scan = next.scan(&limits, &cancel);
    let copy = &scan.sessions[0].copies[0];
    assert_eq!(copy.state, FoundState::Changed);
    assert!(copy.editor_update_source().is_none());
    assert_eq!(fs::read(path).unwrap(), b"editor saved after quit");
}

#[test]
fn a_handed_off_tree_survives_quit_and_the_next_recovery_scan() {
    let scratch = Scratch::new();
    let session = Session::start(&scratch.root()).unwrap();
    let folder = session
        .private_folder("archive-drop", Sensitivity::Sensitive)
        .unwrap();
    let payload = folder.path().join("Project/nested.txt");
    fs::create_dir(payload.parent().unwrap()).unwrap();
    fs::write(&payload, b"held by the receiver").unwrap();
    folder.keep_after_handoff().unwrap();
    assert!(!session.end());
    end_session(session);

    let next = Session::start(&scratch.root()).unwrap();
    let scan = next.scan(&ScanLimits::default(), &CancellationToken::new());
    assert!(scan.sessions.is_empty());
    assert_eq!(scan.cleared, 0);
    assert_eq!(next.clear_abandoned_work(), 0);
    assert_eq!(fs::read(payload).unwrap(), b"held by the receiver");
}

#[test]
fn a_published_tree_survives_quit_if_its_handoff_marker_fails() {
    let scratch = Scratch::new();
    let session = Session::start(&scratch.root()).unwrap();
    let folder = session
        .private_folder("archive-drop", Sensitivity::Sensitive)
        .unwrap();
    let payload = folder.path().join("notes.txt");
    fs::write(&payload, b"already given to the receiver").unwrap();
    fs::create_dir(folder.path().join("handed-off")).unwrap();

    assert!(folder.retain_published().is_err());
    assert!(!session.end());
    drop(session);
    assert_eq!(fs::read(payload).unwrap(), b"already given to the receiver");
}

#[test]
fn a_prepared_drag_copy_has_grace_on_disk_but_can_be_removed_after_a_folder_copy() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    zip_with(&archive, &[("notes.txt", b"original")]);
    let snapshot = open(&archive);
    let session = Session::start(&scratch.root()).unwrap();
    let mut copy = copy_of(&session, &snapshot, 0);
    let path = copy.path().to_owned();

    copy.prepare_drag_handoff(&snapshot).unwrap();
    let record_path = path.parent().unwrap().parent().unwrap().join(RECORD_FILE);
    let record: CopyRecord = serde_json::from_slice(&fs::read(record_path).unwrap()).unwrap();
    assert!(record.dragged_out_at.is_some());
    drop(copy);
    assert!(!path.exists());
}

fn age_dragged_copy(path: &Path) {
    let record_path = path.parent().unwrap().parent().unwrap().join(RECORD_FILE);
    let mut record: CopyRecord = serde_json::from_slice(&fs::read(&record_path).unwrap()).unwrap();
    record.dragged_out_at = Some(now_ms().saturating_sub(25 * 60 * 60 * 1_000));
    fs::write(&record_path, serde_json::to_vec(&record).unwrap()).unwrap();
}

#[test]
fn an_expired_drag_copy_is_preserved_if_its_archive_was_replaced() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    zip_with(&archive, &[("notes.txt", b"original")]);
    let snapshot = open(&archive);
    let session = Session::start(&scratch.root()).unwrap();
    let mut copy = copy_of(&session, &snapshot, 0);
    let path = copy.path().to_owned();
    copy.mark_dragged_out(&snapshot).unwrap();
    assert!(matches!(
        copy.release(std::time::Instant::now()),
        Released::Retained
    ));
    end_session(session);
    age_dragged_copy(&path);
    fs::rename(&archive, scratch.0.join("moved.zip")).unwrap();
    zip_with(&archive, &[("notes.txt", b"a new archive")]);

    let next = Session::start(&scratch.root()).unwrap();
    let scan = next.scan(&ScanLimits::default(), &CancellationToken::new());
    assert_eq!(scan.sessions.len(), 1);
    assert_eq!(scan.sessions[0].copies.len(), 1);
    assert_eq!(scan.sessions[0].copies[0].state, FoundState::Unverified);
    assert_eq!(fs::read(&path).unwrap(), b"original");
}

#[test]
fn cleanup_preserves_a_file_saved_beside_an_unchanged_drag_copy() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    zip_with(&archive, &[("notes.txt", b"original")]);
    let snapshot = open(&archive);
    let session = Session::start(&scratch.root()).unwrap();
    let mut copy = copy_of(&session, &snapshot, 0);
    let path = copy.path().to_owned();
    copy.mark_dragged_out(&snapshot).unwrap();
    assert!(matches!(
        copy.release(std::time::Instant::now()),
        Released::Retained
    ));
    let session_path = session.path().to_owned();
    end_session(session);
    age_dragged_copy(&path);
    let sidecar = path.with_file_name("notes-edited.txt");
    fs::write(&sidecar, b"editor saved a new name").unwrap();

    let next = Session::start(&scratch.root()).unwrap();
    let mut scan = next.scan(&ScanLimits::default(), &CancellationToken::new());
    assert_eq!(scan.cleared, 0);
    assert_eq!(scan.sessions.len(), 1, "{scan:?}");
    let recovered = scan.sessions.pop().unwrap();
    assert!(recovered.copies[0].editor_update_source().is_none());
    drop(recovered);
    // The first recovery offer also held the lock. Model another start.
    session::wait_for_unlock(&session_path);

    let limits = ScanLimits {
        hash_bytes: 0,
        ..ScanLimits::default()
    };
    let mut scan = next.scan(&limits, &CancellationToken::new());
    assert_eq!(scan.sessions.len(), 1, "{scan:?}");
    let recovered = scan.sessions.pop().unwrap();
    assert!(recovered.copies[0].editor_update_source().is_none());
    let output = scratch.0.join("recovered");
    fs::create_dir(&output).unwrap();
    let recovered = recovered.recover_into(&output);
    assert!(recovered.failed.is_empty());
    assert_eq!(fs::read(output.join("notes.txt")).unwrap(), b"original");
    assert_eq!(
        fs::read(output.join("notes-edited.txt")).unwrap(),
        b"editor saved a new name"
    );
}

#[cfg(unix)]
#[test]
fn expired_drag_recovery_does_not_wait_on_a_fifo_at_the_archive_path() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    zip_with(&archive, &[("notes.txt", b"original")]);
    let snapshot = open(&archive);
    let session = Session::start(&scratch.root()).unwrap();
    let mut copy = copy_of(&session, &snapshot, 0);
    let path = copy.path().to_owned();
    copy.mark_dragged_out(&snapshot).unwrap();
    assert!(matches!(
        copy.release(std::time::Instant::now()),
        Released::Retained
    ));
    end_session(session);
    age_dragged_copy(&path);
    fs::remove_file(&archive).unwrap();
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&archive)
            .status()
            .unwrap()
            .success()
    );

    let (result, scan) = std::sync::mpsc::channel();
    let root = scratch.root();
    std::thread::spawn(move || {
        let next = Session::start(&root).unwrap();
        let report = next.scan(&ScanLimits::default(), &CancellationToken::new());
        result.send(report).unwrap();
    });
    let report = scan
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    assert_eq!(report.sessions[0].copies[0].state, FoundState::Unverified);
    assert_eq!(fs::read(&path).unwrap(), b"original");
}

#[test]
fn an_editor_saving_during_a_siblings_recovery_prompt_keeps_the_expired_copy() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    zip_with(
        &archive,
        &[("later.txt", b"unchanged"), ("edit.txt", b"original")],
    );
    let snapshot = open(&archive);
    let session = Session::start(&scratch.root()).unwrap();
    let mut later = copy_of(&session, &snapshot, 0);
    let mut edit = copy_of(&session, &snapshot, 1);
    let later_path = later.path().to_owned();
    let edit_path = edit.path().to_owned();
    later.mark_dragged_out(&snapshot).unwrap();
    edit.mark_dragged_out(&snapshot).unwrap();
    fs::write(&edit_path, b"saved by the editor").unwrap();
    assert!(matches!(
        later.release(std::time::Instant::now()),
        Released::Retained
    ));
    drop(edit);
    end_session(session);
    age_dragged_copy(&later_path);

    let next = Session::start(&scratch.root()).unwrap();
    let mut scan = next.scan(&ScanLimits::default(), &CancellationToken::new());
    let found = scan.sessions.pop().unwrap();
    assert_eq!(found.copies.len(), 1);
    assert_eq!(found.copies[0].file_name(), edit_path.file_name());
    fs::write(&later_path, b"saved while the question is open").unwrap();
    found.discard().unwrap();

    assert!(!edit_path.exists());
    assert_eq!(
        fs::read(later_path).unwrap(),
        b"saved while the question is open"
    );
}

#[cfg(unix)]
#[test]
fn the_copy_record_uses_change_time_before_removing_a_file_without_a_hash() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    zip_with(&archive, &[("notes.txt", b"original")]);
    let session = Session::start(&scratch.root()).unwrap();
    let copy = copy_of(&session, &open(&archive), 0);
    let directory = session.dir().unwrap();
    let relative = copy.path().strip_prefix(session.path()).unwrap();
    let mut baseline = observe(&directory, relative).unwrap();
    assert_eq!(
        super::copy::compare(&directory, relative, &baseline, None).unwrap(),
        CopyState::Unmodified
    );

    // Model a writer that preserved size, identity, and modification time.
    let (seconds, nanos) = baseline.change_time.unwrap();
    baseline.change_time = Some((seconds - 1, nanos));
    assert_eq!(
        super::copy::compare(&directory, relative, &baseline, None).unwrap(),
        CopyState::Modified
    );
}

#[cfg(unix)]
#[test]
fn an_editor_copy_rejects_file_and_ancestor_links() {
    use std::os::unix::fs::symlink;

    let scratch = Scratch::new();
    let archive = scratch.0.join("notes.zip");
    zip_with(&archive, &[("folder/notes.txt", b"original")]);
    let snapshot = open(&archive);
    let session = Session::start(&scratch.root()).unwrap();
    let copy = copy_of(&session, &snapshot, 0);
    let editor = copy.editor_copy();
    let cancel = CancellationToken::new();
    let outside = scratch.0.join("outside");
    fs::create_dir(&outside).unwrap();
    let outside_file = outside.join("notes.txt");
    fs::write(&outside_file, b"other bytes").unwrap();

    fs::remove_file(copy.path()).unwrap();
    fs::hard_link(&outside_file, copy.path()).unwrap();
    assert!(editor.observe(&cancel).is_err());
    fs::remove_file(copy.path()).unwrap();
    symlink(&outside_file, copy.path()).unwrap();
    assert!(editor.observe(&cancel).is_err());
    fs::remove_file(copy.path()).unwrap();

    let parent = copy.path().parent().unwrap();
    fs::remove_dir(parent).unwrap();
    symlink(&outside, parent).unwrap();
    assert!(editor.observe(&cancel).is_err());
    assert_eq!(fs::read(&outside_file).unwrap(), b"other bytes");
}

/// Every byte under `folder` except the payload folders: the markers and
/// records a crash leaves behind. The session lock is skipped: it is always
/// empty, and Windows refuses to read a file range another handle has locked.
fn metadata_bytes(folder: &Path) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut stack = vec![folder.to_path_buf()];
    while let Some(path) = stack.pop() {
        for entry in fs::read_dir(&path).unwrap() {
            let entry = entry.unwrap();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() && entry.file_name() != PAYLOAD_DIR {
                stack.push(entry.path());
            } else if kind.is_file() && entry.file_name() != LOCK_FILE {
                bytes.extend(fs::read(entry.path()).unwrap());
            }
        }
    }
    bytes
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle.as_bytes())
}

fn copy_folders(session: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(session)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with("copy-"))
        .collect();
    names.sort();
    names
}

/// Write a session folder by hand, as a process that crashed would have
/// left it. With `locked`, the lock is held as by a running process.
fn fake_session(root: &Path, id: &str, user: &str, locked: bool) -> (PathBuf, Option<fs::File>) {
    let path = root.join(format!("session-{id}"));
    fs::create_dir(&path).unwrap();
    let lock = fs::File::create(path.join(LOCK_FILE)).unwrap();
    let lock = locked.then(|| {
        lock.try_lock().unwrap();
        lock
    });
    let marker = Marker {
        format: 1,
        application: "ArcForge".into(),
        session: id.into(),
        // A process ID that may now name any process, or none.
        pid: 4_000_000,
        started: 1_700_000_000_000,
        user: user.into(),
    };
    fs::write(path.join(MARKER_FILE), serde_json::to_vec(&marker).unwrap()).unwrap();
    (path, lock)
}

/// Add a copy of `bytes` from `source` to a fake session; `edit` changes
/// it after its record is written.
fn fake_copy(session: &Path, number: u32, source: &Path, bytes: &[u8], edit: Option<&[u8]>) {
    let folder = session.join(format!("copy-{number}"));
    fs::create_dir_all(folder.join(PAYLOAD_DIR).join("docs")).unwrap();
    let relative = Path::new(PAYLOAD_DIR).join("docs/notes.txt");
    fs::write(folder.join(&relative), bytes).unwrap();
    let dir = Dir::open_ambient_dir(&folder, ambient_authority()).unwrap();
    let mut written = observe(&dir, &relative).unwrap();
    written.sha256 = super::copy::sha256(
        &fs::File::open(folder.join(&relative)).unwrap(),
        written.size,
        &|| false,
    )
    .unwrap();
    let record = CopyRecord {
        format: 1,
        sensitive: false,
        source: crate::settings::encode_native_path(source),
        revision: "0".repeat(64),
        entry: 0,
        name: Some("docs/notes.txt".into()),
        document: 1,
        generation: 1,
        created: 1_700_000_000_000,
        written,
        completion_binding: None,
        dragged_out_at: None,
        dragged_source: None,
        saved_recovery: None,
        retained: false,
    };
    fs::write(
        folder.join(RECORD_FILE),
        serde_json::to_vec(&record).unwrap(),
    )
    .unwrap();
    if let Some(edit) = edit {
        fs::write(folder.join(&relative), edit).unwrap();
    }
}

fn user() -> String {
    super::private::current_user().unwrap()
}

#[cfg(unix)]
fn mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt as _;
    fs::symlink_metadata(path).unwrap().permissions().mode() & 0o7777
}

#[test]
fn a_session_owns_a_private_folder_with_a_locked_marker() {
    let scratch = Scratch::new();
    let session = Session::start(&scratch.root()).unwrap();
    assert!(session.path().starts_with(scratch.root()));
    let marker: Marker =
        serde_json::from_slice(&fs::read(session.path().join(MARKER_FILE)).unwrap()).unwrap();
    assert_eq!(marker.pid, std::process::id());
    assert_eq!(marker.user, user());
    assert_eq!(marker.application, "ArcForge");
    assert_eq!(
        session.path().file_name().unwrap().to_str().unwrap(),
        format!("session-{}", marker.session)
    );
    assert_eq!(marker.session.len(), 32);
    // The lock is held: another handle cannot take it.
    let lock = fs::File::open(session.path().join(LOCK_FILE)).unwrap();
    assert!(lock.try_lock().is_err());
    #[cfg(unix)]
    {
        assert_eq!(mode(&scratch.root()), 0o700);
        assert_eq!(mode(session.path()), 0o700);
    }
    let path = session.path().to_path_buf();
    drop(session);
    assert!(!path.exists(), "an empty session removes its folder");
    assert!(scratch.root().is_dir(), "the shared root stays");
}

#[cfg(unix)]
#[test]
fn a_linked_foreign_or_open_root_is_refused_or_made_private() {
    use std::os::unix::fs::PermissionsExt as _;

    let scratch = Scratch::new();
    let elsewhere = scratch.0.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, scratch.root()).unwrap();
    assert!(matches!(
        Session::start(&scratch.root()),
        Err(SessionError::NotPrivate { .. })
    ));
    assert_eq!(
        fs::read_dir(&elsewhere).unwrap().count(),
        0,
        "nothing written through the link"
    );
    fs::remove_file(scratch.root()).unwrap();

    fs::write(scratch.root(), b"a file").unwrap();
    assert!(matches!(
        Session::start(&scratch.root()),
        Err(SessionError::NotPrivate { .. })
    ));
    fs::remove_file(scratch.root()).unwrap();

    // An own root that others can enter is made private again.
    fs::create_dir(scratch.root()).unwrap();
    fs::set_permissions(scratch.root(), fs::Permissions::from_mode(0o777)).unwrap();
    let session = Session::start(&scratch.root()).unwrap();
    assert_eq!(mode(&scratch.root()), 0o700);
    drop(session);

    // A root another account owns is never used. Only a superuser can
    // give it away, so this part runs where the tests run as root.
    if rustix::process::geteuid().is_root() {
        let foreign = scratch.0.join("foreign");
        fs::create_dir(&foreign).unwrap();
        rustix::fs::chown(&foreign, Some(rustix::process::Uid::from_raw(65534)), None).unwrap();
        assert!(matches!(
            Session::start(&foreign),
            Err(SessionError::NotPrivate { .. })
        ));
    }
}

#[test]
fn a_copy_is_private_and_its_record_names_the_archive_entry_and_generation() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("report.zip");
    zip_with(&archive, &[("docs/notes.txt", b"ordinary text")]);
    let snapshot = open(&archive);
    let session = Session::start(&scratch.root()).unwrap();
    let copy = copy_of(&session, &snapshot, 0);
    assert_eq!(copy.sensitivity(), Sensitivity::Ordinary);
    assert!(copy.path().ends_with("docs/notes.txt"));
    assert!(copy.path().starts_with(session.path()));
    assert_eq!(fs::read(copy.path()).unwrap(), b"ordinary text");
    assert_eq!(
        copy.origin(),
        CopyOrigin {
            document: 7,
            generation: 3
        }
    );
    assert_eq!(session.held_bytes(), 13);
    let folder = session.path().join(&copy_folders(session.path())[0]);
    let record: CopyRecord =
        serde_json::from_slice(&fs::read(folder.join(RECORD_FILE)).unwrap()).unwrap();
    assert_eq!(
        crate::settings::decode_native_path(&record.source).as_deref(),
        Some(archive.as_path())
    );
    assert_eq!(record.entry, 0);
    assert_eq!(record.generation, 3);
    assert_eq!(record.revision, snapshot.metadata_revision);
    assert_eq!(record.name.as_deref(), Some("docs/notes.txt"));
    assert_eq!(record.written.size, 13);
    assert!(record.written.sha256.is_some());
    #[cfg(unix)]
    {
        assert_eq!(mode(&folder), 0o700);
        assert_eq!(
            mode(copy.path()) & 0o077,
            0,
            "only the owner reads the copy"
        );
    }
    copy.remove().unwrap();
    assert!(!folder.exists());
    assert_eq!(session.held_bytes(), 0);
}

#[test]
fn copies_from_encrypted_archives_are_sensitive_and_no_record_holds_a_secret() {
    let scratch = Scratch::new();
    let session = Session::start(&scratch.root()).unwrap();
    for headers in [false, true] {
        let archive = scratch.0.join(format!("locked-{headers}.rar"));
        let snapshot = encrypted_rar(&archive, headers);
        assert!(snapshot.entries[0].encrypted);
        let copy = copy_of(&session, &snapshot, 0);
        assert_eq!(
            copy.sensitivity(),
            Sensitivity::Sensitive,
            "headers {headers}"
        );
        assert_eq!(fs::read(copy.path()).unwrap(), b"decrypted payload");
        // Changed in another app, so it is worth recovering.
        fs::write(copy.path(), b"decrypted and edited").unwrap();
        let debug = format!("{copy:?} {session:?}");
        assert!(
            !debug.contains(SECRET_NAME) && !debug.contains(SENTINEL),
            "{debug}"
        );
        // The copy's own name stays, so the other app can recognize it;
        // nothing else ArcForge wrote holds the name or the password.
        let written = metadata_bytes(&scratch.root());
        assert!(!contains(&written, SENTINEL));
        assert!(!contains(&written, SECRET_NAME));
        assert!(!contains(&written, "plaintext-secret"));
        copy.retain().unwrap();
    }
    // The records left for recovery say only what the scan needs.
    let path = session.path().to_path_buf();
    end_session(session);
    let later = Session::start(&scratch.root()).unwrap();
    let scan = later.scan(&ScanLimits::default(), &CancellationToken::new());
    let [found] = scan.sessions.as_slice() else {
        panic!("{scan:?}");
    };
    assert_eq!(found.copies.len(), 2);
    for copy in &found.copies {
        assert!(copy.sensitive);
        assert!(copy.name.is_none());
        assert!(copy.file_name().is_none());
        assert_eq!(copy.entry, Some(0));
    }
    let debug = format!("{scan:?}");
    assert!(
        !debug.contains(SECRET_NAME) && !debug.contains(SENTINEL),
        "{debug}"
    );
    let written = metadata_bytes(&scratch.root());
    assert!(!contains(&written, SENTINEL) && !contains(&written, SECRET_NAME));
    drop(scan);
    assert!(path.exists());
}

/// A stored ZIP of `files`, as bytes.
fn zip_bytes(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, data) in files {
        writer.start_file(*name, options).unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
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

/// What an archive inside an encrypted one holds was decrypted to be read,
/// however plain its own files are: a copy of one of them is sensitive and
/// its record keeps no name, through every level below the encrypted one.
/// A plain chain stays ordinary (#54).
#[test]
fn copies_from_inside_an_encrypted_archive_are_sensitive() {
    let scratch = Scratch::new();
    let session = Session::start(&scratch.root()).unwrap();
    let deeper = zip_bytes(&[(SECRET_NAME, b"deeper secret")]);
    let inner = zip_bytes(&[(SECRET_NAME, b"inner secret"), ("deeper.zip", &deeper)]);
    for headers in [false, true] {
        let archive = scratch.0.join(format!("locked-{headers}.rar"));
        let mut builder = rars::Builder::new(rars::ArchiveVersion::Rar50)
            .password(Some(SENTINEL.as_bytes().to_vec()))
            .header_encryption(headers)
            .store(true);
        builder
            .add_bytes(b"inner.zip".to_vec(), inner.clone(), None, Some(0o644))
            .unwrap();
        fs::write(&archive, builder.to_bytes().unwrap()).unwrap();
        let outer = open_archive_with_password(
            &archive,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &CancellationToken::new(),
            Some(&ArchivePassword::new(SENTINEL.into()).unwrap()),
        )
        .unwrap();
        let child = nested(&outer, "inner.zip");
        assert!(child.entries.iter().all(|entry| !entry.encrypted));
        let grandchild = nested(&child, "deeper.zip");
        for (level, snapshot) in [("child", &child), ("grandchild", &grandchild)] {
            let copy = copy_of(&session, snapshot, 0);
            assert_eq!(
                copy.sensitivity(),
                Sensitivity::Sensitive,
                "{level}, headers {headers}"
            );
            copy.retain().unwrap();
        }
    }
    let written = metadata_bytes(&scratch.root());
    assert!(!contains(&written, SECRET_NAME));

    let plain = scratch.0.join("plain.zip");
    fs::write(&plain, zip_bytes(&[("inner.zip", &inner)])).unwrap();
    let child = nested(&open(&plain), "inner.zip");
    let copy = copy_of(&session, &child, 0);
    assert_eq!(copy.sensitivity(), Sensitivity::Ordinary);
}

#[test]
fn release_removes_an_unmodified_copy_and_hands_back_a_changed_one() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("report.zip");
    zip_with(&archive, &[("notes.txt", b"0123456789")]);
    let snapshot = open(&archive);
    let session = Session::start(&scratch.root()).unwrap();

    // Unmodified: removed.
    let copy = copy_of(&session, &snapshot, 0);
    assert_eq!(copy.state().unwrap(), CopyState::Unmodified);
    assert!(matches!(
        copy.release(std::time::Instant::now()),
        Released::Removed
    ));
    assert!(copy_folders(session.path()).is_empty());

    // Longer: changed.
    let copy = copy_of(&session, &snapshot, 0);
    fs::OpenOptions::new()
        .append(true)
        .open(copy.path())
        .unwrap()
        .write_all(b" more")
        .unwrap();
    let Released::Changed(copy) = copy.release(std::time::Instant::now()) else {
        panic!("a longer file changed");
    };
    copy.remove().unwrap();

    // Same size and modification time, other bytes: the hash tells.
    let copy = copy_of(&session, &snapshot, 0);
    let modified = fs::metadata(copy.path()).unwrap().modified().unwrap();
    let file = fs::OpenOptions::new()
        .write(true)
        .open(copy.path())
        .unwrap();
    (&file).write_all(b"ABCDEFGHIJ").unwrap();
    file.set_modified(modified).unwrap();
    drop(file);
    assert_eq!(copy.state().unwrap(), CopyState::Modified);
    copy.remove().unwrap();

    // Saved by replacing the file with the same bytes and time: another
    // file identity.
    let copy = copy_of(&session, &snapshot, 0);
    let modified = fs::metadata(copy.path()).unwrap().modified().unwrap();
    let replacement = copy.path().with_file_name("saved.tmp");
    fs::write(&replacement, b"0123456789").unwrap();
    fs::File::options()
        .write(true)
        .open(&replacement)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    fs::rename(&replacement, copy.path()).unwrap();
    assert_eq!(copy.state().unwrap(), CopyState::Modified);
    copy.remove().unwrap();

    // Deleted by the other app: nothing to keep.
    let copy = copy_of(&session, &snapshot, 0);
    fs::remove_file(copy.path()).unwrap();
    assert_eq!(copy.state().unwrap(), CopyState::Missing);
    assert!(matches!(
        copy.release(std::time::Instant::now()),
        Released::Removed
    ));

    // Unmodified, but the archive is gone: the only copy left.
    let copy = copy_of(&session, &snapshot, 0);
    fs::remove_file(&archive).unwrap();
    let Released::SourceMissing(copy) = copy.release(std::time::Instant::now()) else {
        panic!("the only copy is not deleted silently");
    };
    copy.remove().unwrap();
    assert!(copy_folders(session.path()).is_empty());
    assert_eq!(session.held_bytes(), 0);
}

#[test]
fn keep_moves_a_changed_copy_where_the_user_chose() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("report.zip");
    zip_with(&archive, &[("notes.txt", b"draft")]);
    let snapshot = open(&archive);
    let session = Session::start(&scratch.root()).unwrap();
    let copy = copy_of(&session, &snapshot, 0);
    fs::write(copy.path(), b"edited in another app").unwrap();
    let destination = scratch.0.join("kept.txt");
    // The save panel already asked whether to replace this file.
    fs::write(&destination, b"older").unwrap();
    assert_eq!(copy.keep_at(&destination).unwrap(), destination);
    assert_eq!(fs::read(&destination).unwrap(), b"edited in another app");
    assert!(copy_folders(session.path()).is_empty());
}

/// The save panel can give the archive that the copy is from.
#[test]
fn keep_does_not_replace_the_archive() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("report.zip");
    zip_with(&archive, &[("notes.txt", b"draft")]);
    let bytes = fs::read(&archive).unwrap();
    let snapshot = open(&archive);
    let session = Session::start(&scratch.root()).unwrap();
    let copy = copy_of(&session, &snapshot, 0);
    fs::write(copy.path(), b"edited").unwrap();
    let unkept = copy.keep_at(&archive).unwrap_err();
    assert!(
        matches!(&unkept.reason, RemoveFailure::Failed(reason) if reason.contains("read from this file")),
        "{:?}",
        unkept.reason
    );
    assert_eq!(fs::read(&archive).unwrap(), bytes);
    assert_eq!(fs::read(unkept.copy.path()).unwrap(), b"edited");
    unkept.copy.remove().unwrap();
}

/// Between two volumes the file is copied, and the copy of a downloaded file
/// counts as downloaded too.
#[cfg(target_os = "macos")]
#[test]
fn a_copied_file_keeps_its_download_mark() {
    const MARK: &str = "com.apple.quarantine";
    let scratch = Scratch::new();
    let source = scratch.0.join("notes.txt");
    let value = b"0081;00000000;ArcForge test;";
    let targets = ["placed.txt", "new.txt"].map(|name| scratch.0.join(name));
    fs::write(&source, b"notes").unwrap();
    rustix::fs::setxattr(&source, MARK, value, rustix::fs::XattrFlags::empty()).unwrap();
    let folder = Dir::open_ambient_dir(&scratch.0, ambient_authority()).unwrap();
    copy::copy_exclusive(&folder, Path::new("notes.txt"), &source, &targets[1]).unwrap();
    copy::copy_into_place(&source, &targets[0]).unwrap();
    for target in &targets {
        let mut mark = [0; 64];
        let length = rustix::fs::getxattr(target, MARK, &mut mark[..]).unwrap();
        assert_eq!(&mark[..length], value, "{target:?}");
        assert_eq!(fs::read(target).unwrap(), b"notes");
    }
}

#[cfg(windows)]
#[test]
fn a_windows_copy_keeps_its_zone_identifier() {
    let scratch = Scratch::new();
    let source = scratch.0.join("notes.txt");
    let mark = b"[ZoneTransfer]\r\nZoneId=3\r\n";
    let targets = ["placed.txt", "new.txt"].map(|name| scratch.0.join(name));
    fs::write(&source, b"notes").unwrap();
    fs::write(zone_stream(&source), mark).unwrap();

    let folder = Dir::open_ambient_dir(&scratch.0, ambient_authority()).unwrap();
    copy::copy_exclusive(&folder, Path::new("notes.txt"), &source, &targets[1]).unwrap();
    copy::copy_into_place(&source, &targets[0]).unwrap();

    for target in &targets {
        assert_eq!(fs::read(zone_stream(target)).unwrap(), mark, "{target:?}");
        assert_eq!(fs::read(target).unwrap(), b"notes");
    }
}

#[cfg(windows)]
fn zone_stream(path: &Path) -> PathBuf {
    let mut stream = path.as_os_str().to_os_string();
    stream.push(":Zone.Identifier");
    PathBuf::from(stream)
}

/// Mount a writable second volume and pass a directory on it with
/// ARCFORGE_DOWNLOAD_MARK_TEST_VOLUME to verify the real copy paths (#809).
#[cfg(any(target_os = "macos", windows))]
#[test]
#[ignore = "requires ARCFORGE_DOWNLOAD_MARK_TEST_VOLUME on a second volume"]
fn keep_and_recover_preserve_the_download_mark_across_volumes() {
    #[cfg(target_os = "macos")]
    const ATTRIBUTE: &str = "com.apple.quarantine";
    #[cfg(target_os = "macos")]
    let mark = b"0081;00000000;ArcForge test;".as_slice();
    #[cfg(windows)]
    let mark = b"[ZoneTransfer]\r\nZoneId=3\r\n".as_slice();
    let volume = std::env::var_os("ARCFORGE_DOWNLOAD_MARK_TEST_VOLUME")
        .expect("a writable directory on a second volume");
    let source = Scratch::new();
    let destination = Scratch::inside(Path::new(&volume));
    let probe = source.0.join("volume-probe.txt");
    fs::write(&probe, b"volume probe").unwrap();
    let rename = fs::rename(&probe, destination.0.join("volume-probe.txt"))
        .expect_err("the session and chosen destination must be on different volumes");
    assert!(private::cross_device(&rename), "{rename}");

    let mark_at = |path: &Path| -> std::io::Result<Vec<u8>> {
        #[cfg(target_os = "macos")]
        {
            let mut bytes = [0; 64];
            let length = rustix::fs::getxattr(path, ATTRIBUTE, &mut bytes[..])?;
            Ok(bytes[..length].to_vec())
        }
        #[cfg(windows)]
        {
            fs::read(zone_stream(path))
        }
    };
    let archive = source.0.join("report.zip");
    zip_with(&archive, &[("notes.txt", b"archive draft")]);
    #[cfg(target_os = "macos")]
    rustix::fs::setxattr(&archive, ATTRIBUTE, mark, rustix::fs::XattrFlags::empty()).unwrap();
    #[cfg(windows)]
    fs::write(zone_stream(&archive), mark).unwrap();
    let original = fs::read(&archive).unwrap();
    let snapshot = open(&archive);
    let session = Session::start(&source.root()).unwrap();
    let changed = |contents: &[u8]| {
        let copy = copy_of(&session, &snapshot, 0);
        fs::write(copy.path(), contents).unwrap();
        assert_eq!(mark_at(copy.path()).unwrap(), mark);
        copy
    };

    let kept = destination.0.join("chosen.txt");
    fs::write(&kept, b"previous version").unwrap();
    assert_eq!(changed(b"kept edit").keep_at(&kept).unwrap(), kept);

    let occupied = destination.0.join("notes.txt");
    fs::write(&occupied, b"the user's file").unwrap();
    let kept_in_folder = changed(b"numbered edit").keep_in(&destination.0).unwrap();
    assert_eq!(kept_in_folder, destination.0.join("notes 2.txt"));
    assert!(copy_folders(session.path()).is_empty());

    changed(b"recovered edit").retain().unwrap();
    let abandoned_path = session.path().to_owned();
    end_session(session);
    let next = Session::start(&source.root()).unwrap();
    let mut scan = next.scan(&ScanLimits::default(), &CancellationToken::new());
    assert_eq!(scan.sessions.len(), 1);
    let recovered = scan.sessions.pop().unwrap().recover_into(&destination.0);
    let recovered_path = destination.0.join("notes (recovered).txt");
    assert_eq!(
        recovered.moved.as_slice(),
        std::slice::from_ref(&recovered_path)
    );
    assert!(
        recovered.removed && recovered.failed.is_empty(),
        "{recovered:?}"
    );
    assert!(!abandoned_path.exists());

    for (path, contents) in [
        (&kept, b"kept edit".as_slice()),
        (&kept_in_folder, b"numbered edit".as_slice()),
        (&recovered_path, b"recovered edit".as_slice()),
    ] {
        assert_eq!(fs::read(path).unwrap(), contents);
    }
    assert_eq!(fs::read(occupied).unwrap(), b"the user's file");
    assert_eq!(fs::read(&archive).unwrap(), original);
    assert_eq!(mark_at(&archive).unwrap(), mark);
    assert_eq!(
        [&kept, &kept_in_folder, &recovered_path]
            .map(|path| mark_at(path).map_err(|error| error.raw_os_error())),
        [(); 3].map(|()| Ok(mark.to_vec())),
        "Keep, Keep in Folder, and Recover must carry the download mark"
    );
}

#[test]
fn keep_in_a_folder_never_replaces_a_file_there() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("report.zip");
    zip_with(&archive, &[("docs/notes.txt", b"draft")]);
    let snapshot = open(&archive);
    let session = Session::start(&scratch.root()).unwrap();
    let folder = scratch.0.join("kept");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("notes.txt"), b"a file of the user").unwrap();
    let first = copy_of(&session, &snapshot, 0);
    fs::write(first.path(), b"first edit").unwrap();
    let second = copy_of(&session, &snapshot, 0);
    fs::write(second.path(), b"second edit").unwrap();
    assert_eq!(first.keep_in(&folder).unwrap(), folder.join("notes 2.txt"));
    assert_eq!(second.keep_in(&folder).unwrap(), folder.join("notes 3.txt"));
    assert_eq!(
        fs::read(folder.join("notes.txt")).unwrap(),
        b"a file of the user"
    );
    assert_eq!(fs::read(folder.join("notes 2.txt")).unwrap(), b"first edit");
    assert_eq!(
        fs::read(folder.join("notes 3.txt")).unwrap(),
        b"second edit"
    );
    assert!(copy_folders(session.path()).is_empty());
    assert_eq!(session.held_bytes(), 0);
}

#[test]
fn the_recovery_root_is_recognized_under_both_spellings_of_the_temporary_folder() {
    let root = recovery_root().unwrap();
    assert!(in_recovery_root(&root.join("session-x/copy-1/entry/a.zip")));
    let alias = std::env::temp_dir().join(root.file_name().unwrap());
    assert!(in_recovery_root(
        &alias.join("session-x/copy-1/entry/a.zip")
    ));
    assert!(!in_recovery_root(
        &std::env::temp_dir().join("elsewhere.zip")
    ));
}

#[test]
fn a_copy_dropped_without_a_decision_is_removed_only_when_unmodified() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("report.zip");
    zip_with(&archive, &[("a.txt", b"first"), ("b.txt", b"second")]);
    let snapshot = open(&archive);
    let session = Session::start(&scratch.root()).unwrap();
    let unmodified = copy_of(&session, &snapshot, 0);
    let changed = copy_of(&session, &snapshot, 1);
    fs::write(changed.path(), b"changed").unwrap();
    // Normal exit: the unmodified copy is removed as before.
    let unmodified_path = unmodified.path().to_path_buf();
    drop(unmodified);
    assert!(!unmodified_path.exists());
    drop(changed);
    let [folder] = copy_folders(session.path()).try_into().unwrap();
    let record: CopyRecord =
        serde_json::from_slice(&fs::read(session.path().join(&folder).join(RECORD_FILE)).unwrap())
            .unwrap();
    assert!(record.retained);
    let path = session.path().to_path_buf();
    end_session(session);
    assert!(path.join(MARKER_FILE).exists(), "kept for the next session");

    let later = Session::start(&scratch.root()).unwrap();
    let mut scan = later.scan(&ScanLimits::default(), &CancellationToken::new());
    let session = scan.sessions.pop().unwrap();
    let [found] = session.copies.as_slice() else {
        panic!("one copy to recover");
    };
    assert_eq!(found.state, FoundState::Changed);
    assert_eq!(found.name.as_deref(), Some("b.txt"));
    assert_eq!(found.file_name(), Some(std::ffi::OsStr::new("b.txt")));
    let recovered_into = scratch.0.join("recovered");
    fs::create_dir(&recovered_into).unwrap();
    fs::write(recovered_into.join("b.txt"), b"a file of the user").unwrap();
    let recovered = session.recover_into(&recovered_into);
    assert!(recovered.failed.is_empty(), "{recovered:?}");
    assert!(recovered.removed);
    assert_eq!(recovered.moved, [recovered_into.join("b (recovered).txt")]);
    assert_eq!(
        fs::read(recovered_into.join("b.txt")).unwrap(),
        b"a file of the user"
    );
    assert_eq!(fs::read(&recovered.moved[0]).unwrap(), b"changed");
    assert!(!path.exists());
}

/// Run in a child process by `a_killed_process_leaves_work_the_next_session_recovers`:
/// start a session, open a copy, change it and wait to be killed.
#[test]
fn helper_session_process() {
    let (Some(root), Some(archive)) = (
        std::env::var_os("ARCFORGE_TEMPORARY_HELPER_ROOT"),
        std::env::var_os("ARCFORGE_TEMPORARY_HELPER_ARCHIVE"),
    ) else {
        return;
    };
    let session = Session::start(Path::new(&root)).unwrap();
    let snapshot = open(Path::new(&archive));
    let copy = copy_of(&session, &snapshot, 0);
    fs::write(copy.path(), b"unsaved work").unwrap();
    println!("READY {}", session.path().display());
    std::io::stdout().flush().unwrap();
    std::thread::sleep(std::time::Duration::from_secs(120));
    drop(copy);
}

#[test]
fn a_killed_process_leaves_work_the_next_session_recovers() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("report.zip");
    zip_with(&archive, &[("notes.txt", b"saved work")]);
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "archive::temporary::tests::helper_session_process",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("ARCFORGE_TEMPORARY_HELPER_ROOT", scratch.root())
        .env("ARCFORGE_TEMPORARY_HELPER_ARCHIVE", &archive)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut lines = std::io::BufReader::new(child.stdout.take().unwrap()).lines();
    let session_path = loop {
        let line = lines.next().expect("the helper said it was ready").unwrap();
        // The test harness prints its own text before the line.
        if let Some((_, path)) = line.split_once("READY ") {
            break PathBuf::from(path);
        }
    };
    // While the helper runs, its session is active and untouched.
    let observer = Session::start(&scratch.root()).unwrap();
    let scan = observer.scan(&ScanLimits::default(), &CancellationToken::new());
    assert!(scan.sessions.is_empty());
    assert_eq!(scan.active, 1);
    drop(scan);

    child.kill().unwrap();
    child.wait().unwrap();
    let mut scan = observer.scan(&ScanLimits::default(), &CancellationToken::new());
    assert_eq!(scan.active, 0, "{scan:?}");
    let abandoned = scan
        .sessions
        .pop()
        .expect("the killed session is abandoned");
    assert_eq!(abandoned.name(), session_path.file_name().unwrap());
    let [found] = abandoned.copies.as_slice() else {
        panic!("its changed copy is found");
    };
    assert_eq!(found.state, FoundState::Changed);
    assert_eq!(found.source.as_deref(), Some(archive.as_path()));
    // A second scanner meanwhile sees it locked, as if it were active.
    let other = Session::start(&scratch.root()).unwrap();
    let second = other.scan(&ScanLimits::default(), &CancellationToken::new());
    assert!(second.sessions.is_empty());
    assert!(second.active >= 1);
    drop(second);
    abandoned.discard().unwrap();
    assert!(!session_path.exists());
}

#[test]
fn fake_ownership_records_decide_what_a_scan_may_touch() {
    let scratch = Scratch::new();
    let root = scratch.root();
    let session = Session::start(&root).unwrap();
    let archive = scratch.0.join("report.zip");
    zip_with(&archive, &[("docs/notes.txt", b"saved")]);
    let me = user();

    // Abandoned, with a changed copy: offered.
    let (abandoned, _) = fake_session(&root, &"a".repeat(32), &me, false);
    fake_copy(&abandoned, 1, &archive, b"saved", Some(b"changed"));
    fake_copy(&abandoned, 2, &archive, b"saved", None);
    // Abandoned, with only an unchanged copy of an existing archive: cleared.
    let (cleared, _) = fake_session(&root, &"b".repeat(32), &me, false);
    fake_copy(&cleared, 1, &archive, b"saved", None);
    // Running: its lock is held.
    let (active, _held) = fake_session(&root, &"c".repeat(32), &me, true);
    fake_copy(&active, 1, &archive, b"saved", Some(b"changed"));
    // Another user's marker.
    let (foreign, _) = fake_session(&root, &"d".repeat(32), "another-user", false);
    fake_copy(&foreign, 1, &archive, b"saved", Some(b"changed"));
    // A marker for another folder.
    let (mismatched, _) = fake_session(&root, &"e".repeat(32), &me, false);
    fs::rename(
        &mismatched,
        root.join(format!("session-{}", "f".repeat(32))),
    )
    .unwrap();
    // No marker, an unrelated prefix, a bad ID and a file.
    fs::create_dir(root.join(format!("session-{}", "0".repeat(32)))).unwrap();
    fs::create_dir(root.join("other-app-cache")).unwrap();
    fs::create_dir(root.join("session-NOTHEX")).unwrap();
    fs::write(root.join(format!("session-{}", "1".repeat(32))), b"a file").unwrap();
    // Just outside the root, a save stage of the archive must never be
    // touched by a sweep.
    let stage = scratch.0.join(".arcforge-save-0123");
    fs::create_dir(&stage).unwrap();
    fs::write(stage.join("report.zip"), b"verified, unpublished").unwrap();

    let mut scan = session.scan(&ScanLimits::default(), &CancellationToken::new());
    assert_eq!(scan.cleared, 1, "{scan:?}");
    assert_eq!(scan.active, 1);
    assert_eq!(scan.foreign, 1);
    assert!(scan.unrelated >= 5, "{scan:?}");
    assert!(!scan.incomplete);
    assert!(!cleared.exists());
    let found = scan.sessions.pop().unwrap();
    assert!(scan.sessions.is_empty());
    let [copy] = found.copies.as_slice() else {
        panic!("only the changed copy is worth keeping: {found:?}");
    };
    assert_eq!(copy.state, FoundState::Changed);
    found.discard().unwrap();
    assert!(!abandoned.exists());
    for kept in [&active, &foreign] {
        assert!(
            kept.join("copy-1/entry/docs/notes.txt").exists(),
            "{kept:?}"
        );
    }
    assert!(
        root.join(format!("session-{}", "f".repeat(32)))
            .join(MARKER_FILE)
            .exists()
    );
    assert!(root.join("other-app-cache").is_dir());
    assert!(root.join("session-NOTHEX").is_dir());
    assert_eq!(
        fs::read(stage.join("report.zip")).unwrap(),
        b"verified, unpublished"
    );
    assert!(
        session.path().join(MARKER_FILE).exists(),
        "the scanner's own session"
    );
}

#[test]
fn an_unchanged_copy_of_a_missing_archive_is_offered_not_cleared() {
    let scratch = Scratch::new();
    let root = scratch.root();
    let session = Session::start(&root).unwrap();
    let gone = scratch.0.join("gone.zip");
    let (abandoned, _) = fake_session(&root, &"a".repeat(32), &user(), false);
    fake_copy(&abandoned, 1, &gone, b"the only copy", None);
    let scan = session.scan(&ScanLimits::default(), &CancellationToken::new());
    let [found] = scan.sessions.as_slice() else {
        panic!("{scan:?}");
    };
    let [copy] = found.copies.as_slice() else {
        panic!("{found:?}");
    };
    assert_eq!(copy.state, FoundState::Unchanged);
    assert!(copy.source_missing);
}

#[cfg(unix)]
#[test]
fn links_are_never_followed_when_scanning_or_discarding() {
    use std::os::unix::fs::symlink;

    let scratch = Scratch::new();
    let root = scratch.root();
    let session = Session::start(&root).unwrap();
    let archive = scratch.0.join("report.zip");
    zip_with(&archive, &[("docs/notes.txt", b"saved")]);
    let me = user();

    // A session folder swapped for a link to a folder that looks abandoned.
    let outside = scratch.0.join("outside");
    fs::create_dir(&outside).unwrap();
    let (decoy, _) = fake_session(&outside, &"a".repeat(32), &me, false);
    fake_copy(&decoy, 1, &archive, b"saved", Some(b"changed"));
    symlink(&decoy, root.join(format!("session-{}", "a".repeat(32)))).unwrap();

    // Inside an abandoned session: a payload swapped for a link to an
    // outside file, and a payload folder swapped for a link to a folder.
    let precious = scratch.0.join("precious.txt");
    fs::write(&precious, b"user data").unwrap();
    let (swapped, _) = fake_session(&root, &"b".repeat(32), &me, false);
    fake_copy(&swapped, 1, &archive, b"saved", Some(b"changed"));
    let payload = swapped.join("copy-1/entry/docs/notes.txt");
    fs::remove_file(&payload).unwrap();
    symlink(&precious, &payload).unwrap();
    fake_copy(&swapped, 2, &archive, b"saved", Some(b"changed"));
    fs::remove_dir_all(swapped.join("copy-2/entry")).unwrap();
    symlink(&outside, swapped.join("copy-2/entry")).unwrap();
    // A copy folder that is itself a link.
    symlink(&outside, swapped.join("copy-3")).unwrap();

    let scan = session.scan(&ScanLimits::default(), &CancellationToken::new());
    assert_eq!(scan.links, 1, "{scan:?}");
    assert_eq!(scan.cleared, 1, "the swapped session held nothing to keep");
    assert!(scan.sessions.is_empty());
    assert!(!swapped.exists());
    assert_eq!(fs::read(&precious).unwrap(), b"user data");
    assert!(decoy.join("copy-1/entry/docs/notes.txt").exists());
    assert!(decoy.join(MARKER_FILE).exists());
    assert!(
        root.join(format!("session-{}", "a".repeat(32)))
            .is_symlink()
    );
}

#[test]
fn parallel_sessions_never_touch_each_other() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("report.zip");
    zip_with(&archive, &[("notes.txt", b"shared")]);
    let root = scratch.root();
    let barrier = Arc::new(std::sync::Barrier::new(6));
    let workers: Vec<_> = (0..6)
        .map(|_| {
            let (root, archive, barrier) = (root.clone(), archive.clone(), barrier.clone());
            std::thread::spawn(move || {
                let session = Session::start(&root).unwrap();
                let copy = copy_of(&session, &open(&archive), 0);
                fs::write(copy.path(), b"changed in this session").unwrap();
                barrier.wait();
                let scan = session.scan(&ScanLimits::default(), &CancellationToken::new());
                barrier.wait();
                assert!(scan.sessions.is_empty(), "{scan:?}");
                assert_eq!(scan.active, 5);
                assert_eq!(fs::read(copy.path()).unwrap(), b"changed in this session");
                copy.remove().unwrap();
                session.path().to_path_buf()
            })
        })
        .collect();
    let paths: Vec<PathBuf> = workers
        .into_iter()
        .map(|worker| worker.join().unwrap())
        .collect();
    let mut unique = paths.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), 6);
    assert!(paths.iter().all(|path| !path.exists()));
}

#[test]
fn a_full_temporary_volume_refuses_the_copy_and_keeps_nothing() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("report.zip");
    zip_with(&archive, &[("notes.txt", b"payload")]);
    let snapshot = open(&archive);
    let session = Session::start(&scratch.root()).unwrap();
    let full = crate::archive::free_space::test_space::set(0);
    let error = session
        .copy_entry(
            &snapshot,
            0,
            CopyOrigin::default(),
            &CancellationToken::new(),
            |_| Ok(()),
        )
        .unwrap_err();
    drop(full);
    assert!(
        matches!(error, ArchiveError::InsufficientSpace { .. }),
        "{error:?}"
    );
    assert!(copy_folders(session.path()).is_empty());
    assert_eq!(session.held_bytes(), 0);
}

/// An extraction goes on without a damaged file. A copy is only that file, so
/// it fails with what is wrong.
#[test]
fn a_copy_of_a_damaged_file_fails_with_the_damage() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("report.lzh");
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let mut bytes = fs::read(fixtures.join("libarchive-lha/test_read_format_lha_lh6.lzh")).unwrap();
    // In the packed data of the last file.
    let at = bytes.len() - 6;
    bytes[at] ^= 0x10;
    fs::write(&archive, bytes).unwrap();
    let snapshot = open(&archive);
    let session = Session::start(&scratch.root()).unwrap();
    let result = session.copy_entry(
        &snapshot,
        5,
        CopyOrigin::default(),
        &CancellationToken::new(),
        |_| Ok(()),
    );
    let Err(error) = result else {
        panic!("a damaged file was copied");
    };
    assert!(matches!(error, ArchiveError::InvalidArchive(_)), "{error}");
    assert!(copy_folders(session.path()).is_empty());
}

#[test]
fn a_refused_or_canceled_copy_writes_nothing() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("report.zip");
    zip_with(
        &archive,
        &[("run.sh", b"#!/bin/sh"), ("notes.txt", b"text")],
    );
    let snapshot = open(&archive);
    let session = Session::start(&scratch.root()).unwrap();
    let refused = session.copy_entry(
        &snapshot,
        0,
        CopyOrigin::default(),
        &CancellationToken::new(),
        |path| {
            Err(ArchiveError::Unsupported(format!(
                "{} runs",
                path.display()
            )))
        },
    );
    assert!(matches!(refused, Err(ArchiveError::Unsupported(_))));
    let cancel = CancellationToken::new();
    cancel.cancel();
    let canceled = session.copy_entry(&snapshot, 1, CopyOrigin::default(), &cancel, |_| Ok(()));
    assert!(
        matches!(canceled, Err(ArchiveError::Cancelled)),
        "{canceled:?}"
    );
    assert!(copy_folders(session.path()).is_empty());
}

#[test]
fn a_legacy_copy_with_no_digest_is_kept_for_recovery() {
    let scratch = Scratch::new();
    let root = scratch.root();
    let session = Session::start(&root).unwrap();
    let archive = scratch.0.join("report.zip");
    zip_with(&archive, &[("docs/notes.txt", b"saved")]);
    let (abandoned, _) = fake_session(&root, &"a".repeat(32), &user(), false);
    fake_copy(&abandoned, 1, &archive, b"saved", None);
    let record_path = abandoned.join("copy-1").join(RECORD_FILE);
    let mut record: CopyRecord = serde_json::from_slice(&fs::read(&record_path).unwrap()).unwrap();
    record.written.sha256 = None;
    fs::write(&record_path, serde_json::to_vec(&record).unwrap()).unwrap();

    let scan = session.scan(&ScanLimits::default(), &CancellationToken::new());
    assert_eq!(scan.sessions[0].copies[0].state, FoundState::Unverified);
    assert!(abandoned.exists());
}

#[test]
fn a_scan_stops_at_its_limits_and_leaves_the_rest_untouched() {
    let scratch = Scratch::new();
    let root = scratch.root();
    let session = Session::start(&root).unwrap();
    let archive = scratch.0.join("report.zip");
    zip_with(&archive, &[("docs/notes.txt", b"saved")]);
    let (abandoned, _) = fake_session(&root, &"a".repeat(32), &user(), false);
    for number in 1..=3 {
        fake_copy(&abandoned, number, &archive, b"saved", Some(b"changed"));
    }
    let limits = ScanLimits {
        copies: 2,
        ..ScanLimits::default()
    };
    let scan = session.scan(&limits, &CancellationToken::new());
    assert!(scan.incomplete);
    assert!(scan.sessions.is_empty());
    assert_eq!(copy_folders(&abandoned).len(), 3);
    // A copy larger than what is left to hash is not called unchanged.
    let limits = ScanLimits {
        hash_bytes: 0,
        ..ScanLimits::default()
    };
    let (unhashed, _) = fake_session(&root, &"b".repeat(32), &user(), false);
    fake_copy(&unhashed, 1, &archive, b"saved", None);
    let scan = session.scan(&limits, &CancellationToken::new());
    let states: Vec<FoundState> = scan
        .sessions
        .iter()
        .flat_map(|session| session.copies.iter().map(|copy| copy.state))
        .collect();
    assert!(states.contains(&FoundState::Unverified), "{states:?}");
}

#[cfg(windows)]
#[test]
fn a_copy_another_app_holds_open_is_reported_and_removed_later() {
    use std::os::windows::fs::OpenOptionsExt as _;

    let scratch = Scratch::new();
    let archive = scratch.0.join("report.zip");
    zip_with(&archive, &[("notes.txt", b"held")]);
    let snapshot = open(&archive);
    let session = Session::start(&scratch.root()).unwrap();
    let copy = copy_of(&session, &snapshot, 0);
    // FILE_SHARE_READ only, as an editor that keeps its file open does.
    let held = fs::File::options()
        .read(true)
        .share_mode(1)
        .open(copy.path())
        .unwrap();
    let Err(unremoved) = copy.remove() else {
        panic!("Windows refuses to delete a file another handle holds");
    };
    assert_eq!(unremoved.reason, RemoveFailure::Locked);
    let Err(unkept) = unremoved.copy.keep_at(&scratch.0.join("kept.txt")) else {
        panic!("nor to move it");
    };
    assert_eq!(unkept.reason, RemoveFailure::Locked);
    drop(held);
    unkept.copy.remove().unwrap();
    assert!(copy_folders(session.path()).is_empty());
}

#[cfg(windows)]
#[test]
fn reparse_points_in_the_root_are_never_followed() {
    let scratch = Scratch::new();
    let root = scratch.root();
    let session = Session::start(&root).unwrap();
    let outside = scratch.0.join("outside");
    fs::create_dir(&outside).unwrap();
    let (decoy, _) = fake_session(&outside, &"a".repeat(32), &user(), false);
    let archive = scratch.0.join("report.zip");
    zip_with(&archive, &[("docs/notes.txt", b"saved")]);
    fake_copy(&decoy, 1, &archive, b"saved", Some(b"changed"));
    // Creating a directory symbolic link needs Developer Mode or an
    // elevated runner; without it there is nothing to test here.
    if std::os::windows::fs::symlink_dir(&decoy, root.join(format!("session-{}", "a".repeat(32))))
        .is_err()
    {
        return;
    }
    let scan = session.scan(&ScanLimits::default(), &CancellationToken::new());
    assert_eq!(scan.links, 1, "{scan:?}");
    assert!(scan.sessions.is_empty());
    assert!(decoy.join("copy-1/entry/docs/notes.txt").exists());
}

#[test]
fn a_private_folder_of_another_component_is_private_and_removed_with_its_files() {
    let scratch = Scratch::new();
    let session = Session::start(&scratch.root()).unwrap();
    let folder = session
        .private_folder("spool", Sensitivity::Sensitive)
        .unwrap();
    assert!(folder.path().starts_with(session.path()));
    fs::write(folder.path().join(SECRET_NAME), b"decrypted").unwrap();
    #[cfg(unix)]
    assert_eq!(mode(folder.path()), 0o700);
    let record = fs::read(folder.path().join("work.json")).unwrap();
    assert!(contains(&record, "spool"));
    assert!(!contains(&record, SECRET_NAME));
    assert!(
        session
            .private_folder("Not a word", Sensitivity::Ordinary)
            .is_err()
    );
    let path = folder.path().to_path_buf();
    drop(folder);
    assert!(!path.exists());
    let session_path = session.path().to_path_buf();
    drop(session);
    assert!(!session_path.exists());
}

/// A process that exits while something still holds its session, such as
/// the CLI on Ctrl+C, ends the session itself: the marker, the lock and the
/// folder go, and the holders that remain find it ended.
#[test]
fn ending_a_session_removes_its_folder_while_holders_remain() {
    let scratch = Scratch::new();
    let session = Session::start(&scratch.root()).unwrap();
    let holder = Arc::clone(&session);
    let path = session.path().to_path_buf();
    let folder = session
        .private_folder("spool", Sensitivity::Sensitive)
        .unwrap();
    drop(folder);
    assert!(path.join(MARKER_FILE).exists() && path.join(LOCK_FILE).exists());
    assert!(session.end());
    assert!(!path.exists());
    assert!(holder.has_ended());
    assert!(
        holder
            .private_folder("spool", Sensitivity::Ordinary)
            .is_err()
    );
    // Ending again and dropping the holders change nothing.
    assert!(holder.end());
    drop(session);
    drop(holder);
    assert_eq!(fs::read_dir(scratch.root()).unwrap().count(), 0);
}

/// A session that still holds a private folder keeps its marker and lock,
/// and goes on working, so nothing it holds is left without its marker.
#[test]
fn ending_keeps_a_session_that_still_holds_a_folder() {
    let scratch = Scratch::new();
    let session = Session::start(&scratch.root()).unwrap();
    let path = session.path().to_path_buf();
    let folder = session
        .private_folder("spool", Sensitivity::Sensitive)
        .unwrap();
    fs::write(folder.path().join(SECRET_NAME), b"decrypted").unwrap();
    assert!(!session.end());
    assert!(path.join(MARKER_FILE).exists() && path.join(LOCK_FILE).exists());
    assert!(!session.has_ended());
    let another = session
        .private_folder("spool", Sensitivity::Ordinary)
        .unwrap();
    drop(another);
    drop(folder);
    assert!(session.end());
    assert!(!path.exists());
}

/// Ending removes only the folder the session opened: one put in its place
/// under the same name is left alone.
#[cfg(unix)]
#[test]
fn ending_never_removes_a_folder_that_replaced_the_session() {
    let scratch = Scratch::new();
    let session = Session::start(&scratch.root()).unwrap();
    let path = session.path().to_path_buf();
    let moved = scratch.0.join("moved");
    fs::rename(&path, &moved).unwrap();
    fs::create_dir(&path).unwrap();
    assert!(!session.end());
    assert!(path.is_dir(), "the folder in its place was removed");
    assert!(moved.join(MARKER_FILE).exists());
    drop(session);
    assert!(path.is_dir());
}

/// An ended session refuses new work, so `process_session` starts a new
/// one rather than handing it out again.
#[test]
fn an_ended_session_refuses_new_work() {
    let scratch = Scratch::new();
    let session = Session::start(&scratch.root()).unwrap();
    assert!(session.end());
    assert!(session.has_ended());
    assert!(session.dir().is_err());
}

#[test]
fn the_process_session_is_shared_while_it_is_held() {
    let first = process_session().unwrap();
    let second = process_session().unwrap();
    assert!(Arc::ptr_eq(&first, &second));
    assert!(
        first
            .root()
            .ends_with(recovery_root().unwrap().file_name().unwrap())
    );
}

#[test]
fn a_crashed_session_s_private_folders_are_offered_for_deletion_only() {
    let scratch = Scratch::new();
    let root = scratch.root();
    let session = Session::start(&root).unwrap();
    let (abandoned, _) = fake_session(&root, &"a".repeat(32), &user(), false);
    fs::create_dir_all(abandoned.join("work-1")).unwrap();
    fs::write(abandoned.join("work-1").join(SECRET_NAME), b"decrypted").unwrap();
    let mut scan = session.scan(&ScanLimits::default(), &CancellationToken::new());
    assert_eq!(
        scan.cleared, 0,
        "a folder that may hold decrypted data is asked about"
    );
    let found = scan.sessions.pop().unwrap();
    assert!(found.copies.is_empty());
    assert_eq!(found.work_folders, 1);
    assert!(!format!("{found:?}").contains(SECRET_NAME));
    found.discard().unwrap();
    assert!(!abandoned.exists());
}

#[test]
fn stale_spool_folders_of_earlier_builds_are_found_and_deleted_safely() {
    let scratch = Scratch::new();
    let session = Session::start(&scratch.root()).unwrap();
    let spool = |id: &str| scratch.0.join(format!("arcforge-spool-{id}"));
    // Stale: one file, as a spool holds.
    fs::create_dir(spool(&"a".repeat(24))).unwrap();
    fs::write(spool(&"a".repeat(24)).join(SECRET_NAME), b"decrypted").unwrap();
    // Holds a folder: not a spool, left alone.
    fs::create_dir_all(spool(&"b".repeat(24)).join("nested")).unwrap();
    // Wrong name.
    fs::create_dir(scratch.0.join("arcforge-spool-short")).unwrap();
    // A file with a spool's name.
    fs::write(spool(&"c".repeat(24)), b"file").unwrap();
    let outside = scratch.0.join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("keep.txt"), b"user data").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, spool(&"d".repeat(24))).unwrap();

    // With the default age, a spool written just now may be in use.
    let fresh = session.scan(&ScanLimits::default(), &CancellationToken::new());
    assert!(fresh.spools.is_none());
    assert_eq!(fresh.active, 1);

    let limits = ScanLimits {
        spool_age: std::time::Duration::ZERO,
        ..ScanLimits::default()
    };
    let mut scan = session.scan(&limits, &CancellationToken::new());
    let spools = scan.spools.take().expect("the stale spool is found");
    assert_eq!(spools.len(), 1);
    assert_eq!(spools.bytes(), 9);
    #[cfg(unix)]
    assert_eq!(scan.links, 1);
    assert!(!format!("{spools:?} {scan:?}").contains(SECRET_NAME));
    assert!(spools.discard().is_empty());
    assert!(!spool(&"a".repeat(24)).exists());
    assert!(spool(&"b".repeat(24)).join("nested").is_dir());
    assert!(scratch.0.join("arcforge-spool-short").is_dir());
    assert!(spool(&"c".repeat(24)).is_file());
    assert_eq!(fs::read(outside.join("keep.txt")).unwrap(), b"user data");
}

#[test]
fn a_later_run_clears_sessions_that_left_only_private_work() {
    let scratch = Scratch::new();
    let root = scratch.root();
    let session = Session::start(&root).unwrap();
    let archive = scratch.0.join("source.zip");
    zip_with(&archive, &[("docs/notes.txt", b"saved")]);
    // A killed run that was staging an extraction in its session.
    let (staged, _) = fake_session(&root, &"a".repeat(32), &user(), false);
    let stage = staged
        .join("work-1")
        .join(format!(".arcforge-extract-{}", "0".repeat(32)));
    fs::create_dir_all(&stage).unwrap();
    fs::write(stage.join("payload.part"), b"partial").unwrap();
    // Copies stay for the recovery offer, even one that may be unchanged.
    let (with_copies, _) = fake_session(&root, &"b".repeat(32), &user(), false);
    fs::create_dir_all(with_copies.join("work-1")).unwrap();
    fake_copy(&with_copies, 1, &archive, b"saved", None);
    // A running process holds its lock.
    let (running, _lock) = fake_session(&root, &"c".repeat(32), &user(), true);
    fs::create_dir_all(running.join("work-1")).unwrap();

    assert_eq!(session.clear_abandoned_work(), 1);
    assert!(!staged.exists());
    assert_eq!(copy_folders(&with_copies).len(), 1);
    assert!(with_copies.join("work-1").is_dir());
    assert!(running.join("work-1").is_dir());
    assert!(session.path().is_dir());
}

/// Open and Open With of an AppleDouble file give its exact bytes, under
/// whatever extraction does with metadata, before and after it is read.
#[test]
fn a_copy_of_an_apple_double_file_holds_its_bytes() {
    let scratch = Scratch::new();
    let archive = scratch.0.join("finder.zip");
    let mut info = [0; 32];
    info[..8].copy_from_slice(b"TEXTttxt");
    let member = crate::archive::apple_double::build(info, &[("com.example", b"note")], b"");
    zip_with(&archive, &[("a.txt", b"alpha"), ("._a.txt", &member)]);
    let snapshot = open(&archive);
    let session = Session::start(&scratch.root()).unwrap();
    let copy = copy_of(&session, &snapshot, 1);
    assert!(copy.path().ends_with("._a.txt"));
    assert_eq!(fs::read(copy.path()).unwrap(), member);
    copy.remove().unwrap();
    crate::archive::check_apple_double(
        &snapshot,
        [1],
        &crate::archive::StreamLimits::default(),
        &CancellationToken::new(),
        &crate::archive::WorkProgressSink::default(),
    )
    .unwrap();
    assert!(snapshot.apple_double(1).is_some());
    let copy = copy_of(&session, &snapshot, 1);
    assert_eq!(fs::read(copy.path()).unwrap(), member);
    copy.remove().unwrap();
}

#[cfg(windows)]
#[test]
fn archive_drag_releases_staging_when_a_receiver_briefly_holds_the_file() {
    use std::os::windows::fs::OpenOptionsExt;
    use std::time::{Duration, Instant};

    let scratch = Scratch::new();
    let session = Session::start(&scratch.root()).unwrap();
    let folder = session
        .private_folder("archive-drop", Sensitivity::Sensitive)
        .unwrap();
    let directory = folder.path().to_owned();
    let payload = directory.join("Notes.txt");
    fs::write(&payload, b"already copied").unwrap();
    let reader = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&payload)
        .unwrap();

    // Explorer can report COPY while a reader still holds one staged file.
    // The session stays open after the reader goes away.
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(150));
        drop(reader);
    });
    drop(folder);
    release.join().unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while directory.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(
        !directory.exists(),
        "staged data remains until session exit"
    );
    end_session(session);
}
