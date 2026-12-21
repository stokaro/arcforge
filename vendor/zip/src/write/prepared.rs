//! A deflated member for the ordered writer. The producer owns only a
//! bounded slice, never the archive sink or the entry metadata.

use super::{
    Cursor, DeflateCache, FileOptionExtension, FileOptions, GenericZipWriter, Hasher,
    MaybeEncrypted, NextWriter, Seek, Write, ZipError, ZipResult, ZipWriter, io,
};
use crate::CompressionMethod::Deflated;

/// One encoder cache per worker, reset between entries just like ZipWriter.
#[derive(Default)]
pub struct EntryDeflater {
    cache: DeflateCache<Cursor<Box<[u8]>>>,
}

/// Only EntryDeflater can construct a member. The writer never accepts
/// externally supplied raw compressed data, lengths, or checksums here.
pub struct DeflatedEntry {
    output: Box<[u8]>,
    written: usize,
    size: u64,
    checksum: Hasher,
    level: i64,
}

impl EntryDeflater {
    /// Hard output capacity for this input. Larger files use a streaming writer.
    /// The fixed cursor reports a write error if an encoder ever exceeds it.
    pub fn output_capacity(size: usize) -> Option<usize> {
        if size > 2 * 1024 * 1024 {
            return None;
        }
        Some(size + size / 8 + 1024)
    }

    /// Compress exactly one member using the same backend and level selection
    /// as start_file. Check for interruption between input blocks.
    pub fn compress(
        &mut self,
        input: &[u8],
        level: i64,
        mut checkpoint: impl FnMut() -> io::Result<()>,
    ) -> ZipResult<DeflatedEntry> {
        checkpoint()?;
        let capacity = Self::output_capacity(input.len())
            .ok_or(ZipError::UnsupportedArchive("Member requires streaming"))?;
        let mut output = Vec::new();
        output
            .try_reserve_exact(capacity)
            .map_err(io::Error::other)?;
        output.resize(capacity, 0);
        let cursor = Cursor::new(output.into_boxed_slice());
        let mut sink = GenericZipWriter::Storer(MaybeEncrypted::Unencrypted(cursor));
        let next = sink.prepare_next_writer(
            Deflated,
            Some(level),
            #[cfg(feature = "deflate-zopfli")]
            None,
        )?;
        sink.switch_to(&mut self.cache, next)?;
        let mut checksum = Hasher::new();
        for chunk in input.chunks(64 * 1024) {
            checkpoint()?;
            sink.ref_mut()
                .ok_or_else(|| io::Error::other("Closed ZIP entry encoder"))?
                .write_all(chunk)?;
            checksum.update(chunk);
        }
        sink.switch_to(&mut self.cache, NextWriter::Stored)?;
        let GenericZipWriter::Storer(MaybeEncrypted::Unencrypted(cursor)) = sink else {
            return Err(io::Error::other("Could not finish ZIP compression").into());
        };
        let written = usize::try_from(cursor.position()).map_err(io::Error::other)?;
        Ok(DeflatedEntry {
            output: cursor.into_inner(),
            written,
            size: input.len() as u64,
            checksum,
            level,
        })
    }
}

impl<W: Write + Seek> ZipWriter<W> {
    /// Write a worker's output through the regular header and descriptor
    /// path. Encryption stays with the streaming encoder.
    pub fn write_deflated<T: FileOptionExtension>(
        &mut self,
        name: &str,
        mut options: FileOptions<'_, '_, T>,
        member: DeflatedEntry,
    ) -> ZipResult<()> {
        if options.encrypt_with.is_some()
            || options.compression_method != Deflated
            || options.compression_level != Some(member.level)
        {
            return Err(ZipError::UnsupportedArchive(
                "Incompatible compressed member",
            ));
        }
        options.normalize();
        self.start_entry(name.as_bytes(), options, None)?;
        self.writing_raw = false;
        let result = self
            .inner
            .try_inner_mut()?
            .write_all(&member.output[..member.written]);
        self.ok_or_abort_file(result.map_err(ZipError::Io))?;
        self.stats.bytes_written = member.size;
        self.stats.hasher = member.checksum;
        self.finish_file()
    }
}
