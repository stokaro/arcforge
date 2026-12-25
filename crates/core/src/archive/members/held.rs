//! Reading headers one after another. Those of small files lie close
//! together, so one read serves several of them.

use std::io::{Read, Seek, SeekFrom};

use crate::archive::ArchiveError;
use crate::archive::provider::BudgetReader;

const HELD: usize = 4096;

pub(in crate::archive) struct Held<'a> {
    pub reader: &'a mut BudgetReader,
    held: Vec<u8>,
    at: u64,
}

impl<'a> Held<'a> {
    pub fn new(reader: &'a mut BudgetReader) -> Self {
        Self {
            reader,
            held: Vec::new(),
            at: 0,
        }
    }

    /// The `count` bytes at `at`, or `None` when the source ends before.
    /// The caller limits `count`, which is held in memory.
    pub fn bytes(&mut self, at: u64, count: usize) -> Result<Option<&[u8]>, ArchiveError> {
        let left = self.reader.len().saturating_sub(at);
        if left < count as u64 {
            return Ok(None);
        }
        let skip = at
            .checked_sub(self.at)
            .and_then(|skip| usize::try_from(skip).ok())
            .filter(|skip| {
                skip.checked_add(count)
                    .is_some_and(|end| end <= self.held.len())
            });
        let skip = match skip {
            Some(skip) => skip,
            None => {
                let length = usize::try_from(left).unwrap_or(HELD).min(HELD).max(count);
                self.held.clear();
                self.held.resize(length, 0);
                self.at = at;
                self.reader.seek(SeekFrom::Start(at))?;
                if let Err(error) = self.reader.read_exact(&mut self.held) {
                    self.held.clear();
                    return Err(error.into());
                }
                0
            }
        };
        Ok(Some(&self.held[skip..skip + count]))
    }
}
