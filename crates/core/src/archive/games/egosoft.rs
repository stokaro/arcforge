//! The catalogs of Egosoft's X games: `01.cat` has the list, and `01.dat` has
//! the files one after another. And the files that the games pack once more:
//! a gzip stream that is masked with its first byte.
//!
//! Nothing names a catalog, so all of its lines have to fit.

use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use super::table::{Codec, Index, MAX_NAME, Member, Opening, Problem, Span, Table};
use super::{CATALOG, PACKED, unsupported};
use crate::archive::members::CHUNK;
use crate::archive::members::fields::{Masked, Subject, Sum};
use crate::archive::provider::BudgetReader;
use crate::archive::registry::OpenedArchive;
use crate::archive::source::{SetSource, SidecarKind};
use crate::archive::stream::{StreamFormat, packed_game_name};
use crate::archive::{ArchiveError, FormatDetail};

const SUBJECT: Subject = Subject {
    name: "Egosoft",
    kind: "catalog",
};
const PACKED_SUBJECT: Subject = Subject {
    name: "Egosoft",
    kind: "packed file",
};
/// Every byte of a data file of X2 and X3 is masked with this one.
const DATA_MASK: u8 = 0x33;
/// The first byte of a catalog of X2 and X3 is masked with this one, and each
/// other byte with one more than the byte before it.
const LIST_MASK: u8 = 0xdb;
/// The first byte of a packed file is this one masked as the others are.
const PACKED_MASK: u8 = 0xc8;
/// A line with a path of the length that the other formats allow, and numbers.
const MAX_LINE: usize = MAX_NAME + 100;
/// The masked byte, a gzip header, the shortest data, and the CRC-32 and the
/// size at the end.
const SHORTEST: u64 = 1 + 10 + 2 + 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Style {
    /// X2 and X3: masked text with the name of a data file, and then a path
    /// and a size in each line.
    Masked,
    /// X Rebirth and X4: a path, a size, a time and an MD5 in each line.
    Plain,
}

struct Row<'a> {
    path: &'a [u8],
    size: u64,
    seconds: u64,
    md5: [u8; 16],
}

fn unmask(text: &mut [u8], at: usize) {
    for (index, byte) in text.iter_mut().enumerate() {
        *byte ^= LIST_MASK.wrapping_add((at + index) as u8);
    }
}

fn is_text(text: &[u8]) -> bool {
    !text.is_empty() && text.iter().all(|&byte| byte >= 0x20 && byte != 0x7f)
}

fn lines(text: &[u8]) -> impl Iterator<Item = &[u8]> {
    text.split(|&byte| byte == b'\n')
        .map(|line| line.strip_suffix(b"\r").unwrap_or(line))
        .filter(|line| !line.is_empty())
}

fn number(text: &[u8]) -> Option<u64> {
    let digits = !text.is_empty() && text.iter().all(u8::is_ascii_digit);
    digits.then(|| std::str::from_utf8(text).ok()?.parse().ok())?
}

fn md5(text: &[u8]) -> Option<[u8; 16]> {
    let mut sum = [0; 16];
    let (pairs, []) = text.as_chunks::<2>() else {
        return None;
    };
    if pairs.len() != sum.len() {
        return None;
    }
    let digit = |byte: u8| char::from(byte).to_digit(16);
    for (byte, &[high, low]) in sum.iter_mut().zip(pairs) {
        *byte = (digit(high)? << 4 | digit(low)?) as u8;
    }
    Some(sum)
}

impl Style {
    /// A line of the list. A path may have spaces, so the fields are taken
    /// from the end.
    fn row(self, line: &[u8]) -> Option<Row<'_>> {
        let mut fields = line.rsplitn(if self == Self::Masked { 2 } else { 4 }, |&b| b == b' ');
        let (md5, seconds) = match self {
            Self::Masked => ([0; 16], 0),
            Self::Plain => (md5(fields.next()?)?, number(fields.next()?)?),
        };
        let size = number(fields.next()?)?;
        let path = fields.next().filter(|path| is_text(path))?;
        Some(Row {
            path,
            size,
            seconds,
            md5,
        })
    }
}

fn names_data(line: &[u8]) -> bool {
    let end = line.len().saturating_sub(4);
    is_text(line) && line[end..].eq_ignore_ascii_case(b".dat")
}

/// The name of the catalog without `.cat`.
fn stem(name: &str) -> Option<&str> {
    let (stem, extension) = name.rsplit_once('.')?;
    (!stem.is_empty() && extension.eq_ignore_ascii_case("cat")).then_some(stem)
}

/// The kind of catalog that a file called `name` can be by its first line.
fn style(name: &str, prefix: &[u8]) -> Option<Style> {
    stem(name)?;
    let first = |text: &[u8]| {
        let mut parts = text.splitn(2, |&byte| byte == b'\n');
        let line = parts.next().unwrap_or_default();
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        // Without an end the line goes on after the prefix.
        (line.to_vec(), parts.next().is_some())
    };
    let mut text = prefix.to_vec();
    unmask(&mut text, 0);
    if names_data(&first(&text).0) {
        return Some(Style::Masked);
    }
    let (line, whole) = first(prefix);
    let fits = Style::Plain.row(&line).is_some() || !whole && is_text(&line);
    fits.then_some(Style::Plain)
}

/// The whole text of the list. `None` when a line does not fit. The lines are
/// checked as they are read, so that no more is read of another file than up
/// to its first line that does not fit.
fn list(
    index: &Index<'_>,
    reader: &mut BudgetReader,
    style: Style,
) -> Result<Option<Vec<u8>>, ArchiveError> {
    let length = reader.len();
    index.allow(0, length)?;
    let mut text: Vec<u8> = Vec::new();
    let (mut checked, mut rows, mut total) = (0, 0_u64, 0_u64);
    let mut named = style == Style::Plain;
    while (text.len() as u64) < length {
        index.cancel.check()?;
        let at = text.len();
        let left = length - at as u64;
        let count = usize::try_from(left).map_or(CHUNK, |left| left.min(CHUNK));
        text.resize(at + count, 0);
        reader.read_exact(&mut text[at..])?;
        if style == Style::Masked {
            unmask(&mut text[at..], at);
        }
        // The last line goes on in the next piece.
        let end = if text.len() as u64 == length {
            text.len()
        } else {
            let last = text[checked..].iter().rposition(|&byte| byte == b'\n');
            last.map_or(checked, |last| checked + last + 1)
        };
        if text.len() - end > MAX_LINE {
            return Ok(None);
        }
        for line in lines(&text[checked..end]) {
            if !named {
                if !names_data(line) {
                    return Ok(None);
                }
                named = true;
                continue;
            }
            let sum = style.row(line).and_then(|row| total.checked_add(row.size));
            let Some(sum) = sum else {
                return Ok(None);
            };
            total = sum;
            rows += 1;
            index.allow(rows, 0)?;
        }
        checked = end;
    }
    Ok((rows > 0 || style == Style::Masked && named).then_some(text))
}

pub(super) fn may_start(name: &str, prefix: &[u8]) -> bool {
    style(name, prefix).is_some()
}

pub(super) fn fits(
    index: &Index<'_>,
    reader: &mut BudgetReader,
    name: &str,
    prefix: &[u8],
) -> Result<bool, ArchiveError> {
    match style(name, prefix) {
        Some(style) => Ok(list(index, reader, style)?.is_some()),
        None => Ok(false),
    }
}

fn files(count: usize) -> String {
    match count {
        1 => "1 file has".into(),
        _ => format!("{count} files have"),
    }
}

pub(super) fn open(mut opening: Opening<'_>, prefix: &[u8]) -> Result<OpenedArchive, ArchiveError> {
    let mut reader = opening.reader(&opening.selected);
    let found = match style(opening.name, prefix) {
        Some(style) => list(&opening.index(), &mut reader, style)?.map(|text| (style, text)),
        None => None,
    };
    let (Some((style, text)), Some(stem)) = (found, stem(opening.name)) else {
        return Err(unsupported("This is not a catalog of an X game."));
    };
    let mut table = Table::new(CATALOG, SUBJECT);
    let mut rows = lines(&text);
    if style == Style::Masked {
        let games = "X2 and X3".to_owned();
        table.details.push(FormatDetail::new("Games", games));
        let first = String::from_utf8_lossy(rows.next().unwrap_or_default()).into_owned();
        // The games look for the data by the name of the catalog.
        table
            .details
            .push(FormatDetail::new("Data file named in the catalog", first));
    } else {
        let games = "X Rebirth and X4".to_owned();
        table.details.push(FormatDetail::new("Games", games));
    }

    let wanted = format!("{stem}.dat");
    let data = match opening
        .beside
        .open(SidecarKind::Data, std::slice::from_ref(&wanted))
    {
        Err(ArchiveError::MissingSidecar { .. }) if !opening.beside.asks() => {
            return Err(unsupported(format_args!(
                "“{}” is the list of a catalog. Its files are in “{wanted}”, which is not beside it.",
                opening.name
            )));
        }
        data => data?,
    };
    let mut set = SetSource::new(&opening.selected)?;
    set.push(Arc::clone(&opening.selected))?;
    let length = data.len();
    let start = set.push(data)?;
    table.files = vec![opening.name.to_owned(), wanted.clone()];
    table.volumes = false;

    let outside: Arc<str> = format!("its data is not all in “{wanted}”").into();
    let (mut at, mut cut, mut without, mut read) = (0_u64, 0_usize, 0_usize, 0_u64);
    for (done, line) in rows.enumerate() {
        if done.is_multiple_of(1024) {
            opening.cancel.check()?;
            opening.report(read, text.len() as u64);
        }
        read += line.len() as u64;
        // Each line was read before.
        let Some(row) = style.row(line) else { continue };
        let body = Span::new(start + at, row.size);
        at += row.size;
        let zero = row.md5 == [0; 16];
        let mut member = Member {
            size: row.size,
            body,
            codec: match style {
                Style::Masked => Codec::Masked(DATA_MASK),
                Style::Plain => Codec::Stored,
            },
            sum: if zero { Sum::None } else { Sum::Md5(row.md5) },
            seconds: i64::try_from(row.seconds).ok().filter(|&time| time > 0),
            ..Member::file(row.path.to_vec())
        };
        if at > length {
            member.body = Span::default();
            member.problem = Some(Problem::Damaged(Arc::clone(&outside)));
            cut += 1;
        }
        if style == Style::Plain && zero {
            if row.size > 0 {
                without += 1;
            } else if row.seconds == 0 {
                member.details.push(FormatDetail::new(
                    "Meaning",
                    "The games remove a file of an earlier catalog with such a row.".into(),
                ));
            }
        }
        table.members.push(member);
    }
    if cut > 0 {
        table.damage = Some(match cut {
            1 => format!("the data of 1 file is not all in “{wanted}”"),
            _ => format!("the data of {cut} files is not all in “{wanted}”"),
        });
    } else if at < length {
        table.unlisted = Some(format!(
            "{} bytes at the end of “{wanted}” that the catalog does not list",
            length - at
        ));
    }
    table.checks.push(match (style, without) {
        (Style::Masked, _) => super::SIZE_ONLY.into(),
        (Style::Plain, 0) => "The MD5 of each file is compared when it is read.".into(),
        (Style::Plain, _) => format!(
            "{} no MD5. The MD5 of the others is compared when they are read.",
            files(without)
        ),
    });
    table.set = Some(Arc::new(set));
    opening.finish(table)
}

/// The start of a gzip stream with the mask that the first byte gives.
pub(super) fn recognizes_packed(prefix: &[u8]) -> bool {
    let Some((&[first, ref header @ ..], _)) = prefix.split_first_chunk::<5>() else {
        return false;
    };
    // The bits after the fifth one of the flags are reserved.
    matches!(
        header.map(|byte| byte ^ first ^ PACKED_MASK),
        [0x1f, 0x8b, 8, 0..0x20]
    )
}

pub(super) fn open_packed(
    opening: Opening<'_>,
    prefix: &[u8],
) -> Result<OpenedArchive, ArchiveError> {
    let mut reader = opening.reader(&opening.selected);
    let length = reader.len();
    if length < SHORTEST {
        return Err(PACKED_SUBJECT.invalid("it is cut short"));
    }
    let mask = prefix[0] ^ PACKED_MASK;
    let mut header = [0; 10];
    reader.read_at(1, &mut header)?;
    let mut end = [0; 8];
    reader.read_at(length - 8, &mut end)?;
    for byte in header.iter_mut().chain(&mut end) {
        *byte ^= mask;
    }
    let word = |bytes: &[u8]| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    let (seconds, crc32, size) = (word(&header[4..]), word(&end), word(&end[4..]));

    // The stream has no name for the file.
    let start = Masked::new(prefix.get(1..).unwrap_or_default(), mask);
    let name = packed_game_name(opening.name, start)
        .unwrap_or_else(|| StreamFormat::Gzip.payload_name(Path::new(opening.name)));

    let mut table = Table::new(PACKED, PACKED_SUBJECT);
    table.details.push(FormatDetail::new(
        "Mask",
        format!("each byte is changed with {mask:#04x}"),
    ));
    table.members.push(Member {
        size: size.into(),
        body: Span::new(1, length - 1),
        codec: Codec::MaskedGzip(mask),
        sum: Sum::Crc32(crc32),
        seconds: (seconds > 0).then_some(seconds.into()),
        ..Member::file(name.into_bytes())
    });
    table
        .checks
        .push("The CRC-32 of the file is compared when it is read.".into());
    opening.finish(table)
}
