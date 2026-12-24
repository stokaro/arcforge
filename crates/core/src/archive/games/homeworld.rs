//! Homeworld BIG, `RBF1.23`: a table of checksums of the names, sizes and
//! places. The name of each file is masked and lies before its data.

use std::io::{self, BufReader, Read};
use std::sync::Arc;

use super::table::{Codec, MAX_NAME, Member, Opening, Problem, Span, Table};
use super::{HOMEWORLD, unsupported};
use crate::archive::ArchiveError;
use crate::archive::members::CHUNK;
use crate::archive::members::fields::{Fields, Subject};
use crate::archive::members::window::{Sink, Window};
use crate::archive::registry::OpenedArchive;

const SUBJECT: Subject = Subject {
    name: "Homeworld BIG",
    kind: "archive",
};
const SIGNATURE: &[u8; 7] = b"RBF1.23";
/// The signature, the number of files, and whether the table is sorted.
const HEADER: u64 = 15;
const ROW: u64 = 32;
/// The first byte of a name is masked with this one, and each other byte with
/// the byte before it.
const MASK: u8 = 0xd5;

/// The matches of the packed data reach this far back.
const REACH: usize = 4096;
/// Shorter runs are stored as they are.
const SHORTEST: usize = 2;

pub(super) fn recognizes(prefix: &[u8]) -> bool {
    prefix.starts_with(SIGNATURE)
}

struct Row {
    /// The CRC-32 of each half of the name in lowercase.
    sums: [u32; 2],
    name_length: u32,
    stored: u32,
    size: u32,
    at: u32,
    seconds: u32,
    packed: bool,
}

/// The second checksum leaves out the last character of an odd name in the
/// games, and other programs may include it.
fn name_fits(name: &[u8], sums: [u32; 2]) -> bool {
    let name = name.to_ascii_lowercase();
    let half = name.len() / 2;
    let (first, second) = name.split_at(half);
    let second = [&second[..half], second].map(crc32fast::hash);
    crc32fast::hash(first) == sums[0] && second.contains(&sums[1])
}

impl Row {
    fn parse(row: &[u8; ROW as usize]) -> Self {
        let mut words = [0; 7];
        for (word, bytes) in words.iter_mut().zip(row.as_chunks::<4>().0) {
            *word = u32::from_le_bytes(*bytes);
        }
        let [first, second, name_length, stored, size, at, seconds] = words;
        Self {
            sums: [first, second],
            name_length,
            stored,
            size,
            at,
            seconds,
            packed: row[28] != 0,
        }
    }

    /// Where the data is, when the name and the data are between the table
    /// and the end of the archive.
    fn body(&self, table_end: u64, length: u64) -> Option<Span> {
        let at = u64::from(self.at) + u64::from(self.name_length) + 1;
        let body = Span::new(at, self.stored.into());
        let inside = u64::from(self.at) >= table_end
            && (1..=MAX_NAME).contains(&(self.name_length as usize))
            && body.end().is_some_and(|end| end <= length);
        inside.then_some(body)
    }
}

pub(super) fn open(opening: Opening<'_>) -> Result<OpenedArchive, ArchiveError> {
    let mut reader = opening.reader(&opening.selected);
    let length = reader.len();
    let mut fields = Fields::new(&mut reader, SIGNATURE.len() as u64, length, SUBJECT)?;
    let count = u64::from(fields.u32()?);
    fields.skip(4)?;
    let list = count * ROW;
    if HEADER + list > length {
        return Err(SUBJECT.invalid("the list of files is not all in the archive"));
    }
    opening.allow(count, list)?;
    let end = HEADER + list;
    let mut rows = Vec::new();
    for index in 0..count {
        if index.is_multiple_of(1024) {
            opening.cancel.check()?;
        }
        let bytes = fields.array()?;
        let row = Row::parse(&bytes);
        // Homeworld Classic of 2015 has the same signature, and rows of 37
        // bytes with a fixed byte after the length of the name.
        if index == 0 && bytes[12] == 0xa7 && row.body(end, length).is_none() {
            return Err(unsupported(
                "This is an archive of Homeworld Classic, whose list has another layout that ArcForge does not read.",
            ));
        }
        rows.push(row);
    }
    drop(fields);
    // The rows are in the order of the checksums, and the data is in the order
    // of the names.
    rows.sort_by_key(|row| row.at);

    let mut table = Table::new(HOMEWORLD, SUBJECT);
    let outside: Arc<str> = "its name and data are not all in the archive".into();
    let other_size: Arc<str> = "it is not compressed, and the list has two sizes for it".into();
    let (mut lost, mut renamed) = (0_u64, 0_u64);
    for (index, row) in rows.into_iter().enumerate() {
        if index.is_multiple_of(256) {
            opening.cancel.check()?;
            opening.report(index as u64, count);
        }
        let Some(body) = row.body(end, length) else {
            lost += 1;
            table.members.push(Member {
                size: row.size.into(),
                problem: Some(Problem::Damaged(Arc::clone(&outside))),
                ..Member::file(format!("unnamed-{}", index + 1).into_bytes())
            });
            continue;
        };
        let mut name = vec![0; row.name_length as usize];
        reader.read_at(row.at.into(), &mut name)?;
        let mut last = MASK;
        for byte in &mut name {
            *byte ^= last;
            last = *byte;
        }
        renamed += u64::from(!name_fits(&name, row.sums));
        table.members.push(Member {
            size: row.size.into(),
            body,
            codec: if row.packed {
                Codec::Lzss
            } else {
                Codec::Stored
            },
            seconds: (row.seconds > 0).then_some(row.seconds.into()),
            problem: (!row.packed && row.stored != row.size)
                .then(|| Problem::Damaged(Arc::clone(&other_size))),
            ..Member::file(name)
        });
    }
    let files = |count: u64| match count {
        1 => "1 file".to_owned(),
        _ => format!("{count} files"),
    };
    if lost > 0 {
        table.damage = Some(format!(
            "the name and data of {} are not all in the archive",
            files(lost)
        ));
    } else if renamed > 0 {
        table.damage = Some(format!(
            "the name of {} does not match its checksum",
            files(renamed)
        ));
    }
    table.checks.push(
        "The format has checksums of the names, which are compared when the archive is opened, and none of the data. Reading a file compares only its size with the one in the list."
            .into(),
    );
    opening.finish(table)
}

/// Bits from the highest of each byte down.
struct Bits<R> {
    input: BufReader<R>,
    held: u32,
    count: u32,
}

impl<R: Read> Bits<R> {
    /// The next `count` bits, at most 16.
    #[inline]
    fn take(&mut self, count: u32) -> io::Result<u32> {
        while self.count < count {
            let mut byte = [0];
            self.input.read_exact(&mut byte)?;
            self.held = self.held << 8 | u32::from(byte[0]);
            self.count += 8;
        }
        self.count -= count;
        Ok(self.held >> self.count & ((1 << count) - 1))
    }
}

/// What the packed data has next.
enum Token {
    Literal(u8),
    /// A place in the ring and a length.
    Run(usize, usize),
    End,
}

impl<R: Read> Bits<R> {
    /// A bit 1 and a byte, or a bit 0, a place and a length. Place 0 ends the
    /// data.
    fn token(&mut self) -> io::Result<Token> {
        if self.take(1)? == 1 {
            return Ok(Token::Literal(self.take(8)? as u8));
        }
        Ok(match self.take(12)? as usize {
            0 => Token::End,
            place => Token::Run(place, self.take(4)? as usize + SHORTEST),
        })
    }
}

/// Unpack a file of `size` bytes. The data starts at place 1 of the ring.
pub(super) fn unpack(input: impl Read, size: u64, sink: Sink<'_>) -> io::Result<()> {
    let damaged = || io::Error::from(io::ErrorKind::InvalidData);
    let mut bits = Bits {
        input: BufReader::with_capacity(CHUNK, input),
        held: 0,
        count: 0,
    };
    let mut output = Window::new(size, sink);
    let mut at = 1;
    loop {
        let length = match bits.token() {
            Ok(Token::End) => break,
            // Without the end, the size still says that all is there.
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof && output.done() => break,
            Err(error) => return Err(error),
            Ok(_) if output.done() => return Err(damaged()),
            Ok(Token::Literal(byte)) => {
                output.literal(byte)?;
                1
            }
            Ok(Token::Run(place, length)) => {
                let distance = match (at + REACH - place) % REACH {
                    0 => REACH,
                    distance => distance,
                };
                if output.left() < length as u64 || !output.repeat(distance, length)? {
                    return Err(damaged());
                }
                length
            }
        };
        at = (at + length) % REACH;
    }
    output.send()
}
