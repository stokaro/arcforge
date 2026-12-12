//! The corpus, and a scratch folder for each test.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::super::super::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, FilenamePolicy, open_archive,
};

const CORPUS: &str = include_str!("../../../../../../tests/fixtures/package-corpus.txt");

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub(super) struct Folder(pub PathBuf);

impl Folder {
    pub(super) fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "arcforge-package-{}-{}",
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

pub(super) struct Fixture {
    pub name: &'static str,
    pub format: &'static str,
    pub bytes: Vec<u8>,
}

/// An entry as the reference tool lists and extracts it.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct Expected {
    pub path: String,
    pub kind: String,
    /// The permissions, where the tool gives them.
    pub mode: Option<u32>,
    pub size: u64,
    pub sha256: Option<String>,
    pub target: String,
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len() / 2)
        .map(|at| u8::from_str_radix(&text[at * 2..at * 2 + 2], 16).unwrap())
        .collect()
}

/// Every file of the corpus that ArcForge reads.
pub(super) fn fixtures() -> Vec<Fixture> {
    let mut rows = rows();
    rows.retain(|fixture| fixture.format != "refused");
    rows
}

fn rows() -> Vec<Fixture> {
    CORPUS
        .lines()
        .filter(|line| !line.starts_with('#') && !line.is_empty())
        .map(|line| {
            let mut fields = line.split(' ');
            Fixture {
                name: fields.next().unwrap(),
                format: fields.next().unwrap(),
                bytes: unhex(fields.next().unwrap()),
            }
        })
        .collect()
}

pub(super) fn fixture(name: &str) -> Vec<u8> {
    rows()
        .into_iter()
        .find(|fixture| fixture.name == name)
        .unwrap_or_else(|| panic!("no fixture {name}"))
        .bytes
}

/// The entries the reference tool gives for each fixture.
pub(super) fn expected() -> HashMap<&'static str, Vec<Expected>> {
    let mut all: HashMap<&str, Vec<Expected>> = HashMap::new();
    let mut same = Vec::new();
    for line in CORPUS.lines() {
        if let Some(line) = line.strip_prefix("# expect-as ") {
            same.push(line.split_once(' ').unwrap());
        } else if let Some(line) = line.strip_prefix("# expect ") {
            let mut fields = line.splitn(6, ' ');
            let name = fields.next().unwrap();
            let kind = fields.next().unwrap().to_owned();
            let mode = u32::from_str_radix(fields.next().unwrap(), 8).ok();
            let size = fields.next().unwrap().parse().unwrap_or(0);
            let sha256 = Some(fields.next().unwrap())
                .filter(|digest| *digest != "-")
                .map(str::to_owned);
            let mut strings =
                serde_json::Deserializer::from_str(fields.next().unwrap()).into_iter::<String>();
            all.entry(name).or_default().push(Expected {
                path: strings.next().unwrap().unwrap(),
                kind,
                mode,
                size,
                sha256,
                target: strings.next().unwrap().unwrap(),
            });
        }
    }
    for (name, other) in same {
        let entries = all[other].clone();
        all.insert(name, entries);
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

/// Open `bytes` as a file called `name`.
pub(super) fn open_bytes(
    folder: &Folder,
    name: &str,
    bytes: &[u8],
) -> Result<ArchiveSnapshot, ArchiveError> {
    open(&folder.write(name, bytes))
}
