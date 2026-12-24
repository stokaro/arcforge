//! Compressed RTF of Outlook ([MS-OXRTFCP]), which `winmail.dat`, PST and OST
//! files have. The decoder gets its input in pieces of any size and keeps
//! 4 KiB of what it wrote.

/// The bytes before the compressed data.
pub(in crate::archive) const HEADER: usize = 16;

const WINDOW: usize = 4096;
// The protocol's initial dictionary, including the space before \froman
// and the CRLF after the color table.
const SEED: &[u8; 207] = b"{\\rtf1\\ansi\\mac\\deff0\\deftab720{\\fonttbl;}{\\f0\\fnil \
    \\froman \\fswiss \\fmodern \\fscript \\fdecor MS Sans SerifSymbolArialTimes New Roman\
    Courier{\\colortbl\\red0\\green0\\blue0\r\n\\par \\pard\\plain\\f0\\fs20\\b\\i\\u\\tab\\tx";

/// Why a stream cannot be read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::archive) struct Damage(pub &'static str);

/// What the header of a stream says.
#[derive(Clone, Copy, Debug)]
pub(in crate::archive) struct Stream {
    /// Whether the RTF is compressed, and not only stored.
    pub packed: bool,
    /// The size of the RTF.
    pub size: u64,
    checksum: u32,
}

impl Stream {
    /// `length` is the size of the stream with its header.
    pub fn parse(header: &[u8], length: u64) -> Result<Self, Damage> {
        let Some(header) = header.first_chunk::<HEADER>() else {
            return Err(Damage("short RTF header"));
        };
        let number = |at: usize| {
            u32::from_le_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]])
        };
        if u64::from(number(0)) + 4 != length {
            return Err(Damage("RTF compressed size mismatch"));
        }
        let mut size = u64::from(number(4));
        let packed = match &header[8..12] {
            // The CRC field of an uncompressed stream is explicitly ignored.
            b"MELA" if size == length - HEADER as u64 => false,
            // Some writers put the first size here again. It counts 12 bytes
            // of the header too, and all of the RTF is there.
            b"MELA" if size == length - 4 => {
                size = length - HEADER as u64;
                false
            }
            b"MELA" => return Err(Damage("stored RTF size mismatch")),
            b"LZFu" => true,
            _ => return Err(Damage("unknown RTF compression type")),
        };
        Ok(Self {
            packed,
            size,
            checksum: number(12),
        })
    }
}

/// Input boundaries can split a control group or the two bytes of a reference.
pub(in crate::archive) struct Decoder {
    stream: Stream,
    crc: crc32fast::Hasher,
    dictionary: [u8; WINDOW],
    next: usize,
    flags: u16,
    first: Option<u8>,
    end: bool,
    count: u64,
    pending: [u8; WINDOW],
    used: usize,
}

impl Decoder {
    pub fn new(stream: Stream) -> Self {
        let mut dictionary = [0; WINDOW];
        dictionary[..SEED.len()].copy_from_slice(SEED);
        Self {
            stream,
            // MS-OXRTFCP uses the CRC-32 recurrence with no initial or final XOR.
            crc: crc32fast::Hasher::new_with_initial(u32::MAX),
            dictionary,
            next: SEED.len(),
            flags: 1,
            first: None,
            end: false,
            count: 0,
            pending: [0; WINDOW],
            used: 0,
        }
    }

    /// The bytes of RTF so far.
    pub fn count(&self) -> u64 {
        self.count
    }

    fn emit<E: From<Damage>>(
        &mut self,
        byte: u8,
        send: &mut impl FnMut(&[u8]) -> Result<(), E>,
    ) -> Result<(), E> {
        if self.count >= self.stream.size {
            return Err(Damage("RTF data exceeds its declared size").into());
        }
        self.dictionary[self.next] = byte;
        self.next = (self.next + 1) % WINDOW;
        self.count += 1;
        self.pending[self.used] = byte;
        self.used += 1;
        if self.used == self.pending.len() {
            send(&self.pending)?;
            self.used = 0;
        }
        Ok(())
    }

    /// Give the RTF in the next bytes after the header to `send`.
    pub fn feed<E: From<Damage>>(
        &mut self,
        input: &[u8],
        mut send: impl FnMut(&[u8]) -> Result<(), E>,
    ) -> Result<(), E> {
        if !self.stream.packed {
            self.count += input.len() as u64;
            return send(input);
        }
        // The CRC covers the entire contents field, including any padding
        // after the end reference.
        self.crc.update(input);
        for &byte in input {
            if self.end {
                break;
            }
            if let Some(first) = self.first.take() {
                let reference = u16::from_be_bytes([first, byte]);
                let mut from = usize::from(reference >> 4);
                if from == self.next {
                    self.end = true;
                    continue;
                }
                if from as u64 >= SEED.len() as u64 + self.count {
                    return Err(Damage("uninitialized RTF dictionary reference").into());
                }
                // Read back each byte after writing the previous one. The
                // source and destination may overlap or wrap independently.
                for _ in 0..(reference & 15) + 2 {
                    self.emit(self.dictionary[from], &mut send)?;
                    from = (from + 1) % WINDOW;
                }
            } else if self.flags == 1 {
                self.flags = 0x100 | u16::from(byte);
            } else {
                if self.flags & 1 == 0 {
                    // MS-OXRTFCP 2.3.3.2 also encodes an empty body as
                    // 02 00 0D 00. That null moves only the end reference.
                    if self.stream.size == 0
                        && self.next == SEED.len()
                        && self.flags == 0x102
                        && byte == 0
                    {
                        self.next += 1;
                    } else {
                        self.emit(byte, &mut send)?;
                    }
                } else {
                    self.first = Some(byte);
                }
                self.flags >>= 1;
            }
        }
        if self.used != 0 {
            send(&self.pending[..self.used])?;
            self.used = 0;
        }
        Ok(())
    }

    /// Whether all of the stream was there.
    pub fn finish(self) -> Result<(), Damage> {
        if self.stream.packed && !self.end {
            return Err(Damage("missing RTF end reference"));
        }
        if self.count != self.stream.size {
            return Err(Damage("decoded RTF size mismatch"));
        }
        if self.stream.packed && !self.crc.finalize() != self.stream.checksum {
            return Err(Damage("RTF CRC mismatch"));
        }
        Ok(())
    }
}
