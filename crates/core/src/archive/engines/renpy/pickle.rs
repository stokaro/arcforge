//! The index of an RPA is a Python pickle. A pickle is a program for a small
//! machine that can call any function, so it is never run. This reads the few
//! instructions that a dict of lists of tuples needs and takes them as data.
//! Any other instruction or name ends with an error.
//!
//! The types are as narrow as the index: a tuple holds numbers and strings, a
//! list holds places and the dict holds lists. So hostile nesting has no form
//! here, and nothing has to be freed by recursion.

use std::collections::HashMap;
use std::mem::size_of;
use std::rc::Rc;

use super::{Piece, Row, broken};
use crate::archive::{ArchiveError, CancellationToken};

#[derive(Clone, Debug)]
struct Text {
    bytes: Rc<[u8]>,
    /// A text, which is UTF-8, and not the bytes that Python 2 calls a string.
    unicode: bool,
}

#[derive(Debug)]
enum Value {
    Scalar(Scalar),
    /// `bytes`, which takes no argument.
    MakeBytes,
    /// `_codecs.encode`, which takes a text and `latin1`. Python 3 writes
    /// bytes as these two calls in the protocols of Python 2.
    Encode,
    Tuple(Vec<Scalar>),
    List(Vec<Piece>),
    Dict(Vec<Row>),
    Mark,
}

#[derive(Clone, Debug)]
enum Scalar {
    None,
    Number(i64),
    Text(Text),
}

/// What an instruction can read again. No known writer repeats a list, a
/// tuple or the dict.
#[derive(Clone, Debug)]
enum Kept {
    Scalar(Scalar),
    MakeBytes,
    Encode,
    Other,
}

struct Machine<'a> {
    data: &'a [u8],
    at: usize,
    stack: Vec<Value>,
    memo: HashMap<u64, Kept>,
    /// The bytes of all strings that were read. A short instruction can
    /// repeat a long one.
    strings: usize,
    /// The most bytes for the strings, and for the values.
    most: usize,
}

/// Read the index `data` as rows. The strings and the values take at most
/// about `most` bytes each.
pub(super) fn rows(
    data: &[u8],
    most: usize,
    cancel: &CancellationToken,
) -> Result<Vec<Row>, ArchiveError> {
    let mut machine = Machine {
        data,
        at: 0,
        stack: Vec::new(),
        memo: HashMap::new(),
        strings: 0,
        most,
    };
    let mut steps = 0_u32;
    loop {
        if steps.is_multiple_of(4096) {
            cancel.check()?;
        }
        steps = steps.wrapping_add(1);
        if !machine.step()? {
            break;
        }
    }
    match (machine.stack.pop(), machine.stack.is_empty()) {
        (Some(Value::Dict(rows)), true) => Ok(rows),
        _ => Err(broken("it is not a dict")),
    }
}

impl<'a> Machine<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], ArchiveError> {
        let bytes = self
            .at
            .checked_add(count)
            .and_then(|end| self.data.get(self.at..end))
            .ok_or_else(|| broken("it ends early"))?;
        self.at += count;
        Ok(bytes)
    }

    fn byte(&mut self) -> Result<u8, ArchiveError> {
        Ok(self.take(1)?[0])
    }

    fn word(&mut self) -> Result<u32, ArchiveError> {
        let bytes = self.take(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn line(&mut self) -> Result<&'a str, ArchiveError> {
        let room = &self.data[self.at..];
        let length = room
            .iter()
            .take(33)
            .position(|&byte| byte == b'\n')
            .ok_or_else(|| broken("a line in it has no end"))?;
        let line = self.take(length)?;
        self.at += 1;
        std::str::from_utf8(line).map_err(|_| broken("a line in it is not text"))
    }

    fn number<T: std::str::FromStr>(line: &str) -> Result<T, ArchiveError> {
        line.parse()
            .map_err(|_| broken("a number in it does not parse"))
    }

    fn push(&mut self, value: Value) -> Result<(), ArchiveError> {
        if self.stack.len() >= self.most / size_of::<Value>() {
            return Err(ArchiveError::LimitExceeded("archive metadata bytes".into()));
        }
        self.stack.push(value);
        Ok(())
    }

    fn push_text(&mut self, bytes: Rc<[u8]>, unicode: bool) -> Result<(), ArchiveError> {
        self.strings = self.strings.saturating_add(bytes.len());
        if self.strings > self.most {
            return Err(ArchiveError::LimitExceeded("archive metadata bytes".into()));
        }
        self.push(Value::Scalar(Scalar::Text(Text { bytes, unicode })))
    }

    fn pop(&mut self) -> Result<Value, ArchiveError> {
        self.stack
            .pop()
            .ok_or_else(|| broken("a value in it is missing"))
    }

    fn since_mark(&mut self) -> Result<Vec<Value>, ArchiveError> {
        let at = self
            .stack
            .iter()
            .rposition(|value| matches!(value, Value::Mark))
            .ok_or_else(|| broken("a mark in it is missing"))?;
        let items = self.stack.split_off(at + 1);
        self.stack.pop();
        Ok(items)
    }

    /// Carry out one instruction. `false` for the last one.
    fn step(&mut self) -> Result<bool, ArchiveError> {
        let instruction = self.byte()?;
        match instruction {
            0x80 => drop(self.byte()?),  // PROTO
            0x95 => drop(self.take(8)?), // FRAME
            b'.' => return Ok(false),
            b'(' => self.push(Value::Mark)?,
            b'N' => self.push(Value::Scalar(Scalar::None))?,
            b'}' => self.push(Value::Dict(Vec::new()))?,
            b']' => self.push(Value::List(Vec::new()))?,
            b')' => self.push(Value::Tuple(Vec::new()))?,
            // BININT1, BININT2, BININT, LONG1, INT and LONG
            b'K' | b'M' | b'J' | 0x8A | b'I' | b'L' => {
                let number = self.integer(instruction)?;
                self.push(Value::Scalar(Scalar::Number(number)))?;
            }
            // SHORT_BINSTRING, SHORT_BINBYTES and SHORT_BINUNICODE
            b'U' | b'C' | 0x8C => {
                let length = self.byte()?.into();
                let bytes = self.take(length)?.into();
                self.push_text(bytes, instruction == 0x8C)?;
            }
            // BINSTRING, BINBYTES and BINUNICODE
            b'T' | b'B' | b'X' => {
                let length = usize::try_from(self.word()?).unwrap_or(usize::MAX);
                let bytes = self.take(length)?.into();
                self.push_text(bytes, instruction == b'X')?;
            }
            // BINPUT, LONG_BINPUT, PUT and MEMOIZE
            b'q' | b'r' | b'p' | 0x94 => {
                let slot = match instruction {
                    b'q' => self.byte()?.into(),
                    b'r' => self.word()?.into(),
                    b'p' => Self::number(self.line()?)?,
                    _ => self.memo.len() as u64,
                };
                self.keep(slot)?;
            }
            // BINGET, LONG_BINGET and GET
            b'h' | b'j' | b'g' => {
                let slot = match instruction {
                    b'h' => self.byte()?.into(),
                    b'j' => self.word()?.into(),
                    _ => Self::number(self.line()?)?,
                };
                match self.memo.get(&slot).cloned() {
                    Some(Kept::Scalar(Scalar::Text(text))) => {
                        self.push_text(text.bytes, text.unicode)?;
                    }
                    Some(Kept::Scalar(scalar)) => self.push(Value::Scalar(scalar))?,
                    Some(Kept::MakeBytes) => self.push(Value::MakeBytes)?,
                    Some(Kept::Encode) => self.push(Value::Encode)?,
                    Some(Kept::Other) => {
                        return Err(broken("it repeats a list or a tuple, which no index does"));
                    }
                    None => return Err(broken("it repeats a value that it does not have")),
                }
            }
            // TUPLE1, TUPLE2 and TUPLE3
            0x85..=0x87 => {
                let from = self
                    .stack
                    .len()
                    .checked_sub(usize::from(instruction - 0x84))
                    .ok_or_else(|| broken("a value in it is missing"))?;
                let items = self.stack.split_off(from);
                self.push(tuple(items)?)?;
            }
            b't' => {
                let items = self.since_mark()?;
                self.push(tuple(items)?)?;
            }
            b'l' => {
                let items = self.since_mark()?;
                self.push(Value::List(places(items)?))?;
            }
            b'd' => {
                let items = self.since_mark()?;
                self.push(Value::Dict(rows_of(items)?))?;
            }
            // APPEND and APPENDS
            b'a' | b'e' => {
                let items = if instruction == b'a' {
                    vec![self.pop()?]
                } else {
                    self.since_mark()?
                };
                let Some(Value::List(list)) = self.stack.last_mut() else {
                    return Err(broken("it adds a value to something else than a list"));
                };
                list.extend(places(items)?);
            }
            // SETITEM and SETITEMS
            b's' | b'u' => {
                let items = if instruction == b's' {
                    let value = self.pop()?;
                    vec![self.pop()?, value]
                } else {
                    self.since_mark()?
                };
                let Some(Value::Dict(dict)) = self.stack.last_mut() else {
                    return Err(broken("it adds a name to something else than a dict"));
                };
                dict.extend(rows_of(items)?);
            }
            b'c' => {
                let value = match (self.line()?, self.line()?) {
                    ("__builtin__" | "builtins", "bytes") => Value::MakeBytes,
                    ("_codecs", "encode") => Value::Encode,
                    (module, name) => {
                        return Err(broken(format_args!(
                            "it calls {}, which no index needs. ArcForge runs nothing from an index",
                            format!("{module}.{name}").escape_default()
                        )));
                    }
                };
                self.push(value)?;
            }
            b'R' => {
                let (arguments, function) = (self.pop()?, self.pop()?);
                self.call(&function, &arguments)?;
            }
            _ => {
                return Err(broken(format_args!(
                    "it has the instruction {instruction:#04x}, which no index needs"
                )));
            }
        }
        Ok(true)
    }

    fn integer(&mut self, instruction: u8) -> Result<i64, ArchiveError> {
        Ok(match instruction {
            b'K' => self.byte()?.into(),
            b'M' => {
                let bytes = self.take(2)?;
                u16::from_le_bytes([bytes[0], bytes[1]]).into()
            }
            b'J' => self.word()?.cast_signed().into(),
            0x8A => {
                let length = usize::from(self.byte()?);
                if length > 8 {
                    return Err(broken("a number in it is longer than 64 bits"));
                }
                // Little-endian, and the last bit is the sign.
                let digits = self.take(length)?;
                let negative = digits.last().is_some_and(|byte| byte & 0x80 != 0);
                let mut wide = [if negative { 0xFF } else { 0 }; 8];
                wide[..length].copy_from_slice(digits);
                i64::from_le_bytes(wide)
            }
            _ => {
                let line = self.line()?;
                Self::number(line.strip_suffix('L').unwrap_or(line))?
            }
        })
    }

    fn keep(&mut self, slot: u64) -> Result<(), ArchiveError> {
        // A map takes about twice the size of its values.
        if self.memo.len() >= self.most / (2 * size_of::<(u64, Kept)>()) {
            return Err(ArchiveError::LimitExceeded("archive metadata bytes".into()));
        }
        let kept = match self.stack.last() {
            Some(Value::Scalar(scalar)) => Kept::Scalar(scalar.clone()),
            Some(Value::MakeBytes) => Kept::MakeBytes,
            Some(Value::Encode) => Kept::Encode,
            Some(_) => Kept::Other,
            None => return Err(broken("a value in it is missing")),
        };
        self.memo.insert(slot, kept);
        Ok(())
    }

    /// The two calls with which Python 3 writes bytes for Python 2.
    fn call(&mut self, function: &Value, arguments: &Value) -> Result<(), ArchiveError> {
        let Value::Tuple(arguments) = arguments else {
            return Err(broken("a call in it has no arguments"));
        };
        match (function, arguments.as_slice()) {
            (Value::MakeBytes, []) => self.push_text(Rc::from([]), false),
            (Value::Encode, [Scalar::Text(text), Scalar::Text(codec)])
                if text.unicode && *codec.bytes == *b"latin1" =>
            {
                let narrow: Option<Rc<[u8]>> = std::str::from_utf8(&text.bytes)
                    .ok()
                    .and_then(|text| text.chars().map(|c| u8::try_from(c).ok()).collect());
                let narrow = narrow.ok_or_else(|| broken("a string in it is not valid"))?;
                self.push_text(narrow, false)
            }
            _ => Err(broken("it has a call that no index needs")),
        }
    }
}

fn tuple(items: Vec<Value>) -> Result<Value, ArchiveError> {
    items
        .into_iter()
        .map(|item| match item {
            Value::Scalar(scalar) => Ok(scalar),
            _ => Err(broken("a place in it holds another list")),
        })
        .collect::<Result<_, _>>()
        .map(Value::Tuple)
}

/// The places of a file, each an offset, a length and sometimes the first
/// bytes.
fn places(items: Vec<Value>) -> Result<Vec<Piece>, ArchiveError> {
    items
        .into_iter()
        .map(|item| match item {
            Value::Tuple(items) => match items.as_slice() {
                [Scalar::Number(at), Scalar::Number(length), rest @ ..] => Ok(Piece {
                    start: match rest {
                        [] | [Scalar::None] => Vec::new(),
                        [Scalar::Text(text)] if !text.unicode || text.bytes.is_empty() => {
                            text.bytes.to_vec()
                        }
                        _ => return Err(broken("a place in it has a form that is not known")),
                    },
                    at: at.cast_unsigned(),
                    length: length.cast_unsigned(),
                }),
                _ => Err(broken("a place in it has no offset and length")),
            },
            _ => Err(broken("a place in it is not a tuple")),
        })
        .collect()
}

fn rows_of(items: Vec<Value>) -> Result<Vec<Row>, ArchiveError> {
    if !items.len().is_multiple_of(2) {
        return Err(broken("a name in it has no value"));
    }
    let mut rows = Vec::with_capacity(items.len() / 2);
    let mut items = items.into_iter();
    while let (Some(name), Some(value)) = (items.next(), items.next()) {
        let (Value::Scalar(Scalar::Text(name)), Value::List(pieces)) = (name, value) else {
            return Err(broken("a file in it has no name or no list of places"));
        };
        rows.push(Row {
            name: name.bytes.to_vec(),
            unicode: name.unicode,
            pieces,
        });
    }
    Ok(rows)
}
