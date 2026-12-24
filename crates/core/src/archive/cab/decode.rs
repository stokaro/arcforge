//! A folder's data, decoded block by block as it is read.
//!
//! [`FolderReader`] is the stream of one folder of a [`CabinetSet`]: it
//! reads each block from the cabinets that store it, compares the block's
//! checksum when the cabinet records one, and decodes it. MSZIP, LZX and
//! Quantum blocks depend on the blocks before them, so a reader of a
//! compressed folder starts at the folder's start; one of a stored folder
//! starts at the block that holds the first byte wanted. MSI (#90) reads
//! the files of its cabinets through this stream, with no copy on disk.

use std::io::{self, Read};
use std::panic::{AssertUnwindSafe, catch_unwind};

use flate2::{Decompress, FlushDecompress, Status};

use super::super::ArchiveError;
use super::checksum::block_checksum;
use super::format::{BLOCK_SIZE, MAX_PACKED, Method};
use super::set::CabinetSet;

/// The most history an MSZIP block can refer to.
const MSZIP_HISTORY: usize = 32 * 1024;

/// An MSZIP decoder: each block is a deflate stream of its own after the
/// signature `CK`, which may refer to the 32 KiB decoded before it.
struct Mszip {
    inflate: Decompress,
    history: Vec<u8>,
    /// The history as one stored deflate block, to start each block with.
    primer: Vec<u8>,
}

impl Mszip {
    fn new() -> Self {
        Self {
            inflate: Decompress::new(false),
            history: Vec::with_capacity(MSZIP_HISTORY),
            primer: Vec::with_capacity(MSZIP_HISTORY + 5),
        }
    }

    fn decode(&mut self, data: &[u8], size: usize, output: &mut Vec<u8>) -> Result<(), String> {
        let Some(stream) = data.strip_prefix(b"CK") else {
            return Err("does not start with the MSZIP signature “CK”".into());
        };
        self.inflate.reset(false);
        if !self.history.is_empty() {
            // The decoder takes the history as a block it has decoded, not
            // the last of its stream, so the block's matches can reach it.
            let length = self.history.len() as u16;
            self.primer.clear();
            self.primer.push(0);
            self.primer.extend_from_slice(&length.to_le_bytes());
            self.primer.extend_from_slice(&(!length).to_le_bytes());
            self.primer.extend_from_slice(&self.history);
            output.clear();
            output.reserve(self.history.len());
            let primed = self
                .inflate
                .decompress_vec(&self.primer, output, FlushDecompress::Sync);
            if primed.is_err()
                || self.inflate.total_in() != self.primer.len() as u64
                || output.len() != self.history.len()
            {
                return Err("cannot take the history of the blocks before it".into());
            }
        }
        output.clear();
        // One byte more than the block declares shows a block that decodes
        // to more.
        output.reserve_exact(size + 1);
        let before = self.inflate.total_in();
        let status = self
            .inflate
            .decompress_vec(stream, output, FlushDecompress::Finish)
            .map_err(|error| format!("holds damaged deflate data: {error}"))?;
        let consumed = self.inflate.total_in() - before;
        match status {
            Status::StreamEnd if output.len() == size => {}
            Status::StreamEnd => {
                return Err(format!(
                    "decodes to {} bytes and declares {size}",
                    output.len()
                ));
            }
            _ if output.len() > size => {
                return Err(format!("decodes to more than the {size} bytes it declares"));
            }
            _ => {
                return Err(format!(
                    "ends after {consumed} of its {} bytes, before its deflate data does",
                    stream.len()
                ));
            }
        }
        if output.len() >= MSZIP_HISTORY {
            self.history.clear();
            self.history
                .extend_from_slice(&output[output.len() - MSZIP_HISTORY..]);
        } else {
            let excess = (self.history.len() + output.len()).saturating_sub(MSZIP_HISTORY);
            self.history.drain(..excess);
            self.history.extend_from_slice(output);
        }
        Ok(())
    }
}

enum Decoder {
    Stored,
    Mszip(Box<Mszip>),
    Lzx(Box<lzxd::Lzxd>),
    Quantum(Box<arcforge_quantum::Decoder>),
    /// A decoder that failed, which nothing can read on from.
    Failed(ArchiveError),
}

pub(in crate::archive) fn lzx_window(window: u8) -> Option<lzxd::WindowSize> {
    use lzxd::WindowSize;
    Some(match window {
        15 => WindowSize::KB32,
        16 => WindowSize::KB64,
        17 => WindowSize::KB128,
        18 => WindowSize::KB256,
        19 => WindowSize::KB512,
        20 => WindowSize::MB1,
        21 => WindowSize::MB2,
        _ => return None,
    })
}

/// The decoded data of one folder, read front to back.
pub(in crate::archive) struct FolderReader<'a> {
    set: &'a CabinetSet,
    folder: usize,
    decoder: Decoder,
    /// The next block to decode.
    next: usize,
    /// The current block, decoded, and how much of it has been read.
    output: Vec<u8>,
    used: usize,
    /// Where `output[used]` is in the folder's data.
    position: u64,
    stored: Vec<u8>,
    reserve: Vec<u8>,
    /// Bytes read from the cabinets.
    read: u64,
    /// Blocks decoded since the reader started, and those of them whose
    /// checksum was compared and matched.
    blocks: u64,
    checked: u64,
    control: Control<'a>,
}

/// What a reader calls before each block with the bytes it will have read
/// from the cabinets once it has read the block, to stop for a cancel or a
/// limit before it reads.
pub(in crate::archive) type Control<'a> = Box<dyn Fn(u64) -> Result<(), ArchiveError> + 'a>;

impl<'a> FolderReader<'a> {
    /// A reader of `folder` whose first byte is at or before `from`.
    pub(in crate::archive) fn new(
        set: &'a CabinetSet,
        folder: usize,
        from: u64,
        control: Control<'a>,
    ) -> Result<Self, ArchiveError> {
        let data = &set.folders[folder];
        if let Some(reason) = data.method.unsupported() {
            return Err(ArchiveError::Unsupported(reason));
        }
        if let Some(before) = &data.starts_before {
            return Err(ArchiveError::InvalidArchive(format!(
                "the folder starts in “{before}”, which is not open with this cabinet"
            )));
        }
        let decoder = match data.method {
            Method::Stored => Decoder::Stored,
            Method::Mszip => Decoder::Mszip(Box::new(Mszip::new())),
            Method::Lzx { window } => Decoder::Lzx(Box::new(lzxd::Lzxd::new(
                lzx_window(window).expect("an unsupported window is refused above"),
            ))),
            Method::Quantum { window, .. } => Decoder::Quantum(Box::new(
                arcforge_quantum::Decoder::new(window)
                    .expect("an unsupported window is refused above"),
            )),
            Method::Unknown(_) => unreachable!("an unsupported method is refused above"),
        };
        // Stored blocks do not depend on each other.
        let next = match decoder {
            Decoder::Stored => data
                .blocks
                .partition_point(|block| block.start + u64::from(block.size) <= from),
            _ => 0,
        };
        let position = data.blocks.get(next).map_or(data.size, |block| block.start);
        Ok(Self {
            set,
            folder,
            decoder,
            next,
            output: Vec::with_capacity(BLOCK_SIZE + 1),
            used: 0,
            position,
            stored: Vec::with_capacity(MAX_PACKED),
            reserve: Vec::new(),
            read: 0,
            blocks: 0,
            checked: 0,
            control,
        })
    }

    /// Where the next byte read is in the folder's data.
    pub(in crate::archive) fn position(&self) -> u64 {
        self.position
    }

    /// Bytes read from the cabinets so far.
    pub(in crate::archive) fn bytes_read(&self) -> u64 {
        self.read
    }

    /// Whether every block decoded so far had a checksum that matched.
    pub(in crate::archive) fn all_checked(&self) -> bool {
        self.blocks == self.checked
    }

    /// Read and check the stored data of block `index`.
    fn load(&mut self, index: usize) -> Result<(), ArchiveError> {
        let folder = &self.set.folders[self.folder];
        let block = folder.blocks[index];
        self.stored.clear();
        let mut all_checked = true;
        for piece in &folder.pieces[block.first..block.first + block.count] {
            let cabinet = &self.set.cabinets[piece.cabinet];
            let reserve = usize::from(cabinet.header.data_reserve);
            let data_at = piece.piece.at + 8 + reserve as u64;
            let start = self.stored.len();
            self.stored
                .resize(start + usize::from(piece.piece.packed), 0);
            cabinet
                .file
                .read_exact_at(data_at, &mut self.stored[start..])?;
            self.read += u64::from(piece.piece.packed);
            if piece.piece.checksum == 0 {
                all_checked = false;
                continue;
            }
            self.reserve.resize(reserve, 0);
            if reserve > 0 {
                cabinet
                    .file
                    .read_exact_at(piece.piece.at + 8, &mut self.reserve)?;
                self.read += reserve as u64;
            }
            let mut sizes = [0; 4];
            sizes[..2].copy_from_slice(&piece.piece.packed.to_le_bytes());
            sizes[2..].copy_from_slice(&piece.piece.size.to_le_bytes());
            let (without, with) = block_checksum(sizes, &self.reserve, &self.stored[start..]);
            if piece.piece.checksum != without && piece.piece.checksum != with {
                return Err(ArchiveError::InvalidArchive(format!(
                    "block {} of the folder, stored in “{}” at {}, does not match its checksum",
                    index + 1,
                    cabinet.name(),
                    piece.piece.at
                )));
            }
        }
        self.blocks += 1;
        if all_checked {
            self.checked += 1;
        }
        Ok(())
    }

    /// Decode the next block. `false` at the end of the folder's data.
    fn fill(&mut self) -> Result<bool, ArchiveError> {
        if let Decoder::Failed(error) = &self.decoder {
            return Err(error.clone());
        }
        let folder = &self.set.folders[self.folder];
        let Some(block) = folder.blocks.get(self.next).copied() else {
            return match &folder.end {
                Some(reason) => Err(ArchiveError::InvalidArchive(reason.clone())),
                None => Ok(false),
            };
        };
        let stored: u64 = folder.pieces[block.first..block.first + block.count]
            .iter()
            .map(|piece| {
                u64::from(piece.piece.packed)
                    + u64::from(self.set.cabinets[piece.cabinet].header.data_reserve)
            })
            .sum();
        (self.control)(self.read + stored)?;
        let index = self.next;
        let result = self
            .load(index)
            .and_then(|()| self.decode(index, usize::from(block.size)));
        if let Err(error) = result {
            if matches!(error, ArchiveError::InvalidArchive(_)) {
                self.decoder = Decoder::Failed(error.clone());
            }
            return Err(error);
        }
        self.position = block.start;
        self.used = 0;
        self.next += 1;
        Ok(true)
    }

    /// Decode block `index`, loaded into `stored`, into `output`.
    fn decode(&mut self, index: usize, size: usize) -> Result<(), ArchiveError> {
        let failed = |problem: String| {
            ArchiveError::InvalidArchive(format!("block {} of the folder {problem}", index + 1))
        };
        match &mut self.decoder {
            Decoder::Stored => {
                self.output.clear();
                self.output.extend_from_slice(&self.stored);
                Ok(())
            }
            Decoder::Mszip(mszip) => mszip
                .decode(&self.stored, size, &mut self.output)
                .map_err(failed),
            Decoder::Lzx(lzx) => {
                // lzxd can panic on damaged data; the decoder is then
                // dropped and the folder reads no further.
                let stored = &self.stored;
                let decoded = catch_unwind(AssertUnwindSafe(|| {
                    lzx.decompress_next(stored, size).map(<[u8]>::to_vec)
                }));
                match decoded {
                    Ok(Ok(decoded)) if decoded.len() == size => {
                        self.output = decoded;
                        Ok(())
                    }
                    Ok(Ok(decoded)) => Err(failed(format!(
                        "decodes to {} bytes and declares {size}",
                        decoded.len()
                    ))),
                    Ok(Err(error)) => Err(failed(format!("holds damaged LZX data: {error}"))),
                    Err(_) => Err(failed("holds damaged LZX data".into())),
                }
            }
            Decoder::Quantum(quantum) => quantum
                .decode_frame(&self.stored, size, &mut self.output)
                .map_err(|error| failed(format!("holds damaged Quantum data: {error}"))),
            Decoder::Failed(error) => Err(error.clone()),
        }
    }

    /// The decoded bytes not read yet, decoding the next block when they
    /// are used up. Empty at the end of the folder.
    fn available(&mut self) -> Result<&[u8], ArchiveError> {
        while self.used == self.output.len() {
            if !self.fill()? {
                return Ok(&[]);
            }
        }
        Ok(&self.output[self.used..])
    }

    fn consume(&mut self, count: usize) {
        self.used += count;
        self.position += count as u64;
    }

    /// Decode up to `to` and drop what is before it, calling `passed`
    /// with the position after each block.
    pub(in crate::archive) fn skip_to(
        &mut self,
        to: u64,
        passed: &mut dyn FnMut(u64),
    ) -> Result<(), ArchiveError> {
        while self.position < to {
            let left = to - self.position;
            let available = self.available()?.len();
            if available == 0 {
                return Err(ArchiveError::InvalidArchive(format!(
                    "the folder's data ends at {}, before byte {to}",
                    self.position
                )));
            }
            self.consume(available.min(usize::try_from(left).unwrap_or(usize::MAX)));
            passed(self.position);
        }
        Ok(())
    }

    /// Pass the next `size` bytes to `sink`.
    pub(in crate::archive) fn copy(
        &mut self,
        size: u64,
        sink: &mut dyn FnMut(&[u8]) -> Result<(), ArchiveError>,
    ) -> Result<u64, ArchiveError> {
        let mut left = size;
        while left > 0 {
            let available = self.available()?;
            if available.is_empty() {
                return Err(ArchiveError::InvalidArchive(format!(
                    "the folder's data ends {left} bytes before the end of the file"
                )));
            }
            let count = available
                .len()
                .min(usize::try_from(left).unwrap_or(usize::MAX));
            sink(&available[..count])?;
            self.consume(count);
            left -= count as u64;
        }
        Ok(size)
    }
}

impl Read for FolderReader<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let available = self.available().map_err(io::Error::other)?;
        let count = available.len().min(buffer.len());
        buffer[..count].copy_from_slice(&available[..count]);
        self.consume(count);
        Ok(count)
    }
}
