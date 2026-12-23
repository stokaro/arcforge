//! Translate the checked folder index and bounded readers into Cloud Files
//! entries. The helper has no password store and never asks for a password.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use arcforge_core::archive::folder_index::{FolderIndex, FolderItem, FolderPlatform, ItemId};
use arcforge_core::archive::{
    ArchiveLimits, CacheLimits, CancellationToken, DecodedCache, EntryKind, ExtractionLimits,
    FilenamePolicy, FolderReadProgress, FolderReaders, PositionedReads, StreamLimits,
    check_room_in, open_archive,
};
use arcforge_platform_windows::archive_folders::{Entry, Source, TRANSFER_CHUNK, Transfer};

/// Windows stores a file itself. Only small neighbors that a decode passes
/// get a private copy, until Windows asks for them.
const CACHE: CacheLimits = CacheLimits {
    max_files: 64,
    max_bytes: 128 * 1024 * 1024,
};

/// Files that decode at the same time. Each takes a decoder's memory.
const READERS: usize = 3;

/// Windows writes this much before the next look at the free space.
const BETWEEN_ROOM_CHECKS: u64 = 32 << 20;

pub(super) struct Archive {
    index: FolderIndex,
    reads: PositionedReads,
    readers: FolderReaders,
    omitted: u64,
    /// Where Windows stores the files.
    root: OnceLock<PathBuf>,
}

/// The size of an item in Explorer, or None for a directory. Explorer
/// would retain decrypted bytes even if the helper crashed. Leave out a
/// locked file.
fn shown(item: &FolderItem) -> Option<Option<u64>> {
    match item.kind {
        EntryKind::Directory => Some(None),
        EntryKind::File if !item.encrypted && item.data_entry.is_some() => item.size.map(Some),
        _ => None,
    }
}

fn entry_id(value: u64) -> io::Result<ItemId> {
    usize::try_from(value)
        .ok()
        .and_then(ItemId::new)
        .ok_or_else(|| io::Error::other("Invalid archive item."))
}

impl Archive {
    pub(super) fn load(
        path: &Path,
        expected: Option<(&str, Option<&str>)>,
        cancel: &CancellationToken,
    ) -> io::Result<Self> {
        let limits = ArchiveLimits::user_started();
        let snapshot = open_archive(path, &FilenamePolicy::default(), &limits, cancel)
            .map_err(io::Error::other)?;
        if let Some((revision, interpretation)) = expected {
            let current = snapshot
                .location
                .as_ref()
                .and_then(|loc| loc.current())
                .map(|layer| layer.interpretation.id.as_str());
            if revision != snapshot.metadata_revision || current != interpretation {
                return Err(io::Error::other("The archive changed. Open it again."));
            }
        }
        if snapshot.names_encrypted() {
            return Err(io::Error::other(
                "Use Extract for password-protected names.",
            ));
        }
        let index = FolderIndex::build(
            &snapshot,
            FolderPlatform::Windows,
            &ExtractionLimits::default(),
            cancel,
        )
        .map_err(io::Error::other)?;
        let cache =
            DecodedCache::for_folder(snapshot, CACHE, &limits, cancel).map_err(io::Error::other)?;
        let hidden = index.items().filter(|item| shown(item).is_none()).count();
        Ok(Self {
            omitted: (index.omissions().len() + hidden) as u64,
            index,
            reads: cache.direct_reads().clone(),
            readers: FolderReaders::new(cache, READERS),
            root: OnceLock::new(),
        })
    }

    fn has_children(&self, id: ItemId) -> bool {
        let shown = |&id: &ItemId| self.index.item(id).and_then(shown).is_some();
        self.index
            .children(id)
            .is_some_and(|children| children.iter().any(shown))
    }

    pub(super) fn omitted(&self) -> u64 {
        self.omitted
    }

    pub(super) fn stored_in(&self, root: &Path) {
        let _ = self.root.set(root.to_owned());
    }
}

impl Source for Archive {
    fn current(&self) -> bool {
        self.reads.check_source().is_ok()
    }

    fn children(&self, parent: u64) -> io::Result<Vec<Entry>> {
        let children = self
            .index
            .children(entry_id(parent)?)
            .ok_or_else(|| io::Error::other("Missing archive directory."))?;
        let mut rows = Vec::with_capacity(children.len());
        for &id in children {
            let item = self
                .index
                .item(id)
                .ok_or_else(|| io::Error::other("Missing archive entry."))?;
            let Some(size) = shown(item) else {
                continue;
            };
            rows.push(Entry {
                id: id.get() as u64,
                name: item.name().into(),
                size,
                modified: item.modified.utc_seconds,
                empty: size.is_none() && !self.has_children(id),
            });
        }
        Ok(rows)
    }

    fn read(&self, id: u64, length: u64, out: &dyn Transfer) -> io::Result<()> {
        let id = entry_id(id)?;
        self.index
            .item(id)
            .filter(|e| !e.encrypted && e.kind == EntryKind::File && e.size == Some(length))
            .ok_or_else(|| io::Error::from(io::ErrorKind::PermissionDenied))?;
        let token = CancellationToken::from_shared_flag(out.canceled());
        let limits = StreamLimits::for_folders();
        let mut progress = |at: FolderReadProgress<'_>| out.decoding(at.decoded, at.total);
        let mut unchecked = u64::MAX;
        let mut pieces = Pieces::new(length, |piece, left| {
            // Other files and other programs take room meanwhile.
            if unchecked >= BETWEEN_ROOM_CHECKS
                && let Some(root) = self.root.get()
            {
                check_room_in(root, left).map_err(io::Error::other)?;
                unchecked = 0;
            }
            unchecked = unchecked.saturating_add(piece.len() as u64);
            out.send(piece)
        });
        self.readers
            .stream(&self.index, id, &limits, &token, &mut progress, &mut pieces)
            .map_err(io::Error::other)?;
        pieces.finish()
    }
}

/// Cuts a decoded file into pieces for Windows. The last one stays here
/// until the decoder has checked the file.
struct Pieces<F> {
    /// Takes a piece, and how much was left before it.
    send: F,
    piece: Vec<u8>,
    /// What Windows does not have yet, with the bytes in `piece`.
    left: u64,
}

impl<F: FnMut(&[u8], u64) -> io::Result<()>> Pieces<F> {
    fn new(length: u64, send: F) -> Self {
        Self {
            send,
            piece: Vec::with_capacity(length.min(TRANSFER_CHUNK as u64) as usize),
            left: length,
        }
    }

    fn finish(mut self) -> io::Result<()> {
        if self.piece.len() as u64 != self.left {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        (self.send)(&self.piece, self.left)
    }
}

impl<F: FnMut(&[u8], u64) -> io::Result<()>> io::Write for Pieces<F> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let whole = self.left.min(TRANSFER_CHUNK as u64) as usize;
        if self.piece.len() == whole {
            if whole as u64 == self.left {
                return Err(io::Error::other("The file is longer than its record."));
            }
            // A canceled request must not look like a call to repeat.
            (self.send)(&self.piece, self.left).map_err(io::Error::other)?;
            self.left -= whole as u64;
            self.piece.clear();
        }
        let whole = self.left.min(TRANSFER_CHUNK as u64) as usize;
        let count = bytes.len().min(whole - self.piece.len());
        self.piece.extend_from_slice(&bytes[..count]);
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    const PIECE: usize = TRANSFER_CHUNK;

    #[test]
    fn the_last_piece_waits_for_the_end_of_the_decode() {
        for length in [1, PIECE - 1, PIECE, PIECE + 1, 3 * PIECE] {
            let data: Vec<_> = (0..length).map(|n| (n % 251) as u8).collect();
            let sent = std::cell::RefCell::new(Vec::new());
            let mut pieces = Pieces::new(length as u64, |piece: &[u8], left| {
                let sent_already: usize = sent.borrow().iter().map(Vec::len).sum();
                assert_eq!(left, (length - sent_already) as u64);
                sent.borrow_mut().push(piece.to_vec());
                Ok(())
            });
            for part in data.chunks(300_000) {
                pieces.write_all(part).unwrap();
            }
            assert_eq!(sent.borrow().len(), length.div_ceil(PIECE) - 1);
            pieces.finish().unwrap();
            let sent = sent.into_inner();
            assert!(sent[..sent.len() - 1].iter().all(|p| p.len() == PIECE));
            assert_eq!(sent.concat(), data);
        }
    }

    #[test]
    fn a_file_with_another_length_never_becomes_complete() {
        let mut short = Pieces::new(10, |_: &[u8], _| panic!("sent"));
        short.write_all(&[0; 9]).unwrap();
        assert!(short.finish().is_err());
        let mut long = Pieces::new(10, |_: &[u8], _| panic!("sent"));
        assert!(long.write_all(&[0; 11]).is_err());
    }

    #[test]
    fn a_canceled_request_ends_the_write_at_once() {
        let mut pieces = Pieces::new(3 * PIECE as u64, |_: &[u8], _| {
            Err(io::ErrorKind::Interrupted.into())
        });
        assert!(pieces.write_all(&vec![0; 2 * PIECE]).is_err());
    }
}
