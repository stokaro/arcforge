//! PR_RTF_COMPRESSED in a message attribute (MS-OXRTFCP sections 2.1 and 2.2).
//! Verify the stream before advertising a body. Keep its span, not the
//! uncompressed RTF, and run the same decoder again on export.
use super::super::index::{Index, Piece, Span, bad, le32};
use crate::archive::ArchiveError;
use crate::archive::derived::Output;
use crate::archive::source::ReadSource;

const WINDOW: usize = 4096;
// The protocol's initial dictionary, including the space before \froman
// and the CRLF after the color table.
const SEED: &[u8; 207] = b"{\\rtf1\\ansi\\mac\\deff0\\deftab720{\\fonttbl;}{\\f0\\fnil \
    \\froman \\fswiss \\fmodern \\fscript \\fdecor MS Sans SerifSymbolArialTimes New Roman\
    Courier{\\colortbl\\red0\\green0\\blue0\r\n\\par \\pard\\plain\\f0\\fs20\\b\\i\\u\\tab\\tx";

#[derive(Debug)]
pub(in crate::archive::views) struct RichText {
    pub source: Span,
    pub decoded: u64,
    checksum: u32,
}

pub(super) fn inspect(ix: &mut Index<'_>, value: Span) -> Result<Piece, ArchiveError> {
    if value.len < 16 {
        return Err(bad("short RTF header"));
    }
    let header = ix.read(value.part(0, 16)?)?;
    if le32(&header, 0) != value.len - 4 {
        return Err(bad("RTF compressed size mismatch"));
    }
    let source = value.part(16, value.len - 16)?;
    let decoded = le32(&header, 4);
    match &header[8..12] {
        // The CRC field of an uncompressed stream is explicitly ignored.
        b"MELA" if decoded == source.len => return Ok(Piece::Source(source)),
        b"MELA" => return Err(bad("stored RTF size mismatch")),
        b"LZFu" => {}
        _ => return Err(bad("unknown RTF compression type")),
    }
    let body = RichText {
        source,
        decoded,
        checksum: le32(&header, 12) as u32,
    };
    if decoded > ix.remaining_decode() {
        return Err(ArchiveError::LimitExceeded("decoded RTF bytes".into()));
    }
    ix.track_memory()?;
    ix.with_scratch(RichText::WORKSPACE, |ix| {
        let mut decoder = Decoder::new(&body);
        let mut at = source.at;
        while at < source.end() {
            let len = (source.end() - at).min(WINDOW as u64);
            let mut result = Ok(());
            let before = decoder.count;
            ix.visit_payload(Span { at, len }, |input| {
                result = decoder.feed(input, |_| Ok(()));
            })?;
            ix.decoded_metadata(decoder.count - before)?;
            result?;
            at += len;
        }
        decoder.finish()
    })?;
    Ok(Piece::RichText(body))
}

impl RichText {
    pub const WORKSPACE: u64 = size_of::<Decoder<'_>>() as u64;

    pub fn copy(
        &self,
        source: &dyn ReadSource,
        input: &mut [u8],
        read: &mut u64,
        discarded: u64,
        output: &mut Output<'_>,
    ) -> Result<(), ArchiveError> {
        let mut decoder = Decoder::new(self);
        let mut at = self.source.at;
        while at < self.source.end() {
            output.check()?;
            let len = (self.source.end() - at).min(input.len() as u64) as usize;
            let n = source.read_at(at, &mut input[..len])?;
            if n == 0 {
                return Err(bad("short RTF read"));
            }
            *read += source.stored_bytes(at, n as u64);
            decoder.feed(&input[..n], |bytes| output.send(bytes, discarded))?;
            at += n as u64;
        }
        decoder.finish()
    }
}

// Input boundaries can split a control group or the two bytes of a reference.
struct Decoder<'a> {
    body: &'a RichText,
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

impl<'a> Decoder<'a> {
    fn new(body: &'a RichText) -> Self {
        let mut dictionary = [0; WINDOW];
        dictionary[..SEED.len()].copy_from_slice(SEED);
        Self {
            body,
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

    fn emit(
        &mut self,
        byte: u8,
        send: &mut impl FnMut(&[u8]) -> Result<(), ArchiveError>,
    ) -> Result<(), ArchiveError> {
        if self.count >= self.body.decoded {
            return Err(bad("RTF data exceeds its declared size"));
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

    fn feed(
        &mut self,
        input: &[u8],
        mut send: impl FnMut(&[u8]) -> Result<(), ArchiveError>,
    ) -> Result<(), ArchiveError> {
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
                    return Err(bad("uninitialized RTF dictionary reference"));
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
                    if self.body.decoded == 0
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

    fn finish(self) -> Result<(), ArchiveError> {
        if !self.end {
            return Err(bad("missing RTF end reference"));
        }
        if self.count != self.body.decoded {
            return Err(bad("decoded RTF size mismatch"));
        }
        let checksum = !self.crc.finalize();
        if checksum != self.body.checksum {
            return Err(bad("RTF CRC mismatch"));
        }
        Ok(())
    }
}
