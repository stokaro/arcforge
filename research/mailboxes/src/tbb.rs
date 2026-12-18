//! The Bat! message base (MESSAGES.TBB) and its index (MESSAGES.TBI). The
//! layout is in docs/research/mailboxes.md.

use crate::ndb::{Result, Source, bad, u32_at};

const FILE: u32 = 0x1979_0620;
const RECORD: u32 = 0x1970_0921;
const INDEX: u32 = 0x1947_0101;

/// One message: its bytes are the file's bytes `at..at + size`.
#[derive(Debug, PartialEq, Eq)]
pub struct Mail {
    pub header: u64,
    pub at: u64,
    pub size: u64,
    pub received: u32,
    pub number: u32,
    pub flags: u32,
    pub priority: i32,
}

/// Follows the records from the file header. A record that is not where the
/// one before it ends stops the list, with a warning.
pub fn list(source: &mut Source) -> Result<(Vec<Mail>, Option<String>)> {
    let head = source.read(0, 8)?;
    if u32_at(&head, 0)? != FILE {
        return bad("not a TBB message base");
    }
    let mut at = u64::from(u32_at(&head, 4)?);
    if at < 8 {
        return bad("the message base has an impossible header size");
    }
    let mut mails = Vec::new();
    while at < source.len {
        if source.len - at < 48 {
            return Ok((
                mails,
                Some(format!(
                    "{} bytes at {at} are not a record",
                    source.len - at
                )),
            ));
        }
        let record = source.read(at, 48)?;
        let (head, size) = (
            u64::from(u32_at(&record, 4)?),
            u64::from(u32_at(&record, 36)?),
        );
        if u32_at(&record, 0)? != RECORD || head < 48 {
            return Ok((mails, Some(format!("no message record at {at}"))));
        }
        if at + head + size > source.len {
            return Ok((mails, Some(format!("the message at {at} is cut off"))));
        }
        mails.push(Mail {
            header: at,
            at: at + head,
            size,
            received: u32_at(&record, 12)?,
            number: u32_at(&record, 16)?,
            flags: u32_at(&record, 20)?,
            priority: u32_at(&record, 32)? as i32,
        });
        at += head + size;
    }
    Ok((mails, None))
}

/// Compares an index with its message base: the number of records for which
/// the offset, number, flags, priority and size are the same in both.
pub fn compare_index(index: &mut Source, base: &mut Source) -> Result<(usize, usize)> {
    let head = index.read(0, 36)?;
    if u32_at(&head, 0)? != INDEX {
        return bad("not a TBI index");
    }
    let (start, count) = (u64::from(u32_at(&head, 4)?), u32_at(&head, 12)? as usize);
    let (mails, _) = list(base)?;
    let first = mails.first().map_or(0, |mail| mail.header);
    let mut same = 0;
    for (n, mail) in mails.iter().enumerate().take(count) {
        let row = index.read(start + 32 * n as u64, 32)?;
        let field = |n: usize| u32_at(&row, 4 * n);
        same += usize::from(
            u64::from(field(1)?) == mail.header - first
                && field(2)? == mail.number
                && field(3)? == mail.flags
                && field(6)? as i32 == mail.priority
                && u64::from(field(7)?) == mail.size,
        );
    }
    Ok((same, count))
}
