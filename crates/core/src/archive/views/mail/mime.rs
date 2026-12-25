//! One pass over the lines of a message or mailbox that finds each MIME
//! entity (RFC 2045, RFC 2046): its header, and either its parts, the
//! message it holds or the span of its body with the size that body
//! decodes to. Bodies stay in the source; only headers are kept.

use super::super::index::{Index, Span};
use super::header::{Headers, parameters};
use super::transfer::Encoding;
use crate::archive::ArchiveError;

/// The bytes read from the source at a time, and the longest line part
/// handled as one.
const CHUNK: usize = 64 * 1024;
/// How deep multiparts and attached messages nest before the rest is kept
/// as one part.
pub(super) const MAX_DEPTH: usize = 32;

/// The lines of a span of the source, read a chunk at a time. A line
/// longer than a chunk comes in several segments.
pub(super) struct Lines {
    end: u64,
    base: u64,
    buf: Vec<u8>,
    pos: usize,
    line_start: bool,
    last: Option<(usize, bool)>,
}

/// A line, or part of a long one, of a [`Lines`].
#[derive(Clone, Copy, Debug)]
pub(super) struct Segment {
    pub at: u64,
    start: usize,
    pub len: usize,
    /// The bytes of the line break after it: 0, 1 (LF) or 2 (CR LF).
    pub term: usize,
    /// Whether the segment starts a line.
    pub first: bool,
    /// Whether the segment ends its line.
    pub ends: bool,
}

impl Segment {
    fn whole(&self) -> bool {
        self.first && self.ends
    }
}

impl Lines {
    pub fn new(span: Span) -> Self {
        Self {
            end: span.end(),
            base: span.at,
            buf: Vec::new(),
            pos: 0,
            line_start: true,
            last: None,
        }
    }

    pub fn position(&self) -> u64 {
        self.base + self.pos as u64
    }

    fn loaded(&self) -> u64 {
        self.base + self.buf.len() as u64
    }

    pub fn next(&mut self, ix: &mut Index<'_>) -> Result<Option<Segment>, ArchiveError> {
        loop {
            let avail = &self.buf[self.pos..];
            let first = self.line_start;
            let at = self.position();
            if let Some(nl) = avail.iter().position(|&b| b == b'\n') {
                let term = if nl > 0 && avail[nl - 1] == b'\r' {
                    2
                } else {
                    1
                };
                let segment = Segment {
                    at,
                    start: self.pos,
                    len: nl + 1 - term,
                    term,
                    first,
                    ends: true,
                };
                self.last = Some((self.pos, first));
                self.pos += nl + 1;
                self.line_start = true;
                return Ok(Some(segment));
            }
            if self.loaded() >= self.end {
                if avail.is_empty() {
                    return Ok(None);
                }
                let segment = Segment {
                    at,
                    start: self.pos,
                    len: avail.len(),
                    term: 0,
                    first,
                    ends: true,
                };
                self.last = Some((self.pos, first));
                self.pos = self.buf.len();
                self.line_start = true;
                return Ok(Some(segment));
            }
            if avail.len() >= CHUNK {
                // Never part a CR from the LF after it.
                let len = if avail[CHUNK - 1] == b'\r' {
                    CHUNK - 1
                } else {
                    CHUNK
                };
                let segment = Segment {
                    at,
                    start: self.pos,
                    len,
                    term: 0,
                    first,
                    ends: false,
                };
                self.last = Some((self.pos, first));
                self.pos += len;
                self.line_start = false;
                return Ok(Some(segment));
            }
            self.buf.drain(..self.pos);
            self.base += self.pos as u64;
            self.pos = 0;
            self.last = None;
            let at = self.loaded();
            let len = (self.end - at).min(CHUNK as u64);
            let buf = &mut self.buf;
            ix.visit_payload(Span { at, len }, |bytes| buf.extend_from_slice(bytes))?;
        }
    }

    /// Read the last segment again.
    fn unread(&mut self) {
        if let Some((pos, first)) = self.last.take() {
            self.pos = pos;
            self.line_start = first;
        }
    }

    pub fn bytes(&self, segment: &Segment) -> &[u8] {
        &self.buf[segment.start..segment.start + segment.len]
    }

    fn terminator(&self, segment: &Segment) -> &[u8] {
        let start = segment.start + segment.len;
        &self.buf[start..start + segment.term]
    }
}

/// What ends a body: a boundary of an enclosing multipart, or the next
/// message of a mailbox.
#[derive(Debug)]
pub(super) enum Stop {
    Boundary(Vec<u8>),
    From,
}

/// How an entity ended.
#[derive(Debug)]
pub(super) enum End {
    /// The delimiter line of `stops[stop]`, the closing one when `close`,
    /// whose text ends at `line_end`.
    Delimiter {
        stop: usize,
        close: bool,
        line_end: u64,
    },
    /// The `From ` line of the next message in a mailbox.
    From {
        line: Vec<u8>,
    },
    Eof,
}

#[derive(Debug)]
pub(super) struct Entity {
    pub start: u64,
    /// Where its content ends: the end of its body, of its last part or
    /// of the message it holds, before the line break of a delimiter.
    pub end: u64,
    pub headers: Headers,
    pub content: Content,
    /// What was wrong with it, for its details.
    pub problems: Vec<String>,
    /// Whether the text ended before the last delimiter of a multipart.
    pub cut: bool,
}

#[derive(Debug)]
pub(super) enum Content {
    Leaf {
        body: Span,
        encoding: Option<Encoding>,
        decoded: u64,
    },
    Multipart {
        parts: Vec<Entity>,
    },
    /// A `message/rfc822` part: its body is the message.
    Message {
        body: Span,
        inner: Box<Entity>,
    },
}

/// The type of an entity, `text/plain` or, in a digest, `message/rfc822`
/// when its header names none (RFC 2046 5.1.5).
pub(super) fn media_type(headers: &Headers, digest: bool) -> String {
    let value = headers
        .get("content-type")
        .map(|field| parameters(field).value)
        .unwrap_or_default();
    if value.contains('/') {
        value
    } else if digest {
        "message/rfc822".into()
    } else {
        "text/plain".into()
    }
}

/// The transfer encoding an entity's header names, in lower case, or an
/// empty string.
pub(super) fn transfer_name(headers: &Headers) -> String {
    headers
        .get("content-transfer-encoding")
        .map(|value| String::from_utf8_lossy(value).trim().to_ascii_lowercase())
        .unwrap_or_default()
}

pub(super) struct Parser<'p, 'a> {
    pub ix: &'p mut Index<'a>,
    pub lines: Lines,
    /// Whether the last whole line was empty, for a mailbox's `From `.
    prev_blank: bool,
    /// The entities found, to bound their number.
    pub count: u64,
    /// Where the last delimiter or `From ` line found starts.
    stop_at: u64,
}

impl<'p, 'a> Parser<'p, 'a> {
    pub fn new(ix: &'p mut Index<'a>, span: Span) -> Self {
        Self {
            ix,
            lines: Lines::new(span),
            prev_blank: true,
            count: 0,
            stop_at: 0,
        }
    }

    pub fn next(&mut self) -> Result<Option<Segment>, ArchiveError> {
        self.lines.next(self.ix)
    }

    fn stop(&self, line: &[u8], stops: &[Stop]) -> Option<(usize, bool)> {
        for (index, stop) in stops.iter().enumerate().rev() {
            match stop {
                Stop::Boundary(boundary) => {
                    let Some(rest) = line
                        .strip_prefix(b"--")
                        .and_then(|rest| rest.strip_prefix(boundary.as_slice()))
                    else {
                        continue;
                    };
                    let (close, rest) = match rest.strip_prefix(b"--") {
                        Some(rest) => (true, rest),
                        None => (false, rest),
                    };
                    if rest.iter().all(|&b| b == b' ' || b == b'\t') {
                        return Some((index, close));
                    }
                }
                Stop::From => {
                    if line.starts_with(b"From ") && (self.prev_blank || envelope_like(line)) {
                        return Some((index, false));
                    }
                }
            }
        }
        None
    }

    fn ended(&self, stops: &[Stop], stop: usize, close: bool, line: &[u8], at: u64) -> End {
        match stops[stop] {
            Stop::Boundary(_) => End::Delimiter {
                stop,
                close,
                line_end: at + line.len() as u64,
            },
            Stop::From => End::From {
                line: line.to_vec(),
            },
        }
    }

    /// Read a header block. Returns the header, where the body starts and,
    /// when a delimiter or the end came first, how the entity ended.
    fn header(&mut self, stops: &[Stop]) -> Result<(Headers, u64, Option<End>), ArchiveError> {
        let mut headers = Headers::default();
        let result = loop {
            let Some(segment) = self.next()? else {
                break (self.lines.position(), Some(End::Eof));
            };
            let line = self.lines.bytes(&segment);
            if !segment.whole() {
                // A field longer than a chunk is not a header field.
                self.lines.unread();
                break (segment.at, None);
            }
            if let Some((stop, close)) = self.stop(line, stops) {
                let end = self.ended(stops, stop, close, line, segment.at);
                self.stop_at = segment.at;
                break (segment.at, Some(end));
            }
            if line.is_empty() {
                self.prev_blank = true;
                break (segment.at + segment.term as u64, None);
            }
            let accepted = if line[0] == b' ' || line[0] == b'\t' {
                headers.continue_last(line)
            } else {
                headers.push(line)
            };
            if !accepted {
                // A line that is no field starts the body, as mail
                // readers take it.
                self.lines.unread();
                break (segment.at, None);
            }
            // The header is kept while the message is listed.
            self.ix.decoded_metadata(segment.len as u64 + 8)?;
            self.prev_blank = false;
        };
        Ok((headers, result.0, result.1))
    }

    /// Read a body from `start` to the next delimiter or the end, counting
    /// what it decodes to in `encoding`.
    fn body(
        &mut self,
        start: u64,
        stops: &[Stop],
        encoding: Option<Encoding>,
    ) -> Result<(Span, u64, End, bool), ArchiveError> {
        let mut decoder = encoding.map(Encoding::decoder);
        let mut decoded = 0_u64;
        let mut count = |bytes: &[u8]| decoded += bytes.len() as u64;
        // The line break after the last line, which belongs to the
        // delimiter if one follows.
        let mut held: Option<(u64, [u8; 2], usize)> = None;
        let mut end = start;
        let ended = loop {
            self.ix.check()?;
            let Some(segment) = self.lines.next(self.ix)? else {
                // In a mailbox, a blank line at the end separates the last
                // message from the next one a writer appends. In a
                // multipart that the input ends before it closes, the
                // last line break is the missing delimiter's, as Python's
                // email parser takes it.
                let separator = stops.iter().any(|s| match s {
                    Stop::From => self.prev_blank,
                    Stop::Boundary(_) => true,
                });
                if let Some((at, bytes, len)) = held.take().filter(|_| !separator) {
                    if let Some(decoder) = &mut decoder {
                        decoder.feed(&bytes[..len], &mut count);
                    }
                    end = at + len as u64;
                }
                break End::Eof;
            };
            let line = self.lines.bytes(&segment);
            if segment.whole()
                && let Some((stop, close)) = self.stop(line, stops)
            {
                self.stop_at = segment.at;
                break self.ended(stops, stop, close, line, segment.at);
            }
            if let Some((_, bytes, len)) = held.take()
                && let Some(decoder) = &mut decoder
            {
                decoder.feed(&bytes[..len], &mut count);
            }
            if let Some(decoder) = &mut decoder {
                decoder.feed(line, &mut count);
            }
            end = segment.at + segment.len as u64;
            if segment.term != 0 {
                let mut bytes = [0; 2];
                bytes[..segment.term].copy_from_slice(self.lines.terminator(&segment));
                held = Some((end, bytes, segment.term));
            }
            self.prev_blank = segment.whole() && line.is_empty();
        };
        if let Some(decoder) = &mut decoder {
            decoder.finish(&mut count);
        }
        let found = decoder.as_ref().is_none_or(|d| d.found());
        let span = Span {
            at: start,
            len: end - start,
        };
        if encoding.is_none() {
            decoded = span.len;
        }
        Ok((span, decoded, ended, found))
    }

    /// Read one entity that starts at `start`, the current position.
    pub fn entity(
        &mut self,
        start: u64,
        stops: &mut Vec<Stop>,
        digest: bool,
        depth: usize,
    ) -> Result<(Entity, End), ArchiveError> {
        self.count += 1;
        // Every part may become an entry, and each is kept until listed.
        self.ix.check_count(self.count)?;
        self.ix
            .decoded_metadata(std::mem::size_of::<Entity>() as u64)?;
        let (headers, body_start, ended) = self.header(stops)?;
        let mut problems = Vec::new();
        if let Some(end) = ended {
            let content = Content::Leaf {
                body: Span {
                    at: body_start,
                    len: 0,
                },
                encoding: None,
                decoded: 0,
            };
            return Ok((
                Entity {
                    start,
                    end: body_start,
                    headers,
                    content,
                    problems,
                    cut: false,
                },
                end,
            ));
        }
        let kind = media_type(&headers, digest);
        let transfer = transfer_name(&headers);
        let identity = matches!(transfer.as_str(), "" | "7bit" | "8bit" | "binary");
        let boundary = headers
            .get("content-type")
            .and_then(|field| parameters(field).get("boundary").map(str::to_owned))
            .filter(|b| !b.is_empty());
        if kind.starts_with("multipart/") {
            match (&boundary, depth < MAX_DEPTH) {
                (Some(boundary), true) => {
                    return self.multipart(start, headers, boundary, &kind, stops, depth);
                }
                (None, _) => problems.push("The multipart names no boundary.".into()),
                (_, false) => problems.push(format!(
                    "Parts nested deeper than {MAX_DEPTH} levels are kept as one part."
                )),
            }
        }
        if matches!(kind.as_str(), "message/rfc822" | "message/global") && identity {
            if depth < MAX_DEPTH {
                let (inner, end) = self.entity(body_start, stops, false, depth + 1)?;
                let body = Span {
                    at: body_start,
                    len: inner.end - body_start,
                };
                return Ok((
                    Entity {
                        start,
                        end: inner.end,
                        headers,
                        content: Content::Message {
                            body,
                            inner: Box::new(inner),
                        },
                        problems,
                        cut: false,
                    },
                    end,
                ));
            }
            problems.push(format!(
                "Messages nested deeper than {MAX_DEPTH} levels are kept as one part."
            ));
        }
        let mut encoding = match transfer.as_str() {
            "base64" => Some(Encoding::Base64),
            "quoted-printable" => Some(Encoding::QuotedPrintable),
            "x-uuencode" | "uuencode" | "x-uue" | "uue" => Some(Encoding::Uuencode),
            _ => None,
        };
        if encoding.is_none() && !identity {
            problems.push(format!(
                "The transfer encoding “{transfer}” is not decoded; the part is as stored."
            ));
        }
        let (body, mut decoded, end, found) = self.body(body_start, stops, encoding)?;
        if !found {
            problems.push(format!(
                "The part has no “begin” line for “{transfer}”; it is as stored."
            ));
            encoding = None;
            decoded = body.len;
        }
        Ok((
            Entity {
                start,
                end: body.end(),
                headers,
                content: Content::Leaf {
                    body,
                    encoding,
                    decoded,
                },
                problems,
                cut: false,
            },
            end,
        ))
    }

    fn multipart(
        &mut self,
        start: u64,
        headers: Headers,
        boundary: &str,
        kind: &str,
        stops: &mut Vec<Stop>,
        depth: usize,
    ) -> Result<(Entity, End), ArchiveError> {
        let mut problems = Vec::new();
        stops.push(Stop::Boundary(boundary.as_bytes().to_vec()));
        let own = stops.len() - 1;
        let position = self.lines.position();
        // The preamble.
        let (preamble, _, mut ended, _) = self.body(position, stops, None)?;
        let mut end = preamble.end();
        let mut parts = Vec::new();
        let mut cut = false;
        let digest = kind == "multipart/digest";
        let ended = loop {
            match ended {
                End::Delimiter {
                    stop,
                    close,
                    line_end,
                } if stop == own => {
                    if close {
                        stops.pop();
                        let position = self.lines.position();
                        let (epilogue, _, after, _) = self.body(position, stops, None)?;
                        // The line break after the closing delimiter is
                        // the next delimiter's when that follows at once.
                        end = if !matches!(after, End::Eof) && self.stop_at == position {
                            line_end
                        } else {
                            epilogue.end()
                        };
                        break after;
                    }
                    let position = self.lines.position();
                    let (part, next) = self.entity(position, stops, digest, depth + 1)?;
                    end = part.end;
                    parts.push(part);
                    ended = next;
                }
                other => {
                    stops.pop();
                    cut = matches!(other, End::Eof);
                    problems.push(if parts.is_empty() {
                        "the multipart has no parts".into()
                    } else {
                        "the multipart has no closing boundary".into()
                    });
                    break other;
                }
            }
        };
        if parts.is_empty() && problems.is_empty() {
            problems.push("the multipart has no parts".into());
        }
        Ok((
            Entity {
                start,
                end,
                headers,
                content: Content::Multipart { parts },
                problems,
                cut,
            },
            ended,
        ))
    }
}

/// A `From ` line in the form mailbox writers put before a message:
/// a sender and a weekday (`From someone Mon Jan  1 00:00:00 2024`).
pub(super) fn envelope_like(line: &[u8]) -> bool {
    let Some(rest) = line.strip_prefix(b"From ") else {
        return false;
    };
    let mut fields = rest.split(|&b| b == b' ').filter(|f| !f.is_empty());
    let (Some(_sender), Some(day)) = (fields.next(), fields.next()) else {
        return false;
    };
    let weekday = [&b"Mon"[..], b"Tue", b"Wed", b"Thu", b"Fri", b"Sat", b"Sun"].contains(&day);
    // And a time of day, `00:00` or `00:00:00`, among the fields after it.
    let time = fields.clone().any(|field| {
        field.len() >= 5
            && field[2] == b':'
            && field[..2].iter().all(u8::is_ascii_digit)
            && field[3..5].iter().all(u8::is_ascii_digit)
    });
    weekday && time
}

/// Whether `prefix` starts with a header block: field lines up to a blank
/// line or the end of the prefix, at least one of them a field only mail
/// has.
pub(super) fn looks_like_message(prefix: &[u8]) -> bool {
    const MAIL: &[&str] = &[
        "return-path",
        "received",
        "delivered-to",
        "mime-version",
        "message-id",
        "x-mozilla-status",
        "dkim-signature",
        "arc-seal",
        "x-unsent",
        "snapshot-content-location",
    ];
    const COMMON: &[&str] = &["from", "to", "date", "subject", "cc", "reply-to", "sender"];
    let mut lines = prefix.split(|&b| b == b'\n').peekable();
    let mut fields = 0;
    let mut mail = false;
    let mut common = 0;
    while let Some(line) = lines.next() {
        // The last piece may be cut by the end of the prefix.
        let complete = lines.peek().is_some();
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() {
            return complete && fields > 0 && (mail || common >= 2);
        }
        if line[0] == b' ' || line[0] == b'\t' {
            if fields == 0 {
                return false;
            }
            continue;
        }
        let Some(colon) = line.iter().position(|&b| b == b':') else {
            return !complete && fields >= 2 && (mail || common >= 2);
        };
        if !super::header::is_field_name(&line[..colon]) {
            return !complete && fields >= 2 && (mail || common >= 2);
        }
        let name = String::from_utf8_lossy(&line[..colon]).to_ascii_lowercase();
        mail |= MAIL.contains(&name.as_str());
        common += usize::from(COMMON.contains(&name.as_str()));
        fields += 1;
    }
    fields >= 2 && (mail || common >= 2)
}

/// Whether `prefix` starts like a mailbox: a `From ` line and a header
/// field after it.
pub(super) fn looks_like_mailbox(prefix: &[u8]) -> bool {
    let Some(rest) = prefix.strip_prefix(b"From ") else {
        return false;
    };
    let Some(nl) = rest.iter().position(|&b| b == b'\n') else {
        return false;
    };
    let envelope = rest[..nl].strip_suffix(b"\r").unwrap_or(&rest[..nl]);
    if envelope.is_empty() || envelope.iter().any(|&b| b < 0x20 && b != b'\t') {
        return false;
    }
    looks_like_message(&rest[nl + 1..])
}
