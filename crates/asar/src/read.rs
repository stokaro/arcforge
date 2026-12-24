//! The data of one file with its checksums.

use std::io::{self, Read};

use sha2::{Digest as _, Sha256};

use crate::entry::Sha256Sums;
use crate::error::{Error, Result, invalid};

/// The data of one file. [`Archive::read`](crate::Archive::read) gives one.
///
/// The SHA-256 of the file and of each of its blocks are compared while the
/// data is read. The [`read`](Read::read) that reaches the end of a block
/// fails when its checksum does not match, so no reader gets the end of a
/// file that was changed. The error is of the kind
/// [`InvalidData`](io::ErrorKind::InvalidData) and holds an [`Error`]. Each
/// read after it fails with the same error, so a file that was changed never
/// looks as if it had come to its end.
#[derive(Debug)]
pub struct FileReader<'a, R> {
    source: R,
    length: u64,
    left: u64,
    checking: Option<Checking<'a>>,
    checked: bool,
    /// What did not match.
    problem: Option<String>,
}

impl<'a, R: Read> FileReader<'a, R> {
    pub(crate) fn new(source: R, length: u64, sums: Option<&'a Sha256Sums>) -> Result<Self> {
        let mut reader = Self {
            source,
            length,
            left: length,
            checking: sums.map(|sums| Checking::new(sums, length)).transpose()?,
            checked: sums.is_some(),
            problem: None,
        };
        // There is no read that reaches the end of an empty file.
        if length == 0 {
            reader.finish()?;
        }
        Ok(reader)
    }

    /// The size of the file.
    #[expect(clippy::len_without_is_empty, reason = "a file is no collection")]
    pub fn len(&self) -> u64 {
        self.length
    }

    /// Whether the data is compared with a SHA-256. It is not when the list
    /// has none, or when a file beside the archive no longer has the size
    /// in the list.
    pub fn is_checked(&self) -> bool {
        self.checked
    }

    /// Compare what `bytes`, the next part of the file, brings to an end.
    fn check(&mut self, bytes: &[u8]) -> Result<()> {
        if let Some(checking) = &mut self.checking {
            checking.update(bytes)?;
        }
        if self.left == 0 {
            self.finish()?;
        }
        Ok(())
    }

    fn finish(&mut self) -> Result<()> {
        self.checking.take().map_or(Ok(()), Checking::finish)
    }
}

impl<R: Read> Read for FileReader<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if let Some(problem) = &self.problem {
            return Err(Error::Invalid(problem.clone()).into());
        }
        let most = usize::try_from(self.left)
            .unwrap_or(usize::MAX)
            .min(buffer.len());
        if most == 0 {
            return Ok(0);
        }
        let count = self.source.read(&mut buffer[..most])?;
        if count == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.left -= count as u64;
        if let Err(error) = self.check(&buffer[..count]) {
            if let Error::Invalid(problem) = &error {
                self.problem = Some(problem.clone());
            }
            return Err(error.into());
        }
        Ok(count)
    }
}

/// Compares a file with its SHA-256 and with those of its blocks, which
/// Electron reads one at a time.
#[derive(Debug)]
pub(crate) struct Checking<'a> {
    sums: &'a Sha256Sums,
    file: Sha256,
    /// The block being read, its hash, and what is left of it. `None` when
    /// the file has one block, whose checksum is that of the file.
    block: Option<(usize, Sha256, u64)>,
}

impl<'a> Checking<'a> {
    pub fn new(sums: &'a Sha256Sums, size: u64) -> Result<Self> {
        let block_size = sums.block_size;
        let needed = if block_size == 0 {
            0
        } else {
            size.div_ceil(block_size).max(1)
        };
        // Older versions of the asar program add an empty block when the
        // size is a multiple of a block.
        let empty = Sha256::digest([]);
        let more = sums.blocks.len() as u64 == needed + 1
            && size > 0
            && size.is_multiple_of(block_size)
            && sums.blocks.last().is_some_and(|last| empty[..] == last[..]);
        if !sums.blocks.is_empty() && sums.blocks.len() as u64 != needed && !more {
            return Err(invalid(
                "a file has more or fewer checksums than blocks of data",
            ));
        }
        if needed == 1 && sums.blocks.first().is_some_and(|only| *only != sums.file) {
            return Err(invalid("the two SHA-256 of a file are not the same"));
        }
        Ok(Self {
            sums,
            file: Sha256::new(),
            block: (needed > 1 && !sums.blocks.is_empty()).then(|| (0, Sha256::new(), block_size)),
        })
    }

    pub fn update(&mut self, mut bytes: &[u8]) -> Result<()> {
        self.file.update(bytes);
        while let Some((_, hash, left)) = &mut self.block
            && !bytes.is_empty()
        {
            let count = usize::try_from(*left)
                .unwrap_or(usize::MAX)
                .min(bytes.len());
            hash.update(&bytes[..count]);
            *left -= count as u64;
            bytes = &bytes[count..];
            if *left == 0 {
                self.end_block()?;
            }
        }
        Ok(())
    }

    fn end_block(&mut self) -> Result<()> {
        if let Some((index, hash, left)) = &mut self.block {
            let found = std::mem::take(hash).finalize();
            if self.sums.blocks.get(*index).map(|sum| &sum[..]) != Some(&found[..]) {
                return Err(invalid(format_args!(
                    "the SHA-256 of block {} of a file does not match",
                    *index + 1
                )));
            }
            *index += 1;
            *left = self.sums.block_size;
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<()> {
        if let Some((_, _, left)) = &self.block
            && *left < self.sums.block_size
        {
            self.end_block()?;
        }
        if self.file.finalize()[..] != self.sums.file[..] {
            return Err(invalid("the SHA-256 of a file does not match"));
        }
        Ok(())
    }
}

/// Fill `buffer` from a source that had this much data when it was opened.
pub(crate) fn read_known(source: &mut impl Read, buffer: &mut [u8]) -> Result<()> {
    source.read_exact(buffer).map_err(|error| {
        if error.kind() == io::ErrorKind::UnexpectedEof {
            Error::Changed
        } else {
            error.into()
        }
    })
}
