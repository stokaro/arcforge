//! InstallShield files: the fixtures, and files built here for what no
//! sample has, such as hostile names and wrong lengths.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::archive::members::test_support::{names, open_with, read};
use crate::archive::{ArchiveLimits, ArchiveSnapshot};

mod cab;
mod setup;
mod z;

pub(super) fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/installshield")
        .join(name)
}

fn direct(name: &str) -> ArchiveSnapshot {
    open_with(&fixture(name), &ArchiveLimits::default())
        .unwrap_or_else(|error| panic!("{name}: {error}"))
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
            let bytes = read(snapshot, entry.id).unwrap();
            // Only decoding shows the size of a zlib stream.
            if let Some(size) = entry.container.size {
                assert_eq!(bytes.len() as u64, size, "{shown}");
            }
            format!("{} {:x} {shown}", bytes.len(), Sha256::digest(&bytes))
        })
        .collect();
    assert_eq!(read, recorded, "{name}");
}
