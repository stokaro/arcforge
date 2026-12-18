//! The corpus, and a scratch folder for each test.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::super::super::{
    ArchiveEntry, ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, FilenamePolicy,
    IntegrityMode, StreamLimits, TestReport, open_archive, test_archive,
};

macro_rules! images {
    ($($name:literal),* $(,)?) => {
        &[$((
            $name,
            include_bytes!(concat!(
                "../../../../../../tests/fixtures/wim/",
                $name,
                ".gz"
            )),
        )),*]
    };
}

const IMAGES: &[(&str, &[u8])] = images![
    "dism-lzx.wim",
    "dism-recovery.esd",
    "dism-xpress.wim",
    "empty.wim",
    "lzms-128k.wim",
    "lzx-2m.wim",
    "lzx-32k.wim",
    "lzx-64k.wim",
    "none.wim",
    "ntfs.wim",
    "solid-lzms-64m.esd",
    "solid-lzms.esd",
    "solid-lzx.wim",
    "split.swm",
    "split2.swm",
    "split3.swm",
    "two-images.wim",
    "xpress-32k.wim",
    "xpress-4k.wim",
    "xpress-64k.wim",
];

const WIMLIB: &str = include_str!("../../../../../../tests/fixtures/wim/expected.json");
const DISM: &str = include_str!("../../../../../../tests/fixtures/wim/dism-expected.json");

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub(super) struct Folder(pub PathBuf);

impl Folder {
    pub(super) fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "arcforge-wim-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    pub(super) fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }

    /// Write the fixture `name` here.
    pub(super) fn fixture(&self, name: &str) -> PathBuf {
        self.write(name, &fixture(name))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) fn fixture(name: &str) -> Vec<u8> {
    let (_, packed) = IMAGES
        .iter()
        .find(|(fixture, _)| *fixture == name)
        .unwrap_or_else(|| panic!("no fixture {name}"));
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(*packed)
        .read_to_end(&mut bytes)
        .unwrap();
    bytes
}

/// The size and SHA-256 of each file of a tree, by path.
pub(super) type Files = BTreeMap<String, (u64, String)>;

/// The files of the tree `name` that the generator captured.
pub(super) fn tree(name: &str) -> Files {
    let source = if matches!(name, "notes" | "drafts") {
        WIMLIB
    } else {
        DISM
    };
    let name = name.trim_start_matches("dism ");
    let all: serde_json::Value = serde_json::from_str(source).unwrap();
    all[name]
        .as_object()
        .unwrap()
        .iter()
        .map(|(path, file)| {
            (
                path.clone(),
                (
                    file["size"].as_u64().unwrap(),
                    file["sha256"].as_str().unwrap().to_owned(),
                ),
            )
        })
        .collect()
}

/// `files` inside the folder `folder`.
pub(super) fn inside(folder: &str, files: Files) -> Files {
    files
        .into_iter()
        .map(|(path, file)| (format!("{folder}/{path}"), file))
        .collect()
}

pub(super) fn open(path: &Path) -> Result<ArchiveSnapshot, ArchiveError> {
    open_within(path, &ArchiveLimits::default())
}

pub(super) fn open_within(
    path: &Path,
    limits: &ArchiveLimits,
) -> Result<ArchiveSnapshot, ArchiveError> {
    open_archive(
        path,
        &FilenamePolicy::default(),
        limits,
        &CancellationToken::new(),
    )
}

pub(super) fn test(snapshot: &ArchiveSnapshot, mode: IntegrityMode) -> TestReport {
    test_archive(
        snapshot,
        &BTreeSet::new(),
        mode,
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap()
}

/// The size and SHA-256 of every file of the snapshot, read by a test.
pub(super) fn found(snapshot: &ArchiveSnapshot) -> Files {
    test(snapshot, IntegrityMode::Sha256)
        .entries
        .into_iter()
        .map(|tested| {
            let entry = snapshot.entry(tested.entry_id).unwrap();
            (
                tested.name,
                (
                    entry.size,
                    tested
                        .sha256
                        .unwrap_or_else(|| format!("{:?}", tested.verdict)),
                ),
            )
        })
        .collect()
}

pub(super) fn entry<'s>(snapshot: &'s ArchiveSnapshot, path: &str) -> &'s ArchiveEntry {
    snapshot
        .entries
        .iter()
        .find(|entry| entry.name.display == path)
        .unwrap_or_else(|| {
            panic!(
                "no entry {path} in {:?}",
                snapshot
                    .entries
                    .iter()
                    .map(|entry| &entry.name.display)
                    .collect::<Vec<_>>()
            )
        })
}

pub(super) fn detail(snapshot: &ArchiveSnapshot, path: Option<&str>, label: &str) -> String {
    let id = path.map(|path| entry(snapshot, path).id);
    snapshot
        .session
        .metadata_properties(id)
        .format_details
        .into_iter()
        .find(|detail| detail.label == label)
        .unwrap_or_else(|| panic!("no {label} for {path:?}"))
        .value
}
