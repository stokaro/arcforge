//! BinHex 4.0 (RFC 1741): a header, the data fork and the resource fork,
//! each with its CRC, as one stream. A run of one byte is `byte 90 count`,
//! and six bits are one character of text between two colons.
//!
//! Only the header is decoded on open. A fork is decoded from the text as it
//! is read. The place where the resource fork starts is known once the data
//! fork has been read, so reading both decodes the text once.
use super::super::index::{Index, Piece, Span, bad};
use super::{MacFile, be32, crc16, mac_roman, shown_name};
use crate::archive::derived::Output;
use crate::archive::source::ReadSource;
use crate::archive::{ArchiveError, StreamTotals};
use std::sync::{Arc, OnceLock};

pub(super) const CODEC: &str = "BinHex";
const MARKER: &[u8] = b"(This file must be converted with BinHex";
/// How far into a file the marker and the first colon may be: a message or a
/// note often stands before them.
const MAX_LEAD: u64 = 1 << 16;
const RUN: u8 = 0x90;
/// The most that a run marker and its count add is 254 bytes, and the two
/// take two and two thirds characters: just over 95 bytes for each one.
const MAX_BYTES_PER_CHARACTER: u64 = 96;
/// Decoded bytes sent on at a time.
const CHUNK: usize = 32768;

const SKIP: u8 = 0xfe;
const OUTSIDE: u8 = 0xff;
const VALUES: [u8; 256] = {
    let alphabet = b"!\"#$%&'()*+,-012345689@ABCDEFGHIJKLMNPQRSTUVXYZ[`abcdefhijklmpqr";
    let mut table = [OUTSIDE; 256];
    let mut index = 0;
    while index < alphabet.len() {
        table[alphabet[index] as usize] = index as u8;
        index += 1;
    }
    table[b'\r' as usize] = SKIP;
    table[b'\n' as usize] = SKIP;
    table[b'\t' as usize] = SKIP;
    table[b' ' as usize] = SKIP;
    table
};

/// Where the marker line starts in `text`, at the start of a line.
pub(super) fn marker(text: &[u8]) -> Option<usize> {
    text.windows(MARKER.len())
        .enumerate()
        .find(|&(at, part)| part == MARKER && (at == 0 || matches!(text[at - 1], b'\r' | b'\n')))
        .map(|(at, _)| at)
}

/// The first colon that starts a line of `text` from `from` on.
fn first_colon(text: &[u8], from: usize) -> Option<usize> {
    let mut line_start = from == 0;
    for (at, &byte) in text.iter().enumerate().skip(from) {
        match byte {
            b'\r' | b'\n' => line_start = true,
            b' ' | b'\t' => {}
            b':' if line_start => return Some(at),
            _ => line_start = false,
        }
    }
    None
}

/// The decoder between two bytes of the stream.
#[derive(Clone, Copy, Debug, Default)]
struct State {
    /// The next character, from the first colon on.
    at: u64,
    bits: u32,
    held: u32,
    last: u8,
    /// A run marker was read, and its count comes next.
    marked: bool,
    repeat: u8,
}

impl State {
    /// Decode `text` into `out` until it has `want` bytes or the text ends.
    fn decode(&mut self, text: &[u8], out: &mut Vec<u8>, want: usize) -> Result<(), ArchiveError> {
        let mut used = 0;
        while out.len() < want {
            if self.repeat > 0 {
                let count = usize::from(self.repeat).min(want - out.len());
                out.resize(out.len() + count, self.last);
                self.repeat -= count as u8;
                continue;
            }
            while self.held < 8 {
                let Some(&letter) = text.get(used) else {
                    self.at += used as u64;
                    return Ok(());
                };
                used += 1;
                match VALUES[usize::from(letter)] {
                    SKIP => {}
                    OUTSIDE if letter == b':' => return Err(ends_early()),
                    OUTSIDE => {
                        return Err(ArchiveError::InvalidArchive(format!(
                            "the BinHex text has a character that does not belong to it, 0x{letter:02X}"
                        )));
                    }
                    value => {
                        self.bits = (self.bits << 6) | u32::from(value);
                        self.held += 6;
                    }
                }
            }
            self.held -= 8;
            let byte = (self.bits >> self.held) as u8;
            self.bits &= (1 << self.held) - 1;
            if self.marked {
                self.marked = false;
                if byte == 0 {
                    // The marker itself as a byte of the file.
                    self.last = RUN;
                    out.push(RUN);
                } else {
                    // The byte is out once already.
                    self.repeat = byte - 1;
                }
            } else if byte == RUN {
                self.marked = true;
            } else {
                self.last = byte;
                out.push(byte);
            }
        }
        self.at += used as u64;
        Ok(())
    }
}

fn ends_early() -> ArchiveError {
    ArchiveError::InvalidArchive("the BinHex text ends before the file does".into())
}

/// The text and what its header says.
#[derive(Debug)]
struct Text {
    /// The characters after the first colon, up to the end of the source.
    span: Span,
    data: u64,
    resource: u64,
    first: State,
    /// The decoder at the start of the resource fork, once it was there.
    second: OnceLock<State>,
}

/// One fork of a BinHex file, decoded as it is read.
#[derive(Clone, Debug)]
pub(in crate::archive::views) struct Fork {
    text: Arc<Text>,
    resource: bool,
}

impl Fork {
    pub const CODEC: &str = CODEC;
    /// The buffers of one copy.
    pub const WORKSPACE: u64 = 2 * CHUNK as u64;

    pub fn len(&self) -> u64 {
        if self.resource {
            self.text.resource
        } else {
            self.text.data
        }
    }
    pub fn source(&self) -> Span {
        self.text.span
    }
    /// Bytes decoded before the fork starts.
    pub fn skipped(&self) -> u64 {
        if self.resource { self.text.data } else { 0 }
    }

    pub fn copy(
        &self,
        source: &dyn ReadSource,
        totals: &mut StreamTotals,
        out: &mut Output<'_>,
    ) -> Result<(), ArchiveError> {
        let text = &*self.text;
        let mut reader = Reader {
            source,
            text,
            state: text.first,
            input: vec![0; CHUNK],
            unused: 0..0,
            output: Vec::with_capacity(CHUNK),
        };
        if self.resource {
            if let Some(state) = text.second.get() {
                reader.state = *state;
            } else {
                // The data fork has its own check when it is read.
                reader.fork(text.data, totals, |bytes, totals| {
                    totals.bytes_discarded += bytes.len() as u64;
                    out.check()?;
                    out.send(&[], totals.bytes_discarded)
                })?;
                let _ = text.second.set(reader.state);
            }
            let intact = reader.fork(text.resource, totals, |bytes, totals| {
                out.check()?;
                out.send(bytes, totals.bytes_discarded)
            })?;
            return checked(intact, "resource fork");
        }
        let intact = reader.fork(text.data, totals, |bytes, totals| {
            out.check()?;
            out.send(bytes, totals.bytes_discarded)
        })?;
        let _ = text.second.set(reader.state);
        checked(intact, "data fork")
    }
}

fn checked(intact: bool, fork: &str) -> Result<(), ArchiveError> {
    if intact {
        Ok(())
    } else {
        Err(ArchiveError::InvalidArchive(format!(
            "the {fork} does not match its BinHex checksum"
        )))
    }
}

struct Reader<'a> {
    source: &'a dyn ReadSource,
    text: &'a Text,
    state: State,
    input: Vec<u8>,
    /// The part of `input` that is not decoded yet.
    unused: std::ops::Range<usize>,
    output: Vec<u8>,
}

impl Reader<'_> {
    /// Decode `want` bytes, at most [`CHUNK`], into the output buffer. Text
    /// can go on without a byte in it, so `send` gets an empty part after
    /// each read, to notice a cancel.
    fn fill(
        &mut self,
        want: usize,
        totals: &mut StreamTotals,
        send: &mut impl FnMut(&[u8], &mut StreamTotals) -> Result<(), ArchiveError>,
    ) -> Result<(), ArchiveError> {
        self.output.clear();
        let span = self.text.span;
        loop {
            let at = self.state.at;
            self.state
                .decode(&self.input[self.unused.clone()], &mut self.output, want)?;
            self.unused.start += (self.state.at - at) as usize;
            if self.output.len() == want {
                return Ok(());
            }
            let length = (span.len - self.state.at).min(self.input.len() as u64) as usize;
            if length == 0 {
                return Err(ends_early());
            }
            let count = self.source.read_counted(
                span.at + self.state.at,
                &mut self.input[..length],
                &mut totals.bytes_read,
            )?;
            if count == 0 {
                return Err(bad("short BinHex read"));
            }
            self.unused = 0..count;
            send(&[], totals)?;
        }
    }

    /// Pass the `length` bytes of a fork to `send`, then compare their
    /// checksum with the one stored after them.
    fn fork(
        &mut self,
        length: u64,
        totals: &mut StreamTotals,
        mut send: impl FnMut(&[u8], &mut StreamTotals) -> Result<(), ArchiveError>,
    ) -> Result<bool, ArchiveError> {
        let mut left = length;
        let mut crc = 0;
        while left > 0 {
            let want = left.min(CHUNK as u64) as usize;
            self.fill(want, totals, &mut send)?;
            crc = crc16(crc, &self.output);
            send(&self.output, totals)?;
            left -= want as u64;
        }
        self.fill(2, totals, &mut send)?;
        Ok(self.output[..] == crc.to_be_bytes())
    }
}

pub(super) fn read(ix: &mut Index<'_>, whole: Span) -> Result<MacFile, ArchiveError> {
    let lead = ix.read(whole.part(0, whole.len.min(MAX_LEAD))?)?;
    // A few old files have only the text. Their name says what they are.
    let from = marker(&lead).map_or(0, |at| {
        lead[at..]
            .iter()
            .position(|b| matches!(b, b'\r' | b'\n'))
            .map_or(lead.len(), |end| at + end)
    });
    let colon = first_colon(&lead, from)
        .ok_or_else(|| ArchiveError::InvalidArchive("no BinHex text was found".into()))?
        as u64
        + 1;
    let span = whole.part(colon, whole.len - colon)?;
    let mut state = State::default();
    let mut header = Vec::new();
    // The longest header is 85 bytes. Spaces and line ends stand between
    // its characters.
    let start = ix.read(span.part(0, span.len.min(4096))?)?;
    let mut decode = |header: &mut Vec<u8>, want: usize| {
        let at = state.at as usize;
        state.decode(&start[at..], header, want)?;
        if header.len() < want {
            return Err(ends_early());
        }
        Ok(())
    };
    decode(&mut header, 1)?;
    let name = usize::from(header[0]);
    // macOS writes no name when it has a character that Mac OS Roman lacks.
    if name > 63 {
        return Err(ArchiveError::InvalidArchive(
            "the BinHex header is damaged: its name has a wrong length".into(),
        ));
    }
    let end = name + 20;
    decode(&mut header, end + 2)?;
    if header[end..] != crc16(0, &header[..end]).to_be_bytes() {
        return Err(ArchiveError::InvalidArchive(
            "the BinHex header does not match its checksum".into(),
        ));
    }
    let fields = &header[name + 2..end];
    let (data, resource) = (be32(fields, 10), be32(fields, 14));
    if (data + resource) / MAX_BYTES_PER_CHARACTER > span.len {
        return Err(ends_early());
    }
    ix.fact("Envelope", "BinHex 4.0");
    ix.retain(size_of::<Text>() as u64)?;
    let text = Arc::new(Text {
        span,
        data,
        resource,
        first: state,
        second: OnceLock::new(),
    });
    let fork = |resource| {
        let fork = Fork {
            text: Arc::clone(&text),
            resource,
        };
        super::Fork {
            size: fork.len(),
            pieces: vec![Piece::BinHex(fork)],
        }
    };
    let raw_name = header[1..=name].to_vec();
    let mut finder_info = [0; 32];
    finder_info[..10].copy_from_slice(&fields[..10]);
    Ok(MacFile {
        name: Some(shown_name(mac_roman(&raw_name))),
        raw_name,
        finder_info,
        data: Some(fork(false)),
        resource: Some(fork(true)),
        ..MacFile::default()
    })
}

#[cfg(test)]
mod tests {
    use super::{State, first_colon, marker};

    fn decode(text: &[u8], want: usize, step: usize) -> Vec<u8> {
        let mut state = State::default();
        let mut out = Vec::new();
        for part in text.chunks(step) {
            state.decode(part, &mut out, want).unwrap();
        }
        out
    }

    /// The alphabet in this test comes from RFC 1741, not from the decoder.
    fn encode(bytes: &[u8]) -> Vec<u8> {
        let alphabet = b"!\"#$%&'()*+,-012345689@ABCDEFGHIJKLMNPQRSTUVXYZ[`abcdefhijklmpqr";
        let mut text = Vec::new();
        for group in bytes.chunks(3) {
            let bits = group
                .iter()
                .chain([0, 0].iter())
                .take(3)
                .fold(0u32, |bits, &b| bits << 8 | u32::from(b));
            for index in 0..=group.len() {
                text.push(alphabet[(bits >> (18 - 6 * index) & 63) as usize]);
            }
        }
        text
    }

    #[test]
    fn runs_and_the_run_marker_decode_wherever_the_text_is_cut() {
        let text = encode(&[7, 0x90, 5, 0x90, 0, 0x90, 3, 9, 0x90, 1, 8, 1]);
        let whole = [7, 7, 7, 7, 7, 0x90, 0x90, 0x90, 9, 8, 1];
        for step in 1..=text.len() {
            assert_eq!(decode(&text, whole.len(), step), whole, "{step}");
        }
        // A run can end one part and go on in the next.
        let mut state = State::default();
        let (mut first, mut second) = (Vec::new(), Vec::new());
        state.decode(&text, &mut first, 3).unwrap();
        let at = state.at as usize;
        state.decode(&text[at..], &mut second, 8).unwrap();
        assert_eq!([first, second].concat(), whole);
    }

    #[test]
    fn the_marker_and_the_text_start_a_line() {
        let text = b"Hi: see below\r\n(This file must be converted with BinHex 4.0)\r\n\r\n:abc";
        let at = marker(text).unwrap();
        assert_eq!(at, 15);
        assert_eq!(first_colon(text, at), Some(text.len() - 4));
        assert_eq!(
            marker(b"> (This file must be converted with BinHex 4.0)"),
            None
        );
        assert_eq!(first_colon(b" :abc", 0), Some(1));
        assert_eq!(first_colon(b"a:b\nc:d", 0), None);
    }
}
