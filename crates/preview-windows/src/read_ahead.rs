//! Read-ahead over the stream the preview host lends.
//!
//! Each read of the host's `IStream` crosses into File Explorer's process,
//! twice when it also seeks. Reading a ZIP in place asks for many small
//! ranges: a 50,000-entry archive took 150,116 reads, nearly all under
//! 4 KiB, which ran into the preview's time limit on Windows 11 ARM64.
//! Reading a block ahead serves the following small reads from memory; the
//! same archive then reaches the stream 199 times.

use std::io;

use arcforge_core::archive::{HostReader, HostStamp};

/// The bytes read ahead of a small read.
pub const BLOCK: usize = 64 * 1024;

/// A [`HostReader`] that reads [`BLOCK`] bytes for a smaller read and
/// serves later reads inside that block from memory. A read of a block or
/// more goes straight to the stream. The stamp is never cached.
pub struct ReadAhead<R> {
    inner: R,
    block: Vec<u8>,
    start: u64,
    filled: usize,
}

impl<R: HostReader> ReadAhead<R> {
    pub fn new(inner: R) -> Self {
        Self {
            inner,
            block: Vec::new(),
            start: 0,
            filled: 0,
        }
    }

    /// Copy what the block holds at `offset` into `buffer`, if anything.
    fn copy_cached(&self, offset: u64, buffer: &mut [u8]) -> Option<usize> {
        let index = usize::try_from(offset.checked_sub(self.start)?).ok()?;
        if index >= self.filled {
            return None;
        }
        let count = (self.filled - index).min(buffer.len());
        buffer[..count].copy_from_slice(&self.block[index..index + count]);
        Some(count)
    }
}

impl<R: HostReader> HostReader for ReadAhead<R> {
    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        if let Some(count) = self.copy_cached(offset, buffer) {
            return Ok(count);
        }
        if buffer.len() >= BLOCK {
            return self.inner.read_at(offset, buffer);
        }
        self.block.resize(BLOCK, 0);
        self.filled = 0;
        self.filled = self.inner.read_at(offset, &mut self.block)?.min(BLOCK);
        self.start = offset;
        Ok(self.copy_cached(offset, buffer).unwrap_or(0))
    }

    fn stamp(&mut self) -> io::Result<HostStamp> {
        self.inner.stamp()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bytes `0, 1, 2, …` modulo 251, served in pieces of at most
    /// `piece` bytes, counting the reads.
    struct Source {
        len: u64,
        piece: usize,
        reads: usize,
    }

    fn byte(offset: u64) -> u8 {
        (offset % 251) as u8
    }

    impl HostReader for Source {
        fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
            self.reads += 1;
            let count = usize::try_from(self.len.saturating_sub(offset))
                .unwrap_or(usize::MAX)
                .min(buffer.len())
                .min(self.piece);
            for (index, slot) in buffer[..count].iter_mut().enumerate() {
                *slot = byte(offset + index as u64);
            }
            Ok(count)
        }

        fn stamp(&mut self) -> io::Result<HostStamp> {
            Ok(HostStamp {
                len: self.len,
                modified: Some(7),
            })
        }
    }

    fn reader(len: u64, piece: usize) -> ReadAhead<Source> {
        ReadAhead::new(Source {
            len,
            piece,
            reads: 0,
        })
    }

    fn read(reader: &mut ReadAhead<Source>, offset: u64, len: usize) -> Vec<u8> {
        let mut buffer = vec![0; len];
        let count = reader.read_at(offset, &mut buffer).unwrap();
        buffer.truncate(count);
        buffer
    }

    fn expected(offset: u64, len: usize) -> Vec<u8> {
        (0..len as u64).map(|index| byte(offset + index)).collect()
    }

    #[test]
    fn small_reads_inside_a_block_reach_the_stream_once() {
        let mut reader = reader(1 << 20, usize::MAX);
        for record in 0..1000_u64 {
            assert_eq!(
                read(&mut reader, record * 46, 46),
                expected(record * 46, 46)
            );
        }
        assert_eq!(reader.inner.reads, 1);
    }

    #[test]
    fn reads_anywhere_return_the_stream_bytes() {
        let len = 300_000;
        let mut reader = reader(len, usize::MAX);
        for (offset, size) in [
            (0, 10),
            (299_990, 50),
            (70_000, 30),
            (65_530, 20),
            (131_072, BLOCK + 5),
            (5, 0),
        ] {
            let got = read(&mut reader, offset, size);
            let available = usize::try_from(len - offset).unwrap().min(size);
            assert!(!got.is_empty() || size == 0 || available == 0);
            assert_eq!(got, expected(offset, got.len()), "at {offset}");
        }
    }

    #[test]
    fn a_large_read_goes_straight_to_the_stream() {
        let mut reader = reader(1 << 20, usize::MAX);
        assert_eq!(read(&mut reader, 0, BLOCK).len(), BLOCK);
        assert!(reader.block.is_empty());
        assert_eq!(reader.inner.reads, 1);
    }

    /// A whole archive in memory, counting the reads.
    struct Archive {
        bytes: Vec<u8>,
        reads: usize,
    }

    impl HostReader for Archive {
        fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
            self.reads += 1;
            let start = usize::try_from(offset)
                .unwrap_or(usize::MAX)
                .min(self.bytes.len());
            let count = (self.bytes.len() - start).min(buffer.len());
            buffer[..count].copy_from_slice(&self.bytes[start..start + count]);
            Ok(count)
        }

        fn stamp(&mut self) -> io::Result<HostStamp> {
            Ok(HostStamp {
                len: self.bytes.len() as u64,
                modified: Some(7),
            })
        }
    }

    /// Lend `bytes`, with or without read-ahead, and return the model and
    /// how many reads reached the bytes.
    fn lend(
        bytes: Vec<u8>,
        read_ahead: bool,
    ) -> (arcforge_core::archive::ArchivePreviewModel, usize) {
        use arcforge_core::archive::{
            HostStream, PreviewLimits, PreviewRequests, PreviewSource, load_preview,
        };
        use std::sync::{Arc, Mutex};

        /// Shares the count with the test after the core drops the reader.
        struct Shared(Archive, Arc<Mutex<usize>>);
        impl HostReader for Shared {
            fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
                let count = self.0.read_at(offset, buffer);
                *self.1.lock().unwrap() = self.0.reads;
                count
            }
            fn stamp(&mut self) -> io::Result<HostStamp> {
                self.0.stamp()
            }
        }

        let reads = Arc::new(Mutex::new(0));
        let archive = Shared(Archive { bytes, reads: 0 }, Arc::clone(&reads));
        let reader: Box<dyn HostReader> = if read_ahead {
            Box::new(ReadAhead::new(archive))
        } else {
            Box::new(archive)
        };
        let requests = PreviewRequests::new();
        let ticket = requests.begin();
        let stream = HostStream::new(reader, "fixture").unwrap();
        let outcome = load_preview(
            PreviewSource::Lent(stream),
            &ticket,
            &PreviewLimits::default(),
        );
        let count = *reads.lock().unwrap();
        (outcome.model, count)
    }

    #[test]
    fn a_zip_with_many_entries_shows_the_same_outline_from_few_reads() {
        let names: Vec<String> = (0..3000)
            .map(|index| format!("Folder {:02}/file {index:04}.txt", index % 30))
            .collect();
        let entries: Vec<crate::testing::Entry<'_>> = names
            .iter()
            .map(|name| crate::testing::Entry::file(name, b"x"))
            .collect();
        let bytes = crate::testing::zip(&entries);
        let (direct, direct_reads) = lend(bytes.clone(), false);
        let (ahead, ahead_reads) = lend(bytes, true);
        assert_eq!(ahead.state, direct.state);
        assert_eq!(ahead.nodes.len(), direct.nodes.len());
        assert_eq!(ahead.summary(true), direct.summary(true));
        assert!(direct_reads > 3000, "{direct_reads}");
        assert!(ahead_reads < 20, "{ahead_reads}");
    }

    #[test]
    fn the_end_is_zero_and_a_short_stream_read_is_kept() {
        let mut reader = reader(100, 30);
        assert_eq!(read(&mut reader, 0, 50), expected(0, 30));
        assert_eq!(read(&mut reader, 30, 50), expected(30, 30));
        assert_eq!(read(&mut reader, 100, 10), Vec::<u8>::new());
        assert_eq!(read(&mut reader, 400, 10), Vec::<u8>::new());
        assert_eq!(reader.stamp().unwrap().len, 100);
    }
}
