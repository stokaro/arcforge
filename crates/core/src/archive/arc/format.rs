//! The headers of classic ARC, and the comments that PKPAK and PAK add after
//! the archive. The layout is taken from deark's `modules/arc.c` (MIT-style
//! license); see `docs/reference/deark.md`.

use sha2::{Digest, Sha256};

use crate::archive::ArchiveError;
use crate::archive::members::held::Held;
use crate::archive::provider::BudgetReader;

pub(super) const MARK: u8 = 0x1a;
/// The header of method 1 has no unpacked size.
const SHORT: usize = 25;
const LONG: usize = 29;
/// A name of DOS, 8.3 and the NUL that ends it.
const NAME: usize = 13;

/// The end of the archive, or of a folder in one written by ARC 6.
const END: u8 = 0;
const END_OF_FOLDER: u8 = 31;
pub(super) const FOLDER: u8 = 30;
/// Records of ARC 6 and later about the archive, a file and the system.
pub(super) const ARCHIVE_INFO: u8 = 20;
const SYSTEM_INFO: u8 = 22;

fn le16(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn le32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Header {
    pub method: u8,
    pub name: Vec<u8>,
    pub packed: u32,
    pub date: u16,
    pub time: u16,
    pub crc: u16,
    pub size: u32,
    /// The bytes of the header itself.
    pub length: u64,
}

impl Header {
    fn length(method: u8) -> usize {
        if method == 1 { SHORT } else { LONG }
    }

    /// `bytes` is a header of [`Self::length`] bytes.
    fn parse(bytes: &[u8]) -> Self {
        let method = bytes[1];
        let name = &bytes[2..2 + NAME];
        let end = name.iter().position(|&byte| byte == 0).unwrap_or(NAME);
        let packed = le32(bytes, 15);
        Self {
            method,
            name: name[..end].to_vec(),
            packed,
            date: le16(bytes, 19),
            time: le16(bytes, 21),
            crc: le16(bytes, 23),
            size: if method == 1 {
                packed
            } else {
                le32(bytes, SHORT)
            },
            length: Self::length(method) as u64,
        }
    }

    /// Where the next header starts, from the start of this one.
    pub fn next(&self) -> u64 {
        self.length + u64::from(self.packed)
    }

    /// The first header of a file that starts with `prefix`, when it can be
    /// one of ARC. One byte is a weak signature, so the method and the name
    /// must fit as well.
    pub fn first(prefix: &[u8]) -> Option<Self> {
        let method = *prefix.get(1).filter(|_| prefix[0] == MARK)?;
        if !matches!(method, 1..=11 | ARCHIVE_INFO | FOLDER) {
            return None;
        }
        let bytes = prefix.get(..Self::length(method))?;
        let name = &bytes[2..2 + NAME];
        let end = name.iter().position(|&byte| byte == 0)?;
        let printed = end > 0 && name[..end].iter().all(|&byte| byte >= b' ' && byte != 0x7f);
        (printed || method == ARCHIVE_INFO).then(|| Self::parse(bytes))
    }
}

/// Whether a header, or the mark at the end, can start with `bytes`.
pub(super) fn goes_on(bytes: [u8; 2]) -> bool {
    bytes[0] == MARK && matches!(bytes[1], END..=11 | ARCHIVE_INFO..=SYSTEM_INFO | FOLDER)
}

pub(super) enum Next {
    Header(Header),
    /// The mark at the end of the archive or of a folder, which has 2 bytes.
    End,
    /// No header is here, and why, after "the header at byte N".
    Damaged(&'static str),
}

/// What programs add after the end mark. Files are in the order of their
/// headers, from 0.
#[derive(Debug, Default, Eq, PartialEq)]
pub(super) struct Notes {
    pub archive: Vec<u8>,
    pub files: Vec<(u64, Vec<u8>)>,
    /// The folders of files in a PAK archive.
    pub folders: Vec<(u64, Vec<u8>)>,
    /// Where the notes end.
    pub end: u64,
}

pub(super) struct Headers<'a> {
    pub held: Held<'a>,
    /// Every header read goes into the fingerprint of the archive.
    pub hash: Sha256,
}

impl<'a> Headers<'a> {
    pub fn new(reader: &'a mut BudgetReader, hash: Sha256) -> Self {
        Self {
            held: Held::new(reader),
            hash,
        }
    }

    /// The header at `at`, in a list that goes to `end`.
    pub fn read(&mut self, at: u64, end: u64) -> Result<Next, ArchiveError> {
        const CUT: Next = Next::Damaged("is cut short");
        self.held.reader.check()?;
        let left = end.saturating_sub(at);
        if left < 2 {
            return Ok(CUT);
        }
        let Some(&[mark, method]) = self.held.bytes(at, 2)? else {
            return Ok(CUT);
        };
        if mark != MARK {
            return Ok(Next::Damaged("does not start with the byte 1A"));
        }
        match method {
            END | END_OF_FOLDER => return Ok(Next::End),
            128.. => return Ok(Next::Damaged("is not one of ARC")),
            _ => {}
        }
        let length = Header::length(method);
        if left < length as u64 {
            return Ok(CUT);
        }
        let Some(bytes) = self.held.bytes(at, length)? else {
            return Ok(CUT);
        };
        self.hash.update(at.to_le_bytes());
        self.hash.update(bytes);
        Ok(Next::Header(Header::parse(bytes)))
    }

    /// Whether the last `count` bytes, from `at` on, only fill the file up to
    /// a whole block, as transfers with XMODEM and disks of CP/M do.
    pub fn is_filler(&mut self, at: u64, count: u64) -> Result<bool, ArchiveError> {
        const BLOCK: u64 = 1024;
        if count >= BLOCK {
            return Ok(false);
        }
        let bytes = self.held.bytes(at, count as usize)?.unwrap_or_default();
        Ok(bytes.iter().all(|&byte| byte == 0) || bytes.iter().all(|&byte| byte == MARK))
    }

    /// The comments after the end mark of an archive of `headers` headers,
    /// which ends at `at`. `most` limits the bytes held.
    pub fn notes(&mut self, at: u64, headers: u64, most: u64) -> Result<Notes, ArchiveError> {
        let length = self.held.reader.len();
        let notes = match self.held.bytes(at, 2)? {
            Some(&[0xfe, 0..=3]) => self.pak_notes(at, length, most)?,
            Some(_) => self.pkpak_notes(at, length, headers, most)?,
            None => None,
        };
        let notes = notes.unwrap_or(Notes {
            end: at,
            ..Notes::default()
        });
        for text in std::iter::once(&notes.archive)
            .chain(notes.files.iter().map(|(_, text)| text))
            .chain(notes.folders.iter().map(|(_, text)| text))
        {
            self.hash.update((text.len() as u64).to_le_bytes());
            self.hash.update(text);
        }
        Ok(notes)
    }

    /// PKARC and PKPAK keep comments in records of 32 bytes. `PK AA 55` and
    /// the place of the record that describes them come after the last one.
    fn pkpak_notes(
        &mut self,
        at: u64,
        length: u64,
        headers: u64,
        most: u64,
    ) -> Result<Option<Notes>, ArchiveError> {
        const RECORD: u64 = 32;
        const TAIL: u64 = 8;
        // The tail ends the file, or comes earlier when a transfer filled
        // the file up. It follows a whole number of records.
        let last = length.checked_sub(TAIL).filter(|&last| last > at);
        let records = (1..=headers.saturating_add(10)).map(|count| at + count * RECORD);
        let mut found = None;
        for tail in last
            .into_iter()
            .chain(records.take_while(|&tail| tail + TAIL <= length))
        {
            self.held.reader.check()?;
            let Some(bytes) = self.held.bytes(tail, TAIL as usize)? else {
                break;
            };
            let descriptor = u64::from(le32(bytes, 4));
            if bytes[..4] == *b"PK\xaa\x55" && descriptor >= at && descriptor + 4 <= tail {
                found = Some((tail, descriptor));
                break;
            }
        }
        let Some((tail, descriptor)) = found else {
            return Ok(None);
        };
        if tail - at > most {
            return Err(ArchiveError::LimitExceeded("ARC comment bytes".into()));
        }
        let mut notes = Notes {
            end: tail + TAIL,
            ..Notes::default()
        };
        let (archive, files) = match self.held.bytes(descriptor, 4)? {
            Some(&[b' ', b' ', b' ', 0]) => (true, false),
            Some(&[1, _, _, b' ']) => (false, true),
            Some(&[1, _, _, 0]) => (true, true),
            _ => (false, false),
        };
        if archive
            && descriptor >= at + RECORD
            && let Some(text) = self.held.bytes(descriptor - RECORD, RECORD as usize)?
        {
            notes.archive = trimmed(text);
        }
        if files {
            for file in 0..headers {
                let record = descriptor + (file + 1) * RECORD;
                if record + RECORD > tail {
                    break;
                }
                if let Some(text) = self.held.bytes(record, RECORD as usize)? {
                    let text = trimmed(text);
                    if !text.is_empty() {
                        notes.files.push((file, text));
                    }
                }
            }
        }
        Ok(Some(notes))
    }

    /// PAK keeps records of any length: `FE`, the kind, the number of a file
    /// from 1, or 0 for the archive, the length and the text.
    fn pak_notes(
        &mut self,
        at: u64,
        length: u64,
        most: u64,
    ) -> Result<Option<Notes>, ArchiveError> {
        const HEAD: usize = 8;
        let mut notes = Notes {
            end: at,
            ..Notes::default()
        };
        loop {
            self.held.reader.check()?;
            let Some(&[0xfe, kind]) = self.held.bytes(notes.end, 2)? else {
                break;
            };
            if kind == 0 {
                notes.end += 2;
                break;
            }
            let Some(head) = self.held.bytes(notes.end, HEAD)? else {
                break;
            };
            let file = u64::from(le16(head, 2));
            let count = u64::from(le32(head, 4));
            let text_at = notes.end + HEAD as u64;
            let Some(end) = text_at.checked_add(count).filter(|&end| end <= length) else {
                break;
            };
            if matches!(kind, 1 | 2) {
                if end - at > most {
                    return Err(ArchiveError::LimitExceeded("ARC comment bytes".into()));
                }
                let text = usize::try_from(count)
                    .ok()
                    .map(|count| self.held.bytes(text_at, count))
                    .transpose()?
                    .flatten()
                    .unwrap_or_default()
                    .to_vec();
                match (kind, file.checked_sub(1)) {
                    (1, None) => notes.archive = text,
                    (1, Some(file)) => notes.files.push((file, text)),
                    (_, Some(file)) => notes.folders.push((file, text)),
                    (_, None) => {}
                }
            }
            notes.end = end;
        }
        Ok(Some(notes))
    }
}

/// The text of a record without the spaces that fill it up.
fn trimmed(text: &[u8]) -> Vec<u8> {
    let end = text
        .iter()
        .rposition(|&byte| byte != b' ' && byte != 0)
        .map_or(0, |last| last + 1);
    text[..end].to_vec()
}
