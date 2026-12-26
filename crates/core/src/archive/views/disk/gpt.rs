//! GUID partition tables, version 1.0. The primary header decides. The backup
//! is for a disk whose first sectors are lost, and an image can grow or be cut
//! after it was partitioned, so what does not match is a warning.
use super::super::index::{Ranges, guid, le16, le64};
use super::{ArchiveError, FormatDetail, Index, Partition, Span, bad, le32};
use std::collections::BTreeSet;

const SECTORS: [u64; 2] = [512, 4096];
const SIGNATURE: &[u8] = b"EFI PART";
/// The size of the fields that version 1.0 defines.
const HEADER: u64 = 92;
const OVERLAP: &str = "Partitions of the table overlap.";
/// A table that a tool writes has 128 or 256 entries.
const MAX_ENTRIES: u64 = 1 << 16;

struct Header {
    sector: u64,
    /// The other header.
    other: u64,
    first: u64,
    last: u64,
    disk: [u8; 16],
    entries: u64,
    count: u64,
    width: u64,
    checksum: u64,
}

/// Whether both describe the same table.
impl PartialEq for Header {
    fn eq(&self, other: &Self) -> bool {
        (
            self.disk,
            self.count,
            self.width,
            self.checksum,
            self.first,
            self.last,
        ) == (
            other.disk,
            other.count,
            other.width,
            other.checksum,
            other.first,
            other.last,
        )
    }
}

/// A sector size of the source, or the ones that disks have.
fn sectors(ix: &Index<'_>) -> Vec<u64> {
    match ix.logical_sector() {
        Some(sector) => vec![sector],
        None => SECTORS.to_vec(),
    }
}

/// Why a header cannot be used.
#[derive(Clone, Copy, PartialEq)]
enum Reason {
    Missing,
    Damaged(&'static str),
    Unknown(&'static str),
}

impl Reason {
    fn text(self) -> &'static str {
        match self {
            Self::Missing => "it is missing",
            Self::Damaged(text) | Self::Unknown(text) => text,
        }
    }
}

/// The header in the sector `at`, or why there is none. `other` gets where the
/// other header is, also from a header whose table is damaged.
fn header(
    ix: &mut Index<'_>,
    image: Span,
    sector: u64,
    at: u64,
    other: &mut Option<u64>,
) -> Result<Result<Header, Reason>, ArchiveError> {
    let place = at
        .checked_mul(sector)
        .and_then(|start| image.part(start, sector).ok());
    let Some(place) = place else {
        return Ok(Err(Reason::Damaged("it is outside the image")));
    };
    let mut b = ix.read(place)?;
    if !b.starts_with(SIGNATURE) {
        return Ok(Err(Reason::Missing));
    }
    let length = le32(&b, 12);
    if le32(&b, 8) != 0x10000 || !(HEADER..=sector).contains(&length) {
        return Ok(Err(Reason::Unknown("its version is unknown")));
    }
    let checksum = le32(&b, 16);
    b[16..20].fill(0);
    if u64::from(crc32fast::hash(&b[..length as usize])) != checksum {
        return Ok(Err(Reason::Damaged("its checksum is wrong")));
    }
    if le64(&b, 24) != at {
        return Ok(Err(Reason::Damaged("it is for another place")));
    }
    *other = Some(le64(&b, 32));
    let header = Header {
        sector,
        other: le64(&b, 32),
        first: le64(&b, 40),
        last: le64(&b, 48),
        disk: b[56..72].try_into().expect("GUID"),
        entries: le64(&b, 72),
        count: le32(&b, 80),
        width: le32(&b, 84),
        checksum: le32(&b, 88),
    };
    if !header.width.is_power_of_two() || !(128..=4096).contains(&header.width) {
        return Ok(Err(Reason::Unknown("the size of its entries is unknown")));
    }
    if header.count > MAX_ENTRIES {
        return Ok(Err(Reason::Unknown("it has too many entries")));
    }
    match header.table(image) {
        Err(_) => Ok(Err(Reason::Damaged("its partitions are outside the image"))),
        Ok(table) if !header.matches(ix, table)? => Ok(Err(Reason::Damaged(
            "the checksum of its partitions is wrong",
        ))),
        Ok(_) => Ok(Ok(header)),
    }
}

impl Header {
    fn table(&self, image: Span) -> Result<Span, ArchiveError> {
        let start = self
            .entries
            .checked_mul(self.sector)
            .ok_or_else(|| bad("GPT table offset overflow"))?;
        image.table(start, self.count, self.width)
    }

    fn matches(&self, ix: &mut Index<'_>, table: Span) -> Result<bool, ArchiveError> {
        let mut sum = crc32fast::Hasher::new();
        for at in (0..table.len).step_by(16384) {
            sum.update(&ix.read(table.part(at, 16384.min(table.len - at))?)?);
        }
        Ok(u64::from(sum.finalize()) == self.checksum)
    }
}

/// The table that is read.
struct Choice {
    header: Header,
    /// What is wrong with the other copy.
    note: Option<String>,
    /// The first copy is lost.
    is_backup: bool,
}

/// The header that decides, and what is wrong with the other one.
fn choose(ix: &mut Index<'_>, image: Span) -> Result<Result<Choice, Reason>, ArchiveError> {
    let mut why = Reason::Missing;
    let mut found = None;
    let mut backups = Vec::new();
    for sector in sectors(ix) {
        let mut other = None;
        let first = header(ix, image, sector, 1, &mut other)?;
        backups.extend(other.map(|at| (sector, at)));
        match first {
            Ok(_) if found.is_some() => return Err(bad("ambiguous GPT sector size")),
            Ok(header) => found = Some(header),
            // The reason of a header that is there says more.
            Err(reason) if why == Reason::Missing => why = reason,
            Err(_) => {}
        }
    }
    let end = |sector: u64| (image.len / sector).checked_sub(1);
    if let Some(primary) = found {
        let last = end(primary.sector);
        let backup = header(ix, image, primary.sector, primary.other, &mut None)?;
        let note = match backup {
            Ok(backup) if backup != primary => {
                Some("The backup of the partition table is for another table.".into())
            }
            Ok(_) if Some(primary.other) != last => Some(
                "The backup of the partition table is not at the end of the image. The image was probably made larger later.".into(),
            ),
            Ok(_) => None,
            Err(_) if last.is_some_and(|last| primary.other > last) => {
                Some("The image ends before the backup of its partition table.".into())
            }
            Err(reason) => Some(format!(
                "The backup of the partition table cannot be used: {}.",
                reason.text()
            )),
        };
        return Ok(Ok(Choice {
            header: primary,
            note,
            is_backup: false,
        }));
    }
    // The first header can still say where the other one is, which is not at
    // the end of an image that was made larger.
    let last = sectors(ix)
        .into_iter()
        .filter_map(|sector| Some((sector, end(sector)?)));
    let places: Vec<_> = last.chain(backups).filter(|(_, at)| *at > 1).collect();
    for (sector, at) in places {
        if let Ok(backup) = header(ix, image, sector, at, &mut None)? {
            let place = if end(sector) == Some(at) {
                "at the end of the image"
            } else {
                "that it names"
            };
            let note = format!(
                "The first partition table cannot be used: {}. ArcForge read the backup {place}.",
                why.text()
            );
            return Ok(Ok(Choice {
                header: backup,
                note: Some(note),
                is_backup: true,
            }));
        }
    }
    Ok(Err(why))
}

/// Whether the image has a table that can be used.
pub(super) fn is_present(ix: &mut Index<'_>, image: Span) -> Result<bool, ArchiveError> {
    match choose(ix, image) {
        Ok(found) => Ok(found.is_ok()),
        Err(ArchiveError::InvalidArchive(_)) => Ok(false),
        Err(error) => Err(error),
    }
}

/// The entries of an MBR that are not there for programs without GPT.
fn others(head: &[u8]) -> usize {
    let slots = head[446..510].as_chunks::<16>().0.iter();
    slots.filter(|slot| !matches!(slot[4], 0 | 0xee)).count()
}

fn label(b: &[u8]) -> (String, &[u8]) {
    let text: Vec<_> = b
        .as_chunks::<2>()
        .0
        .iter()
        .map(|unit| le16(unit, 0) as u16)
        .take_while(|unit| *unit != 0)
        .collect();
    (String::from_utf16_lossy(&text), &b[..2 * text.len()])
}

/// List the partitions. Those of a `hybrid` image share its data with a file
/// system, so they can overlap.
pub(super) fn read(
    ix: &mut Index<'_>,
    image: Span,
    head: &[u8],
    hybrid: bool,
) -> Result<(), ArchiveError> {
    let Choice {
        header,
        note,
        is_backup,
    } = choose(ix, image)?.map_err(|why| match why {
        Reason::Unknown(text) => ArchiveError::Unsupported(format!(
            "ArcForge cannot read the GUID partition table: {text}."
        )),
        _ => bad(&format!(
            "the image has no GUID partition table that can be used: {}",
            why.text()
        )),
    })?;
    match note {
        Some(note) if is_backup => ix.note(note),
        note => ix.warnings.extend(note),
    }
    let sector = header.sector;
    ix.fact("Sector size", sector.to_string());
    ix.fact("Disk GUID", guid(&header.disk));
    let others = others(head);
    if others != 0 {
        ix.fact("MBR", format!("Hybrid: it lists {others} partitions, too"));
    }
    let table = header.table(image)?;
    let mut used = Ranges::default();
    let mut ids = BTreeSet::<[u8; 16]>::new();
    let mut notes = BTreeSet::new();
    let (mut cut, mut wrong) = (0_u64, 0_u64);
    ix.retain(16384)?;
    for at in (0..table.len).step_by(16384) {
        let rows = ix.read(table.part(at, 16384.min(table.len - at))?)?;
        for (n, slot) in rows.chunks_exact(header.width as usize).enumerate() {
            if slot[..16] == [0; 16] {
                continue;
            }
            let number = at / header.width + n as u64 + 1;
            let key: [u8; 16] = slot[16..32].try_into().expect("GUID");
            let (start, end) = (le64(slot, 32), le64(slot, 40));
            let span = end
                .checked_sub(start)
                .and_then(|len| len.checked_add(1)?.checked_mul(sector))
                .and_then(|len| {
                    Some(Span {
                        at: start.checked_mul(sector)?,
                        len,
                    })
                })
                .filter(|span| span.at.checked_add(span.len).is_some());
            ix.retain(128)?;
            if !ids.insert(key) {
                notes.insert("Two partitions have the same GUID.");
            }
            let missing = match span {
                None => {
                    wrong += 1;
                    Some("The table says that this partition ends before it starts.")
                }
                Some(span) => {
                    if start < header.first || end > header.last {
                        notes.insert(
                            "A partition is outside of the area that the table sets aside.",
                        );
                    }
                    if used.add(span).is_err() {
                        notes.insert(OVERLAP);
                    }
                    let is_cut = span.end() > image.len;
                    cut += u64::from(is_cut);
                    is_cut.then_some(super::CUT)
                }
            };
            let span = span.unwrap_or(Span {
                at: start.saturating_mul(sector),
                len: 0,
            });
            let (label, original) = label(&slot[56..128]);
            Partition {
                number,
                span,
                sector,
                label: &label,
                original,
                kind: guid(slot),
                missing,
            }
            .publish(
                ix,
                vec![
                    FormatDetail::new("Partition GUID", guid(&key)),
                    FormatDetail::new("Partition flags", format!("0x{:016X}", le64(slot, 48))),
                ],
            )?;
        }
    }
    if !hybrid {
        ix.warnings.extend(notes.into_iter().map(String::from));
    } else if notes.contains(OVERLAP) {
        ix.warnings.push(format!(
            "{OVERLAP} That is usual for an image that is a disc, too."
        ));
    }
    super::cut_partitions(ix, cut);
    if wrong != 0 {
        ix.damaged(format!(
            "The place of {wrong} {} in the partition table is damaged.",
            if wrong == 1 {
                "partition"
            } else {
                "partitions"
            }
        ));
    }
    Ok(())
}
