//! The fixtures of research/game-archives, and archives built here for what
//! no fixture has, such as hostile names and wrong lengths.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::archive::members::test_support::{Folder, names, open_with, read, test};
use crate::archive::{ArchiveLimits, ArchiveSnapshot, EntryVerdict, TestOutcome};

mod bsp;
mod egosoft;
mod homeworld;
mod sga;
mod vp;
mod vpk;
mod zanzarah;

/// The files that the generator packs, in its order.
const INPUTS: [(&str, &str); 4] = [
    ("text/readme.txt", "632763b3"),
    ("art/pixels.tga", "b233d0d7"),
    ("sound/tone.wav", "6daf7385"),
    ("data/big.bin", "d71fbf44"),
];

pub(in crate::archive) fn research(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../research/game-archives/fixtures")
        .join(name)
}

fn bytes(name: &str) -> Vec<u8> {
    std::fs::read(research(name)).unwrap()
}

/// The contents of an input file.
pub(in crate::archive) fn input(path: &str) -> Vec<u8> {
    bytes(&format!("inputs/{path}"))
}

fn direct(name: &str) -> ArchiveSnapshot {
    open_with(&research(name), &ArchiveLimits::default())
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

/// The files of `snapshot` are the inputs, whatever their order.
fn holds_the_inputs(snapshot: &ArchiveSnapshot) {
    holds_the_inputs_in(snapshot, "");
}

fn holds_the_inputs_in(snapshot: &ArchiveSnapshot, folder: &str) {
    let mut found: Vec<(String, Vec<u8>)> = snapshot
        .entries
        .iter()
        .zip(names(snapshot))
        .filter(|(entry, _)| !entry.is_directory)
        .map(|(entry, name)| (name, read(snapshot, entry.id).unwrap()))
        .collect();
    found.sort();
    let mut expected: Vec<(String, Vec<u8>)> = INPUTS
        .iter()
        .map(|&(name, hash)| {
            let bytes = input(name);
            assert!(format!("{:x}", Sha256::digest(&bytes)).starts_with(hash));
            (format!("{folder}{name}"), bytes)
        })
        .collect();
    expected.sort();
    let named = |files: &[(String, Vec<u8>)]| -> Vec<String> {
        files.iter().map(|(name, _)| name.clone()).collect()
    };
    assert_eq!(named(&found), named(&expected));
    assert!(found == expected, "the contents differ");
}

/// A test finds every entry whole.
fn all_verified(snapshot: &ArchiveSnapshot) {
    let report = test(snapshot);
    assert!(
        matches!(report.outcome, TestOutcome::Verified),
        "{:?}",
        report
    );
}

/// The verdict of a test on each entry, in words.
fn verdicts(snapshot: &ArchiveSnapshot) -> Vec<String> {
    test(snapshot)
        .entries
        .into_iter()
        .map(|entry| match entry.verdict {
            EntryVerdict::Verified { .. } => "verified".to_owned(),
            EntryVerdict::Unsupported { reason } => reason,
            other => format!("{other:?}"),
        })
        .collect()
}

/// A copy of the named fixtures in a folder of its own.
fn copied(files: &[&str]) -> Folder {
    let folder = Folder::new();
    for name in files {
        folder.write(name, &bytes(name));
    }
    folder
}

/// A test reads every entry whole, and says that nothing proves the bytes.
fn unverified(snapshot: &ArchiveSnapshot) {
    let report = test(snapshot);
    assert!(
        matches!(report.outcome, TestOutcome::Unverified),
        "{report:?}"
    );
    assert_eq!(report.damaged, 0, "{report:?}");
}
