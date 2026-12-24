//! The start of an archive: two nested "pickles" of Chromium, which are
//! little-endian lengths before the value.
//!
//! | Offset | Field |
//! | --- | --- |
//! | 0 | 4, the length of the next field |
//! | 4 | the length of all that follows up to the data |
//! | 8 | the same without this field |
//! | 12 | the length of the JSON |
//! | 16 | the JSON, padded to a multiple of 4 |

use std::fmt;
use std::io::{Read, Seek, SeekFrom};

use sha2::{Digest as _, Sha256};

use crate::CHUNK;
use crate::error::{Error, Limit, Result, invalid};

/// The lengths before the JSON.
const LENGTHS: usize = 16;

/// How much an archive may need when it is opened. Each entry takes about a
/// hundred bytes of memory. Its name, its target and its checksums take no
/// more than in the list, or up to four times as much for text that is not
/// Unicode. Opening takes the list and about twice all that for a moment.
///
/// ```
/// let limits = arcforge_asar::Limits::default().with_max_entries(10_000);
/// assert_eq!(limits.max_entries, 10_000);
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub struct Limits {
    /// The length of the list. The default is 128 MiB.
    pub max_list_bytes: u64,
    /// The files, folders and links in the list. The default is a million.
    pub max_entries: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_list_bytes: 128 << 20,
            max_entries: 1_000_000,
        }
    }
}

impl Limits {
    /// Only the limits of the format: 4 GiB for the list and 2^32 entries.
    pub fn none() -> Self {
        Self {
            max_list_bytes: u64::MAX,
            max_entries: u64::MAX,
        }
    }

    #[must_use]
    pub fn with_max_list_bytes(mut self, bytes: u64) -> Self {
        self.max_list_bytes = bytes;
        self
    }

    #[must_use]
    pub fn with_max_entries(mut self, entries: u64) -> Self {
        self.max_entries = entries;
        self
    }
}

/// Where the JSON and the data are.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Frame {
    list: u32,
    data_start: u64,
}

/// Read the lengths that an archive starts with. The JSON has to fit in the
/// length around it and to start as an object, so few other files pass. The
/// asar program pads the JSON to a multiple of 4. Electron does not need
/// that, and neither does this.
fn frame(prefix: &[u8]) -> Option<Frame> {
    let word = |at: usize| {
        let bytes = prefix.get(at..at + 4)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    };
    let (inner, payload, list) = (word(4)?, word(8)?, word(12)?);
    let fits = word(0)? == 4
        && payload.checked_add(4) == Some(inner)
        && list.checked_add(4).is_some_and(|list| list <= payload)
        && prefix.get(LENGTHS) == Some(&b'{');
    fits.then_some(Frame {
        list,
        data_start: 8 + u64::from(inner),
    })
}

/// The lengths and the list that come before the data.
pub(crate) fn head(json: &str) -> Result<Vec<u8>> {
    let too_long = || Error::Limit(Limit::ListBytes);
    let length = u32::try_from(json.len()).map_err(|_| too_long())?;
    let padded = length.checked_next_multiple_of(4).ok_or_else(too_long)?;
    let inner = padded.checked_add(8).ok_or_else(too_long)?;
    let mut head = Vec::with_capacity(LENGTHS + padded as usize);
    for word in [4, inner, inner - 4, length] {
        head.extend_from_slice(&word.to_le_bytes());
    }
    head.extend_from_slice(json.as_bytes());
    head.resize(LENGTHS + padded as usize, 0);
    Ok(head)
}

/// The list of an archive as it is stored, before it is taken apart.
#[derive(Clone)]
pub struct Header {
    json: Vec<u8>,
    pub(crate) data_start: u64,
    /// The length of the whole archive.
    pub(crate) length: u64,
}

impl fmt::Debug for Header {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Header")
            .field("json", &format_args!("{} bytes", self.json.len()))
            .field("data_start", &self.data_start)
            .field("length", &self.length)
            .finish()
    }
}

impl Header {
    /// Whether a file that starts with `prefix` is an ASAR archive. It needs
    /// the first 17 bytes. A file name does not matter.
    pub fn recognizes(prefix: &[u8]) -> bool {
        frame(prefix).is_some()
    }

    /// Read the list of an archive and nothing else. The archive has to start
    /// at the start of `source` and to end where that ends.
    pub fn read<R: Read + Seek>(mut source: R, limits: &Limits) -> Result<Self> {
        let length = source.seek(SeekFrom::End(0))?;
        let mut lengths = [0; LENGTHS + 1];
        if length < lengths.len() as u64 {
            return Err(invalid("it ends before its list"));
        }
        source.seek(SeekFrom::Start(0))?;
        source.read_exact(&mut lengths)?;
        let Frame { list, data_start } = frame(&lengths)
            .ok_or_else(|| invalid("the lengths at its start do not fit each other"))?;
        if data_start > length {
            return Err(invalid("it ends inside its list"));
        }
        if u64::from(list) > limits.max_list_bytes {
            return Err(Error::Limit(Limit::ListBytes));
        }
        let memory = || Error::Limit(Limit::Memory);
        let size = usize::try_from(list).map_err(|_| memory())?;
        let mut json = Vec::new();
        json.try_reserve_exact(size).map_err(|_| memory())?;
        json.resize(size, 0);
        source.seek(SeekFrom::Start(LENGTHS as u64))?;
        for chunk in json.chunks_mut(CHUNK) {
            source.read_exact(chunk)?;
        }
        Ok(Self {
            json,
            data_start,
            length,
        })
    }

    /// The JSON text of the list, as `getRawHeader` of `@electron/asar`
    /// returns it.
    pub fn json(&self) -> &[u8] {
        &self.json
    }

    /// The checksum that Electron compares with the one stored in the app,
    /// when the app turns that on. See [the overview](crate#electrons-checksum-of-the-list).
    pub fn sha256(&self) -> [u8; 32] {
        Sha256::digest(&self.json).into()
    }

    pub(crate) fn into_json(self) -> Vec<u8> {
        self.json
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The lengths have to fit each other, so other files that start with a 4
    /// are left alone.
    #[test]
    fn only_an_archive_is_recognized() {
        let whole = head(r#"{"files":{}}"#).unwrap();
        assert!(Header::recognizes(&whole));
        assert!(Header::recognizes(&whole[..17]));
        assert!(!Header::recognizes(&whole[..16]));
        for at in [0, 4, 8, 12] {
            let mut bytes = whole.clone();
            bytes[at] ^= 0x10;
            assert!(!Header::recognizes(&bytes), "{at}");
        }
        let mut bytes = whole;
        bytes[16] = b'[';
        assert!(!Header::recognizes(&bytes));
        for list in [u32::MAX, u32::MAX - 3, u32::MAX - 4] {
            let mut bytes = Vec::new();
            for word in [4, u32::MAX, u32::MAX - 4, list] {
                bytes.extend(word.to_le_bytes());
            }
            bytes.push(b'{');
            assert!(!Header::recognizes(&bytes), "{list}");
        }
    }
}
