//! Reading one entry's data: decrypt, decompress, and check all of it.
//!
//! [`Access::read`] gives the plain data to a sink as it is decoded and
//! returns only once the decoder reached its end, the size is the declared
//! one, and the entry's check passed: the authentication code for AES, and
//! the CRC-32 where the entry records one. What a sink got before an error
//! is not verified.
//!
//! A failure is one of four kinds: the entry needs a password, the password
//! is wrong, ArcForge does not read the entry's encryption or method, or the
//! data is damaged.

use std::io::{self, BufReader, Read, Seek as _, SeekFrom, Write};

#[cfg(not(arcforge_variant = "unpacker-free"))]
use zip::ZipReadOptions;

use super::super::stream::{DecodeBudget, StreamFailure, StreamFormat, decode};
#[cfg(not(arcforge_variant = "unpacker-free"))]
use super::super::stream::{lzma_lc_lp, lzma_memory};
use super::super::{
    ArchiveError, ArchivePassword, CancellationToken, DecoderMemory, EntryId, PasswordEvidence,
};
use super::ProviderRecord;
use super::crypt::Encryption;
#[cfg(not(arcforge_variant = "unpacker-free"))]
use super::crypt::{DecryptError, Decryptor};
use super::io::BudgetReader;

const CHUNK: usize = 16 * 1024;
const BUFFER: usize = 64 * 1024;
/// What PPMd keeps besides the memory its header names.
#[cfg(not(arcforge_variant = "unpacker-free"))]
const PPMD_STATE: u64 = 64 * 1024;

/// The password a session keeps for its document.
#[derive(Debug)]
pub(super) struct SessionPassword {
    pub password: ArchivePassword,
    /// An AES entry's verifier accepted it, or an encrypted entry decrypted
    /// with it and passed its check.
    pub checked: bool,
}

impl SessionPassword {
    pub fn share(&self) -> Self {
        Self {
            password: self.password.share(),
            checked: self.checked,
        }
    }
}

/// What a complete read of an entry's data found.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Plain {
    pub size: u64,
    /// The CRC-32 of the plain data, which an AE-2 entry does not record.
    pub crc32: u32,
}

/// One entry to read, whose local header was checked against its directory
/// record.
pub(super) struct Access<'a> {
    pub record: &'a ProviderRecord,
    pub id: EntryId,
    pub password: Option<SessionPassword>,
    pub memory: DecoderMemory,
    pub cancel: &'a CancellationToken,
}

/// Why a read stopped.
enum Stop {
    /// The source, a limit, Cancel or the sink stopped it, or the kind is
    /// already known.
    Typed(ArchiveError),
    /// The data is not what the entry declares. With ZipCrypto a wrong
    /// password does that too.
    Data(String),
}

impl From<ArchiveError> for Stop {
    fn from(error: ArchiveError) -> Self {
        Self::Typed(error)
    }
}

/// Reads for a decoder, and keeps why the source failed: a decoder reports
/// only that it did.
struct Source<'a> {
    inner: &'a mut dyn Read,
    failure: Option<Stop>,
}

impl Read for Source<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.inner.read(buffer).map_err(|error| {
            let kind = error.kind();
            self.failure.get_or_insert_with(|| read_stop(error));
            kind.into()
        })
    }
}

/// An error of the source's own is typed, or the system's. Any other is the
/// decryption refusing the data, as its authentication code does.
fn read_stop(error: io::Error) -> Stop {
    let typed = error
        .get_ref()
        .is_some_and(|inner| inner.is::<ArchiveError>());
    if typed || error.raw_os_error().is_some() {
        return Stop::Typed(error.into());
    }
    match error.kind() {
        io::ErrorKind::InvalidData | io::ErrorKind::InvalidInput => Stop::Data(
            "its authentication code does not match: the encrypted data is damaged or was changed"
                .into(),
        ),
        _ => Stop::Typed(error.into()),
    }
}

/// Where decoded data goes: counted, checked against the declared size, and
/// added to the CRC-32.
struct Sink<'a> {
    take: &'a mut dyn FnMut(&[u8]) -> Result<(), ArchiveError>,
    size: u64,
    declared: u64,
    /// `None` while the zip crate compares the CRC-32 itself.
    crc32: Option<crc32fast::Hasher>,
    failure: Option<Stop>,
}

impl Sink<'_> {
    fn put(&mut self, bytes: &[u8]) -> Result<(), Stop> {
        let size = self.size.saturating_add(bytes.len() as u64);
        if size > self.declared {
            return Err(Stop::Data(
                "its data is longer than the declared entry size".into(),
            ));
        }
        (self.take)(bytes)?;
        if let Some(crc32) = &mut self.crc32 {
            crc32.update(bytes);
        }
        self.size = size;
        Ok(())
    }

    /// Copy what `decoder` gives. With `lookahead`, one byte past the
    /// declared size is asked for, which tells its end from longer data.
    fn fill(&mut self, decoder: &mut dyn Read, lookahead: bool) -> Result<(), DecodeError> {
        let mut chunk = [0; CHUNK];
        loop {
            let room = (self.declared - self.size).saturating_add(u64::from(lookahead));
            let wanted = usize::try_from(room).map_or(CHUNK, |room| room.min(CHUNK));
            if wanted == 0 {
                return Ok(());
            }
            match decoder.read(&mut chunk[..wanted]) {
                Ok(0) => return Ok(()),
                Ok(count) => self.put(&chunk[..count]).map_err(DecodeError::Stop)?,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(DecodeError::Read(error)),
            }
        }
    }
}

impl Write for Sink<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self.put(bytes) {
            Ok(()) => Ok(bytes.len()),
            Err(stop) => {
                self.failure = Some(stop);
                Err(io::Error::other("the sink stopped"))
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

enum DecodeError {
    Stop(Stop),
    /// The decoder failed, or its source did.
    Read(io::Error),
}

impl From<Stop> for DecodeError {
    fn from(stop: Stop) -> Self {
        Self::Stop(stop)
    }
}

impl From<ArchiveError> for DecodeError {
    fn from(error: ArchiveError) -> Self {
        Self::Stop(Stop::Typed(error))
    }
}

impl Access<'_> {
    /// Decode the entry's data into `take`. The entry's kind and method were
    /// checked ([`super::stream::check_streamable`]).
    pub fn read(
        &self,
        reader: &mut BudgetReader,
        take: &mut dyn FnMut(&[u8]) -> Result<(), ArchiveError>,
    ) -> Result<Plain, ArchiveError> {
        let record = self.record;
        let by_crate =
            record.encryption == Encryption::None && matches!(record.raw.method(), 0 | 8);
        let mut sink = Sink {
            take,
            size: 0,
            declared: record.raw.size,
            crc32: (!by_crate).then(crc32fast::Hasher::new),
            failure: None,
        };
        let mut crc32 = record.raw.crc32();
        if by_crate {
            #[cfg(arcforge_variant = "unpacker-free")]
            let mut file =
                super::entry_data::EntryData::open(record, reader, record.local.data_start)?;
            #[cfg(not(arcforge_variant = "unpacker-free"))]
            // The crate decodes these and compares the CRC-32. Borrowed
            // metadata keeps it from reading a failed or canceled entry's
            // remaining data when the reader is dropped.
            let mut file = record
                .metadata
                .as_ref()
                .with_reader(reader, ZipReadOptions::new())?;
            sink.fill(&mut file, true).map_err(|error| match error {
                DecodeError::Stop(Stop::Typed(error)) => error,
                DecodeError::Stop(Stop::Data(reason)) => self.damaged(&reason),
                DecodeError::Read(error) => super::payload_read_error(error),
            })?;
        } else {
            self.with_compressed(reader, &mut |compressed| {
                self.decode(compressed, &mut sink)?;
                if sink.size != sink.declared {
                    return Err(short());
                }
                // A decoder can stop before the entry's data ends, which for
                // AES is where the authentication code is checked.
                io::copy(compressed, &mut io::sink()).map_err(|error| stop(compressed, error))?;
                if let Some(found) = sink.crc32.take() {
                    crc32 = found.finalize();
                }
                if record.records_crc32() && crc32 != record.raw.crc32() {
                    return Err(Stop::Data("its CRC-32 does not match".into()));
                }
                Ok(())
            })?;
        }
        if sink.size != sink.declared {
            return Err(self.failed(short()));
        }
        Ok(Plain {
            size: sink.size,
            crc32,
        })
    }

    /// Give `body` the entry's compressed data, decrypted. A `body` that
    /// reads to the end has had AES data authenticated.
    fn with_compressed(
        &self,
        reader: &mut BudgetReader,
        body: &mut dyn FnMut(&mut Source<'_>) -> Result<(), Stop>,
    ) -> Result<(), ArchiveError> {
        let record = self.record;
        let start = record.local.data_start;
        if record.encryption == Encryption::None {
            reader.seek(SeekFrom::Start(start))?;
            let mut data = reader.take(record.raw.compressed_size);
            return body(&mut Source {
                inner: &mut data,
                failure: None,
            })
            .map_err(|stop| self.failed(stop));
        }
        #[cfg(arcforge_variant = "unpacker-free")]
        return Err(super::super::capabilities::not_in_this_build(
            "encrypted ZIP entries",
        ));
        #[cfg(not(arcforge_variant = "unpacker-free"))]
        {
            let Some(session) = &self.password else {
                return Err(ArchiveError::PasswordRequired {
                    entry_id: Some(self.id),
                });
            };
            let decryptor = Decryptor::new(&record.raw, record.encryption, start)?;
            let mut data =
                decryptor
                    .open(reader, &session.password)
                    .map_err(|error| match error {
                        DecryptError::WrongPassword => {
                            self.wrong_password(PasswordEvidence::CheckValue)
                        }
                        DecryptError::Other(error) => error,
                    })?;
            body(&mut Source {
                inner: &mut data,
                failure: None,
            })
            .map_err(|stop| self.failed(stop))
        }
    }

    /// Copy the entry's compressed data, decrypted and authenticated, to
    /// `take`. Nothing is decompressed, so the CRC-32 is not compared.
    pub fn copy_compressed(
        &self,
        reader: &mut BudgetReader,
        take: &mut dyn FnMut(&[u8]) -> Result<(), ArchiveError>,
    ) -> Result<u64, ArchiveError> {
        let mut copied = 0_u64;
        self.with_compressed(reader, &mut |compressed| {
            let mut chunk = [0; CHUNK];
            loop {
                let count = match compressed.read(&mut chunk) {
                    Ok(0) => return Ok(()),
                    Ok(count) => count,
                    Err(error) => return Err(stop(compressed, error)),
                };
                take(&chunk[..count])?;
                copied += count as u64;
            }
        })?;
        Ok(copied)
    }

    /// Whether the entry's own check takes the session's password, without
    /// reading its data: the 2-byte verifier of AES, or one byte of
    /// ZipCrypto, which a wrong password passes once in 256.
    pub fn check_password(&self, reader: &mut BudgetReader) -> Result<(), ArchiveError> {
        self.with_compressed(reader, &mut |_| Ok(()))
    }

    fn decode(&self, compressed: &mut Source<'_>, sink: &mut Sink<'_>) -> Result<(), Stop> {
        let method = self.record.method();
        let decoded = match method {
            0 => sink.fill(compressed, true),
            8 => {
                let buffered = BufReader::with_capacity(BUFFER, &mut *compressed);
                sink.fill(&mut flate2::bufread::DeflateDecoder::new(buffered), true)
            }
            #[cfg(not(arcforge_variant = "unpacker-free"))]
            9 => {
                let buffered = BufReader::with_capacity(BUFFER, &mut *compressed);
                let mut decoder = deflate64::Deflate64Decoder::with_buffer(buffered);
                sink.fill(&mut decoder, true)
            }
            #[cfg(not(arcforge_variant = "unpacker-free"))]
            14 => self.lzma(compressed, sink),
            #[cfg(not(arcforge_variant = "unpacker-free"))]
            98 => self.ppmd(compressed, sink),
            12 => return self.stream(StreamFormat::Bzip2, compressed, sink),
            93 => return self.stream(StreamFormat::Zstd, compressed, sink),
            95 => return self.stream(StreamFormat::Xz, compressed, sink),
            _ => return Err(Stop::Typed(super::unsupported_method(method))),
        };
        decoded.map_err(|error| match error {
            DecodeError::Stop(stop) => stop,
            DecodeError::Read(error) => stop(compressed, error),
        })
    }

    /// A method whose data is a stream format of its own.
    fn stream(
        &self,
        format: StreamFormat,
        compressed: &mut Source<'_>,
        sink: &mut Sink<'_>,
    ) -> Result<(), Stop> {
        // The source counts what is read and keeps the time, and the sink
        // the size.
        let budget = DecodeBudget {
            max_output: u64::MAX,
            output_limit: "entry output",
            max_input: u64::MAX,
            input_limit: "entry input",
            deadline: None,
            time_limit: "operation time budget",
            cancel: self.cancel,
            memory: self.memory,
            recorded_size: Some(self.record.raw.size),
        };
        let Err(failure) = decode(format, compressed, sink, &budget, &mut |_| {}) else {
            return Ok(());
        };
        if let Some(stop) = sink.failure.take().or_else(|| compressed.failure.take()) {
            return Err(stop);
        }
        Err(match failure {
            StreamFailure::Cancelled => Stop::Typed(ArchiveError::Cancelled),
            StreamFailure::Memory { needed, limit } => {
                Stop::Typed(ArchiveError::MemoryNeeded { needed, limit })
            }
            StreamFailure::Limit { limit } => Stop::Typed(ArchiveError::LimitExceeded(limit)),
            failure @ (StreamFailure::Unsupported { .. }
            | StreamFailure::NeedsDictionary { .. }) => {
                Stop::Typed(ArchiveError::Unsupported(failure.to_string()))
            }
            failure => Stop::Data(failure.to_string()),
        })
    }

    /// LZMA (APPNOTE 5.8.8): two version bytes, the size of the properties,
    /// the properties, and the raw data, which may end in a marker.
    #[cfg(not(arcforge_variant = "unpacker-free"))]
    fn lzma(&self, compressed: &mut Source<'_>, sink: &mut Sink<'_>) -> Result<(), DecodeError> {
        let mut header = [0; 9];
        compressed
            .read_exact(&mut header)
            .map_err(DecodeError::Read)?;
        if header[2..4] != [5, 0] || header[4] >= 9 * 5 * 5 {
            return Err(Stop::Data("its LZMA properties are not valid".into()).into());
        }
        let dictionary = u32::from_le_bytes([header[5], header[6], header[7], header[8]]);
        // No distance reaches back past the data, so its size bounds the
        // window.
        let window = u64::from(dictionary).min(sink.declared.max(4096));
        self.memory
            .check(lzma_memory(window, lzma_lc_lp(header[4])))?;
        let mut decoder = lzma_rust2::LzmaReader::new_with_props(
            &mut *compressed,
            sink.declared,
            header[4],
            u32::try_from(window).unwrap_or(u32::MAX),
            None,
        )
        .map_err(DecodeError::Read)?;
        decoder.set_relaxed_end_condition(false);
        sink.fill(&mut decoder, false)
    }

    /// PPMd version I, revision 1 (APPNOTE 5.10): two bytes of parameters,
    /// and the data, which may end in a marker.
    #[cfg(not(arcforge_variant = "unpacker-free"))]
    fn ppmd(&self, compressed: &mut Source<'_>, sink: &mut Sink<'_>) -> Result<(), DecodeError> {
        let mut header = [0; 2];
        compressed
            .read_exact(&mut header)
            .map_err(DecodeError::Read)?;
        let parameters = u16::from_le_bytes(header);
        let order = u32::from(parameters & 0x0f) + 1;
        let memory = (u32::from(parameters >> 4 & 0xff) + 1) << 20;
        self.memory.check(u64::from(memory) + PPMD_STATE)?;
        let invalid = || Stop::Data("its PPMd parameters are not valid".into());
        if order < ppmd_rust::PPMD8_MIN_ORDER || parameters >> 12 > 1 {
            return Err(invalid().into());
        }
        let buffered = BufReader::with_capacity(BUFFER, &mut *compressed);
        let decoder =
            ppmd_rust::Ppmd8Decoder::new(buffered, order, memory, (parameters >> 12).into());
        let mut decoder = match decoder {
            Ok(decoder) => decoder,
            Err(ppmd_rust::Error::IoError(error)) => return Err(DecodeError::Read(error)),
            Err(ppmd_rust::Error::MemoryAllocation) => {
                return Err(ArchiveError::MemoryNeeded {
                    needed: u64::from(memory) + PPMD_STATE,
                    limit: self.memory.refusal(u64::from(memory) + PPMD_STATE),
                }
                .into());
            }
            Err(_) => return Err(invalid().into()),
        };
        // Data without the end marker goes on past its end, so nothing is
        // asked for past the declared size.
        sink.fill(&mut decoder, false)
    }

    fn wrong_password(&self, evidence: PasswordEvidence) -> ArchiveError {
        ArchiveError::WrongPassword {
            entry_id: Some(self.id),
            evidence,
        }
    }

    fn damaged(&self, reason: &str) -> ArchiveError {
        ArchiveError::InvalidArchive(format!("entry {} is damaged: {reason}", self.id))
    }

    /// ZipCrypto has no check of its own, so data that does not decode is
    /// the password's fault or the data's. Once the password has opened
    /// another entry it is the data's.
    fn failed(&self, stop: Stop) -> ArchiveError {
        match stop {
            Stop::Typed(error) => error,
            Stop::Data(_)
                if self.record.encryption == Encryption::ZipCrypto
                    && self.password.as_ref().is_some_and(|kept| !kept.checked) =>
            {
                self.wrong_password(PasswordEvidence::Checksum)
            }
            Stop::Data(reason) => self.damaged(&reason),
        }
    }
}

fn short() -> Stop {
    Stop::Data("its data is shorter than the declared entry size".into())
}

/// Why a decoder failed: its source's reason when it has one.
fn stop(source: &mut Source<'_>, error: io::Error) -> Stop {
    if let Some(stop) = source.failure.take() {
        return stop;
    }
    if error.kind() == io::ErrorKind::OutOfMemory {
        return Stop::Typed(ArchiveError::LimitExceeded("decoder memory".into()));
    }
    Stop::Data(if error.kind() == io::ErrorKind::UnexpectedEof {
        "its compressed data ends too early".into()
    } else {
        format!("its compressed data is not valid ({error})")
    })
}
