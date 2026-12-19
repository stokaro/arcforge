//! Archives assembled byte by byte, independent of the writer under test,
//! and a scratch folder per test.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::super::super::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, FilenamePolicy, open_archive,
};
use super::super::header::{BLOCK_BYTES, put_base256, put_octal, seal};
use super::super::pax::PaxRecord;

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub(super) struct Folder(pub PathBuf);

impl Folder {
    pub(super) fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "arcforge-tar-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    pub(super) fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&path, bytes).unwrap();
        path
    }

    pub(super) fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) fn open(path: &Path) -> Result<ArchiveSnapshot, ArchiveError> {
    open_archive(
        path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
}

/// The header layout a test header uses.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Magic {
    V7,
    Ustar,
    Gnu,
}

/// One header block, sealed.
#[derive(Clone)]
pub(super) struct Header {
    pub block: [u8; BLOCK_BYTES],
}

impl Header {
    pub(super) fn new(magic: Magic, name: &[u8], typeflag: u8, size: u64) -> Self {
        let mut block = [0_u8; BLOCK_BYTES];
        block[..name.len()].copy_from_slice(name);
        put_octal(&mut block[100..108], 0o644);
        put_octal(&mut block[108..116], 1000);
        put_octal(&mut block[116..124], 1000);
        if !put_octal(&mut block[124..136], size) {
            assert!(put_base256(&mut block[124..136], size as i64));
        }
        put_octal(&mut block[136..148], 1_700_000_000);
        block[156] = typeflag;
        match magic {
            Magic::V7 => {}
            Magic::Ustar => {
                block[257..263].copy_from_slice(b"ustar\0");
                block[263..265].copy_from_slice(b"00");
                block[265..269].copy_from_slice(b"user");
                block[297..302].copy_from_slice(b"group");
            }
            Magic::Gnu => {
                block[257..263].copy_from_slice(b"ustar ");
                block[263..265].copy_from_slice(b" \0");
                block[265..269].copy_from_slice(b"user");
                block[297..302].copy_from_slice(b"group");
            }
        }
        let mut header = Self { block };
        header.seal();
        header
    }

    pub(super) fn set(mut self, at: usize, bytes: &[u8]) -> Self {
        self.block[at..at + bytes.len()].copy_from_slice(bytes);
        self.seal();
        self
    }

    pub(super) fn octal(mut self, at: usize, length: usize, value: u64) -> Self {
        assert!(put_octal(&mut self.block[at..at + length], value));
        self.seal();
        self
    }

    fn seal(&mut self) {
        self.block[148..156].fill(b' ');
        seal(&mut self.block);
    }
}

/// Bytes of an archive, member by member.
#[derive(Default)]
pub(super) struct Raw {
    pub bytes: Vec<u8>,
}

impl Raw {
    pub(super) fn header(&mut self, header: &Header) -> &mut Self {
        self.bytes.extend_from_slice(&header.block);
        self
    }

    /// Data padded to a block.
    pub(super) fn data(&mut self, data: &[u8]) -> &mut Self {
        self.bytes.extend_from_slice(data);
        let pad = (BLOCK_BYTES - data.len() % BLOCK_BYTES) % BLOCK_BYTES;
        self.bytes.extend(std::iter::repeat_n(0, pad));
        self
    }

    pub(super) fn file(&mut self, magic: Magic, name: &str, data: &[u8]) -> &mut Self {
        let header = Header::new(magic, name.as_bytes(), b'0', data.len() as u64);
        self.header(&header).data(data)
    }

    pub(super) fn directory(&mut self, magic: Magic, name: &str) -> &mut Self {
        let header = Header::new(magic, name.as_bytes(), b'5', 0).octal(100, 8, 0o755);
        self.header(&header)
    }

    pub(super) fn link(&mut self, typeflag: u8, name: &str, target: &str) -> &mut Self {
        let header =
            Header::new(Magic::Ustar, name.as_bytes(), typeflag, 0).set(157, target.as_bytes());
        self.header(&header)
    }

    /// A PAX extended header with `records`, for the member after it.
    pub(super) fn pax(&mut self, typeflag: u8, records: &[PaxRecord]) -> &mut Self {
        let data = super::super::pax::encode(records);
        let header = Header::new(Magic::Ustar, b"./PaxHeaders/x", typeflag, data.len() as u64);
        self.header(&header).data(&data)
    }

    /// A GNU long-name (`L`) or long-link (`K`) record.
    pub(super) fn gnu_long(&mut self, typeflag: u8, name: &[u8]) -> &mut Self {
        let mut data = name.to_vec();
        data.push(0);
        let header = Header::new(Magic::Gnu, b"././@LongLink", typeflag, data.len() as u64);
        self.header(&header).data(&data)
    }

    pub(super) fn end(&mut self) -> Vec<u8> {
        self.bytes.extend(std::iter::repeat_n(0, 2 * BLOCK_BYTES));
        std::mem::take(&mut self.bytes)
    }
}

/// The first of `candidates` whose `--version` output contains `marker`,
/// on standard output or, as Apple's gzip writes it, standard error.
/// Where none is installed, a test that needs it skips with a message, but
/// fails in CI (where `CI` is set), so a missing reader cannot pass there.
#[cfg(unix)]
fn reader(what: &str, candidates: &[&str], marker: &str) -> Option<PathBuf> {
    let found = candidates.iter().find(|candidate| {
        std::process::Command::new(candidate)
            .arg("--version")
            .output()
            .is_ok_and(|output| {
                output.status.success()
                    && [&output.stdout, &output.stderr]
                        .iter()
                        .any(|text| String::from_utf8_lossy(text).contains(marker))
            })
    });
    match found {
        Some(found) => Some(PathBuf::from(found)),
        None if std::env::var_os("CI").is_some() => {
            panic!("{what} is required in CI: install it so this test runs")
        }
        None => {
            eprintln!("skipped: {what} is not installed");
            None
        }
    }
}

/// GNU tar: `gtar` on macOS, `tar` on Linux.
#[cfg(unix)]
pub(super) fn gnu_tar() -> Option<PathBuf> {
    reader("GNU tar", &["gtar", "tar"], "GNU tar")
}

/// bsdtar (libarchive): `tar` on macOS, `bsdtar` from libarchive-tools on
/// Linux.
#[cfg(unix)]
pub(super) fn bsdtar() -> Option<PathBuf> {
    reader("bsdtar", &["bsdtar", "tar"], "bsdtar")
}

/// gzip, whose `-t` checks a gzip stream without a TAR reader in between.
#[cfg(unix)]
pub(super) fn gzip() -> Option<PathBuf> {
    reader("gzip", &["gzip"], "gzip")
}

/// Python 3, whose `tarfile` module is a third reader.
#[cfg(unix)]
pub(super) fn python3() -> Option<PathBuf> {
    reader("Python 3", &["python3"], "Python 3")
}

/// Every file under `root` with its bytes, and every link with its target.
/// Names join their components with `/` on every system, as archive paths
/// do.
pub(super) fn tree(root: &Path) -> Vec<(String, Vec<u8>)> {
    let mut found = Vec::new();
    let mut stack = vec![(PathBuf::new(), String::new())];
    while let Some((relative, prefix)) = stack.pop() {
        for item in fs::read_dir(root.join(&relative)).unwrap() {
            let item = item.unwrap();
            let path = relative.join(item.file_name());
            let kind = item.file_type().unwrap();
            let name = format!("{prefix}{}", item.file_name().to_string_lossy());
            if kind.is_symlink() {
                let target = fs::read_link(root.join(&path)).unwrap();
                found.push((
                    format!("{name} ->"),
                    target.as_os_str().as_encoded_bytes().to_vec(),
                ));
            } else if kind.is_dir() {
                found.push((format!("{name}/"), Vec::new()));
                stack.push((path, format!("{name}/")));
            } else {
                found.push((name, fs::read(root.join(&path)).unwrap()));
            }
        }
    }
    found.sort();
    found
}
