//! Read the PAX TAR a helper writes while it passes to its private copy.
//!
//! The reading is narrow on purpose: every header block's checksum, the
//! size each member's data takes, the SHA-256 of the regular files' data
//! in the order they come, and the end marker. That digest is what the
//! helper's second pass, which extracts every file to its standard output
//! and checks the format's own CRCs, must give again. The full TAR reader
//! reads the copy afterwards, as it reads any TAR.

use std::io::{self, Write};

use sha2::{Digest, Sha256};

use crate::archive::ArchiveError;

const BLOCK: usize = 512;
/// The most an extended header may hold. libarchive writes a few records.
const MOST_EXTENDED: u64 = 1024 * 1024;
/// The most a kept file may hold; only the probe keeps its files.
const MOST_KEPT: u64 = 64 * 1024;

/// What the stream held.
#[derive(Debug, Default)]
pub(crate) struct Listed {
    /// SHA-256 of the regular files' data, in member order.
    pub digest: [u8; 32],
    pub members: u64,
    /// Bytes of regular-file data.
    pub data: u64,
    /// Names and data of the regular files, when they are kept.
    pub files: Vec<(Vec<u8>, Vec<u8>)>,
}

enum State {
    /// Collecting a header block.
    Header,
    /// An extended header's records; `global` ones say nothing about the
    /// next member.
    Extended {
        left: u64,
        global: bool,
    },
    /// A member's data: hashed for a regular file, passed over otherwise.
    Data {
        left: u64,
        file: bool,
    },
    Padding {
        left: u64,
    },
    /// After the two zero blocks: only more zero padding may follow.
    Done,
}

/// Passes a TAR stream to `inner` and reads it as it goes.
pub(crate) struct TarData<W> {
    inner: W,
    state: State,
    block: Vec<u8>,
    zero_blocks: u8,
    extended: Vec<u8>,
    /// What the last extended header says about the next member.
    next_path: Option<Vec<u8>>,
    next_size: Option<u64>,
    /// The data length of the member or extended header being read.
    last_size: u64,
    digest: Sha256,
    listed: Listed,
    keep: bool,
}

impl<W: Write> TarData<W> {
    pub(crate) fn new(inner: W) -> Self {
        Self {
            inner,
            state: State::Header,
            block: Vec::with_capacity(BLOCK),
            zero_blocks: 0,
            extended: Vec::new(),
            next_path: None,
            next_size: None,
            last_size: 0,
            digest: Sha256::new(),
            listed: Listed::default(),
            keep: false,
        }
    }

    /// As [`Self::new`], keeping each regular file's name and data.
    pub(crate) fn keeping(inner: W) -> Self {
        Self {
            keep: true,
            ..Self::new(inner)
        }
    }

    /// The writer and what the stream held, once it ended with its end
    /// marker.
    pub(crate) fn finish(mut self) -> Result<(W, Listed), ArchiveError> {
        if !matches!(self.state, State::Done) {
            return Err(protocol("it ended before the end of its TAR"));
        }
        self.inner.flush()?;
        self.listed.digest = self.digest.finalize().into();
        Ok((self.inner, self.listed))
    }

    fn read(&mut self, mut bytes: &[u8]) -> Result<(), ArchiveError> {
        while !bytes.is_empty() {
            match &mut self.state {
                State::Header => {
                    let take = (BLOCK - self.block.len()).min(bytes.len());
                    self.block.extend_from_slice(&bytes[..take]);
                    bytes = &bytes[take..];
                    if self.block.len() == BLOCK {
                        let block = std::mem::take(&mut self.block);
                        self.header(&block)?;
                        self.block = block;
                        self.block.clear();
                    }
                }
                State::Extended { left, global } => {
                    let take = usize::try_from(*left)
                        .unwrap_or(usize::MAX)
                        .min(bytes.len());
                    self.extended.extend_from_slice(&bytes[..take]);
                    bytes = &bytes[take..];
                    *left -= take as u64;
                    if *left == 0 {
                        let global = *global;
                        let length = self.extended.len() as u64;
                        let records = std::mem::take(&mut self.extended);
                        if !global {
                            self.records(&records)?;
                        }
                        self.state = State::Padding {
                            left: padding(length),
                        };
                    }
                }
                State::Data { left, file } => {
                    let take = usize::try_from(*left)
                        .unwrap_or(usize::MAX)
                        .min(bytes.len());
                    let (data, rest) = bytes.split_at(take);
                    if *file {
                        self.digest.update(data);
                        if self.keep
                            && let Some((_, kept)) = self.listed.files.last_mut()
                        {
                            kept.extend_from_slice(data);
                        }
                    }
                    bytes = rest;
                    *left -= take as u64;
                    if *left == 0 {
                        let length = self.last_size;
                        self.state = State::Padding {
                            left: padding(length),
                        };
                    }
                }
                State::Padding { left } => {
                    let take = usize::try_from(*left)
                        .unwrap_or(usize::MAX)
                        .min(bytes.len());
                    bytes = &bytes[take..];
                    *left -= take as u64;
                    if *left == 0 {
                        self.state = State::Header;
                    }
                }
                State::Done => {
                    if bytes.iter().any(|&byte| byte != 0) {
                        return Err(protocol("it wrote data after the end of its TAR"));
                    }
                    bytes = &[];
                }
            }
        }
        Ok(())
    }

    fn header(&mut self, block: &[u8]) -> Result<(), ArchiveError> {
        if block.iter().all(|&byte| byte == 0) {
            self.zero_blocks += 1;
            if self.zero_blocks == 2 {
                self.state = State::Done;
            }
            return Ok(());
        }
        if self.zero_blocks > 0 {
            return Err(protocol("a member follows a zero block"));
        }
        if !checksum_matches(block) {
            return Err(protocol("a header's checksum does not match"));
        }
        let recorded =
            size(&block[124..136]).ok_or_else(|| protocol("a header's size is not a number"))?;
        let kind = block[156];
        match kind {
            b'x' | b'g' => {
                if recorded > MOST_EXTENDED {
                    return Err(protocol("an extended header is too long"));
                }
                self.extended.clear();
                self.last_size = recorded;
                self.state = if recorded == 0 {
                    if kind == b'x' {
                        self.next_path = None;
                        self.next_size = None;
                    }
                    State::Header
                } else {
                    State::Extended {
                        left: recorded,
                        global: kind == b'g',
                    }
                };
                return Ok(());
            }
            _ => {}
        }
        let size = self.next_size.take().unwrap_or(recorded);
        let path = self.next_path.take().unwrap_or_else(|| ustar_path(block));
        self.listed.members += 1;
        let file = match kind {
            b'0' | 0 | b'7' => true,
            // A hard link carries no data in the PAX libarchive writes.
            b'1' if size > 0 => return Err(protocol("a hard link carries data")),
            b'1' | b'2' | b'3' | b'4' | b'5' | b'6' => false,
            _ => return Err(protocol("a member has a type ArcForge does not expect")),
        };
        if file {
            self.listed.data = self.listed.data.saturating_add(size);
            if self.keep {
                if size > MOST_KEPT {
                    return Err(protocol("a probe file is too long"));
                }
                self.listed.files.push((path, Vec::new()));
            }
        }
        self.last_size = size;
        self.state = if size == 0 {
            State::Header
        } else {
            State::Data { left: size, file }
        };
        Ok(())
    }

    /// The `path` and `size` records of an extended header.
    fn records(&mut self, mut records: &[u8]) -> Result<(), ArchiveError> {
        while !records.is_empty() {
            let space = records
                .iter()
                .position(|&byte| byte == b' ')
                .ok_or_else(|| protocol("an extended record has no length"))?;
            let length: usize = std::str::from_utf8(&records[..space])
                .ok()
                .and_then(|text| text.parse().ok())
                .filter(|&length| length > space + 1 && length <= records.len())
                .ok_or_else(|| protocol("an extended record's length is wrong"))?;
            let record = &records[space + 1..length];
            let record = record
                .strip_suffix(b"\n")
                .ok_or_else(|| protocol("an extended record does not end a line"))?;
            let equals = record
                .iter()
                .position(|&byte| byte == b'=')
                .ok_or_else(|| protocol("an extended record has no value"))?;
            let (key, value) = (&record[..equals], &record[equals + 1..]);
            match key {
                b"path" => self.next_path = Some(value.to_vec()),
                b"size" => {
                    let size = std::str::from_utf8(value)
                        .ok()
                        .and_then(|text| text.parse().ok())
                        .ok_or_else(|| protocol("an extended size is not a number"))?;
                    self.next_size = Some(size);
                }
                _ => {}
            }
            records = &records[length..];
        }
        Ok(())
    }
}

impl<W: Write> Write for TarData<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.read(bytes).map_err(io::Error::other)?;
        self.inner.write_all(bytes)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

fn protocol(reason: &str) -> ArchiveError {
    ArchiveError::InvalidArchive(format!(
        "the helper program's output cannot be read: {reason}"
    ))
}

fn padding(length: u64) -> u64 {
    (BLOCK as u64 - length % BLOCK as u64) % BLOCK as u64
}

/// The header checksum: the sum of the block's bytes with the checksum
/// field read as spaces, in octal.
fn checksum_matches(block: &[u8]) -> bool {
    let sum: u64 = block
        .iter()
        .enumerate()
        .map(|(index, &byte)| {
            if (148..156).contains(&index) {
                u64::from(b' ')
            } else {
                u64::from(byte)
            }
        })
        .sum();
    octal(&block[148..156]) == Some(sum)
}

/// A numeric field: octal digits ended by a space or NUL, or base-256 with
/// the high bit of the first byte set.
fn size(field: &[u8]) -> Option<u64> {
    if field.first().is_some_and(|&byte| byte & 0x80 != 0) {
        let mut value: u64 = u64::from(field[0] & 0x7f);
        for &byte in &field[1..] {
            value = value.checked_mul(256)?.checked_add(u64::from(byte))?;
        }
        return Some(value);
    }
    octal(field)
}

fn octal(field: &[u8]) -> Option<u64> {
    let text = field
        .iter()
        .skip_while(|&&byte| byte == b' ')
        .take_while(|&&byte| byte != 0 && byte != b' ')
        .copied()
        .collect::<Vec<u8>>();
    if text.is_empty() {
        return Some(0);
    }
    u64::from_str_radix(std::str::from_utf8(&text).ok()?, 8).ok()
}

/// The name a USTAR header gives: the prefix, a slash and the name.
fn ustar_path(block: &[u8]) -> Vec<u8> {
    let field = |range: std::ops::Range<usize>| {
        let bytes = &block[range];
        let end = bytes
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(bytes.len());
        bytes[..end].to_vec()
    };
    let name = field(0..100);
    let prefix = field(345..500);
    if prefix.is_empty() {
        name
    } else {
        [prefix, b"/".to_vec(), name].concat()
    }
}
