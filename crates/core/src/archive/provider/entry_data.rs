//! Unencrypted Stored and Deflate data in both editions.
//!
//! The central-directory iterator has already agreed with the raw record's
//! sizes and CRC-32. Read from the checked local offset, bound the output
//! and verify its checksum at EOF. Drop stops reading immediately. This
//! reader also keeps Unpacker Free independent of cipher code (#643).

use std::io::{self, BufReader, Read, Seek, SeekFrom, Take};

use crc32fast::Hasher;
use flate2::bufread::DeflateDecoder;
use zip::result::ZipError;

use super::{ArchiveError, ProviderRecord};

enum Decoder<'a, R> {
    Stored(Take<&'a mut R>),
    Deflated(DeflateDecoder<BufReader<Take<&'a mut R>>>),
}

pub(super) struct EntryData<'a, R> {
    decoder: Decoder<'a, R>,
    hasher: Hasher,
    crc32: u32,
    size: u64,
    read: u64,
}

impl<'a, R: Read + Seek> EntryData<'a, R> {
    /// The caller has checked the original local header and its extent.
    pub(super) fn open(record: &ProviderRecord, reader: &'a mut R) -> Result<Self, ArchiveError> {
        let data_start = record.local.data_start;
        let compressed = record.raw.compressed_size;
        if data_start.checked_add(compressed).is_none() {
            return Err(
                ZipError::InvalidArchive("File data end offset overflows u64".into()).into(),
            );
        }
        reader.seek(SeekFrom::Start(data_start))?;
        Self::from_payload(
            reader,
            record.raw.method(),
            compressed,
            record.raw.size,
            record.raw.crc32(),
        )
    }

    pub(super) fn from_payload(
        reader: &'a mut R,
        method: u16,
        compressed: u64,
        size: u64,
        crc32: u32,
    ) -> Result<Self, ArchiveError> {
        let input = reader.take(compressed);
        let decoder = match method {
            0 => Decoder::Stored(input),
            8 => Decoder::Deflated(DeflateDecoder::new(BufReader::new(input))),
            method => {
                return Err(ArchiveError::Unsupported(format!(
                    "ZIP method {method} is not read"
                )));
            }
        };
        Ok(Self {
            decoder,
            hasher: Hasher::new(),
            crc32,
            size,
            read: 0,
        })
    }
}

impl<R: Read> Read for EntryData<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = match &mut self.decoder {
            Decoder::Stored(input) => input.read(buffer)?,
            Decoder::Deflated(input) => input.read(buffer)?,
        };
        self.read = self.read.saturating_add(count as u64);
        if self.read > self.size {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "File is larger than its declared uncompressed size",
            ));
        }
        if count == 0 && !buffer.is_empty() && self.hasher.clone().finalize() != self.crc32 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Invalid checksum",
            ));
        }
        self.hasher.update(&buffer[..count]);
        Ok(count)
    }
}
