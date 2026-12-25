//! The packages of game engines: the fixtures, and packages built here for
//! what no writer makes, such as hostile names and wrong lengths.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::archive::members::test_support::{
    Folder, cancel_inside, change_bytes, detail, entry, extract_refusal,
    leaves_out_what_a_test_finds, names, open_with, opened, read, reads_damage_once, refused,
    repeated_path_is_renamed, test,
};
use crate::archive::registry::builtin_registry;
use crate::archive::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, EntryVerdict, FilenameChoice,
    FilenameEncoding, FilenamePolicy, TestOutcome, TestReport,
};

mod godot;
mod mpq;
mod renpy;
mod rpgmaker;
mod unity;

pub(in crate::archive) fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/game-engines")
        .join(name)
}

fn direct(name: &str) -> ArchiveSnapshot {
    open_with(&fixture(name), &ArchiveLimits::default())
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

/// Open the archive with the encoding that a user can choose for its names.
fn open_as_japanese(path: &Path) -> ArchiveSnapshot {
    let policy = FilenamePolicy {
        archive: FilenameChoice {
            encoding: Some(FilenameEncoding::ShiftJis),
            ..FilenameChoice::default()
        },
        ..FilenamePolicy::default()
    };
    builtin_registry()
        .open(
            path,
            &policy,
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap()
}

/// The files of `snapshot` are those that the manifest records for `name`,
/// with the same sizes and contents.
fn holds_what_is_recorded(snapshot: &ArchiveSnapshot, name: &str) {
    let manifest = std::fs::read_to_string(fixture("manifest.txt")).unwrap();
    let prefix = format!("entry {name} ");
    let recorded: Vec<&str> = manifest
        .lines()
        .filter_map(|line| line.strip_prefix(&prefix))
        .collect();
    assert!(!recorded.is_empty(), "{name}");
    let read: Vec<String> = snapshot
        .entries
        .iter()
        .zip(names(snapshot))
        .map(|(entry, shown)| {
            let bytes = read(snapshot, entry.id).unwrap_or_else(|error| panic!("{shown}: {error}"));
            assert_eq!(bytes.len() as u64, entry.size, "{shown}");
            format!("{} {:x} {shown}", bytes.len(), Sha256::digest(&bytes))
        })
        .collect();
    assert_eq!(read, recorded, "{name}");
}

/// A test finds every entry whole.
fn all_verified(snapshot: &ArchiveSnapshot) {
    let report = test(snapshot);
    assert!(
        matches!(report.outcome, TestOutcome::Verified),
        "{:?}",
        report.problems().collect::<Vec<_>>()
    );
}

/// A test reads every entry and has no checksum to compare.
fn none_checked(snapshot: &ArchiveSnapshot) {
    let report = test(snapshot);
    assert!(matches!(report.outcome, TestOutcome::Unverified));
    assert_eq!(report.unverified, snapshot.entries.len());
}

/// The verdict of a test on the entry `name`.
fn verdict<'a>(report: &'a TestReport, snapshot: &ArchiveSnapshot, name: &str) -> &'a EntryVerdict {
    let id = entry(snapshot, name).id;
    &report
        .entries
        .iter()
        .find(|tested| tested.entry_id == id)
        .unwrap()
        .verdict
}

fn change_at(bytes: &mut [u8], at: usize, value: &[u8]) {
    bytes[at..at + value.len()].copy_from_slice(value);
}
