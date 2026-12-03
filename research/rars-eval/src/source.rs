//! The deterministic input tree that every writer test archives and every
//! reader must give back.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

use crate::util::{Entry, sha256_bytes};

/// The link member every writer test adds, and its target.
pub const LINK_NAME: &str = "link-to-small";
pub const LINK_TARGET: &str = "nested/deeper/small.txt";

/// First modification time. Every file gets its own even second, which DOS
/// time fields in RAR 1.3 to 4.x can hold exactly.
const FIRST_MTIME: i64 = 1_715_000_000;

pub struct SourceFile {
    pub name: String,
    pub bytes: Vec<u8>,
    pub mtime: i64,
}

/// A small xorshift generator, so the tree is the same on every system.
pub struct Noise(u64);

impl Noise {
    pub fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    pub fn fill(&mut self, bytes: &mut [u8]) {
        for chunk in bytes.chunks_mut(8) {
            let value = self.next().to_le_bytes();
            chunk.copy_from_slice(&value[..chunk.len()]);
        }
    }
}

/// Text made of words from a fixed vocabulary: compressible, like documents.
pub fn words(seed: u64, len: usize) -> Vec<u8> {
    const VOCABULARY: [&str; 24] = [
        "archive",
        "volume",
        "header",
        "member",
        "solid",
        "window",
        "filter",
        "table",
        "stream",
        "record",
        "repair",
        "parity",
        "block",
        "offset",
        "length",
        "dictionary",
        "the",
        "of",
        "and",
        "a",
        "to",
        "in",
        "is",
        "for",
    ];
    let mut noise = Noise::new(seed);
    let mut text = Vec::with_capacity(len + 16);
    let mut column = 0;
    while text.len() < len {
        let word = VOCABULARY[(noise.next() % VOCABULARY.len() as u64) as usize];
        text.extend_from_slice(word.as_bytes());
        column += word.len() + 1;
        if column > 72 {
            text.push(b'\n');
            column = 0;
        } else {
            text.push(b' ');
        }
    }
    text.truncate(len);
    text
}

/// x86-like code with relative CALL operands, which RAR's E8 filter targets.
pub fn x86_like(len: usize) -> Vec<u8> {
    let mut noise = Noise::new(0xE8);
    let mut bytes = vec![0; len];
    noise.fill(&mut bytes);
    let mut at = 0;
    while at + 5 < len {
        bytes[at] = 0xE8;
        let target = ((noise.next() % 4096) as u32).wrapping_sub(at as u32);
        bytes[at + 1..at + 5].copy_from_slice(&target.to_le_bytes());
        at += 5 + (noise.next() % 11) as usize;
    }
    bytes
}

/// Little-endian records that grow slowly, which delta filtering targets.
fn table(len: usize) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(len);
    let mut value = 0u32;
    while bytes.len() < len {
        value = value.wrapping_add(7);
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes.truncate(len);
    bytes
}

pub fn files() -> Vec<SourceFile> {
    let mut random = vec![0; 32 * 1024];
    Noise::new(42).fill(&mut random);
    let long_name = format!("names/{}.txt", "long-name-".repeat(18));
    let list: Vec<(String, Vec<u8>)> = vec![
        ("text/words.txt".into(), words(7, 96 * 1024)),
        ("bin/random.bin".into(), random),
        ("bin/x86.bin".into(), x86_like(32 * 1024)),
        ("bin/table.bin".into(), table(16 * 1024)),
        ("empty.txt".into(), Vec::new()),
        (LINK_TARGET.into(), b"small file\n".to_vec()),
        (
            "names/Привет, мир.txt".into(),
            "Привет\n".as_bytes().to_vec(),
        ),
        (
            "names/日本語の名前.txt".into(),
            "日本語\n".as_bytes().to_vec(),
        ),
        (long_name, b"long\n".to_vec()),
    ];
    list.into_iter()
        .enumerate()
        .map(|(index, (name, bytes))| SourceFile {
            name,
            bytes,
            mtime: FIRST_MTIME + 2 * index as i64,
        })
        .collect()
}

/// Directories, including one that stays empty.
pub fn directories() -> Vec<&'static str> {
    vec![
        "bin",
        "emptydir",
        "names",
        "nested",
        "nested/deeper",
        "text",
    ]
}

/// Write the tree below `root` with its modification times. The link is
/// added to archives directly, not created on disk.
pub fn materialize(root: &Path) -> io::Result<()> {
    for dir in directories() {
        fs::create_dir_all(root.join(dir))?;
    }
    for file in files() {
        let path = root.join(&file.name);
        fs::write(&path, &file.bytes)?;
        let handle = fs::OpenOptions::new().write(true).open(&path)?;
        handle.set_modified(UNIX_EPOCH + Duration::from_secs(file.mtime as u64))?;
    }
    Ok(())
}

/// What a reader must give back. `link` adds the symlink member.
pub fn expected(link: bool) -> (BTreeMap<String, Entry>, BTreeMap<String, i64>) {
    let mut entries = BTreeMap::new();
    let mut times = BTreeMap::new();
    for dir in directories() {
        entries.insert(dir.to_string(), Entry::Dir);
    }
    for file in files() {
        entries.insert(
            file.name.clone(),
            Entry::File {
                size: file.bytes.len() as u64,
                sha256: sha256_bytes(&file.bytes),
            },
        );
        times.insert(file.name, file.mtime);
    }
    if link {
        entries.insert(
            LINK_NAME.to_string(),
            Entry::Link {
                target: LINK_TARGET.to_string(),
            },
        );
    }
    (entries, times)
}
