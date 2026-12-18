//! Readers for game archives, written to find out what a provider needs.
//!
//! One `Archive` lists entries from metadata alone. Extraction reads only the
//! selected entry, in chunks, and checks its size and checksum. Sidecar files
//! are opened by [`Files::sidecar`] only: a plain name beside the archive.

pub mod crypt;
pub mod mpq;
pub mod rpa;
pub mod tables;
pub mod unity;
pub mod vpk;

use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use md5::{Digest, Md5};

#[derive(Debug)]
pub enum Error {
    /// The bytes do not identify a format this prototype reads.
    Unknown,
    Malformed(String),
    Unsupported(String),
    /// A fixed bound on metadata or decoder memory was reached.
    Limit(&'static str),
    MissingSidecar(String),
    SidecarDenied(String),
    /// The data is encrypted and the key is not in the files.
    KeyNeeded(&'static str),
    Checksum,
    Cancelled,
    Io(io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::UnexpectedEof => Self::Malformed("data ends early".into()),
            io::ErrorKind::InvalidData | io::ErrorKind::InvalidInput => {
                Self::Malformed(error.to_string())
            }
            _ => Self::Io(error),
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

pub fn bad<T>(what: impl Into<String>) -> Result<T> {
    Err(Error::Malformed(what.into()))
}

/// Bounds for data that is held in memory. Entry data is streamed and has none.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Decoded index bytes of one archive.
    pub metadata: usize,
    pub entries: usize,
    /// One compressed block or one dictionary.
    pub block: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            metadata: 16 << 20,
            entries: 1 << 20,
            block: 16 << 20,
        }
    }
}

/// The selected file (index 0) and the sidecars resolved so far.
pub struct Files {
    pub path: PathBuf,
    open: Vec<(Arc<File>, u64)>,
}

impl Files {
    pub fn new(path: &Path) -> Result<Self> {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        Ok(Self {
            path: path.to_owned(),
            open: vec![(Arc::new(file), len)],
        })
    }

    pub fn len(&self, file: usize) -> u64 {
        self.open[file].1
    }

    pub fn is_empty(&self) -> bool {
        self.open.is_empty()
    }

    /// Opens a file beside the archive. The name comes from the archive or is
    /// built from its own name, so it must be one plain component and must
    /// not be a link. The product's `SidecarResolver` does this and more.
    pub fn sidecar(&mut self, name: &str) -> Result<usize> {
        let mut parts = Path::new(name).components();
        let plain = matches!(
            (parts.next(), parts.next()),
            (Some(Component::Normal(_)), None)
        );
        if !plain || name.contains(['/', '\\', ':', '\0']) {
            return Err(Error::SidecarDenied(name.into()));
        }
        let path = self.path.with_file_name(name);
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() => {}
            Ok(_) => return Err(Error::SidecarDenied(name.into())),
            Err(_) => return Err(Error::MissingSidecar(name.into())),
        }
        let file = File::open(&path)?;
        let len = file.metadata()?.len();
        self.open.push((Arc::new(file), len));
        Ok(self.open.len() - 1)
    }

    /// A bounded view. Fails before any read when it does not fit the file.
    /// Read one view before opening the next: the handles share a position.
    pub fn range(&self, file: usize, at: u64, len: u64) -> Result<io::Take<File>> {
        match at.checked_add(len) {
            Some(end) if end <= self.len(file) => {}
            _ => return bad(format!("range {at}+{len} is outside the file")),
        }
        let mut handle = self.open[file].0.try_clone()?;
        handle.seek(SeekFrom::Start(at))?;
        Ok(handle.take(len))
    }

    /// Reads metadata into memory, within `max` bytes.
    pub fn bytes(&self, file: usize, at: u64, len: u64, max: usize) -> Result<Vec<u8>> {
        let mut range = self.range(file, at, len)?;
        if len > max as u64 {
            return Err(Error::Limit("metadata"));
        }
        let mut out = Vec::with_capacity(len as usize);
        range.read_to_end(&mut out)?;
        if out.len() as u64 != len {
            return bad("data ends early");
        }
        Ok(out)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    None,
    Crc32(u32),
    Md5([u8; 16]),
}

/// Where an entry's bytes are and what must be undone to get them.
#[derive(Clone, Debug)]
pub enum Body {
    /// Plain bytes: some from the index, then ranges of the files.
    Plain {
        head: Vec<u8>,
        parts: Vec<(usize, u64, u64)>,
    },
    /// Every byte XOR one value.
    Xor {
        file: usize,
        at: u64,
        len: u64,
        key: u8,
    },
    /// gzip, after the byte mask if any.
    Gzip {
        at: u64,
        len: u64,
        key: u8,
    },
    Zlib {
        at: u64,
        len: u64,
    },
    Rgss {
        at: u64,
        len: u64,
        key: u32,
    },
    Mpq(mpq::Block),
    Unity {
        at: u64,
        len: u64,
    },
    /// Listed, but its data cannot be read; the reason is for the user.
    KeyNeeded(&'static str),
    Refused(&'static str),
}

#[derive(Clone, Debug)]
pub struct Entry {
    /// None where the archive stores only a hash of the name.
    pub name: Option<String>,
    /// None where only decoding tells.
    pub size: Option<u64>,
    pub check: Check,
    pub body: Body,
}

impl Entry {
    pub fn plain(name: impl Into<String>, file: usize, at: u64, len: u64) -> Self {
        let body = Body::Plain {
            head: Vec::new(),
            parts: vec![(file, at, len)],
        };
        Self {
            name: Some(name.into()),
            size: Some(len),
            check: Check::None,
            body,
        }
    }
}

pub struct Archive {
    pub format: String,
    pub entries: Vec<Entry>,
    pub notes: Vec<String>,
    files: Files,
    limits: Limits,
    unity: Option<unity::Blocks>,
}

impl Archive {
    /// Identifies by content. A name decides only where the format has no
    /// signature of its own, and then the index must also parse.
    pub fn open(path: &Path, limits: Limits) -> Result<Self> {
        let mut files = Files::new(path)?;
        let head = files.bytes(0, 0, files.len(0).min(64), 64)?;
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let mut unity = None;
        let (format, entries, notes) = if head.starts_with(b"Unity") {
            let (format, entries, notes, blocks) = unity::open(&files, &limits)?;
            unity = blocks;
            (format, entries, notes)
        } else if head.starts_with(b"RPA-") || ext == "rpi" {
            rpa::open(&mut files, &limits)?
        } else if head.starts_with(&0x55AA_1234_u32.to_le_bytes()) {
            vpk::open(&mut files, &limits)?
        } else if let Some(at) = mpq::find(&files)? {
            mpq::open(&files, at, &limits)?
        } else if let Some(found) = crypt::open(&mut files, &head, &ext, &limits)? {
            found
        } else {
            tables::open(&files, &head, &limits)?
        };
        if entries.len() > limits.entries {
            return Err(Error::Limit("entries"));
        }
        Ok(Self {
            format,
            entries,
            notes,
            files,
            limits,
            unity,
        })
    }

    /// Writes one entry. On an error the output is incomplete; the caller
    /// discards its staged file, as ArcForge's extraction does.
    pub fn extract(&self, index: usize, out: &mut dyn Write, cancel: &AtomicBool) -> Result<u64> {
        let entry = &self.entries[index];
        let mut sink = Sink {
            out,
            cancel,
            left: entry.size,
            written: 0,
            crc: crc32fast::Hasher::new(),
            md5: Md5::new(),
        };
        match &entry.body {
            Body::Plain { head, parts } => {
                sink.put(head)?;
                for &(file, at, len) in parts {
                    sink.copy(&mut self.files.range(file, at, len)?)?;
                }
            }
            Body::Xor { file, at, len, key } => {
                sink.copy(&mut Mask(self.files.range(*file, *at, *len)?, *key))?
            }
            Body::Gzip { at, len, key } => {
                let input = Mask(self.files.range(0, *at, *len)?, *key);
                sink.copy(&mut flate2::read::MultiGzDecoder::new(input))?;
            }
            Body::Zlib { at, len } => sink.copy(&mut flate2::read::ZlibDecoder::new(
                self.files.range(0, *at, *len)?,
            ))?,
            Body::Rgss { at, len, key } => sink.copy(&mut crypt::RgssReader::new(
                self.files.range(0, *at, *len)?,
                *key,
            ))?,
            Body::Mpq(block) => {
                mpq::extract(&self.files, block, &self.limits, &mut |data| sink.put(data))?
            }
            Body::Unity { at, len } => {
                let blocks = self.unity.as_ref().ok_or(Error::Unknown)?;
                blocks.read(&self.files, *at, *len, &self.limits, &mut |data| {
                    sink.put(data)
                })?;
            }
            Body::KeyNeeded(why) => return Err(Error::KeyNeeded(why)),
            Body::Refused(why) => return Err(Error::Unsupported((*why).into())),
        }
        if sink.left.is_some_and(|left| left != 0) {
            return bad("the entry is shorter than its index says");
        }
        match entry.check {
            Check::Crc32(want) if sink.crc.finalize() != want => return Err(Error::Checksum),
            Check::Md5(want) if sink.md5.finalize()[..] != want => return Err(Error::Checksum),
            _ => {}
        }
        Ok(sink.written)
    }
}

/// Counts, hashes and cancels. Refuses the first byte over the declared size.
struct Sink<'a> {
    out: &'a mut dyn Write,
    cancel: &'a AtomicBool,
    left: Option<u64>,
    written: u64,
    crc: crc32fast::Hasher,
    md5: Md5,
}

impl Sink<'_> {
    fn put(&mut self, data: &[u8]) -> Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        if let Some(left) = &mut self.left {
            match left.checked_sub(data.len() as u64) {
                Some(rest) => *left = rest,
                None => return bad("the entry is longer than its index says"),
            }
        }
        self.crc.update(data);
        self.md5.update(data);
        self.out.write_all(data)?;
        self.written += data.len() as u64;
        Ok(())
    }

    fn copy(&mut self, input: &mut dyn Read) -> Result<()> {
        let mut buffer = [0; 32 << 10];
        loop {
            match input.read(&mut buffer)? {
                0 => return Ok(()),
                n => self.put(&buffer[..n])?,
            }
        }
    }
}

struct Mask<R>(R, u8);

impl<R: Read> Read for Mask<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let n = self.0.read(buffer)?;
        buffer[..n].iter_mut().for_each(|b| *b ^= self.1);
        Ok(n)
    }
}

/// A checked little-endian (or big-endian) reader over metadata in memory.
pub struct Fields<'a> {
    data: &'a [u8],
    pub at: usize,
}

impl<'a> Fields<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    pub fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.at.checked_add(n).filter(|end| *end <= self.data.len());
        let Some(end) = end else {
            return bad("metadata ends early");
        };
        let out = &self.data[self.at..end];
        self.at = end;
        Ok(out)
    }

    pub fn left(&self) -> usize {
        self.data.len() - self.at
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        Ok(self.take(N)?.try_into().expect("take returns N bytes"))
    }

    pub fn u16(&mut self) -> Result<u16> {
        self.array().map(u16::from_le_bytes)
    }

    pub fn u32(&mut self) -> Result<u32> {
        self.array().map(u32::from_le_bytes)
    }

    pub fn u64(&mut self) -> Result<u64> {
        self.array().map(u64::from_le_bytes)
    }

    pub fn be16(&mut self) -> Result<u16> {
        self.array().map(u16::from_be_bytes)
    }

    pub fn be32(&mut self) -> Result<u32> {
        self.array().map(u32::from_be_bytes)
    }

    pub fn be64(&mut self) -> Result<u64> {
        self.array().map(u64::from_be_bytes)
    }

    /// Bytes up to a NUL, which is consumed.
    pub fn text(&mut self) -> Result<String> {
        let rest = &self.data[self.at..];
        let Some(end) = rest.iter().position(|b| *b == 0) else {
            return bad("a name has no end");
        };
        self.at += end + 1;
        Ok(String::from_utf8_lossy(&rest[..end]).into_owned())
    }

    /// A fixed field that a NUL ends early.
    pub fn fixed(&mut self, n: usize) -> Result<String> {
        let field = self.take(n)?;
        let end = field.iter().position(|b| *b == 0).unwrap_or(n);
        Ok(String::from_utf8_lossy(&field[..end]).into_owned())
    }
}
