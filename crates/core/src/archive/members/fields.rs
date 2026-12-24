//! Reading the fields of a header one after another, and comparing a file
//! with what the archive records of it.

use std::fmt;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};

use md5::{Digest, Md5};

use super::{CHUNK, Decoded};
use crate::archive::ArchiveError;
use crate::archive::provider::BudgetReader;

/// What a reader reads, for its messages: the name of the format, and what
/// a file of it is, as "Wise" and "installer".
#[derive(Clone, Copy, Debug)]
pub(in crate::archive) struct Subject {
    pub name: &'static str,
    pub kind: &'static str,
}

impl Subject {
    pub fn invalid(self, problem: impl fmt::Display) -> ArchiveError {
        ArchiveError::InvalidArchive(format!("invalid {} {}: {problem}", self.name, self.kind))
    }
}

/// Reads fields one after another, never past `end`.
pub(in crate::archive) struct Fields<'a> {
    reader: BufReader<&'a mut BudgetReader>,
    at: u64,
    end: u64,
    /// What the fields are part of, for messages.
    subject: Subject,
}

impl<'a> Fields<'a> {
    pub fn new(
        reader: &'a mut BudgetReader,
        at: u64,
        end: u64,
        subject: Subject,
    ) -> Result<Self, ArchiveError> {
        if at > end || end > reader.len() {
            return Err(subject.invalid("its header lies outside the file"));
        }
        reader.seek(SeekFrom::Start(at))?;
        Ok(Self {
            reader: BufReader::with_capacity(4096, reader),
            at,
            end,
            subject,
        })
    }

    /// Where the next field is.
    pub fn at(&self) -> u64 {
        self.at
    }

    pub fn end(&self) -> u64 {
        self.end
    }

    /// The fields end at `end` from now on.
    pub fn end_at(&mut self, end: u64) {
        self.end = end;
    }

    /// Where `count` more bytes end, or an error when they do not fit.
    pub fn room(&self, count: u64) -> Result<u64, ArchiveError> {
        self.at
            .checked_add(count)
            .filter(|&end| end <= self.end)
            .ok_or_else(|| {
                self.subject.invalid(format_args!(
                    "the field at byte {} runs past the end",
                    self.at
                ))
            })
    }

    pub fn array<const N: usize>(&mut self) -> Result<[u8; N], ArchiveError> {
        let end = self.room(N as u64)?;
        let mut bytes = [0; N];
        self.reader.read_exact(&mut bytes)?;
        self.at = end;
        Ok(bytes)
    }

    pub fn u8(&mut self) -> Result<u8, ArchiveError> {
        Ok(self.array::<1>()?[0])
    }

    pub fn u16(&mut self) -> Result<u16, ArchiveError> {
        Ok(u16::from_le_bytes(self.array()?))
    }

    pub fn u32(&mut self) -> Result<u32, ArchiveError> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    pub fn u64(&mut self) -> Result<u64, ArchiveError> {
        Ok(u64::from_le_bytes(self.array()?))
    }

    /// `count` bytes to keep, at most `most`.
    pub fn bytes(&mut self, count: u64, most: usize) -> Result<Vec<u8>, ArchiveError> {
        let end = self.room(count)?;
        let count = usize::try_from(count)
            .ok()
            .filter(|&count| count <= most)
            .ok_or_else(|| {
                self.subject
                    .invalid(format_args!("the field at byte {} is too long", self.at))
            })?;
        let mut bytes = vec![0; count];
        self.reader.read_exact(&mut bytes)?;
        self.at = end;
        Ok(bytes)
    }

    /// The bytes before the next NUL, at most `most`.
    pub fn text(&mut self, most: usize) -> Result<Vec<u8>, ArchiveError> {
        let mut text = Vec::new();
        let room = (self.end - self.at).min(most as u64 + 1);
        (&mut self.reader).take(room).read_until(0, &mut text)?;
        self.at += text.len() as u64;
        if text.pop() != Some(0) {
            return Err(self
                .subject
                .invalid(format_args!("the text before byte {} has no end", self.at)));
        }
        Ok(text)
    }

    pub fn skip(&mut self, count: u64) -> Result<(), ArchiveError> {
        let end = self.room(count)?;
        match i64::try_from(count) {
            Ok(count) => self.reader.seek_relative(count)?,
            Err(_) => return Err(self.subject.invalid("a field is too long")),
        }
        self.at = end;
        Ok(())
    }
}

/// What an archive records of the bytes of a file.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(in crate::archive) enum Sum {
    #[default]
    None,
    Crc32(u32),
    Md5([u8; 16]),
}

enum Running {
    None,
    Crc32(crc32fast::Hasher, u32),
    Md5(Md5, [u8; 16]),
}

/// Passes a file on and compares its size and its checksum with the recorded
/// ones.
pub(in crate::archive) struct Checked<'a> {
    output: &'a mut dyn Decoded,
    sum: Running,
    left: u64,
    subject: Subject,
}

impl<'a> Checked<'a> {
    pub fn new(output: &'a mut dyn Decoded, size: u64, sum: Sum, subject: Subject) -> Self {
        Self {
            output,
            sum: match sum {
                Sum::None => Running::None,
                Sum::Crc32(expected) => Running::Crc32(crc32fast::Hasher::new(), expected),
                Sum::Md5(expected) => Running::Md5(Md5::new(), expected),
            },
            left: size,
            subject,
        }
    }

    pub fn take(&mut self, bytes: &[u8]) -> Result<(), ArchiveError> {
        self.left = self.left.checked_sub(bytes.len() as u64).ok_or_else(|| {
            self.subject
                .invalid("the data of a file is longer than its recorded size")
        })?;
        match &mut self.sum {
            Running::None => {}
            Running::Crc32(hash, _) => hash.update(bytes),
            Running::Md5(hash, _) => hash.update(bytes),
        }
        for part in bytes.chunks(CHUNK) {
            self.output.take(part)?;
        }
        Ok(())
    }

    pub fn pass(&mut self, count: u64) -> Result<(), ArchiveError> {
        self.output.pass(count)
    }

    /// Copy `input` to its end.
    pub fn copy(&mut self, input: &mut dyn Read) -> Result<(), ArchiveError> {
        let mut chunk = vec![0; CHUNK];
        loop {
            let count = input
                .read(&mut chunk)
                .map_err(|error| self.damaged(error))?;
            if count == 0 {
                return Ok(());
            }
            self.take(&chunk[..count])?;
        }
    }

    pub fn invalid(&self, problem: impl fmt::Display) -> ArchiveError {
        self.subject.invalid(problem)
    }

    /// Decoders report data that is not valid in several ways.
    pub fn damaged(&self, error: io::Error) -> ArchiveError {
        match error.kind() {
            io::ErrorKind::InvalidInput | io::ErrorKind::InvalidData => self
                .subject
                .invalid("the compressed data of a file is damaged"),
            io::ErrorKind::UnexpectedEof => self.subject.invalid("the data of a file is cut short"),
            _ => error.into(),
        }
    }

    pub fn finish(self) -> Result<(), ArchiveError> {
        if self.left > 0 {
            return Err(self
                .subject
                .invalid("the data of a file is shorter than its recorded size"));
        }
        let (name, same) = match self.sum {
            Running::None => return Ok(()),
            Running::Crc32(hash, expected) => ("CRC-32", hash.finalize() == expected),
            Running::Md5(hash, expected) => ("MD5", hash.finalize()[..] == expected),
        };
        if same {
            Ok(())
        } else {
            Err(self
                .subject
                .invalid(format_args!("the {name} of a file does not match")))
        }
    }
}

/// Bytes that were all changed with one value.
pub(in crate::archive) struct Masked<R> {
    input: R,
    mask: u8,
}

impl<R> Masked<R> {
    pub fn new(input: R, mask: u8) -> Self {
        Self { input, mask }
    }
}

impl<R: Read> Read for Masked<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.input.read(buffer)?;
        for byte in &mut buffer[..count] {
            *byte ^= self.mask;
        }
        Ok(count)
    }
}
