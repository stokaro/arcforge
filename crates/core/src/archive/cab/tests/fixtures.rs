//! The corpus, and a scratch folder for each test.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::super::super::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, FilenamePolicy, open_archive,
};

/// The corpus of cabinet tools (#86), and the Quantum cabinets of the test
/// encoder (#828); cabextract, 7-Zip and expand.exe read both.
const CORPORA: [&str; 2] = [
    include_str!("../../../../../../tests/fixtures/cab-corpus.txt"),
    include_str!("../../../../../../tests/fixtures/cab-quantum-corpus.txt"),
];

fn corpus_lines() -> impl Iterator<Item = &'static str> {
    CORPORA.iter().flat_map(|corpus| corpus.lines())
}

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub(super) struct Folder(pub PathBuf);

impl Folder {
    pub(super) fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "arcforge-cab-{}-{}",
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
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A file the corpus lists for a fixture, in the fixture's order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Expected {
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len() / 2)
        .map(|at| u8::from_str_radix(&text[at * 2..at * 2 + 2], 16).unwrap())
        .collect()
}

/// Every cabinet of the corpus, by name.
pub(super) fn fixtures() -> Vec<(&'static str, Vec<u8>)> {
    corpus_lines()
        .filter(|line| !line.starts_with('#') && !line.is_empty())
        .map(|line| {
            let (name, hex) = line.split_once(' ').unwrap();
            (name, unhex(hex))
        })
        .collect()
}

pub(super) fn fixture(name: &str) -> Vec<u8> {
    fixtures()
        .into_iter()
        .find(|(fixture, _)| *fixture == name)
        .unwrap_or_else(|| panic!("no fixture {name}"))
        .1
}

/// What cabextract lists and extracts for each fixture that is a whole
/// cabinet or the first of a set.
pub(super) fn expected() -> Vec<(&'static str, Vec<Expected>)> {
    let mut all: Vec<(&str, Vec<Expected>)> = Vec::new();
    for line in corpus_lines() {
        let Some(line) = line.strip_prefix("# expect ") else {
            continue;
        };
        let mut fields = line.splitn(4, ' ');
        let name = fields.next().unwrap();
        let size = fields.next().unwrap().parse().unwrap();
        let sha256 = fields.next().unwrap().to_owned();
        let path: String = serde_json::from_str(fields.next().unwrap()).unwrap();
        let expected = Expected { path, size, sha256 };
        match all.iter_mut().find(|(fixture, _)| *fixture == name) {
            Some((_, entries)) => entries.push(expected),
            None => all.push((name, vec![expected])),
        }
    }
    all
}

pub(super) fn open(path: &Path) -> Result<ArchiveSnapshot, ArchiveError> {
    open_archive(
        path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
}

/// Write every cabinet of the set `stem` (`stem1.cab`, `stem2.cab`, …)
/// into `folder`.
pub(super) fn write_set(folder: &Folder, stem: &str) -> Vec<PathBuf> {
    fixtures()
        .into_iter()
        .filter(|(name, _)| {
            name.strip_prefix(stem)
                .and_then(|rest| rest.strip_suffix(".cab"))
                .is_some_and(|number| number.parse::<u32>().is_ok())
        })
        .map(|(name, bytes)| folder.write(name, &bytes))
        .collect()
}
