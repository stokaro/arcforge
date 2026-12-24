//! The archives of Ren'Py: RPA-2.0 and RPA-3.0, whose header says where the
//! index is, and RPA-1.0, whose index is a file of its own beside the data.
//! The index is compressed with zlib. Files are stored as they are and have
//! no checksum. The layout follows `renpy/loader.py` of Ren'Py (MIT), read as
//! a description.

mod pickle;

use std::io::Read as _;

use flate2::read::ZlibDecoder;
use flate2::{Decompress, FlushDecompress};

use super::{
    Archive, BudgetReader, CHUNK, Checked, Kind, List, MAX_NAME, Member, Opening, RENPY, STORED,
    Sums, invalid, unsupported,
};
use crate::archive::installshield::{Beside, SetSource};
use crate::archive::registry::OpenedArchive;
use crate::archive::source::{SidecarKind, SourceWindow};
use crate::archive::{ArchiveError, FormatDetail, NameResolution};
use std::fmt;
use std::io::{Seek as _, SeekFrom};
use std::sync::Arc;

const NAME: &str = "Ren'Py RPA";

/// Signatures of archives that other programs write for Ren'Py games. Ren'Py
/// itself has none of them.
const FOREIGN: [&[u8]; 2] = [b"ALT-1.0", b"ZiX-12"];

fn broken(problem: impl fmt::Display) -> ArchiveError {
    invalid(NAME, format_args!("the index cannot be read: {problem}"))
}

/// A run of bytes of a file.
#[derive(Debug)]
struct Piece {
    /// The first bytes, which are only in the index. The archiver of the
    /// first versions with RPA-3.0 moved 16 bytes of each file there.
    start: Vec<u8>,
    /// Where the other bytes are.
    at: u64,
    /// Of the start and the other bytes together, as Ren'Py counts them.
    length: u64,
}

impl Piece {
    /// The bytes that are not in the index.
    fn rest(&self) -> u64 {
        self.length.saturating_sub(self.start.len() as u64)
    }
}

/// A file in the index.
#[derive(Debug)]
struct Row {
    name: Vec<u8>,
    unicode: bool,
    pieces: Vec<Piece>,
}

pub(super) fn recognizes(prefix: &[u8]) -> bool {
    let version = |rest: &[u8]| matches!(rest, [major, b'.', minor, ..] if major.is_ascii_digit() && minor.is_ascii_digit());
    prefix.strip_prefix(b"RPA-").is_some_and(version)
        || FOREIGN
            .iter()
            .any(|&signature| prefix.starts_with(signature))
}

/// Whether a file named `name` that starts with `prefix` can be the index of
/// an RPA-1.0, which has no signature: a zlib stream that starts with a dict
/// in a pickle. The open reads the whole index before it takes the file.
pub(super) fn is_index(name: &str, prefix: &[u8]) -> bool {
    let named = name
        .rsplit_once('.')
        .is_some_and(|(_, extension)| extension.eq_ignore_ascii_case("rpi"));
    let [method, flags, ..] = *prefix else {
        return false;
    };
    if !named || method & 0x0F != 8 || !u16::from_be_bytes([method, flags]).is_multiple_of(31) {
        return false;
    }
    let mut start = [0; 12];
    let mut decoder = Decompress::new(true);
    if decoder
        .decompress(prefix, &mut start, FlushDecompress::None)
        .is_err()
    {
        return false;
    }
    let start = &start[..decoder.total_out() as usize];
    // PROTO, then a FRAME in the later protocols, then EMPTY_DICT.
    match start {
        [0x80, 2..=5, 0x95, frame @ ..] => frame.get(8) == Some(&b'}'),
        [0x80, 2..=5, b'}', ..] => true,
        _ => false,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Version {
    /// With the data in another file.
    One,
    Two,
    Three,
}

#[derive(Debug)]
struct Rpa {
    version: Version,
    /// The file with the data of an RPA-1.0.
    data: Option<String>,
}

#[derive(Debug)]
struct Pieces {
    unicode: bool,
    /// With their offsets in the source.
    pieces: Vec<Piece>,
}

impl Kind for Rpa {
    const NAME: &'static str = NAME;
    const FORMAT: &'static str = RENPY;
    const CHECKSUMS: bool = false;
    type Body = Pieces;
    type State = ();

    fn utf8(&self, member: &Member<Pieces>) -> bool {
        member.body.unicode
    }

    fn decode(
        &self,
        member: &Member<Pieces>,
        _state: &mut (),
        reader: &mut BudgetReader,
        output: &mut Checked<'_>,
    ) -> Result<(), ArchiveError> {
        for piece in &member.body.pieces {
            let start = (piece.length - piece.rest()) as usize;
            output.take(&piece.start[..start])?;
            output.copy(reader, piece.at, piece.rest(), &mut |_| {})?;
        }
        Ok(())
    }

    fn path(&self, _member: &Member<Pieces>, _name: &mut NameResolution) {}

    fn window(&self, member: &Member<Pieces>) -> Option<SourceWindow> {
        match member.body.pieces.as_slice() {
            [piece] if piece.start.is_empty() => SourceWindow::new(piece.at, piece.length).ok(),
            _ => None,
        }
    }

    fn details(&self, member: Option<&Member<Pieces>>) -> Vec<FormatDetail> {
        if let Some(member) = member {
            let pieces = &member.body.pieces;
            let start: usize = pieces.iter().map(|piece| piece.start.len()).sum();
            let mut details = Vec::new();
            if pieces.len() > 1 {
                details.push(FormatDetail::new("Parts", pieces.len().to_string()));
            }
            if start > 0 {
                details.push(FormatDetail::new(
                    "In the index",
                    format!("the first {start} bytes"),
                ));
            }
            return details;
        }
        let version = match self.version {
            Version::One => "1.0",
            Version::Two => "2.0",
            Version::Three => "3.0",
        };
        let mut details = vec![FormatDetail::new("RPA version", version.into())];
        if let Some(data) = &self.data {
            details.push(FormatDetail::new("Data file", data.clone()));
        }
        details
    }

    fn checks(&self) -> Vec<String> {
        vec!["The format has no checksum for the files, so only their lengths are compared.".into()]
    }
}

pub(super) fn open(
    mut opening: Opening<'_>,
    mut reader: BudgetReader,
    name: &str,
    mut beside: Beside<'_>,
) -> Result<OpenedArchive, ArchiveError> {
    let mut head = [0; 40];
    let length = reader.len().min(head.len() as u64) as usize;
    reader.read_at(0, &mut head[..length])?;
    let head = &head[..length];
    let (version, at, key) = match head.get(..8) {
        Some(b"RPA-2.0 ") => (Version::Two, hexadecimal(head, 8, 16)?, 0),
        Some(b"RPA-3.0 ") => (
            Version::Three,
            hexadecimal(head, 8, 16)?,
            hexadecimal(head, 25, 8)?,
        ),
        _ if recognizes(head) => {
            let signature = String::from_utf8_lossy(&head[..7]).into_owned();
            return Err(unsupported(
                NAME,
                format_args!(
                    "this is {signature}, which Ren'Py itself does not write. ArcForge reads RPA-1.0, RPA-2.0 and RPA-3.0"
                ),
            ));
        }
        _ => (Version::One, 0, 0),
    };
    let rows = index(&opening, &mut reader, at)?;

    // The index is whole, so the file is what its name says and its data can
    // be looked for.
    let (mut base, mut end, mut data) = (0, opening.source.len(), None);
    if version == Version::One {
        let file = format!(
            "{}.rpa",
            name.rsplit_once('.').map_or(name, |(stem, _)| stem)
        );
        let found = beside.open(SidecarKind::Data, std::slice::from_ref(&file))?;
        let mut set = SetSource::new(&opening.source)?;
        set.push(Arc::clone(&opening.source))?;
        base = set.push(found)?;
        opening.source = Arc::new(set);
        end = opening.source.len();
        data = Some(file);
    }

    let count = rows.len() as u64;
    let mut list = List::new(opening.limits);
    for (done, row) in rows.into_iter().enumerate() {
        if done % 1024 == 0 {
            opening.cancel.check()?;
            opening.report(done as u64, count);
        }
        if row.name.len() > MAX_NAME {
            return Err(broken("a name in it is too long"));
        }
        list.push(member(row, key, base, end, version)?)?;
    }
    let read = reader.bytes_read();
    let facts = [at, key, base, version as u64];
    opening.finish(
        Archive {
            kind: Rpa { version, data },
            members: list.members,
            warnings: Vec::new(),
        },
        &facts,
        read,
    )
}

/// The number of `digits` at `at` in the header.
fn hexadecimal(head: &[u8], at: usize, digits: usize) -> Result<u64, ArchiveError> {
    head.get(at..at + digits)
        .filter(|text| text.iter().all(u8::is_ascii_hexdigit))
        .and_then(|text| std::str::from_utf8(text).ok())
        .and_then(|text| u64::from_str_radix(text, 16).ok())
        .ok_or_else(|| invalid(NAME, "its header does not say where the index is"))
}

/// The rows of the index at `at`.
fn index(
    opening: &Opening<'_>,
    reader: &mut BudgetReader,
    at: u64,
) -> Result<Vec<Row>, ArchiveError> {
    if at >= reader.len() {
        return Err(broken("it lies outside the file"));
    }
    reader.seek(SeekFrom::Start(at))?;
    let most = usize::try_from(opening.limits.max_metadata_bytes).unwrap_or(usize::MAX);
    let mut decoder = ZlibDecoder::new(reader);
    let mut index = Vec::new();
    let mut chunk = vec![0; CHUNK];
    loop {
        let read = decoder
            .read(&mut chunk)
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::InvalidInput | std::io::ErrorKind::InvalidData => {
                    broken("its zlib data is damaged")
                }
                std::io::ErrorKind::UnexpectedEof => broken("its zlib data is cut short"),
                _ => error.into(),
            })?;
        if read == 0 {
            break;
        }
        if index.len() + read > most {
            return Err(ArchiveError::LimitExceeded("archive metadata bytes".into()));
        }
        index.extend_from_slice(&chunk[..read]);
    }
    pickle::rows(&index, most, opening.cancel)
}

fn member(
    row: Row,
    key: u64,
    base: u64,
    end: u64,
    version: Version,
) -> Result<Member<Pieces>, ArchiveError> {
    let mut size = 0_u64;
    let mut pieces = row.pieces;
    for piece in &mut pieces {
        piece.length ^= key;
        size = size
            .checked_add(piece.length)
            .ok_or_else(|| broken("a size in it is not possible"))?;
        piece.at = (piece.at ^ key)
            .checked_add(base)
            .ok_or_else(|| broken("a place in it is not possible"))?;
        // Without a signature, only an index that fits its data shows that
        // the two files are an archive.
        let last = piece.at.checked_add(piece.rest());
        if version == Version::One && last.is_none_or(|last| last > end) {
            return Err(broken("a place in it lies outside the .rpa file"));
        }
    }
    Ok(Member {
        name: row.name,
        size,
        packed: size,
        at: pieces.first().map_or(base, |piece| piece.at),
        sums: Sums::default(),
        codec: Some(STORED.into()),
        encrypted: false,
        refusal: None,
        body: Pieces {
            unicode: row.unicode,
            pieces,
        },
    })
}
