//! The list of an ASAR archive: a JSON tree in two nested "pickles" of
//! Chromium, which are little-endian lengths before the value.
//!
//! | Offset | Field |
//! | --- | --- |
//! | 0 | 4, the length of the next field |
//! | 4 | the length of all that follows up to the data |
//! | 8 | the same without this field |
//! | 12 | the length of the JSON |
//! | 16 | the JSON, padded to a multiple of 4 |

use std::fmt;

use serde::Deserialize;
use serde::de::{DeserializeSeed, Error as _, IgnoredAny, MapAccess, Visitor};

use super::invalid;
use crate::archive::{ArchiveError, ArchiveLimits, CancellationToken};

/// The lengths before the JSON.
pub(super) const LENGTHS: usize = 16;

/// Longer than a path that Linux and macOS accept.
const MAX_PATH: usize = 4095;

/// The paths of a real list take at most a few times its length. A list
/// made to use up the memory can have one long folder with a million files.
const PATHS_PER_LIST: u64 = 64;

/// Where the JSON and the data are.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Frame {
    pub list: u32,
    pub data_at: u64,
}

/// Read the lengths that an archive starts with. They have to agree with
/// each other, and the JSON has to start as an object, so few other files
/// pass.
pub(super) fn frame(prefix: &[u8]) -> Option<Frame> {
    let word = |at: usize| {
        let bytes = prefix.get(at..at + 4)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    };
    let (inner, payload, list) = (word(4)?, word(8)?, word(12)?);
    let padded = list.checked_add(3)? / 4 * 4;
    let fits = word(0)? == 4
        && payload.checked_add(4) == Some(inner)
        && padded.checked_add(4) == Some(payload)
        && prefix.get(LENGTHS) == Some(&b'{');
    fits.then_some(Frame {
        list,
        data_at: 8 + u64::from(inner),
    })
}

/// The checksum that the list has for a file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Checksum {
    None,
    Sha256(Box<Sha256Sums>),
    /// Another algorithm, by its name.
    Other(Box<str>),
    /// What is wrong with it.
    Invalid(&'static str),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Sha256Sums {
    pub whole: [u8; 32],
    pub block: u64,
    pub blocks: Vec<[u8; 32]>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Kind {
    Folder,
    Link {
        /// The path that it leads to, from the top of the archive.
        target: Box<str>,
        /// How many entries the list has below the link. Old versions of the
        /// asar program wrote them. Electron looks for files where the link
        /// leads to, and never reads these.
        below: usize,
    },
    File {
        size: u64,
        /// From the start of the data. `None` for a file that lies beside the
        /// archive.
        offset: Option<u64>,
        executable: bool,
        checksum: Checksum,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Node {
    /// `None` at the top of the archive.
    pub parent: Option<u32>,
    pub name: Box<str>,
    pub kind: Kind,
    /// Whether the list marks it as lying beside the archive. The asar
    /// program also marks folders and links.
    pub unpacked: bool,
}

/// The names from the top of the archive to node `index`. The list can have
/// any text as a name. Extraction and the resolver of files beside the archive
/// refuse those that would lead somewhere else.
pub(super) fn path(nodes: &[Node], index: usize) -> Vec<&str> {
    let mut names = Vec::new();
    let mut at = Some(index);
    while let Some(node) = at.and_then(|at| nodes.get(at)) {
        names.push(&*node.name);
        // A folder comes before what is in it, so this ends.
        at = node.parent.map(|parent| parent as usize);
    }
    names.reverse();
    names
}

/// Read the list, in its own order: each folder before what is in it.
pub(super) fn parse(
    json: &[u8],
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
) -> Result<Vec<Node>, ArchiveError> {
    let mut build = Build {
        nodes: Vec::new(),
        paths: 0,
        most_paths: (json.len() as u64)
            .saturating_mul(PATHS_PER_LIST)
            .saturating_add(1 << 20),
        limits,
        cancel,
        failure: None,
    };
    // serde_json ends at 128 nested values, which is 61 folders.
    let mut json = serde_json::Deserializer::from_slice(json);
    let read = Entry {
        build: &mut build,
        index: None,
        depth: 0,
    }
    .deserialize(&mut json)
    .and_then(|()| json.end());
    match (read, build.failure) {
        (_, Some(failure)) => Err(failure),
        (Err(error), None) => Err(invalid(format_args!("its list cannot be read: {error}"))),
        (Ok(()), None) => Ok(build.nodes),
    }
}

struct Build<'a> {
    nodes: Vec<Node>,
    /// The bytes that the paths of all nodes take.
    paths: u64,
    most_paths: u64,
    limits: &'a ArchiveLimits,
    cancel: &'a CancellationToken,
    /// Why the list is refused, when it is not for its JSON.
    failure: Option<ArchiveError>,
}

impl Build<'_> {
    fn fail<E: serde::de::Error>(&mut self, failure: ArchiveError) -> E {
        self.failure = Some(failure);
        E::custom("the list is refused")
    }

    /// Add a node whose kind is not known yet, and return its index and the
    /// length of its path.
    fn add(
        &mut self,
        name: String,
        parent: Option<u32>,
        above: usize,
    ) -> Result<(u32, usize), ArchiveError> {
        if self.nodes.len().is_multiple_of(1024) {
            self.cancel.check()?;
        }
        let path = above + usize::from(above > 0) + name.len();
        if path > MAX_PATH {
            return Err(invalid(format_args!(
                "it has a path of more than {MAX_PATH} bytes"
            )));
        }
        self.paths += path as u64;
        if self.paths > self.most_paths {
            return Err(invalid(
                "the paths of its files are many times longer than its list",
            ));
        }
        if self.nodes.len() as u64 >= self.limits.max_entries {
            return Err(ArchiveError::LimitExceeded("ASAR entry count".into()));
        }
        let index = u32::try_from(self.nodes.len())
            .map_err(|_| ArchiveError::LimitExceeded("ASAR entry count".into()))?;
        self.nodes.push(Node {
            parent,
            name: name.into(),
            kind: Kind::Folder,
            unpacked: false,
        });
        Ok((index, path))
    }
}

/// The value of one name in the list: a folder, a file or a link. The top of
/// the list is a folder too.
struct Entry<'a, 'b> {
    build: &'a mut Build<'b>,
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

impl<'de> DeserializeSeed<'de> for Entry<'_, '_> {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, json: D) -> Result<(), D::Error> {
        json.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for Entry<'_, '_> {
    type Value = ();

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a file, a folder or a link")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<(), M::Error> {
        let mut folder = false;
        let mut link: Option<String> = None;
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
                Field::Size => size = Some(map.next_value::<u64>()?),
                Field::Offset => offset = Some(map.next_value::<Offset>()?.0),
                Field::Unpacked => unpacked = map.next_value()?,
                Field::Executable => executable = map.next_value()?,
                Field::Integrity => checksum = map.next_value::<Integrity>()?.checksum(),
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
        let nodes = &mut self.build.nodes;
        let kind = match (link, folder, size) {
            (Some(link), _, _) => {
                let next = index as usize + 1;
                let below = nodes.len() - next;
                nodes.truncate(next);
                Kind::Link {
                    target: link.into(),
                    below,
                }
            }
            (None, true, _) => Kind::Folder,
            (None, false, Some(size)) if unpacked || offset.is_some() => Kind::File {
                size,
                offset: offset.filter(|_| !unpacked),
                executable,
                checksum,
            },
            _ => {
                return Err(M::Error::custom(format_args!(
                    "“{}” is no file, folder or link",
                    nodes[index as usize].name
                )));
            }
        };
        let node = &mut nodes[index as usize];
        node.kind = kind;
        node.unpacked = unpacked;
        Ok(())
    }
}

/// The names in a folder with their values.
struct Files<'a, 'b> {
    build: &'a mut Build<'b>,
    parent: Option<u32>,
    above: usize,
}

impl<'de> DeserializeSeed<'de> for Files<'_, '_> {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, json: D) -> Result<(), D::Error> {
        json.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for Files<'_, '_> {
    type Value = ();

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the files of a folder")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<(), M::Error> {
        while let Some(name) = map.next_key::<String>()? {
            let (index, depth) = match self.build.add(name, self.parent, self.above) {
                Ok(added) => added,
                Err(failure) => return Err(self.build.fail(failure)),
            };
            map.next_value_seed(Entry {
                build: &mut *self.build,
                index: Some(index),
                depth,
            })?;
        }
        Ok(())
    }
}

/// A number of up to 64 bits, which JavaScript cannot hold, as text.
struct Offset(u64);

impl<'de> Deserialize<'de> for Offset {
    fn deserialize<D: serde::Deserializer<'de>>(json: D) -> Result<Self, D::Error> {
        struct Text;
        impl Visitor<'_> for Text {
            type Value = Offset;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("the place of a file as a number in quotes")
            }
            fn visit_str<E: serde::de::Error>(self, text: &str) -> Result<Offset, E> {
                // `parse` also takes a plus sign.
                let digits = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
                digits
                    .then(|| text.parse().ok())
                    .flatten()
                    .map(Offset)
                    .ok_or_else(|| E::invalid_value(serde::de::Unexpected::Str(text), &self))
            }
        }
        json.deserialize_str(Text)
    }
}

#[derive(Deserialize)]
struct Integrity {
    algorithm: String,
    hash: Option<Hash>,
    #[serde(rename = "blockSize")]
    block_size: Option<u64>,
    blocks: Option<Vec<Hash>>,
}

/// A SHA-256 in hexadecimal digits, or `None` for any other text.
struct Hash(Option<[u8; 32]>);

impl<'de> Deserialize<'de> for Hash {
    fn deserialize<D: serde::Deserializer<'de>>(json: D) -> Result<Self, D::Error> {
        struct Text;
        impl Visitor<'_> for Text {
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
        json.deserialize_str(Text)
    }
}

impl Integrity {
    fn checksum(self) -> Checksum {
        if !self.algorithm.eq_ignore_ascii_case("SHA256") {
            return Checksum::Other(self.algorithm.into());
        }
        let Some(Hash(Some(whole))) = self.hash else {
            return Checksum::Invalid("its SHA-256 is not a SHA-256");
        };
        let Some(blocks) = self
            .blocks
            .unwrap_or_default()
            .into_iter()
            .map(|hash| hash.0)
            .collect::<Option<Vec<_>>>()
        else {
            return Checksum::Invalid("the SHA-256 of one of its blocks is not a SHA-256");
        };
        let block = self.block_size.unwrap_or(0);
        if block == 0 && !blocks.is_empty() {
            return Checksum::Invalid("its checksums are for blocks of 0 bytes");
        }
        Checksum::Sha256(Box::new(Sha256Sums {
            whole,
            block,
            blocks,
        }))
    }
}
