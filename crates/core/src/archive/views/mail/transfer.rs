//! MIME transfer encodings decoded while a part is read (RFC 2045). The
//! same decoder counts a part's decoded size when the message is opened and
//! writes its bytes when the part is read, so the two always agree.

use super::super::index::Span;

/// A transfer encoding that changes the bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::archive::views) enum Encoding {
    Base64,
    QuotedPrintable,
    /// The `x-uuencode` that mail before MIME used, between a `begin` and
    /// an `end` line.
    Uuencode,
}

impl Encoding {
    pub fn name(self) -> &'static str {
        match self {
            Self::Base64 => "base64",
            Self::QuotedPrintable => "quoted-printable",
            Self::Uuencode => "x-uuencode",
        }
    }

    pub fn decoder(self) -> Decoder {
        match self {
            Self::Base64 => Decoder::Base64(Base64::default()),
            Self::QuotedPrintable => Decoder::QuotedPrintable(QuotedPrintable::default()),
            Self::Uuencode => Decoder::Uuencode(Uuencode::default()),
        }
    }
}

/// The encoded bytes of a part in the source, and what they decode to.
#[derive(Clone, Copy, Debug)]
pub(in crate::archive::views) struct Transfer {
    pub source: Span,
    pub encoding: Encoding,
    pub decoded: u64,
}

pub(in crate::archive::views) enum Decoder {
    Base64(Base64),
    QuotedPrintable(QuotedPrintable),
    Uuencode(Uuencode),
}

impl Decoder {
    /// Decode `input`, a piece of the part that follows the pieces given
    /// before, passing the decoded bytes to `out` as they are ready.
    pub fn feed(&mut self, input: &[u8], out: &mut dyn FnMut(&[u8])) {
        match self {
            Self::Base64(decoder) => decoder.feed(input, out),
            Self::QuotedPrintable(decoder) => decoder.feed(input, out),
            Self::Uuencode(decoder) => decoder.feed(input, out),
        }
    }

    /// Whether the part had what its encoding needs: for uuencode, a
    /// `begin` line.
    pub fn found(&self) -> bool {
        match self {
            Self::Uuencode(decoder) => decoder.state != Uu::Seeking,
            _ => true,
        }
    }

    /// Pass what is still held back at the end of the part.
    pub fn finish(&mut self, out: &mut dyn FnMut(&[u8])) {
        match self {
            Self::Base64(_) => {}
            Self::QuotedPrintable(decoder) => decoder.finish(out),
            Self::Uuencode(decoder) => decoder.finish(out),
        }
    }
}

/// Base64 that skips every character outside its alphabet, as RFC 2045
/// says, padding included. Bits left over at the end, fewer than eight, are
/// dropped.
#[derive(Default)]
pub(in crate::archive::views) struct Base64 {
    bits: u32,
    count: u32,
}

impl Base64 {
    fn feed(&mut self, input: &[u8], out: &mut dyn FnMut(&[u8])) {
        let mut buffer = [0_u8; 3072];
        let mut length = 0;
        for &byte in input {
            let value = match byte {
                b'A'..=b'Z' => byte - b'A',
                b'a'..=b'z' => byte - b'a' + 26,
                b'0'..=b'9' => byte - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => continue,
            };
            self.bits = (self.bits << 6) | u32::from(value);
            self.count += 6;
            if self.count >= 8 {
                self.count -= 8;
                buffer[length] = (self.bits >> self.count) as u8;
                self.bits &= (1 << self.count) - 1;
                length += 1;
                if length == buffer.len() {
                    out(&buffer);
                    length = 0;
                }
            }
        }
        if length != 0 {
            out(&buffer[..length]);
        }
    }
}

/// How many bytes of spaces and tabs before a line break are held back to
/// see whether they end the line. RFC 5322 lines have at most 998
/// characters; a longer run is data.
const MAX_TRAILING: usize = 998;

/// Quoted-printable as RFC 2045 decodes it: `=XX` is a byte, `=` at the
/// end of a line joins it to the next, and spaces and tabs at the end of a
/// line are dropped. An `=` that starts neither is kept, with what follows.
/// Line breaks are kept as the source has them.
#[derive(Default)]
pub(in crate::archive::views) struct QuotedPrintable {
    /// Bytes after an `=` that may still turn out to be a code or a soft
    /// break: up to two hex digits, or spaces and tabs and a CR.
    pending: Vec<u8>,
    escaped: bool,
    /// Spaces and tabs not yet known to end the line.
    blanks: Vec<u8>,
    /// A CR not yet known to start a line break.
    cr: bool,
}

impl QuotedPrintable {
    fn feed(&mut self, input: &[u8], out: &mut dyn FnMut(&[u8])) {
        let mut text = Vec::with_capacity(input.len().min(4096));
        let flush = |text: &mut Vec<u8>, out: &mut dyn FnMut(&[u8])| {
            if !text.is_empty() {
                out(text);
                text.clear();
            }
        };
        for &byte in input {
            if self.escaped {
                self.escape(byte, &mut text);
                if text.len() >= 4096 {
                    flush(&mut text, out);
                }
                continue;
            }
            self.plain(byte, &mut text);
            if text.len() >= 4096 {
                flush(&mut text, out);
            }
        }
        flush(&mut text, out);
    }

    /// One byte outside an escape.
    fn plain(&mut self, byte: u8, text: &mut Vec<u8>) {
        if self.cr {
            self.cr = false;
            if byte == b'\n' {
                // Spaces before a hard line break are padding.
                self.blanks.clear();
                text.extend_from_slice(b"\r\n");
                return;
            }
            self.release_blanks(text);
            text.push(b'\r');
        }
        match byte {
            b' ' | b'\t' => {
                if self.blanks.len() == MAX_TRAILING {
                    self.release_blanks(text);
                }
                self.blanks.push(byte);
            }
            b'\r' => self.cr = true,
            b'\n' => {
                self.blanks.clear();
                text.push(b'\n');
            }
            b'=' => {
                self.release_blanks(text);
                self.escaped = true;
            }
            _ => {
                self.release_blanks(text);
                text.push(byte);
            }
        }
    }

    /// One byte after an `=`.
    fn escape(&mut self, byte: u8, text: &mut Vec<u8>) {
        let hex = |byte: u8| (byte as char).to_digit(16);
        match self.pending.as_slice() {
            [] if hex(byte).is_some() => self.pending.push(byte),
            [first] if hex(*first).is_some() => {
                if let Some(low) = hex(byte) {
                    let high = hex(*first).unwrap_or(0);
                    text.push((high * 16 + low) as u8);
                    self.pending.clear();
                    self.escaped = false;
                } else {
                    // Not a code: keep the `=` and the digit, and read on.
                    text.push(b'=');
                    text.push(*first);
                    self.pending.clear();
                    self.escaped = false;
                    self.plain(byte, text);
                }
            }
            pending if pending.iter().all(|&b| b == b' ' || b == b'\t') => match byte {
                b' ' | b'\t' if pending.len() < MAX_TRAILING => self.pending.push(byte),
                b'\r' => self.pending.push(byte),
                b'\n' => {
                    // A soft line break, with padding before it.
                    self.pending.clear();
                    self.escaped = false;
                }
                _ => self.literal(byte, text),
            },
            [.., b'\r'] if byte == b'\n' => {
                self.pending.clear();
                self.escaped = false;
            }
            _ => self.literal(byte, text),
        }
    }

    /// An `=` that is neither a code nor a soft break: keep it and what was
    /// held after it, and read `byte` again as plain text.
    fn literal(&mut self, byte: u8, text: &mut Vec<u8>) {
        text.push(b'=');
        let held = std::mem::take(&mut self.pending);
        self.escaped = false;
        for held in held {
            self.plain(held, text);
        }
        self.plain(byte, text);
    }

    fn release_blanks(&mut self, text: &mut Vec<u8>) {
        text.append(&mut self.blanks);
    }

    fn finish(&mut self, out: &mut dyn FnMut(&[u8])) {
        let mut text = Vec::new();
        if self.escaped {
            let held = std::mem::take(&mut self.pending);
            self.escaped = false;
            // An `=` and spaces at the very end: a soft break before the
            // end of the part.
            if !held.iter().all(|&b| b == b' ' || b == b'\t' || b == b'\r') {
                text.push(b'=');
                for byte in held {
                    self.plain(byte, &mut text);
                }
            }
        }
        if self.cr {
            self.cr = false;
            self.release_blanks(&mut text);
            text.push(b'\r');
        }
        // Spaces at the end of the part end its last line.
        self.blanks.clear();
        if !text.is_empty() {
            out(&text);
        }
    }
}

/// The longest uuencoded line read; the rest of a longer line is ignored.
const MAX_UU_LINE: usize = 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Uu {
    #[default]
    Seeking,
    Data,
    Done,
}

/// Uuencode as Python's email package decodes it: lines before a `begin
/// MODE NAME` line are skipped, each line after it gives the number of
/// bytes its first character says, and an `end` line, or the end of the
/// part, ends it.
#[derive(Default)]
pub(in crate::archive::views) struct Uuencode {
    state: Uu,
    line: Vec<u8>,
}

impl Uuencode {
    fn feed(&mut self, input: &[u8], out: &mut dyn FnMut(&[u8])) {
        for &byte in input {
            if byte == b'\n' {
                self.line_end(out);
            } else if self.line.len() < MAX_UU_LINE {
                self.line.push(byte);
            }
        }
    }

    fn line_end(&mut self, out: &mut dyn FnMut(&[u8])) {
        let line = std::mem::take(&mut self.line);
        let line = line.strip_suffix(b"\r").unwrap_or(&line);
        match self.state {
            Uu::Seeking => {
                if let Some(rest) = line.strip_prefix(b"begin ") {
                    let mode = rest.split(|&b| b == b' ').next().unwrap_or_default();
                    if !mode.is_empty() && mode.iter().all(|b| (b'0'..=b'7').contains(b)) {
                        self.state = Uu::Data;
                    }
                }
            }
            Uu::Data => {
                let trimmed = line
                    .iter()
                    .rposition(|b| !b" \t\x0c".contains(b))
                    .map_or(&line[..0], |end| &line[..=end]);
                if trimmed == b"end" {
                    self.state = Uu::Done;
                    return;
                }
                let Some((&count, data)) = line.split_first() else {
                    return;
                };
                let value = |b: u8| u32::from(b.wrapping_sub(32) & 63);
                let count = value(count) as usize;
                let mut bytes = Vec::with_capacity(count + 2);
                for group in 0..count.div_ceil(3) {
                    let digit = |i: usize| data.get(group * 4 + i).map_or(0, |&b| value(b));
                    let bits = digit(0) << 18 | digit(1) << 12 | digit(2) << 6 | digit(3);
                    bytes.extend_from_slice(&[(bits >> 16) as u8, (bits >> 8) as u8, bits as u8]);
                }
                bytes.truncate(count);
                if !bytes.is_empty() {
                    out(&bytes);
                }
            }
            Uu::Done => {}
        }
    }

    fn finish(&mut self, out: &mut dyn FnMut(&[u8])) {
        if !self.line.is_empty() {
            self.line_end(out);
        }
    }
}

/// Base64 text decoded whole, for an encoded word in a header.
pub(super) fn decode_base64(input: &[u8]) -> Vec<u8> {
    let mut output = Vec::with_capacity(input.len() / 4 * 3);
    Base64::default().feed(input, &mut |bytes| output.extend_from_slice(bytes));
    output
}

/// `input` decoded whole, as [`Decoder`] writes it.
#[cfg(test)]
pub(in crate::archive::views) fn decode_all(encoding: Encoding, input: &[u8]) -> Vec<u8> {
    let mut decoder = encoding.decoder();
    let mut output = Vec::new();
    decoder.feed(input, &mut |bytes| output.extend_from_slice(bytes));
    decoder.finish(&mut |bytes| output.extend_from_slice(bytes));
    output
}

#[cfg(test)]
mod tests {
    use super::{Encoding, decode_all};

    #[test]
    fn base64_skips_what_is_outside_its_alphabet() {
        assert_eq!(decode_all(Encoding::Base64, b"aGVs\r\nbG8=\r\n"), b"hello");
        assert_eq!(decode_all(Encoding::Base64, b"aGVsbG8"), b"hello");
        assert_eq!(
            decode_all(Encoding::Base64, b"  a G V s * b G 8 = = "),
            b"hello"
        );
        assert_eq!(decode_all(Encoding::Base64, b""), b"");
        // One character more than whole bytes need is dropped.
        assert_eq!(decode_all(Encoding::Base64, b"aGVsbG8hI"), b"hello!");
    }

    #[test]
    fn uuencode_reads_between_begin_and_end() {
        let uu = |input: &[u8]| decode_all(Encoding::Uuencode, input);
        assert_eq!(uu(b"begin 644 a\n#86)C\n`\nend\n"), b"abc");
        assert_eq!(
            uu(b"junk\r\nbegin 600 x y\r\n%:&5L;&\\\r\n`\r\nend\r\nafter\r\n"),
            b"hello"
        );
        assert_eq!(uu(b"no begin line\n#86)C\n"), b"");
        let mut decoder = Encoding::Uuencode.decoder();
        assert!(!decoder.found());
        decoder.feed(b"begin 644 a\n", &mut |_| {});
        assert!(decoder.found());
    }

    #[test]
    fn quoted_printable_decodes_codes_soft_breaks_and_trailing_blanks() {
        let qp = |input: &[u8]| decode_all(Encoding::QuotedPrintable, input);
        assert_eq!(qp(b"caf=C3=A9\r\n"), "café\r\n".as_bytes());
        assert_eq!(qp(b"caf=c3=a9"), "café".as_bytes());
        assert_eq!(qp(b"long line=\r\ncontinued"), b"long linecontinued");
        assert_eq!(qp(b"long line=  \t\ncontinued"), b"long linecontinued");
        assert_eq!(qp(b"padded   \r\nnext \t\n"), b"padded\r\nnext\n");
        assert_eq!(qp(b"inner  spaces stay"), b"inner  spaces stay");
        // An `=` that starts no code is kept.
        assert_eq!(qp(b"a=zz b=4"), b"a=zz b=4");
        assert_eq!(qp(b"1+1=2\n"), b"1+1=2\n");
        assert_eq!(qp(b"x= y"), b"x= y");
        assert_eq!(qp(b"end="), b"end");
        assert_eq!(qp(b"lone\rcr"), b"lone\rcr");
        // Split anywhere, the bytes are the same.
        let input = b"caf=C3=A9 =\r\nnext  \r\n=3D=\n";
        let whole = qp(input);
        for split in 0..input.len() {
            let mut decoder = Encoding::QuotedPrintable.decoder();
            let mut output = Vec::new();
            decoder.feed(&input[..split], &mut |b| output.extend_from_slice(b));
            decoder.feed(&input[split..], &mut |b| output.extend_from_slice(b));
            decoder.finish(&mut |b| output.extend_from_slice(b));
            assert_eq!(output, whole, "split at {split}");
        }
    }
}
