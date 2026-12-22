//! A bounded PDF object reader for the dictionaries along an EmbeddedFiles
//! name tree. No recovery search, stream decoding or document evaluation.
use super::{ArchiveError, Index, bad};
use std::collections::BTreeMap;

pub(super) type Dict = BTreeMap<String, Value>;
pub(super) type Reference = (u64, u64);
pub(super) enum Value {
    Number(u64),
    Reference(Reference),
    Name(String),
    String(Vec<u8>),
    Array(Vec<Value>),
    Dict(Dict),
    Other,
}

impl Value {
    pub fn dictionary(self) -> Result<Dict, ArchiveError> {
        if let Self::Dict(d) = self {
            Ok(d)
        } else {
            Err(bad("expected a PDF dictionary"))
        }
    }
    pub fn reference(&self) -> Result<Reference, ArchiveError> {
        if let Self::Reference(r) = self {
            Ok(*r)
        } else {
            Err(bad("expected a PDF object reference"))
        }
    }
    pub fn number(&self) -> Result<u64, ArchiveError> {
        if let Self::Number(n) = self {
            Ok(*n)
        } else {
            Err(bad("expected a PDF length or count"))
        }
    }
}

fn space(b: u8) -> bool {
    matches!(b, 0 | 9 | 10 | 12 | 13 | 32)
}
fn delimiter(b: u8) -> bool {
    space(b) || b"()<>[]{}/%".contains(&b)
}
fn digit(b: u8) -> Result<u8, ArchiveError> {
    (b as char)
        .to_digit(16)
        .map(|d| d as u8)
        .ok_or_else(|| bad("invalid PDF hex digit"))
}

#[derive(Clone, Copy)]
pub(super) struct Cursor<'a> {
    pub rest: &'a [u8],
}

impl<'a> Cursor<'a> {
    fn byte(&mut self) -> Result<u8, ArchiveError> {
        let (&first, rest) = self
            .rest
            .split_first()
            .ok_or_else(|| bad("short PDF object"))?;
        self.rest = rest;
        Ok(first)
    }

    pub fn take(&mut self, bytes: &[u8]) -> bool {
        if let Some(tail) = self.rest.strip_prefix(bytes) {
            self.rest = tail;
            true
        } else {
            false
        }
    }

    pub fn skip(&mut self) {
        loop {
            self.rest = self.rest.trim_ascii_start();
            while self.take(&[0]) {
                self.rest = self.rest.trim_ascii_start();
            }
            if !self.take(b"%") {
                break;
            }
            let n = self
                .rest
                .iter()
                .position(|b| matches!(b, b'\r' | b'\n'))
                .unwrap_or(self.rest.len());
            self.rest = &self.rest[n..];
        }
    }

    pub fn word(&mut self) -> Result<&'a [u8], ArchiveError> {
        self.skip();
        let n = self
            .rest
            .iter()
            .position(|&b| delimiter(b))
            .unwrap_or(self.rest.len());
        if n == 0 {
            return Err(bad("expected a PDF token"));
        }
        let (word, rest) = self.rest.split_at(n);
        self.rest = rest;
        Ok(word)
    }
    pub fn expect(&mut self, token: &[u8]) -> Result<(), ArchiveError> {
        if self.word()? == token {
            Ok(())
        } else {
            Err(bad("unexpected PDF token"))
        }
    }
    pub fn number(&mut self) -> Result<u64, ArchiveError> {
        let token = self.word()?;
        std::str::from_utf8(token)
            .ok()
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| bad("invalid PDF number"))
    }

    fn name(&mut self) -> Result<String, ArchiveError> {
        if !self.take(b"/") {
            return Err(bad("expected a PDF name"));
        }
        let mut bytes = Vec::new();
        while self.rest.first().is_some_and(|&b| !delimiter(b)) {
            let b = self.byte()?;
            bytes.push(if b == b'#' {
                digit(self.byte()?)? * 16 + digit(self.byte()?)?
            } else {
                b
            });
        }
        String::from_utf8(bytes).map_err(|_| bad("invalid PDF dictionary name"))
    }

    fn hex(&mut self) -> Result<Vec<u8>, ArchiveError> {
        let mut bytes = Vec::new();
        let mut high = None;
        loop {
            let b = self.byte()?;
            if b == b'>' {
                if let Some(h) = high {
                    bytes.push(h * 16);
                }
                return Ok(bytes);
            }
            if space(b) {
                continue;
            }
            let n = digit(b)?;
            if let Some(h) = high.take() {
                bytes.push(h * 16 + n);
            } else {
                high = Some(n);
            }
        }
    }
    fn literal(&mut self) -> Result<Vec<u8>, ArchiveError> {
        let mut out = Vec::new();
        let mut depth = 0;
        loop {
            let c = match self.byte()? {
                b'(' => {
                    depth += 1;
                    b'('
                }
                b')' if depth == 0 => return Ok(out),
                b')' => {
                    depth -= 1;
                    b')'
                }
                b'\r' => {
                    self.take(b"\n");
                    b'\n'
                }
                b'\\' => match self.byte()? {
                    b'\r' => {
                        self.take(b"\n");
                        continue;
                    }
                    b'\n' => continue,
                    b'n' => b'\n',
                    b't' => b'\t',
                    b'r' => b'\r',
                    b'b' => 8,
                    b'f' => 12,
                    first @ b'0'..=b'7' => {
                        let mut n = first - b'0';
                        for _ in 0..2 {
                            if !matches!(self.rest.first(), Some(b'0'..=b'7')) {
                                break;
                            }
                            n = n.wrapping_mul(8) + (self.byte()? - b'0');
                        }
                        n
                    }
                    c => c,
                },
                c => c,
            };
            out.push(c);
        }
    }

    /// The value after the object header, which must carry the number and
    /// generation of the cross-reference record that led here.
    pub fn object(&mut self, index: &mut Index<'_>, key: Reference) -> Result<Value, ArchiveError> {
        if (self.number()?, self.number()?) != key {
            return Err(bad("PDF object does not match the cross-reference table"));
        }
        self.expect(b"obj")?;
        let before = self.rest.len();
        let value = self.value(index, 0)?;
        index.retain((before - self.rest.len()) as u64 * 2)?;
        Ok(value)
    }

    pub fn value(&mut self, index: &mut Index<'_>, depth: u8) -> Result<Value, ArchiveError> {
        if depth > 16 {
            return Err(ArchiveError::LimitExceeded("PDF object nesting".into()));
        }
        index.check()?;
        // Reserve the nodes and collection overhead before growing either.
        index.retain(256)?;
        self.skip();
        if self.take(b"<<") {
            let mut fields = Dict::new();
            loop {
                self.skip();
                if self.take(b">>") {
                    return Ok(Value::Dict(fields));
                }
                let name = self.name()?;
                let value = self.value(index, depth + 1)?;
                if fields.insert(name, value).is_some() {
                    return Err(bad("repeated PDF dictionary key"));
                }
            }
        }
        if self.take(b"[") {
            let mut items = Vec::new();
            loop {
                self.skip();
                if self.take(b"]") {
                    return Ok(Value::Array(items));
                }
                items.push(self.value(index, depth + 1)?);
            }
        }
        if self.take(b"(") {
            return Ok(Value::String(self.literal()?));
        }
        if self.take(b"<") {
            return Ok(Value::String(self.hex()?));
        }
        if self.rest.starts_with(b"/") {
            return Ok(Value::Name(self.name()?));
        }
        let mut ahead = *self;
        if let Ok(n) = ahead.number() {
            *self = ahead;
            if let Ok(generation) = ahead.number()
                && ahead.expect(b"R").is_ok()
            {
                *self = ahead;
                return Ok(Value::Reference((n, generation)));
            }
            return Ok(Value::Number(n));
        }
        let atom = self.word()?;
        if matches!(atom, b"true" | b"false" | b"null")
            || std::str::from_utf8(atom).is_ok_and(|s| s.parse::<f64>().is_ok_and(f64::is_finite))
        {
            Ok(Value::Other)
        } else {
            Err(bad("unexpected PDF value"))
        }
    }
}
