//! The sparse maps of GNU tar: where each stored segment of a sparse file
//! goes, with holes of zeros between them.
//!
//! GNU tar puts no limit on a map, and fragmented disk images or databases
//! have millions of segments, so ArcForge does not either. A small map stays
//! with its member. A map past [`INLINE_SEGMENTS`] moves to a file in a
//! private folder of the process's session, shared by the listing, so the
//! memory a map takes stays small however many segments it has; the file is
//! checked against the volume's free-space reserve as it grows.

use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::sync::{Mutex, PoisonError};

use crc32fast::Hasher;
use serde::{Deserialize, Serialize};

use super::super::ArchiveError;
use super::super::free_space::{check_needed, volume_space};
use super::super::temporary::PrivateFolder;
use super::index::{SPACE_CHECK, spill_file};

/// Segments a map keeps in memory before it moves to the map file.
const INLINE_SEGMENTS: usize = 4096;

#[cfg(test)]
thread_local! {
    static TEST_INLINE: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// Move the maps this thread builds to the map file past `segments`.
#[cfg(test)]
pub(super) fn inline_segments_for_tests(segments: Option<usize>) {
    TEST_INLINE.with(|cell| cell.set(segments));
}

fn inline_segments() -> usize {
    #[cfg(test)]
    if let Some(segments) = TEST_INLINE.with(std::cell::Cell::get) {
        return segments;
    }
    INLINE_SEGMENTS
}

/// The `(offset, length)` pairs of a map, in logical order.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(super) enum SparseMap {
    Inline(Vec<(u64, u64)>),
    /// `count` pairs from byte `at` of the listing's map file.
    Stored {
        at: u64,
        count: u64,
    },
}

impl SparseMap {
    /// Pairs held in memory.
    pub(super) fn inline_len(&self) -> usize {
        match self {
            Self::Inline(pairs) => pairs.len(),
            Self::Stored { .. } => 0,
        }
    }
}

const PAIR_BYTES: usize = 16;

#[derive(Debug)]
struct Store {
    reader: File,
    writer: BufWriter<File>,
    length: u64,
    unchecked: u64,
    _folder: PrivateFolder,
}

/// The file the large maps of one listing move to, created when the first
/// one does.
#[derive(Debug, Default)]
pub(super) struct MapStore {
    store: Mutex<Option<Store>>,
}

impl MapStore {
    fn append(&self, pairs: &[(u64, u64)]) -> Result<u64, ArchiveError> {
        let mut slot = self.store.lock().unwrap_or_else(PoisonError::into_inner);
        if slot.is_none() {
            let (folder, file) = spill_file("tar-sparse")?;
            *slot = Some(Store {
                writer: BufWriter::with_capacity(256 * 1024, file.try_clone()?),
                reader: file,
                length: 0,
                unchecked: 0,
                _folder: folder,
            });
        }
        let store = slot.as_mut().expect("created above");
        let at = store.length;
        for &(offset, length) in pairs {
            store.writer.write_all(&offset.to_le_bytes())?;
            store.writer.write_all(&length.to_le_bytes())?;
        }
        let bytes = (pairs.len() * PAIR_BYTES) as u64;
        store.length += bytes;
        store.unchecked += bytes;
        if store.unchecked >= SPACE_CHECK {
            store.unchecked = 0;
            check_needed(volume_space(store.writer.get_ref()), SPACE_CHECK)?;
        }
        Ok(at)
    }

    /// Call `visit` with each pair of `map`, in order.
    pub(super) fn for_each(
        &self,
        map: &SparseMap,
        mut visit: impl FnMut(u64, u64) -> Result<(), ArchiveError>,
    ) -> Result<(), ArchiveError> {
        let (at, count) = match map {
            SparseMap::Inline(pairs) => {
                for &(offset, length) in pairs {
                    visit(offset, length)?;
                }
                return Ok(());
            }
            SparseMap::Stored { at, count } => (*at, *count),
        };
        let mut slot = self.store.lock().unwrap_or_else(PoisonError::into_inner);
        let store = slot.as_mut().ok_or_else(map_lost)?;
        store.writer.flush()?;
        let mut file = store.reader.try_clone()?;
        drop(slot);
        file.seek(SeekFrom::Start(at))?;
        let mut reader = BufReader::with_capacity(64 * 1024, file);
        let mut pair = [0_u8; PAIR_BYTES];
        for _ in 0..count {
            reader.read_exact(&mut pair).map_err(|_| map_lost())?;
            let (offset, length) = pair.split_at(8);
            visit(
                u64::from_le_bytes(offset.try_into().expect("eight bytes")),
                u64::from_le_bytes(length.try_into().expect("eight bytes")),
            )?;
        }
        Ok(())
    }
}

fn map_lost() -> ArchiveError {
    ArchiveError::Io("the temporary TAR sparse map could not be read back".into())
}

/// A map as its pairs arrive: checked in order, kept in memory while it is
/// small and moved to the [`MapStore`] past [`INLINE_SEGMENTS`].
#[derive(Debug, Default)]
pub(super) struct MapBuilder {
    inline: Vec<(u64, u64)>,
    stored: Option<(u64, u64)>,
    count: u64,
    /// The end of the last segment.
    end: u64,
    /// Stored bytes.
    total: u64,
    crc: Hasher,
}

/// A finished map and what identifies it.
#[derive(Debug)]
pub(super) struct BuiltMap {
    pub map: SparseMap,
    pub segments: u64,
    /// CRC-32 of the pairs, to compare a map read again.
    pub crc: u32,
}

impl MapBuilder {
    pub(super) fn count(&self) -> u64 {
        self.count
    }

    /// Add the next segment. Segments must be in order and must not
    /// overlap.
    pub(super) fn push(
        &mut self,
        store: &MapStore,
        offset: u64,
        length: u64,
    ) -> Result<(), String> {
        if offset < self.end {
            return Err("has a sparse map whose segments overlap or are out of order".into());
        }
        self.end = offset
            .checked_add(length)
            .ok_or("has a sparse segment beyond the largest file size")?;
        self.total = self
            .total
            .checked_add(length)
            .ok_or("has a sparse map that is too large")?;
        self.crc.update(&offset.to_le_bytes());
        self.crc.update(&length.to_le_bytes());
        self.count += 1;
        self.inline.push((offset, length));
        if self.inline.len() >= inline_segments() {
            self.flush(store).map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    fn flush(&mut self, store: &MapStore) -> Result<(), ArchiveError> {
        let at = store.append(&self.inline)?;
        let (start, count) = self.stored.get_or_insert((at, 0));
        // One builder writes at a time, so its pairs follow each other.
        debug_assert_eq!(*start + *count * PAIR_BYTES as u64, at);
        *count += self.inline.len() as u64;
        self.inline.clear();
        Ok(())
    }

    /// End the map of a file of `size` bytes with `content` bytes stored.
    pub(super) fn finish(
        mut self,
        store: &MapStore,
        size: u64,
        content: u64,
    ) -> Result<Result<BuiltMap, String>, ArchiveError> {
        if self.end > size {
            return Ok(Err("has a sparse segment beyond the file's size".into()));
        }
        if self.total != content {
            return Ok(Err(format!(
                "has a sparse map of {} bytes for {content} stored bytes",
                self.total
            )));
        }
        let map = if self.stored.is_some() {
            if !self.inline.is_empty() {
                self.flush(store)?;
            }
            let (at, count) = self.stored.expect("set above");
            SparseMap::Stored { at, count }
        } else {
            SparseMap::Inline(std::mem::take(&mut self.inline))
        };
        Ok(Ok(BuiltMap {
            map,
            segments: self.count,
            crc: self.crc.finalize(),
        }))
    }
}
