//! The tokens and values of PDF (ISO 32000-1, 7.2 and 7.3), read from bytes
//! that are in memory. Common mistakes of programs that write PDF are read
//! as their authors meant them; nothing is evaluated.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

use super::document::ObjectStream;
use crate::archive::memory::DecoderMemory;
use crate::archive::{ArchiveError, ArchiveLimits, CancellationToken};

/// The number and the generation of an object.
pub(super) type Reference = (u32, u16);

/// Values inside one another. Real documents stay far below it, and the
/// reader calls itself for each level.
const MAX_DEPTH: usize = 96;
/// How many more bytes are kept before the memory is asked about again.
const STEP: u64 = 16 * 1024 * 1024;
/// How many values are read between two looks at the cancellation.
const VALUES_BETWEEN_CHECKS: u32 = 1024;
/// What a value takes in memory besides its bytes: its place in the list or
/// dictionary around it, which can have twice the room that it needs.
const VALUE: u64 = 64;
/// What the bytes of a name or a text take besides themselves.
const TEXT: u64 = 32;
/// What the number of an object takes in a set.
pub(super) const NUMBER: u64 = 16;
/// What a name in a dictionary takes besides its bytes.
const KEY: u64 = TEXT + 16;
/// The most of a text from the document that an error or Info quotes.
const QUOTED: usize = 200;

/// Unpacked object streams that are kept for the next use. They are more
/// when one has to be read again, as long as nothing else needs the memory.
#[derive(Debug)]
struct Streams {
    kept: HashMap<u32, Rc<ObjectStream>>,
    order: VecDeque<u32>,
    held: u64,
    most: u64,
    /// All that were read.
    seen: HashSet<u32>,
}

impl Streams {
    const MOST: u64 = 32 * 1024 * 1024;

    fn new() -> Self {
        Self {
            kept: HashMap::new(),
            order: VecDeque::new(),
            held: 0,
            most: Self::MOST,
            seen: HashSet::new(),
        }
    }

    /// Drop the oldest one that is not in use. Whether there was one.
    fn drop_oldest(&mut self) -> bool {
        let is_free = |number: &u32| {
            let stream = self.kept.get(number);
            stream.is_none_or(|stream| Rc::strong_count(stream) == 1)
        };
        let Some(at) = self.order.iter().position(is_free) else {
            return false;
        };
        let stream = self.order.remove(at).and_then(|it| self.kept.remove(&it));
        self.held -= stream.map_or(0, |stream| stream.cost());
        true
    }
}

/// What the reader of a document keeps in memory, and whether it goes on.
#[derive(Debug)]
pub(super) struct Budget {
    memory: DecoderMemory,
    most: u64,
    /// What is in memory besides the object streams that can be read again.
    held: u64,
    streams: Streams,
    /// `memory` allows this much, as last asked.
    allowed: u64,
    pub cancel: CancellationToken,
    values: u32,
}

impl Budget {
    pub fn new(limits: &ArchiveLimits, cancel: &CancellationToken) -> Self {
        Self {
            memory: limits.decoder_memory,
            most: limits.max_metadata_bytes,
            held: 0,
            streams: Streams::new(),
            allowed: 0,
            cancel: cancel.clone(),
            values: 0,
        }
    }

    /// Keep `bytes` more.
    pub fn take(&mut self, bytes: u64) -> Result<(), ArchiveError> {
        self.held = self.held.saturating_add(bytes);
        while let Err(error) = self.check() {
            if !self.streams.drop_oldest() {
                return Err(error);
            }
        }
        Ok(())
    }

    fn check(&mut self) -> Result<(), ArchiveError> {
        let held = self.held.saturating_add(self.streams.held);
        if held > self.most {
            return Err(ArchiveError::LimitExceeded("PDF metadata bytes".into()));
        }
        if held > self.allowed {
            self.memory.check(held)?;
            let ahead = held.saturating_add(STEP);
            self.allowed = match self.memory.check(ahead) {
                Ok(()) => ahead,
                Err(_) => held,
            };
        }
        Ok(())
    }

    /// An object stream that is kept.
    pub fn stream(&self, number: u32) -> Option<Rc<ObjectStream>> {
        self.streams.kept.get(&number).cloned()
    }

    /// Make room for an object stream that is read next.
    pub fn before_stream(&mut self, number: u32) -> Result<(), ArchiveError> {
        if !self.streams.seen.contains(&number) {
            self.take(NUMBER)?;
            self.streams.seen.insert(number);
        } else {
            self.streams.most = self.streams.most.saturating_mul(2);
        }
        while self.streams.held > self.streams.most && self.streams.drop_oldest() {}
        Ok(())
    }

    /// Keep an object stream for the next use.
    pub fn keep_stream(&mut self, number: u32, stream: &Rc<ObjectStream>) {
        let before = self.streams.kept.insert(number, Rc::clone(stream));
        if before.is_none() {
            self.streams.held += stream.cost();
            self.streams.order.push_back(number);
        }
    }

    /// Forget all object streams.
    pub fn forget_streams(&mut self) {
        self.held = (self.held).saturating_sub(self.streams.seen.len() as u64 * NUMBER);
        self.streams = Streams::new();
    }

    pub fn give_back(&mut self, bytes: u64) {
        self.held = self.held.saturating_sub(bytes);
    }

    pub fn held(&self) -> u64 {
        self.held
    }

    /// Go back to what was held at an earlier time.
    pub fn back_to(&mut self, held: u64) {
        self.held = self.held.min(held);
    }

    /// Count one value, without the values in it.
    pub fn value(&mut self, value: &Value) -> Result<(), ArchiveError> {
        self.values = self.values.wrapping_add(1);
        if self.values.is_multiple_of(VALUES_BETWEEN_CHECKS) {
            self.cancel.check()?;
        }
        self.take(match value {
            Value::Name(bytes) | Value::String(bytes) => VALUE + TEXT + bytes.len() as u64,
            _ => VALUE,
        })
    }

    /// Count a name in a dictionary.
    pub fn key(&mut self, key: &[u8]) -> Result<(), ArchiveError> {
        self.take(KEY + key.len() as u64)
    }

    /// A copy of `value`, which counts like the value itself.
    pub fn copy(&mut self, value: &Value) -> Result<Value, ArchiveError> {
        self.value(value)?;
        Ok(match value {
            Value::Array(items) => {
                let items = items.iter().map(|item| self.copy(item));
                Value::Array(items.collect::<Result<_, _>>()?)
            }
            Value::Dict(dict) => {
                let mut copy = Vec::new();
                for (key, value) in &dict.0 {
                    self.key(key)?;
                    copy.push((key.clone(), self.copy(value)?));
                }
                Value::Dict(Dict(copy))
            }
            value => value.clone(),
        })
    }
}

/// A dictionary, in the order of its names. Most have a few of them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Dict(Vec<(Vec<u8>, Value)>);

/// For something that has no dictionary.
pub(super) static NO_DICT: Dict = Dict(Vec::new());
pub(super) static NULL: Value = Value::Null;

impl Dict {
    /// The dictionary of names and values in the order in which they are
    /// written. The last value of a repeated name counts.
    fn new(mut pairs: Vec<(Vec<u8>, Value)>) -> Self {
        if !pairs.is_sorted_by(|(first, _), (second, _)| first < second) {
            pairs.reverse();
            pairs.sort_by(|(first, _), (second, _)| first.cmp(second));
            pairs.dedup_by(|(next, _), (first, _)| next == first);
        }
        pairs.shrink_to_fit();
        Self(pairs)
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        let found = self
            .0
            .binary_search_by(|(found, _)| found.as_slice().cmp(key.as_bytes()));
        let (_, value) = &self.0[found.ok()?];
        (*value != Value::Null).then_some(value)
    }

    pub fn set(&mut self, key: &[u8], value: Value) {
        match (self.0).binary_search_by(|(found, _)| found.as_slice().cmp(key)) {
            Ok(at) => self.0[at].1 = value,
            Err(at) => self.0.insert(at, (key.to_vec(), value)),
        }
    }

    /// The first of several keys that has a value.
    pub fn first(&self, keys: &[&str]) -> Option<&Value> {
        keys.iter().find_map(|key| self.get(key))
    }

    pub fn has(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    /// Whether the key is there, also when it has no value.
    pub fn names(&self, key: &str) -> bool {
        self.iter().any(|(found, _)| found == key.as_bytes())
    }

    /// The one of the `known` keys that `key` can be with a damaged letter:
    /// `key` is none of them, and the dictionary lacks that one.
    pub fn damaged_key(&self, key: &[u8], known: &[&'static str]) -> Option<&'static str> {
        if known.iter().any(|known| known.as_bytes() == key) {
            return None;
        }
        let mut known = known.iter().copied();
        known.find(|known| is_damaged(key, known) && !self.names(known))
    }

    pub fn is(&self, key: &str, name: &str) -> bool {
        matches!(self.get(key), Some(Value::Name(found)) if found == name.as_bytes())
    }

    pub fn iter(&self) -> impl Iterator<Item = (&[u8], &Value)> {
        self.0.iter().map(|(key, value)| (key.as_slice(), value))
    }

    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut Value> {
        self.0.iter_mut().map(|(_, value)| value)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) enum Value {
    #[default]
    Null,
    Bool(bool),
    Integer(i64),
    Real(f64),
    Reference(Reference),
    Name(Vec<u8>),
    String(Vec<u8>),
    Array(Vec<Value>),
    Dict(Dict),
}

impl Value {
    pub fn dict(&self) -> Option<&Dict> {
        match self {
            Self::Dict(dict) => Some(dict),
            _ => None,
        }
    }

    pub fn array(&self) -> Option<&[Value]> {
        match self {
            Self::Array(items) => Some(items),
            _ => None,
        }
    }

    pub fn reference(&self) -> Option<Reference> {
        match self {
            Self::Reference(reference) => Some(*reference),
            _ => None,
        }
    }

    pub fn name(&self) -> Option<&[u8]> {
        match self {
            Self::Name(name) => Some(name),
            _ => None,
        }
    }

    pub fn string(&self) -> Option<&[u8]> {
        match self {
            Self::String(string) => Some(string),
            _ => None,
        }
    }

    pub fn boolean(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    /// A whole number, also one that is written as `5.0`.
    pub fn integer(&self) -> Option<i64> {
        match self {
            Self::Integer(value) => Some(*value),
            Self::Real(value) if value.fract() == 0.0 && value.abs() < 9e15 => Some(*value as i64),
            _ => None,
        }
    }

    /// Call `each` for the references in the value.
    pub fn references(&self, each: &mut impl FnMut(Reference)) {
        match self {
            Self::Reference(reference) => each(*reference),
            Self::Array(items) => items.iter().for_each(|item| item.references(each)),
            Self::Dict(dict) => dict.iter().for_each(|(_, value)| value.references(each)),
            _ => {}
        }
    }

    pub fn number(&self) -> Option<f64> {
        match self {
            Self::Integer(value) => Some(*value as f64),
            Self::Real(value) => Some(*value),
            _ => None,
        }
    }
}

/// Why a value could not be read.
#[derive(Debug)]
pub(super) enum Problem {
    /// The bytes end inside it.
    Short,
    Damaged(Cow<'static, str>),
    /// The work ends: it was canceled, or there is no memory for it.
    Stop(ArchiveError),
}

impl From<ArchiveError> for Problem {
    fn from(error: ArchiveError) -> Self {
        match error {
            ArchiveError::InvalidArchive(reason) => Self::Damaged(reason.into()),
            error => Self::Stop(error),
        }
    }
}

impl From<Problem> for ArchiveError {
    fn from(problem: Problem) -> Self {
        match problem {
            Problem::Short => Self::InvalidArchive("a PDF object ends too early".into()),
            Problem::Damaged(reason) => Self::InvalidArchive(reason.into_owned()),
            Problem::Stop(error) => error,
        }
    }
}

fn damaged<T>(reason: &'static str) -> Result<T, Problem> {
    Err(Problem::Damaged(reason.into()))
}

pub(super) fn is_space(byte: u8) -> bool {
    matches!(byte, 0 | 9 | 10 | 12 | 13 | 32)
}

pub(super) fn is_delimiter(byte: u8) -> bool {
    is_space(byte) || b"()<>[]{}/%".contains(&byte)
}

/// Whether `name` is `known` with one other byte, or with another byte in the
/// place of the space after it. A short name can be one of its own.
pub(super) fn is_damaged(name: &[u8], known: &str) -> bool {
    let differ = || {
        let pairs = known.bytes().zip(name.iter().copied());
        pairs.filter(|(known, found)| known != found).count()
    };
    known.len() > 2
        && match name.len().checked_sub(known.len()) {
            Some(0) => differ() == 1,
            // A number after the space is a part of the name then. “Widths”
            // is another name than “Width”.
            Some(_) => differ() == 0 && !name[known.len()].is_ascii_alphabetic(),
            None => false,
        }
}

fn hex_digit(byte: u8) -> Option<u8> {
    char::from(byte).to_digit(16).map(|digit| digit as u8)
}

/// Bytes that are read from the front.
#[derive(Clone, Copy, Debug)]
pub(super) struct Cursor<'a> {
    pub rest: &'a [u8],
    /// Nothing comes after the bytes, so a token may end where they end.
    pub last: bool,
    /// A word that is no value was read as null.
    pub odd: bool,
}

impl<'a> Cursor<'a> {
    pub fn new(rest: &'a [u8], last: bool) -> Self {
        Self {
            rest,
            last,
            odd: false,
        }
    }

    #[cfg(test)]
    pub fn whole(rest: &'a [u8]) -> Self {
        Self::new(rest, true)
    }

    fn byte(&mut self) -> Result<u8, Problem> {
        let (&first, rest) = self.rest.split_first().ok_or(Problem::Short)?;
        self.rest = rest;
        Ok(first)
    }

    pub fn take(&mut self, bytes: &[u8]) -> bool {
        match self.rest.strip_prefix(bytes) {
            Some(rest) => {
                self.rest = rest;
                true
            }
            None => false,
        }
    }

    /// Go to the next token, past white space and comments.
    pub fn skip(&mut self) {
        loop {
            let spaces = self.rest.iter().take_while(|&&byte| is_space(byte)).count();
            self.rest = &self.rest[spaces..];
            if !self.take(b"%") {
                return;
            }
            let comment = self
                .rest
                .iter()
                .take_while(|&&byte| byte != b'\r' && byte != b'\n')
                .count();
            self.rest = &self.rest[comment..];
        }
    }

    /// A token of regular characters.
    pub fn word(&mut self) -> Result<&'a [u8], Problem> {
        self.skip();
        let length = self
            .rest
            .iter()
            .position(|&byte| is_delimiter(byte))
            .unwrap_or(self.rest.len());
        if length == self.rest.len() && !(self.last && length > 0) {
            return Err(Problem::Short);
        }
        if length == 0 {
            return damaged("a PDF object has a character where a value should be");
        }
        let (word, rest) = self.rest.split_at(length);
        self.rest = rest;
        Ok(word)
    }

    /// The word, when it is the next token.
    pub fn takes(&mut self, word: &[u8]) -> bool {
        let mut ahead = *self;
        let found = ahead.word().is_ok_and(|found| found == word);
        if found {
            *self = ahead;
        }
        found
    }

    /// A number without a sign.
    pub fn count(&mut self) -> Result<u64, Problem> {
        match digits(self.word()?) {
            Some(count) => Ok(count),
            None => damaged("a PDF object has something else where a number should be"),
        }
    }

    fn name(&mut self) -> Result<Vec<u8>, Problem> {
        let length = self
            .rest
            .iter()
            .position(|&byte| is_delimiter(byte))
            .unwrap_or(self.rest.len());
        if length == self.rest.len() && !self.last {
            return Err(Problem::Short);
        }
        let (raw, rest) = self.rest.split_at(length);
        self.rest = rest;
        let mut name = Vec::with_capacity(length);
        let mut at = 0;
        while let Some(&byte) = raw.get(at) {
            let code = raw.get(at + 1..at + 3).filter(|_| byte == b'#');
            let code = code.and_then(|code| Some(hex_digit(code[0])? * 16 + hex_digit(code[1])?));
            name.push(code.unwrap_or(byte));
            at += if code.is_some() { 3 } else { 1 };
        }
        Ok(name)
    }

    fn hex(&mut self) -> Result<Vec<u8>, Problem> {
        let mut bytes = Vec::new();
        let mut high = None;
        loop {
            let byte = self.byte()?;
            if byte == b'>' {
                bytes.extend(high.map(|high: u8| high * 16));
                bytes.shrink_to_fit();
                return Ok(bytes);
            }
            let Some(digit) = hex_digit(byte) else {
                continue;
            };
            match high.take() {
                Some(high) => bytes.push(high * 16 + digit),
                None => high = Some(digit),
            }
        }
    }

    fn literal(&mut self) -> Result<Vec<u8>, Problem> {
        let mut bytes = Vec::new();
        let mut depth = 0_usize;
        loop {
            let byte = match self.byte()? {
                b')' if depth == 0 => {
                    bytes.shrink_to_fit();
                    return Ok(bytes);
                }
                b')' => {
                    depth -= 1;
                    b')'
                }
                b'(' => {
                    depth += 1;
                    b'('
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
                        let mut code = first - b'0';
                        for _ in 0..2 {
                            let Some(&digit @ b'0'..=b'7') = self.rest.first() else {
                                break;
                            };
                            code = code.wrapping_mul(8).wrapping_add(digit - b'0');
                            self.rest = &self.rest[1..];
                        }
                        code
                    }
                    byte => byte,
                },
                byte => byte,
            };
            bytes.push(byte);
        }
    }

    pub fn value(&mut self, budget: &mut Budget) -> Result<Value, Problem> {
        self.nested(budget, 0)
    }

    /// Go past the second word of a name with a space in it, which some
    /// programs write for a font. A name of a value whose first letter is
    /// damaged is not taken for one: it leaves its value without a name.
    fn is_after_name(&mut self) -> Result<bool, Problem> {
        let size = self
            .rest
            .iter()
            .take_while(|&&byte| !is_space(byte) && !is_delimiter(byte))
            .count();
        let mut after = Cursor {
            rest: &self.rest[size..],
            ..*self
        };
        after.skip();
        if after.rest.len() < 2 {
            return Err(Problem::Short);
        }
        let is_word = self.rest[0].is_ascii_alphabetic()
            && (after.rest[0] == b'/' || after.rest.starts_with(b">>"));
        if is_word {
            self.rest = after.rest;
        }
        Ok(is_word)
    }

    fn nested(&mut self, budget: &mut Budget, depth: usize) -> Result<Value, Problem> {
        if depth > MAX_DEPTH {
            return damaged("a PDF object has too many values inside one another");
        }
        self.skip();
        let value = match self.rest {
            [] | [b'<'] => return Err(Problem::Short),
            [b'<', b'<', ..] => {
                self.rest = &self.rest[2..];
                budget.value(&NULL)?;
                let mut pairs = Vec::new();
                let mut is_name = false;
                loop {
                    self.skip();
                    if self.take(b">>") {
                        return Ok(Value::Dict(Dict::new(pairs)));
                    }
                    if self.rest.len() < 2 {
                        return Err(Problem::Short);
                    }
                    if !self.take(b"/") {
                        if self.take(b")") || (is_name && self.is_after_name()?) {
                            continue;
                        }
                        return damaged("a PDF dictionary has a value without a name");
                    }
                    let key = self.name()?;
                    self.skip();
                    let has_space = self.rest.starts_with(b"/ ");
                    // A name whose value is missing at the end.
                    let value = if self.rest.starts_with(b">>") {
                        Value::Null
                    } else {
                        self.nested(budget, depth + 1)?
                    };
                    budget.key(&key)?;
                    // Some programs write a space before the name too.
                    is_name = matches!(&value, Value::Name(name) if has_space || !name.is_empty());
                    pairs.push((key, value));
                }
            }
            [b'[', ..] => {
                self.rest = &self.rest[1..];
                budget.value(&NULL)?;
                let mut items = Vec::new();
                loop {
                    self.skip();
                    if self.take(b"]") {
                        items.shrink_to_fit();
                        return Ok(Value::Array(items));
                    }
                    items.push(self.nested(budget, depth + 1)?);
                }
            }
            [b'(', ..] => {
                self.rest = &self.rest[1..];
                Value::String(self.literal()?)
            }
            [b'<', ..] => {
                self.rest = &self.rest[1..];
                Value::String(self.hex()?)
            }
            [b'/', ..] => {
                self.rest = &self.rest[1..];
                Value::Name(self.name()?)
            }
            _ => self.atom()?,
        };
        budget.value(&value)?;
        Ok(value)
    }

    /// A number, a reference or a keyword.
    fn atom(&mut self) -> Result<Value, Problem> {
        self.skip();
        let start = self.rest;
        let mut word = self.word()?;
        // Some programs write the end of an object right after its number.
        if let Some(value) = word.strip_suffix(b"endobj")
            && !value.is_empty()
        {
            (word, self.rest) = start.split_at(value.len());
        }
        if let Some(number) = digits(word) {
            let mut ahead = *self;
            let reference = |ahead: &mut Self| -> Result<Option<Reference>, Problem> {
                let Some(generation) = digits(ahead.word()?) else {
                    return Ok(None);
                };
                let found = ahead.word()? == b"R";
                let reference = u32::try_from(number).ok().zip(generation.try_into().ok());
                Ok(reference.filter(|_| found))
            };
            match reference(&mut ahead) {
                Ok(Some(reference)) => {
                    *self = ahead;
                    return Ok(Value::Reference(reference));
                }
                // What comes next decides whether this is a reference.
                Err(Problem::Short) if !self.last => return Err(Problem::Short),
                _ => {}
            }
        }
        match word {
            b"true" => Ok(Value::Bool(true)),
            b"false" => Ok(Value::Bool(false)),
            b"null" => Ok(Value::Null),
            _ => match number(word) {
                Some(value) => Ok(value),
                // Readers go past a word that they do not know. A word that
                // ends the object means that the value is missing.
                None if !word.is_empty() && !ENDS.contains(&word) => {
                    // Some programs put a text between double quotes.
                    self.odd |= !(word.len() > 1 && word[0] == b'"' && word.ends_with(b"\""));
                    Ok(Value::Null)
                }
                None => damaged("a PDF object has a word that is no value"),
            },
        }
    }
}

/// Words that are never inside a value.
const ENDS: [&[u8]; 7] = [
    b"obj",
    b"endobj",
    b"stream",
    b"endstream",
    b"xref",
    b"trailer",
    b"startxref",
];

fn digits(word: &[u8]) -> Option<u64> {
    if word.is_empty() || !word.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(word).ok()?.parse().ok()
}

fn number(word: &[u8]) -> Option<Value> {
    let text = std::str::from_utf8(word).ok()?;
    if let Ok(value) = text.parse() {
        return Some(Value::Integer(value));
    }
    // Programs write `--5` and `1.2-3` too, which other readers take as -5
    // and 1.2.
    let sign = text.len() - text.trim_start_matches(['+', '-']).len();
    let digits = &text[sign..];
    let end = digits.find('-').unwrap_or(digits.len());
    let digits = &digits[..end];
    if !digits
        .bytes()
        .all(|byte| byte.is_ascii_digit() || byte == b'.')
        || !digits.bytes().any(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let value: f64 = digits.parse().ok()?;
    Some(Value::Real(if text.starts_with('-') {
        -value
    } else {
        value
    }))
}

/// A name or text of the document for an error, in one line.
pub(super) fn quoted(raw: &[u8]) -> String {
    let part = &raw[..raw.len().min(QUOTED)];
    let more = if part.len() < raw.len() { "…" } else { "" };
    format!("{}{more}", text(part).escape_debug())
}

/// The text of a text string (ISO 32000-1, 7.9.2.2): UTF-16 or UTF-8 with a
/// mark, or PDFDocEncoding.
pub(super) fn text(raw: &[u8]) -> String {
    let utf16 = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        let (units, _) = rest.as_chunks::<2>();
        let units: Vec<u16> = units.iter().map(|&bytes| unit(bytes)).collect();
        without_language(&String::from_utf16_lossy(&units))
    };
    match raw {
        [0xfe, 0xff, rest @ ..] => utf16(rest, u16::from_be_bytes),
        [0xff, 0xfe, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xef, 0xbb, 0xbf, rest @ ..] => without_language(&String::from_utf8_lossy(rest)),
        // Some programs write UTF-8 without a mark. PDFDocEncoding text that
        // is also valid UTF-8 outside ASCII does not occur in words.
        _ => match std::str::from_utf8(raw) {
            Ok(text) if !raw.is_ascii() => text.to_owned(),
            _ => raw.iter().map(|&byte| pdf_doc(byte)).collect(),
        },
    }
}

/// Text without the escape sequences that name its language.
fn without_language(text: &str) -> String {
    let mut parts = text.split('\u{1b}');
    let mut plain = parts.next().unwrap_or_default().to_owned();
    // The text between two escapes is a language code.
    let mut inside = true;
    for part in parts {
        if !inside {
            plain.push_str(part);
        }
        inside = !inside;
    }
    plain
}

/// The characters of PDFDocEncoding that are not those of Latin-1.
const PDF_DOC: [(u8, char); 41] = [
    (0x18, '\u{02d8}'),
    (0x19, '\u{02c7}'),
    (0x1a, '\u{02c6}'),
    (0x1b, '\u{02d9}'),
    (0x1c, '\u{02dd}'),
    (0x1d, '\u{02db}'),
    (0x1e, '\u{02da}'),
    (0x1f, '\u{02dc}'),
    (0x7f, '\u{fffd}'),
    (0x80, '\u{2022}'),
    (0x81, '\u{2020}'),
    (0x82, '\u{2021}'),
    (0x83, '\u{2026}'),
    (0x84, '\u{2014}'),
    (0x85, '\u{2013}'),
    (0x86, '\u{0192}'),
    (0x87, '\u{2044}'),
    (0x88, '\u{2039}'),
    (0x89, '\u{203a}'),
    (0x8a, '\u{2212}'),
    (0x8b, '\u{2030}'),
    (0x8c, '\u{201e}'),
    (0x8d, '\u{201c}'),
    (0x8e, '\u{201d}'),
    (0x8f, '\u{2018}'),
    (0x90, '\u{2019}'),
    (0x91, '\u{201a}'),
    (0x92, '\u{2122}'),
    (0x93, '\u{fb01}'),
    (0x94, '\u{fb02}'),
    (0x95, '\u{0141}'),
    (0x96, '\u{0152}'),
    (0x97, '\u{0160}'),
    (0x98, '\u{0178}'),
    (0x99, '\u{017d}'),
    (0x9a, '\u{0131}'),
    (0x9b, '\u{0142}'),
    (0x9c, '\u{0153}'),
    (0x9d, '\u{0161}'),
    (0x9e, '\u{017e}'),
    (0xa0, '\u{20ac}'),
];

fn pdf_doc(byte: u8) -> char {
    PDF_DOC
        .iter()
        .find(|(code, _)| *code == byte)
        .map_or(char::from(byte), |(_, letter)| *letter)
}

/// `text` in PDFDocEncoding, or `None` when a character is not in it.
pub(super) fn to_pdf_doc(text: &str) -> Option<Vec<u8>> {
    text.chars()
        .map(|letter| {
            let special = PDF_DOC.iter().find(|(_, found)| *found == letter);
            match special {
                Some((code, _)) => Some(*code),
                None => u8::try_from(u32::from(letter))
                    .ok()
                    .filter(|&code| pdf_doc(code) == letter),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn budget() -> Budget {
        Budget::new(&ArchiveLimits::default(), &CancellationToken::new())
    }

    fn value(text: &[u8]) -> Result<Value, Problem> {
        Cursor::whole(text).value(&mut budget())
    }

    #[test]
    fn values_are_read_as_other_readers_read_them() {
        for (text, expected) in [
            (&b"12 0 R"[..], Value::Reference((12, 0))),
            (b"12 0", Value::Integer(12)),
            (b"12 70000 R", Value::Integer(12)),
            (b"-.5", Value::Real(-0.5)),
            (b"4.", Value::Real(4.0)),
            (b"--5", Value::Real(-5.0)),
            (b"+17", Value::Integer(17)),
            (b"null", Value::Null),
            (b"/A#20b#zz", Value::Name(b"A b#zz".to_vec())),
            (b"<48 65 6c6>", Value::String(b"Hel`".to_vec())),
            (
                b"(a\\(b(c)\\051\\\r\nd\\53\r\n)",
                Value::String(b"a(b(c))d+\n".to_vec()),
            ),
            (
                b"[1 2 R % comment\n]",
                Value::Array(vec![Value::Reference((1, 2))]),
            ),
        ] {
            assert_eq!(
                value(text).unwrap(),
                expected,
                "{}",
                String::from_utf8_lossy(text)
            );
        }
        let dict = value(b"<</A 1/B<</C/D>>/A 2/E>>").unwrap();
        let dict = dict.dict().unwrap();
        assert_eq!(dict.get("A"), Some(&Value::Integer(2)));
        assert!(dict.get("B").unwrap().dict().unwrap().is("C", "D"));
        assert!(!dict.has("E"));
    }

    #[test]
    fn a_value_that_can_go_on_is_short_and_not_wrong() {
        for text in [
            &b"12"[..],
            b"12 0",
            b"12 0 R",
            b"/Nam",
            b"(open",
            b"<<",
            b"<</A 1",
            b"<</A 1>",
            b"[1 2",
            b"<",
            b"tru",
            b"% only a comment",
        ] {
            let mut cursor = Cursor::new(text, false);
            assert!(
                matches!(cursor.value(&mut budget()), Err(Problem::Short)),
                "{}",
                String::from_utf8_lossy(text)
            );
        }
        for text in [&b"endobj "[..], b"<< 1 2 >>", b") "] {
            assert!(matches!(value(text), Err(Problem::Damaged(_))));
        }
    }

    /// What a value takes in memory, as the allocator sees it.
    fn heap(value: &Value) -> usize {
        // An allocation is a multiple of 16 bytes and has a header.
        let block = |bytes: usize| if bytes == 0 { 0 } else { bytes + 16 };
        match value {
            Value::Name(bytes) | Value::String(bytes) => block(bytes.capacity()),
            Value::Array(items) => {
                block(items.capacity() * size_of::<Value>()) + items.iter().map(heap).sum::<usize>()
            }
            Value::Dict(Dict(pairs)) => {
                let keys = pairs
                    .iter()
                    .map(|(key, value)| block(key.capacity()) + heap(value));
                block(pairs.capacity() * size_of::<(Vec<u8>, Value)>()) + keys.sum::<usize>()
            }
            _ => 0,
        }
    }

    #[test]
    fn what_is_counted_is_what_the_values_take() {
        assert_eq!(size_of::<Value>(), 32);
        for (what, part) in [
            ("small dictionaries", "<</A 1>>"),
            ("empty dictionaries", "<<>>"),
            ("nested dictionaries", "<</A<</B<</C 1>>>>>>"),
            ("large dictionaries", "<</A 1/B 2/C 3/D 4/E 5/F 6/G 7>>"),
            ("small lists", "[1]"),
            ("names", "/A "),
            ("texts", "(a)"),
            ("numbers", "1 "),
        ] {
            let text = format!("[{}]", part.repeat(10_000));
            let mut budget = budget();
            let value = Cursor::whole(text.as_bytes()).value(&mut budget).unwrap();
            let (counted, taken) = (budget.held(), heap(&value) as u64);
            assert!(counted >= taken, "{what}: {counted} counted, {taken} taken");
            assert!(
                counted <= 5 * taken,
                "{what}: {counted} counted, {taken} taken"
            );
            let copy = budget.copy(&value).unwrap();
            assert_eq!((budget.held(), copy), (2 * counted, value), "{what}");
        }
    }

    #[test]
    fn nesting_and_memory_have_a_limit() {
        assert!(matches!(
            value(&b"[".repeat(100_000)),
            Err(Problem::Damaged(_))
        ));
        let limits = ArchiveLimits {
            max_metadata_bytes: 10_000,
            ..ArchiveLimits::default()
        };
        let mut budget = Budget::new(&limits, &CancellationToken::new());
        let many = [&b"["[..], &b"1 ".repeat(1000), b"]"].concat();
        assert!(matches!(
            Cursor::whole(&many).value(&mut budget),
            Err(Problem::Stop(ArchiveError::LimitExceeded(_)))
        ));
        let cancel = CancellationToken::new();
        cancel.cancel();
        let mut budget = Budget::new(&ArchiveLimits::default(), &cancel);
        let many = [&b"["[..], &b"1 ".repeat(5000), b"]"].concat();
        assert!(matches!(
            Cursor::whole(&many).value(&mut budget),
            Err(Problem::Stop(ArchiveError::Cancelled))
        ));
    }

    #[test]
    fn text_strings_have_three_encodings() {
        assert_eq!(text(b"\xfe\xff\x04\x16\x00a"), "Жa");
        assert_eq!(text(b"\xff\xfe\x16\x04"), "Ж");
        assert_eq!(text(b"\xef\xbb\xbf\xd0\x96"), "Ж");
        assert_eq!(text(b"caf\xe9 \x80\xa0"), "café •€");
        assert_eq!(text("données".as_bytes()), "données");
        assert_eq!(text(b"\xfe\xff\0\x1b\0e\0n\0\x1b\0h\0i"), "hi");
        assert_eq!(to_pdf_doc("é•€").unwrap(), b"\xe9\x80\xa0");
        assert_eq!(to_pdf_doc("Ж"), None);
    }
}
