//! Fields of a header or a table, one after another and little-endian unless
//! the caller turns them. The bytes come through a bounded reader, so a table
//! is never read whole to find that it is cut short.

use std::fmt;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};

use crate::archive::ArchiveError;
use crate::archive::provider::BudgetReader;

fn invalid(label: &str, problem: impl fmt::Display) -> ArchiveError {
    ArchiveError::InvalidArchive(format!("invalid {label}: {problem}"))
}

/// Reads fields one after another, never past `end`.
pub(in crate::archive) struct Fields<'a> {
    reader: BufReader<&'a mut BudgetReader>,
    pub at: u64,
    pub end: u64,
    /// What the fields are part of, for messages.
    label: &'static str,
}

impl<'a> Fields<'a> {
    pub fn new(
        reader: &'a mut BudgetReader,
        at: u64,
        end: u64,
        label: &'static str,
    ) -> Result<Self, ArchiveError> {
        if at > end || end > reader.len() {
            return Err(invalid(label, "its header lies outside the file"));
        }
        reader.seek(SeekFrom::Start(at))?;
        Ok(Self {
            reader: BufReader::with_capacity(4096, reader),
            at,
            end,
            label,
        })
    }

    pub fn room(&self, count: u64) -> Result<u64, ArchiveError> {
        self.at
            .checked_add(count)
            .filter(|&end| end <= self.end)
            .ok_or_else(|| {
                invalid(
                    self.label,
                    format_args!("the field at byte {} runs past the end", self.at),
                )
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
                invalid(
                    self.label,
                    format_args!("the field at byte {} is too long", self.at),
                )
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
            return Err(invalid(
                self.label,
                format_args!("the text before byte {} has no end", self.at),
            ));
        }
        Ok(text)
    }

    pub fn skip(&mut self, count: u64) -> Result<(), ArchiveError> {
        let end = self.room(count)?;
        match i64::try_from(count) {
            Ok(count) => self.reader.seek_relative(count)?,
            Err(_) => return Err(invalid(self.label, "a field is too long")),
        }
        self.at = end;
        Ok(())
    }
}
