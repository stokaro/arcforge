use super::super::super::super::{FormatDetail, ModifiedTime, derived::dos_time};
use super::super::super::index::Piece;
use super::super::fat::tree::{Folder, Tree};
use super::super::filesystem::{self, Node, apart};
use super::{ArchiveError, Index, Span, le16, le32, le64};

/// How much of the allocation bitmap is read at a time.
const PAGE: u64 = 4096;

/// The items of a volume, and what is wrong with their records.
#[derive(Default)]
pub(super) struct Items {
    /// The bitmap of the clusters that are in use, and what its record says.
    bitmap: Option<Vec<Span>>,
    /// Items whose records contradict themselves.
    damaged: u64,
    /// Names that are not UTF-16.
    unreadable: u64,
}

/// The records of one file or folder: its own, one for its data and those of
/// its name.
struct Set {
    at: u64,
    count: usize,
    data: Vec<u8>,
}

impl Set {
    fn is_complete(&self) -> bool {
        self.data.len() == (self.count + 1) * 32
    }

    /// Where the records of the name start.
    fn has_layout(&self) -> bool {
        let names = usize::from(self.data[35]).div_ceil(15);
        self.data[32] == 0xc0
            && names != 0
            && self.data.len() >= 64 + names * 32
            && self.data[64..64 + names * 32]
                .as_chunks::<32>()
                .0
                .iter()
                .all(|record| record[0] == 0xc1)
    }
}

impl Items {
    pub fn list(
        &mut self,
        ix: &mut Index<'_>,
        tree: &mut Tree,
        folder: &Folder,
    ) -> Result<(), ArchiveError> {
        let mut set: Option<Set> = None;
        let mut wrong = None;
        let mut hidden = 0;
        // Records after a kind that ArcForge does not know belong to it.
        let mut skipped = false;
        tree.records(ix, folder, |tree, ix, start, records| {
            for (i, record) in records.iter().enumerate() {
                let at = start + 32 * i as u64;
                // The bits say "in use" and "belongs to the record before".
                if record[0] & 0xc0 == 0xc0 {
                    match &mut set {
                        Some(found) => {
                            found.data.extend_from_slice(record);
                            if found.is_complete()
                                && let Some(found) = set.take()
                            {
                                if !found.has_layout() {
                                    wrong = Some(INCOMPLETE);
                                } else if !self.item(ix, tree, folder, &found)? {
                                    hidden += 1;
                                }
                            }
                        }
                        None if !skipped => wrong = Some(INCOMPLETE),
                        None => {}
                    }
                    continue;
                }
                if set.take().is_some() {
                    wrong = Some(INCOMPLETE);
                }
                skipped = false;
                match record[0] {
                    0 => {
                        // Nothing in use can follow the end.
                        if records[i..].iter().any(|record| record[0] & 0x80 != 0) {
                            wrong = Some("it has records behind its end");
                        }
                        return Ok(false);
                    }
                    // Deleted: a known kind without the bit "in use".
                    1..=5 | 0x20..=0x23 | 0x40..=0x43 | 0x60..=0x63 => {}
                    0x85 if (2..=18).contains(&record[1]) => {
                        set = Some(Set {
                            at,
                            count: record[1].into(),
                            data: record.to_vec(),
                        });
                    }
                    0x85 => wrong = Some(INCOMPLETE),
                    // The label, the bitmap and the table of capital letters.
                    0x81..=0x83 if folder.id.is_none() => self.system(ix, tree, record)?,
                    // A kind that a reader may skip.
                    kind if kind & 0xa0 == 0xa0 => skipped = true,
                    _ => {
                        skipped = true;
                        wrong = Some("it has a record of a kind that ArcForge does not know");
                    }
                }
            }
            Ok(true)
        })?;
        if set.is_some() {
            wrong = Some(INCOMPLETE);
        }
        if let Some(reason) = wrong {
            filesystem::damaged_folder(ix, &folder.path, folder.id, reason);
        }
        if hidden != 0 {
            filesystem::long_paths(ix, folder.id, hidden)?;
        }
        Ok(())
    }

    fn system(
        &mut self,
        ix: &mut Index<'_>,
        tree: &mut Tree,
        record: &[u8; 32],
    ) -> Result<(), ArchiveError> {
        // The second bitmap of a volume with two tables has a mark.
        if record[0] == 0x83 || record[0] == 0x81 && record[1] & 1 != 0 {
            return Ok(());
        }
        let place = tree.place(ix, le32(record, 20), Some(le64(record, 24)), false)?;
        tree.keep(ix, &place)?;
        if record[0] == 0x81 && self.bitmap.is_none() {
            self.bitmap = Some(place.areas);
        }
        Ok(())
    }

    /// List one file or folder. `false` when its path is too long.
    fn item(
        &mut self,
        ix: &mut Index<'_>,
        tree: &mut Tree,
        folder: &Folder,
        set: &Set,
    ) -> Result<bool, ArchiveError> {
        let data = set.data.as_slice();
        let flags = le16(data, 4);
        let directory = flags & 16 != 0;
        let units: Vec<u8> = data[64..]
            .as_chunks::<32>()
            .0
            .iter()
            .flat_map(|record| &record[2..])
            .copied()
            .take(usize::from(data[35]) * 2)
            .collect();
        let text = char::decode_utf16(
            units
                .as_chunks::<2>()
                .0
                .iter()
                .map(|unit| u16::from_le_bytes(*unit)),
        );
        let whole = text.clone().all(|unit| unit.is_ok());
        self.unreadable += u64::from(!whole);
        let name: String = text
            .map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect();
        ix.check_count(1)?;
        let path = match filesystem::unix_path(&folder.path, &filesystem::text_component(&name)) {
            Err(ArchiveError::Unsupported(_)) => return Ok(false),
            path => path?,
        };
        let first = le32(data, 52);
        let (valid, size) = (le64(data, 40), le64(data, 56));
        let place = tree.place(ix, first, Some(size), data[33] & 2 != 0)?;
        let sum = checksum(data[..2].iter().chain(&data[4..]).copied());
        let wrong = if sum != le16(data, 2) {
            Some("the checksum of its record does not match")
        } else if valid > size {
            Some("its record has a wrong length")
        } else {
            None
        };
        self.damaged += u64::from(wrong.is_some());
        let parts = if directory {
            Vec::new()
        } else if let Some(reason) = wrong {
            vec![Piece::NotRead {
                reason: format!("Damaged: {reason}."),
                size: Some(size),
                damaged: true,
            }]
        } else if let Some(problem) = tree.loss(&place, valid) {
            vec![problem.piece(Some(size))]
        } else {
            contents(&place.areas, valid, size)
        };
        let (time, modified) = modified(data);
        let id = Node {
            path: path.clone(),
            original: &units,
            at: set.at,
            directory,
            time,
            modified,
            details: vec![
                FormatDetail::new("First cluster", first.to_string()),
                FormatDetail::new("Directory record", set.at.to_string()),
                FormatDetail::new("exFAT attributes", format!("0x{flags:04X}")),
                FormatDetail::new("Valid data length", valid.to_string()),
            ],
        }
        .publish(ix, parts)?;
        if directory {
            if let Some(reason) = wrong {
                filesystem::damaged_folder(ix, &path, Some(id), reason);
            }
            tree.folder(ix, id, path, place)?;
        } else {
            tree.file(ix, id, &place)?;
        }
        Ok(true)
    }

    /// Say what is wrong with several items. `end` is where the image ends.
    pub fn report(&self, ix: &mut Index<'_>, tree: &Tree, end: u64) -> Result<(), ArchiveError> {
        if self.damaged != 0 {
            ix.damaged(match self.damaged {
                1 => "The records of one item of the volume are damaged.".into(),
                count => format!("The records of {count} items of the volume are damaged."),
            });
        }
        filesystem::note_names(ix, self.unreadable, "UTF-16");
        self.unused(ix, tree, end)
    }

    /// Look for items whose clusters the volume calls free. The next file that
    /// is written gets them.
    fn unused(&self, ix: &mut Index<'_>, tree: &Tree, end: u64) -> Result<(), ArchiveError> {
        let Some(bitmap) = &self.bitmap else {
            ix.warnings
                .push("The volume has no list of the clusters that are in use.".into());
            return Ok(());
        };
        let mut page = (u64::MAX, Vec::new());
        let found = tree.entries_without(ix, |ix, (first, count)| {
            let (mut at, stop) = (first - 2, first - 2 + count);
            while at < stop {
                let start = at / (PAGE * 8) * PAGE;
                if start != page.0 {
                    page = (start, read_page(ix, bitmap, start, end)?);
                }
                // What a cut image or a short bitmap lacks says nothing.
                let known = (start + page.1.len() as u64) * 8;
                let is_free = |cluster: u64| {
                    page.1[(cluster / 8 - start) as usize] & (1 << (cluster % 8)) == 0
                };
                if (at..stop.min(known)).any(is_free) {
                    return Ok(false);
                }
                at = (start + PAGE) * 8;
            }
            Ok(true)
        })?;
        if found.is_empty() {
            return Ok(());
        }
        const REASON: &str = "The volume calls a part of its clusters free, so other data can have replaced the contents.";
        for &id in &found {
            ix.row_mut(id).warnings.push(REASON.into());
        }
        ix.doubt = true;
        ix.damaged(format!(
            "The volume calls clusters of {} free, so other data can have replaced their contents.",
            match found.len() {
                1 => "one item".to_owned(),
                count => format!("{count} items"),
            }
        ));
        Ok(())
    }
}

const INCOMPLETE: &str = "the records of an item in it are not complete";

/// Up to a page of the bitmap from the byte `start` on. What cannot be read is
/// left out.
fn read_page(
    ix: &mut Index<'_>,
    areas: &[Span],
    mut start: u64,
    end: u64,
) -> Result<Vec<u8>, ArchiveError> {
    ix.check()?;
    let mut page = Vec::new();
    for area in areas {
        let there = end.saturating_sub(area.at).min(area.len);
        let len = there.saturating_sub(start).min(PAGE - page.len() as u64);
        if len != 0 {
            let Ok(data) = apart(ix.read(area.part(start, len)?))? else {
                break;
            };
            page.extend(data);
        }
        if there < area.len || page.len() as u64 == PAGE {
            break;
        }
        start = start.saturating_sub(area.len);
    }
    Ok(page)
}

fn checksum(bytes: impl Iterator<Item = u8>) -> u64 {
    u64::from(bytes.fold(0u16, |n, b| n.rotate_right(1).wrapping_add(u16::from(b))))
}

fn modified(data: &[u8]) -> (ModifiedTime, Option<String>) {
    let (seconds, _) = dos_time(le16(data, 14) as u16, le16(data, 12) as u16);
    let Some(s) = seconds.filter(|_| data[21] < 200) else {
        return (ModifiedTime::default(), None);
    };
    let local = s + i64::from(data[21] / 100);
    let offset = data[23];
    if offset & 0x80 == 0 {
        let time = ModifiedTime {
            utc_seconds: None,
            dos_seconds: Some(local),
        };
        let display = jiff::Timestamp::from_second(local)
            .ok()
            .map(|t| t.strftime("%Y-%m-%d %H:%M:%S").to_string());
        return (time, display);
    }
    let quarters = ((offset << 1) as i8) >> 1;
    let time = ModifiedTime {
        utc_seconds: Some(local - i64::from(quarters) * 900),
        dos_seconds: None,
    };
    (time, time.in_zone(&jiff::tz::TimeZone::UTC))
}

/// The data of a file up to its valid length, and zeros behind that.
fn contents(areas: &[Span], valid: u64, size: u64) -> Vec<Piece> {
    let mut left = valid;
    let mut out: Vec<_> = areas
        .iter()
        .map(|area| {
            let len = area.len.min(left);
            left -= len;
            Span { at: area.at, len }
        })
        .filter(|area| area.len != 0)
        .map(Piece::Source)
        .collect();
    if size > valid {
        out.push(Piece::Zero(size - valid));
    }
    out
}
