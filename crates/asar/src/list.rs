//! The list of an archive: a JSON tree of folders with files and links.

use std::fmt;

use serde::Deserialize;
use serde::de::value::MapAccessDeserializer;
use serde::de::{DeserializeSeed, Error as _, IgnoredAny, MapAccess, SeqAccess, Visitor};

use crate::entry::{Checksum, ChecksumProblem, Entry, EntryProblem, File, Kind, Link, Sha256Sums};
use crate::error::{Error, Limit, Result, invalid};
use crate::header::Limits;
use crate::progress::Count;

/// Longer than a path that Linux and macOS accept.
pub(crate) const MAX_PATH: usize = 4095;

/// The paths of a real list take at most a few times its length. A list
/// made to use up the memory can have one long folder with a million files.
const PATHS_PER_LIST: u64 = 64;

/// What the list has in it.
#[derive(Debug)]
pub(crate) struct Listing {
    /// Each folder before what is in it, in the order of the list.
    pub entries: Vec<Entry>,
    /// Whether all names and targets are Unicode.
    pub unicode: bool,
    /// Whether a folder has a name twice.
    pub repeated: bool,
    pub hidden: Hidden,
}

/// The files below links, which are no entries.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Hidden {
    /// Whether one of them is damaged.
    pub damaged: bool,
    /// Where the last of their data ends, from the start of the data.
    pub end: u64,
}

pub(crate) fn path_too_long() -> Error {
    invalid(format_args!("it has a path of more than {MAX_PATH} bytes"))
}

/// Read the list in its own order.
pub(crate) fn parse(json: &[u8], limits: &Limits, count: &mut Count<'_, '_>) -> Result<Listing> {
    let mut build = Build {
        entries: Vec::new(),
        overridden: Vec::new(),
        unicode: true,
        hidden: Hidden::default(),
        paths: 0,
        most_paths: (json.len() as u64)
            .saturating_mul(PATHS_PER_LIST)
            .saturating_add(1 << 20),
        limits,
        count,
        failure: None,
    };
    // serde_json ends at 128 nested values, which is 61 folders.
    let mut json = serde_json::Deserializer::from_slice(json);
    let read = Value {
        build: &mut build,
        index: None,
        depth: 0,
    }
    .deserialize(&mut json)
    .and_then(|()| json.end());
    match (read, build.failure.take()) {
        (_, Some(failure)) => Err(failure),
        (Err(error), None) => Err(invalid(format_args!("its list cannot be read: {error}"))),
        (Ok(()), None) => Ok(build.finish()),
    }
}

struct Build<'a, 'b, 'c> {
    entries: Vec<Entry>,
    /// Entries that a later one with the same name replaces.
    overridden: Vec<u32>,
    unicode: bool,
    hidden: Hidden,
    /// The bytes that the paths of all entries take.
    paths: u64,
    most_paths: u64,
    limits: &'a Limits,
    count: &'a mut Count<'b, 'c>,
    /// Why the list is refused, when it is not for its JSON.
    failure: Option<Error>,
}

impl Build<'_, '_, '_> {
    fn fail<E: serde::de::Error>(&mut self, failure: Error) -> E {
        self.failure = Some(failure);
        E::custom("the list is refused")
    }

    /// Add an entry whose kind is not known yet, and return its index and the
    /// length of its path.
    fn add(&mut self, name: Text, parent: Option<u32>, above: usize) -> Result<(u32, usize)> {
        if self.entries.len().is_multiple_of(1024) {
            self.count.done(self.entries.len() as u64);
            self.count.report()?;
        }
        let path = above + usize::from(above > 0) + name.text.len();
        if path > MAX_PATH {
            return Err(path_too_long());
        }
        self.paths += path as u64;
        if self.paths > self.most_paths {
            return Err(invalid(
                "the paths of its files are many times longer than its list",
            ));
        }
        if self.entries.len() as u64 >= self.limits.max_entries {
            return Err(Error::Limit(Limit::Entries));
        }
        let index = u32::try_from(self.entries.len()).map_err(|_| Error::Limit(Limit::Entries))?;
        self.unicode &= name.raw.is_none();
        self.entries.push(Entry {
            parent,
            name: name.text.into(),
            raw_name: name.raw,
            kind: Kind::Folder,
            unpacked: false,
            overridden: 0,
            problem: None,
        });
        Ok((index, path))
    }

    /// JavaScript and Chromium keep the last of two values with one name.
    fn override_repeated(&mut self, items: &mut [u32]) {
        let entries = &mut self.entries;
        items.sort_unstable_by(|&a, &b| {
            let name = |index: u32| entries[index as usize].raw_name();
            name(a).cmp(name(b)).then(a.cmp(&b))
        });
        for pair in items.windows(2) {
            let (old, new) = (pair[0] as usize, pair[1] as usize);
            if entries[old].raw_name() == entries[new].raw_name() {
                entries[new].overridden = entries[old].overridden + 1;
                self.overridden.push(pair[0]);
            }
        }
    }

    /// Leave out what was added since there were `entries` entries and
    /// `overridden` overridden ones, all of it below one link. Returns how
    /// many entries the list has there.
    fn hide(&mut self, entries: usize, overridden: usize) -> usize {
        self.overridden.truncate(overridden);
        let mut count = 0;
        for entry in self.entries.drain(entries..) {
            count += 1;
            match entry.kind {
                _ if entry.problem.is_some() => self.hidden.damaged = true,
                Kind::File(File { size, offset, .. }) if !entry.unpacked => {
                    let end = offset.unwrap_or(0).saturating_add(size);
                    self.hidden.end = self.hidden.end.max(end);
                }
                Kind::Link(link) => count += link.hidden,
                _ => {}
            }
        }
        count
    }

    /// Leave out the overridden entries with all that is in them.
    fn finish(self) -> Listing {
        let mut entries = self.entries;
        let repeated = !self.overridden.is_empty();
        if repeated {
            let mut out = vec![false; entries.len()];
            for index in self.overridden {
                out[index as usize] = true;
            }
            let mut places = Vec::with_capacity(entries.len());
            let mut next = 0;
            let mut index = 0;
            entries.retain_mut(|entry| {
                // A folder comes before what is in it.
                let gone = out[index] || entry.parent.is_some_and(|at| out[at as usize]);
                out[index] = gone;
                index += 1;
                places.push(next);
                if !gone {
                    next += 1;
                    entry.parent = entry.parent.map(|at| places[at as usize]);
                }
                !gone
            });
        }
        // A vector that grew can have room for twice as many.
        entries.shrink_to_fit();
        Listing {
            entries,
            unicode: self.unicode,
            repeated,
            hidden: self.hidden,
        }
    }
}

/// A text of the list, which JavaScript lets have half of a surrogate pair.
struct Text {
    text: String,
    /// The bytes, when they are not Unicode.
    raw: Option<Box<[u8]>>,
}

impl Text {
    fn new(bytes: &[u8]) -> Self {
        match std::str::from_utf8(bytes) {
            Ok(text) => Self {
                text: text.to_owned(),
                raw: None,
            },
            Err(_) => Self {
                text: readable(bytes),
                raw: Some(bytes.into()),
            },
        }
    }
}

/// `bytes` with one `U+FFFD` for each half of a surrogate pair and for each
/// other part that is not UTF-8.
fn readable(bytes: &[u8]) -> String {
    let mut text = String::new();
    let mut rest = bytes;
    while !rest.is_empty() {
        // serde_json writes a surrogate as UTF-8 would, if it allowed them.
        let half = rest
            .windows(3)
            .position(|part| matches!(part, [0xed, 0xa0..=0xbf, 0x80..=0xbf]));
        let (before, after) = rest.split_at(half.unwrap_or(rest.len()));
        text.push_str(&String::from_utf8_lossy(before));
        rest = after.get(3..).unwrap_or_default();
        if half.is_some() {
            text.push(char::REPLACEMENT_CHARACTER);
        }
    }
    text
}

impl<'de> Deserialize<'de> for Text {
    fn deserialize<D: serde::Deserializer<'de>>(json: D) -> Result<Self, D::Error> {
        struct Bytes;
        impl Visitor<'_> for Bytes {
            type Value = Text;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a text")
            }
            fn visit_bytes<E: serde::de::Error>(self, bytes: &[u8]) -> Result<Text, E> {
                Ok(Text::new(bytes))
            }
            fn visit_str<E: serde::de::Error>(self, text: &str) -> Result<Text, E> {
                Ok(Text::new(text.as_bytes()))
            }
        }
        json.deserialize_bytes(Bytes)
    }
}

/// The value of one name in the list: a folder, a file or a link. The top of
/// the list is a folder too.
struct Value<'a, 'b, 'c, 'd> {
    build: &'a mut Build<'b, 'c, 'd>,
    index: Option<u32>,
    /// The length of its path.
    depth: usize,
}

#[derive(Deserialize)]
#[serde(field_identifier, rename_all = "lowercase")]
enum Field {
    Files,
    Link,
    Size,
    Offset,
    Unpacked,
    Executable,
    Integrity,
    #[serde(other)]
    Other,
}

impl<'de> DeserializeSeed<'de> for Value<'_, '_, '_, '_> {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, json: D) -> Result<(), D::Error> {
        json.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for Value<'_, '_, '_, '_> {
    type Value = ();

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a file, a folder or a link")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<(), M::Error> {
        let overridden = self.build.overridden.len();
        let mut folder = false;
        let mut link: Option<Text> = None;
        let mut size = None;
        let mut offset = None;
        let mut unpacked = false;
        let mut executable = false;
        let mut checksum = Checksum::None;
        while let Some(field) = map.next_key()? {
            match field {
                Field::Files if folder => {
                    return Err(M::Error::custom("a folder with two lists of files"));
                }
                Field::Files => {
                    folder = true;
                    map.next_value_seed(Files {
                        build: &mut *self.build,
                        parent: self.index,
                        above: self.depth,
                    })?;
                }
                Field::Link => link = Some(map.next_value()?),
                Field::Size => size = map.next_value::<Option<Number>>()?,
                Field::Offset => offset = map.next_value::<Option<Number>>()?,
                Field::Unpacked => unpacked = map.next_value::<Option<bool>>()?.unwrap_or(false),
                Field::Executable => {
                    executable = map.next_value::<Option<bool>>()?.unwrap_or(false);
                }
                Field::Integrity => {
                    checksum = map
                        .next_value::<Option<Integrity>>()?
                        .map_or(Checksum::None, Integrity::checksum);
                }
                Field::Other => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        let Some(index) = self.index else {
            return if folder {
                Ok(())
            } else {
                Err(M::Error::custom("the list has no files"))
            };
        };
        let next = index + 1;
        let build = self.build;
        let mut problem = None;
        let kind = if let Some(link) = link {
            let hidden = build.hide(next as usize, overridden);
            build.unicode &= link.raw.is_none();
            Kind::Link(Link {
                target: link.text,
                hidden,
            })
        } else if folder {
            Kind::Folder
        } else {
            let whole = |number: Option<Number>| number.and_then(|number| number.0);
            problem = match (&size, &offset) {
                (None, _) => Some(EntryProblem::NoSize),
                (Some(Number(None)), _) => Some(EntryProblem::Size),
                _ if unpacked => None,
                (_, Some(Number(None))) => Some(EntryProblem::Offset),
                (Some(Number(Some(1..))), None) => Some(EntryProblem::NoOffset),
                _ => None,
            };
            Kind::File(File {
                size: whole(size).unwrap_or(0),
                offset: whole(offset).filter(|_| !unpacked),
                executable,
                checksum,
            })
        };
        let entry = &mut build.entries[index as usize];
        entry.kind = kind;
        entry.unpacked = unpacked;
        entry.problem = problem;
        Ok(())
    }
}

/// The names in a folder with their values.
struct Files<'a, 'b, 'c, 'd> {
    build: &'a mut Build<'b, 'c, 'd>,
    parent: Option<u32>,
    above: usize,
}

impl<'de> DeserializeSeed<'de> for Files<'_, '_, '_, '_> {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, json: D) -> Result<(), D::Error> {
        json.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for Files<'_, '_, '_, '_> {
    type Value = ();

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the files of a folder")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<(), M::Error> {
        let mut items = Vec::new();
        while let Some(name) = map.next_key::<Text>()? {
            let (index, depth) = match self.build.add(name, self.parent, self.above) {
                Ok(added) => added,
                Err(failure) => return Err(self.build.fail(failure)),
            };
            items.push(index);
            map.next_value_seed(Value {
                build: &mut *self.build,
                index: Some(index),
                depth,
            })?;
        }
        self.build.override_repeated(&mut items);
        Ok(())
    }
}

/// A size or an offset. The asar program writes an offset as text, because a
/// JavaScript number cannot hold each one of 64 bits, and a size as a number.
/// Both are read either way. `None` is a number that is not a whole one from
/// 0 on, or a text that is no number.
struct Number(Option<u64>);

impl<'de> Deserialize<'de> for Number {
    fn deserialize<D: serde::Deserializer<'de>>(json: D) -> Result<Self, D::Error> {
        struct Digits;
        impl<'de> Visitor<'de> for Digits {
            type Value = Number;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a number")
            }
            fn visit_u64<E>(self, number: u64) -> Result<Number, E> {
                Ok(Number(Some(number)))
            }
            fn visit_i64<E>(self, number: i64) -> Result<Number, E> {
                Ok(Number(u64::try_from(number).ok()))
            }
            fn visit_f64<E>(self, number: f64) -> Result<Number, E> {
                // 2^64 is the first one that does not fit.
                let whole =
                    number.fract() == 0.0 && (0.0..18_446_744_073_709_551_616.0).contains(&number);
                Ok(Number(whole.then_some(number as u64)))
            }
            fn visit_str<E>(self, text: &str) -> Result<Number, E> {
                // `parse` also takes a plus sign.
                let digits = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
                Ok(Number(digits.then(|| text.parse().ok()).flatten()))
            }
            /// With its feature `arbitrary_precision`, which another crate of
            /// the program can turn on, serde_json gives a number as a map.
            fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<Number, M::Error> {
                let number = serde_json::Number::deserialize(MapAccessDeserializer::new(map))?;
                if let Some(number) = number.as_u64() {
                    return Ok(Number(Some(number)));
                }
                number
                    .as_f64()
                    .map_or(Ok(Number(None)), |number| self.visit_f64(number))
            }
        }
        json.deserialize_any(Digits)
    }
}

/// The number that `json`, the value of a size or an offset, says.
pub(crate) fn number(json: &str) -> Option<u64> {
    serde_json::from_str::<Option<Number>>(json).ok()??.0
}

#[derive(Deserialize)]
struct Integrity {
    algorithm: String,
    hash: Option<Hash>,
    #[serde(rename = "blockSize")]
    block_size: Option<u64>,
    blocks: Option<Blocks>,
}

/// A SHA-256 in hexadecimal digits, or `None` for any other text.
struct Hash(Option<[u8; 32]>);

impl<'de> Deserialize<'de> for Hash {
    fn deserialize<D: serde::Deserializer<'de>>(json: D) -> Result<Self, D::Error> {
        struct Digits;
        impl Visitor<'_> for Digits {
            type Value = Hash;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a checksum")
            }
            fn visit_str<E: serde::de::Error>(self, text: &str) -> Result<Hash, E> {
                let mut hash = [0; 32];
                let digits = text.as_bytes();
                let read = digits.len() == 64
                    && hash.iter_mut().zip(digits.chunks(2)).all(|(byte, pair)| {
                        let digit = |digit: u8| char::from(digit).to_digit(16);
                        match (digit(pair[0]), digit(pair[1])) {
                            (Some(high), Some(low)) => {
                                *byte = (high * 16 + low) as u8;
                                true
                            }
                            _ => false,
                        }
                    });
                Ok(Hash(read.then_some(hash)))
            }
        }
        json.deserialize_str(Digits)
    }
}

/// The checksums of the blocks. When one of them is no SHA-256, none is kept.
/// A wrong one can be shorter than the space that it would take.
struct Blocks(Option<Vec<[u8; 32]>>);

impl<'de> Deserialize<'de> for Blocks {
    fn deserialize<D: serde::Deserializer<'de>>(json: D) -> Result<Self, D::Error> {
        struct Hashes;
        impl<'de> Visitor<'de> for Hashes {
            type Value = Blocks;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("the checksums of the blocks")
            }
            fn visit_seq<S: SeqAccess<'de>>(self, mut list: S) -> Result<Blocks, S::Error> {
                // Most files have one block.
                let mut blocks = Some(Vec::with_capacity(1));
                while let Some(Hash(hash)) = list.next_element()? {
                    match (&mut blocks, hash) {
                        (Some(blocks), Some(hash)) => blocks.push(hash),
                        _ => blocks = None,
                    }
                }
                if let Some(blocks) = &mut blocks {
                    blocks.shrink_to_fit();
                }
                Ok(Blocks(blocks))
            }
        }
        json.deserialize_seq(Hashes)
    }
}

impl Integrity {
    fn checksum(self) -> Checksum {
        if !self.algorithm.eq_ignore_ascii_case("SHA256") {
            return Checksum::Other(self.algorithm.into());
        }
        let Some(Hash(Some(file))) = self.hash else {
            return Checksum::Invalid(ChecksumProblem::File);
        };
        let Some(blocks) = self
            .blocks
            .map_or_else(|| Some(Vec::new()), |blocks| blocks.0)
        else {
            return Checksum::Invalid(ChecksumProblem::Block);
        };
        let block_size = self.block_size.unwrap_or(0);
        if block_size == 0 && !blocks.is_empty() {
            return Checksum::Invalid(ChecksumProblem::BlockSize);
        }
        Checksum::Sha256(Box::new(Sha256Sums {
            file,
            block_size,
            blocks,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::readable;

    #[test]
    fn what_is_not_unicode_is_one_replacement_character() {
        for (bytes, expected) in [
            (&b"a\xed\xa0\x80b"[..], "a\u{fffd}b"),
            (b"\xed\xa0\x80\xed\xb0\x80", "\u{fffd}\u{fffd}"),
            (b"\xff.txt", "\u{fffd}.txt"),
            (b"\xc3", "\u{fffd}"),
            ("퟿".as_bytes(), "\u{d7ff}"),
        ] {
            assert_eq!(readable(bytes), expected, "{bytes:?}");
        }
    }
}
