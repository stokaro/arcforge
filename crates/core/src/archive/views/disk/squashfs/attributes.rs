//! Extended attributes, for Info. Inodes refer to sets of names and values in
//! a table of their own. Extraction does not write them, so damage here leaves
//! the files as they are.
use super::table::{Blocks, Lookup, Table};
use super::{ABSENT, ArchiveError, Index, Span, bad, le16, le32, le64};
use crate::archive::FormatDetail;
use std::fmt::Write as _;

/// The value is somewhere else, and this one says where.
const ELSEWHERE: u64 = 0x100;
/// How much of a value Info shows.
const SHOWN: usize = 256;

#[derive(Default)]
pub(super) struct Attributes {
    sets: Vec<u8>,
    pairs: Table,
    /// Where the first block of the names or sets is, or [`ABSENT`].
    pub first: u64,
    damaged: bool,
}

/// Whether the error is about the data, and not about a limit or the source.
fn about_data(error: &ArchiveError) -> bool {
    matches!(
        error,
        ArchiveError::InvalidArchive(_) | ArchiveError::Unsupported(_)
    )
}

impl Attributes {
    pub fn open(
        ix: &mut Index<'_>,
        blocks: &mut Blocks,
        used: Span,
        at: u64,
    ) -> Result<Self, ArchiveError> {
        let absent = Self {
            first: ABSENT,
            ..Self::default()
        };
        if at == ABSENT {
            return Ok(absent);
        }
        match Self::read(ix, blocks, used, at) {
            Err(error) if about_data(&error) => Ok(Self {
                damaged: true,
                ..absent
            }),
            other => other,
        }
    }

    fn read(
        ix: &mut Index<'_>,
        blocks: &mut Blocks,
        used: Span,
        at: u64,
    ) -> Result<Self, ArchiveError> {
        let head = ix.read(used.part(at, 16)?)?;
        let (start, count) = (le64(&head, 0), le32(&head, 8));
        let Lookup { data: sets, first } = blocks.lookup(ix, used, at + 16, count * 16)?;
        if count == 0 {
            return Ok(Self {
                first: ABSENT,
                ..Self::default()
            });
        }
        let len = first
            .checked_sub(start)
            .ok_or_else(|| bad("invalid SquashFS attribute table"))?;
        let pairs = blocks.table(ix, used.part(start, len)?)?;
        Ok(Self {
            sets,
            pairs,
            first: start,
            damaged: false,
        })
    }

    /// The names and values of the set with this number.
    pub fn of(&mut self, ix: &Index<'_>, set: u64) -> Result<Vec<FormatDetail>, ArchiveError> {
        match self.parse(ix, set) {
            Err(error) if about_data(&error) => {
                self.damaged = true;
                Ok(Vec::new())
            }
            other => other,
        }
    }

    fn parse(&self, ix: &Index<'_>, set: u64) -> Result<Vec<FormatDetail>, ArchiveError> {
        let at = usize::try_from(set * 16).map_err(|_| bad("SquashFS attribute set"))?;
        let record = self
            .sets
            .get(at..at + 16)
            .ok_or_else(|| bad("unknown SquashFS attribute set"))?;
        let mut at = self.pairs.location(le64(record, 0))?;
        let mut details = Vec::new();
        for _ in 0..le32(record, 8) {
            ix.check()?;
            let head = self.bytes(at, 4)?;
            let (kind, length) = (le16(head, 0), le16(head, 2) as usize);
            let name = self.bytes(at + 4, length)?;
            at += 4 + length;
            let mut value = self.value(at)?;
            at += 4 + value.len();
            if kind & ELSEWHERE != 0 {
                if value.len() != 8 {
                    return Err(bad("invalid SquashFS attribute reference"));
                }
                value = self.value(self.pairs.location(le64(value, 0))?)?;
            }
            let space = match kind & 0xff {
                0 => "user",
                1 => "trusted",
                2 => "security",
                _ => return Err(bad("unknown SquashFS attribute type")),
            };
            details.push(FormatDetail::new(
                "Extended attribute",
                format!(
                    "{space}.{} = {}",
                    String::from_utf8_lossy(name).escape_debug(),
                    shown(value)
                ),
            ));
        }
        Ok(details)
    }

    fn bytes(&self, at: usize, len: usize) -> Result<&[u8], ArchiveError> {
        self.pairs
            .data
            .get(at..at + len)
            .ok_or_else(|| bad("short SquashFS attribute"))
    }

    fn value(&self, at: usize) -> Result<&[u8], ArchiveError> {
        let len = le32(self.bytes(at, 4)?, 0) as usize;
        self.bytes(at + 4, len)
    }

    pub fn finish(&self, ix: &mut Index<'_>) {
        if self.damaged {
            ix.warnings.push(
                "Some extended attributes of the SquashFS image are damaged. Info leaves them out."
                    .into(),
            );
        }
    }
}

/// Text as it is, and other values as numbers.
fn shown(value: &[u8]) -> String {
    let part = &value[..value.len().min(SHOWN)];
    // Programs often store the zero byte that ends a text.
    let text = std::str::from_utf8(part.strip_suffix(b"\0").unwrap_or(part));
    let mut shown = match text {
        Ok(text) if !text.chars().any(char::is_control) => text.to_owned(),
        _ => part.iter().fold("0x".to_owned(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        }),
    };
    if part.len() < value.len() {
        let _ = write!(shown, "… ({} bytes)", value.len());
    }
    shown
}
