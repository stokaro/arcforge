//! A RAR 5 password's key derivation while an archive opens (#566): it
//! reports as the Password phase, stops on Cancel, and each distinct key is
//! derived once per open, however many parses the open makes.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use rars::crypto::rar50::Rar50Keys;
use rars::{ArchiveVersion, Builder};

use super::super::{
    ArchiveError, ArchiveLimits, ArchivePassword, CancellationToken, FilenamePolicy, OpenPhase,
    OpenProgress, OpenProgressSink, open_archive_with_password, open_archive_with_progress,
    preview_entry,
};
use super::tests::Scratch;

pub(in crate::archive) const PASSWORD: &str = "derivation";

/// RAR allows 2^24; 2^20 takes long enough to be seen and stopped on a
/// processor with SHA instructions without making the suite slow.
const HIGH_COUNT: u8 = 20;

pub(in crate::archive) fn password() -> ArchivePassword {
    ArchivePassword::new(PASSWORD.to_owned()).unwrap()
}

/// RAR 5 key derivations on this thread, through any cache: rars counts
/// each one it starts, so a parse that derives through a fresh cache counts
/// as well. The archives here have one salt each, which rars derives on the
/// calling thread.
fn derivations() -> usize {
    rars::crypto::rar50_key_derivations()
}

/// A RAR 5 archive with plain headers and two files encrypted under the
/// password, which rars derives with its own count.
pub(in crate::archive) fn encrypted_files() -> Vec<u8> {
    let mut builder = Builder::new(ArchiveVersion::Rar50)
        .password(Some(PASSWORD.as_bytes().to_vec()))
        .store(true);
    for name in ["first.txt", "second.txt"] {
        builder
            .add_bytes(
                name.as_bytes().to_vec(),
                name.repeat(40).into_bytes(),
                None,
                None,
            )
            .unwrap();
    }
    builder.to_bytes().unwrap()
}

/// `bytes` with each file's key derivation raised to 2^`count` iterations:
/// the count and the password check value of its encryption record are
/// rewritten, and its header CRC32 with them. The data keeps the key it was
/// encrypted with, so the archive opens and checks the password but does
/// not read.
pub(in crate::archive) fn with_kdf_count(bytes: &[u8], count: u8) -> Vec<u8> {
    let archive =
        rars::rar50::Archive::parse_with_options(bytes, rars::ArchiveReadOptions::default())
            .unwrap();
    let mut out = bytes.to_vec();
    for file in archive.files() {
        let encryption = file.encryption.as_ref().expect("an encrypted file");
        let header = &mut out[file.block.offset..file.block.data_range.start];
        // The record holds the count, then the salt, the IV and the check.
        let at = header
            .windows(16)
            .position(|window| window == encryption.salt)
            .expect("the salt in its header");
        header[at - 1] = count;
        let keys = Rar50Keys::derive(PASSWORD.as_bytes(), encryption.salt, count).unwrap();
        header[at + 32..at + 44].copy_from_slice(&keys.password_check_record());
        let crc = crc32fast::hash(&header[4..]);
        header[..4].copy_from_slice(&crc.to_le_bytes());
    }
    out
}

fn high_count_archive(scratch: &Scratch) -> PathBuf {
    let path = scratch.0.join("slow-password.rar");
    fs::write(&path, with_kdf_count(&encrypted_files(), HIGH_COUNT)).unwrap();
    path
}

fn recording() -> (OpenProgressSink, Arc<Mutex<Vec<OpenProgress>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = {
        let seen = Arc::clone(&seen);
        OpenProgressSink::new(move |sample| seen.lock().unwrap().push(sample))
    };
    (sink, seen)
}

#[test]
fn a_high_iteration_count_reports_while_the_password_is_checked() {
    let scratch = Scratch::new();
    let path = high_count_archive(&scratch);
    let (sink, seen) = recording();
    let snapshot = open_archive_with_progress(
        &path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
        Some(&password()),
        &sink,
    )
    .unwrap();
    assert_eq!(snapshot.entries.len(), 2);
    let seen = seen.lock().unwrap();
    let checking: Vec<&OpenProgress> = seen
        .iter()
        .filter(|sample| sample.phase == OpenPhase::Password)
        .collect();
    let total = (1 << HIGH_COUNT) + 32;
    assert!(checking.len() >= 2, "{seen:?}");
    assert_eq!(checking[0].steps, 0);
    assert!(
        checking
            .iter()
            .all(|sample| sample.total_steps == Some(total)),
        "{checking:?}"
    );
    assert!(
        checking
            .windows(2)
            .all(|pair| pair[0].steps <= pair[1].steps),
        "{checking:?}"
    );
    assert!(
        checking
            .iter()
            .any(|sample| (1..total).contains(&sample.steps)),
        "no report while the key was derived: {checking:?}"
    );
    // The derivation's end is reported.
    assert_eq!(checking.last().unwrap().steps, total);
}

#[test]
fn cancel_while_the_password_is_checked_returns_at_once() {
    let scratch = Scratch::new();
    let path = high_count_archive(&scratch);
    let cancel = CancellationToken::new();
    let (deriving, derivation) = mpsc::channel();
    // When each report of the derivation came: one every 4096 iterations.
    let steps = Arc::new(Mutex::new(Vec::new()));
    let sink = {
        let steps = Arc::clone(&steps);
        OpenProgressSink::every_report(move |sample: OpenProgress| {
            if sample.phase == OpenPhase::Password && sample.steps > 0 {
                let mut steps = steps.lock().unwrap();
                steps.push(Instant::now());
                if steps.len() == 3 {
                    let _ = deriving.send(());
                }
            }
        })
    };
    let opening = {
        let cancel = cancel.clone();
        thread::spawn(move || {
            let result = open_archive_with_progress(
                &path,
                &FilenamePolicy::default(),
                &ArchiveLimits::default(),
                &cancel,
                Some(&password()),
                &sink,
            );
            (result.map(|_| ()), Instant::now())
        })
    };
    derivation
        .recv_timeout(Duration::from_secs(120))
        .expect("the derivation reported");
    let canceled = Instant::now();
    cancel.cancel();
    let (result, returned) = opening.join().unwrap();
    assert!(matches!(result, Err(ArchiveError::Cancelled)), "{result:?}");
    let latency = returned.saturating_duration_since(canceled);
    // The derivation sees Cancel at its next report, so the open returns
    // within about one step of 4096 iterations, then unwinds. A loaded
    // machine or an unoptimized build makes each step longer: the bound is
    // twice the longest step seen before Cancel, plus 100 ms to unwind.
    let longest = steps
        .lock()
        .unwrap()
        .windows(2)
        .take(2)
        .map(|pair| pair[1].saturating_duration_since(pair[0]))
        .max()
        .unwrap();
    let bound = longest * 2 + Duration::from_millis(100);
    assert!(
        latency < bound,
        "{latency:?}; a step took up to {longest:?}"
    );
}

#[test]
fn checking_the_headers_again_derives_no_key() {
    let scratch = Scratch::new();
    let volumes = header_encrypted_set(&scratch);
    let snapshot = open_with_password(&volumes[0]).unwrap();
    // Listings, inventories and filename reviews check the headers again
    // through the keys the open derived.
    let before = derivations();
    snapshot
        .session
        .verify_metadata(&ArchiveLimits::default(), &CancellationToken::new())
        .unwrap();
    assert_eq!(derivations() - before, 0);
}

#[test]
fn a_wrong_password_leaves_no_key_behind() {
    let scratch = Scratch::new();
    let path = scratch.0.join("files.rar");
    fs::write(&path, encrypted_files()).unwrap();
    let snapshot = open_archive_with_password(
        &path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
        None,
    )
    .unwrap();
    let wrong = ArchivePassword::new("wrong".to_owned()).unwrap();
    // The session keeps its keys for as long as the document is open: a
    // wrong password's key is not among them, so each try derives it.
    for _ in 0..2 {
        let before = derivations();
        let refused = snapshot.unlock(&wrong, None, &CancellationToken::new());
        assert!(
            matches!(refused, Err(ArchiveError::WrongPassword { .. })),
            "{refused:?}"
        );
        assert_eq!(derivations() - before, 1);
    }
    snapshot
        .unlock(&password(), None, &CancellationToken::new())
        .unwrap();
    // A password forgotten after a read refused it takes its keys along.
    snapshot.forget_password();
    let before = derivations();
    snapshot
        .unlock(&password(), None, &CancellationToken::new())
        .unwrap();
    assert_eq!(derivations() - before, 1);
}

/// A header-encrypted RAR 5 volume set rars writes into `scratch`: one
/// salt for the whole set, as WinRAR writes it.
fn header_encrypted_set(scratch: &Scratch) -> Vec<PathBuf> {
    let mut builder = Builder::new(ArchiveVersion::Rar50)
        .password(Some(PASSWORD.as_bytes().to_vec()))
        .header_encryption(true)
        .store(true)
        .volume_size(Some(16 * 1024));
    for index in 0..6 {
        let data: Vec<u8> = (0..12_000u32)
            .map(|byte| (byte * 7 + index) as u8)
            .collect();
        builder
            .add_bytes(format!("part-{index}.bin").into_bytes(), data, None, None)
            .unwrap();
    }
    let volumes = builder.build_volumes(None).unwrap();
    assert!(volumes.len() >= 3, "{} volumes", volumes.len());
    let base = scratch.0.join("secret.rar");
    let naming = rars::volume_name::VolumeNaming::of(ArchiveVersion::Rar50);
    volumes
        .iter()
        .enumerate()
        .map(|(index, bytes)| {
            let path = rars::volume_name::for_writing(&base, naming, index, volumes.len()).unwrap();
            fs::write(&path, bytes).unwrap();
            path
        })
        .collect()
}

fn open_with_password(path: &Path) -> Result<super::super::ArchiveSnapshot, ArchiveError> {
    open_archive_with_password(
        path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
        Some(&password()),
    )
}

#[test]
fn a_header_encrypted_volume_set_derives_its_key_once_per_open() {
    let scratch = Scratch::new();
    let volumes = header_encrypted_set(&scratch);
    // From the first volume and from a later one: the open parses the one
    // selected, then every volume of the set.
    for selected in [&volumes[0], &volumes[volumes.len() - 1]] {
        let before = derivations();
        let snapshot = open_with_password(selected).unwrap();
        assert_eq!(snapshot.entries.len(), 6);
        assert_eq!(
            derivations() - before,
            1,
            "{} of {} volumes",
            selected.display(),
            volumes.len()
        );
    }
}

#[test]
fn a_password_checked_at_open_is_not_derived_again_to_read() {
    let scratch = Scratch::new();
    let path = scratch.0.join("files.rar");
    fs::write(&path, encrypted_files()).unwrap();
    let before = derivations();
    let snapshot = open_with_password(&path).unwrap();
    assert_eq!(derivations() - before, 1, "the open checks the password");
    let before = derivations();
    let data = preview_entry(
        &snapshot,
        0,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(data.bytes, "first.txt".repeat(40).into_bytes());
    assert_eq!(derivations() - before, 0, "the read uses the open's key");
}

#[test]
fn operations_watching_one_cache_at_once_keep_their_own_watch() {
    let bytes = encrypted_files();
    let archive =
        rars::rar50::Archive::parse_with_options(&bytes, rars::ArchiveReadOptions::default())
            .unwrap();
    let header = archive.files().next().unwrap().clone();
    let watch = super::KeyWatch::default();
    // Each check derives through a new cache that the same watch sees.
    let check = || header.password_matches_with(PASSWORD.as_bytes(), &watch.cache());
    let (sink, seen) = recording();
    let outer_cancel = CancellationToken::new();
    let _outer = watch.watch(&sink, &outer_cancel);
    {
        let inner_cancel = CancellationToken::new();
        let _inner = watch.watch(&OpenProgressSink::default(), &inner_cancel);
        // One operation's Cancel does not stop a derivation another one
        // still watches.
        inner_cancel.cancel();
        assert_eq!(check().unwrap(), Some(true));
    }
    // The inner watch ended without ending the outer one.
    seen.lock().unwrap().clear();
    assert_eq!(check().unwrap(), Some(true));
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .any(|sample| sample.phase == OpenPhase::Password),
        "the outer watch still reports"
    );
    outer_cancel.cancel();
    let stopped = check().unwrap_err();
    assert_eq!(stopped.kind(), rars::ErrorKind::Cancelled);
}
