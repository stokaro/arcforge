//! Read NTFS 3.1 through the volume's own master file table and live
//! directory indexes. No device handle, mount, journal replay or repair.
mod directory;
mod record;
mod runs;

use super::super::super::{ArchiveError, FormatDetail, ModifiedTime};
use super::super::index::{Index, Piece, Span, bad, le16, le32, le64};
use super::filesystem::{self, Node};
use directory::Child;
use record::Record;
use runs::{Data, Runs};
use std::collections::VecDeque;

struct Shape {
    heap: Span,
    unit: u64,
    record: u64,
    index: u64,
    mft: u64,
    mirror: u64,
}

fn number(reference: u64) -> u64 {
    reference & 0x0000_ffff_ffff_ffff
}
fn text(raw: &[u8]) -> Result<String, ArchiveError> {
    char::decode_utf16(
        raw.as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_le_bytes),
    )
    .collect::<Result<_, _>>()
    .map_err(|_| bad("invalid NTFS UTF-16"))
}

fn remove_bit(map: &mut [u8], bit: u64) -> bool {
    let Some(value) = usize::try_from(bit / 8).ok().and_then(|i| map.get_mut(i)) else {
        return false;
    };
    let mask = 1 << (bit % 8);
    let used = (*value & mask) != 0;
    *value &= !mask;
    used
}

fn block_size(value: u8, unit: u64) -> Result<u64, ArchiveError> {
    match value as i8 {
        n @ 1..=64 if value.is_power_of_two() => Ok(n as u64 * unit),
        n @ -16..=-9 => Ok(1 << (-n)),
        _ => Err(bad("invalid NTFS record size")),
    }
}

impl Shape {
    fn boot(ix: &mut Index<'_>, image: Span, b: &[u8]) -> Result<Self, ArchiveError> {
        if le16(b, 11) != 512 || !b[13].is_power_of_two() {
            return Err(ArchiveError::Unsupported(
                "ArcForge reads NTFS with 512-byte sectors and clusters through 64 KiB.".into(),
            ));
        }
        let unit = u64::from(b[13]) * 512;
        let record = block_size(b[64], unit)?;
        let index = block_size(b[68], unit)?;
        if !(1024..=4096).contains(&record) || index > 65536 {
            return Err(ArchiveError::Unsupported(
                "NTFS needs 1 to 4 KiB file records and index blocks up to 64 KiB.".into(),
            ));
        }
        let volume = image.table(0, le64(b, 40), 512)?;
        let backup = ix.read(image.part(volume.end(), 512)?)?;
        if backup[..84] != b[..84]
            || backup[510..] != [0x55, 0xaa]
            || b[14..21] != [0; 7]
            || le16(b, 22) != 0
        {
            return Err(bad("invalid NTFS boot record or backup"));
        }
        let heap = volume.part(0, volume.len / unit * unit)?;
        let mft = le64(b, 48)
            .checked_mul(unit)
            .ok_or_else(|| bad("NTFS MFT offset overflow"))?;
        if mft == 0 || le64(b, 56) >= heap.len / unit || le64(b, 56) == mft / unit {
            return Err(bad("invalid NTFS MFT location"));
        }
        Ok(Self {
            heap,
            unit,
            record,
            index,
            mft,
            mirror: le64(b, 56) * unit,
        })
    }
}

pub(super) fn read(ix: &mut Index<'_>, image: Span, b: &[u8]) -> Result<(), ArchiveError> {
    let shape = Shape::boot(ix, image, b)?;
    ix.fact("File system", "NTFS 3.1");
    ix.fact("Cluster size", shape.unit.to_string());
    ix.fact("File record size", shape.record.to_string());
    // At most the MFT base, the allocation record and one current
    // record with their attribute descriptors are live at a time.
    ix.with_scratch(24 * shape.record, |ix| walk(ix, &shape))
}

fn walk(ix: &mut Index<'_>, shape: &Shape) -> Result<(), ArchiveError> {
    let seed = ix.read(shape.heap.part(shape.mft, shape.record)?)?;
    let mut master = Record::parse(ix, shape, 0, seed, true)?;
    let table = master.get(0x80, "")?.runs()?;
    if table.offset(0)? != shape.mft
        || !table.size.is_multiple_of(shape.record)
        || table.size < 16 * shape.record
    {
        return Err(bad("invalid NTFS MFT origin or length"));
    }
    let count = table.size / shape.record;
    let mut records = master.get(0xb0, "")?.bitmap(ix, count)?;
    let volume_bytes = table.read(ix, 6 * shape.record, shape.record)?;
    let volume_map = Record::parse(ix, shape, 6, volume_bytes, true)?;
    let mut clusters = volume_map
        .get(0x80, "")?
        .bitmap(ix, shape.heap.len / shape.unit)?;
    claim(ix, shape, &master, &mut clusters)?;
    claim(ix, shape, &volume_map, &mut clusters)?;
    if !remove_bit(&mut records, 0) || !remove_bit(&mut records, 6) {
        return Err(bad("missing NTFS allocation record reference"));
    }
    let Data::Mapped(table) = master.take(0x80, "")? else {
        unreachable!()
    };
    let mut queue = VecDeque::new();
    let mut reserved: [Option<Key>; 12] = std::array::from_fn(|_| None);
    reserved[0] = Some(Key::of(&master)?);
    reserved[6] = Some(Key::of(&volume_map)?);
    for id in 1..16 {
        if id == 6 {
            continue;
        }
        if !remove_bit(&mut records, id) {
            if id >= 12 {
                continue;
            }
            return Err(bad("missing NTFS system record reference"));
        }
        let bytes = table.read(ix, id * shape.record, shape.record)?;
        let record = Record::parse(ix, shape, id, bytes, true)?;
        claim(ix, shape, &record, &mut clusters)?;
        if id < 12 {
            reserved[id as usize] = Some(Key::of(&record)?)
        }
        match id {
            1 if record.get(0x80, "")?.runs()?.offset(0)? != shape.mirror => {
                return Err(bad("NTFS MFT mirror is not at the recorded location"));
            }
            3 => {
                let info = record.get(0x70, "")?.inline()?;
                if info.len() < 12 || info[8..10] != [3, 1] {
                    return Err(ArchiveError::Unsupported(
                        "ArcForge reads NTFS 3.1 volumes.".into(),
                    ));
                }
                if le16(info, 10) != 0 {
                    return Err(ArchiveError::Unsupported(
                        "This NTFS volume requires recovery or has unsupported flags.".into(),
                    ));
                }
            }
            5 | 11 => {
                if !record.directory {
                    return Err(bad("missing NTFS system directory"));
                }
                directory::enqueue(ix, shape, &record, "", &mut queue)?;
            }
            _ => {}
        }
    }
    while let Some(child) = queue.pop_front() {
        ix.check()?;
        let id = number(child.reference);
        if id < 12 {
            reserved[id as usize]
                .take()
                .ok_or_else(|| bad("duplicate NTFS system reference"))?
                .check(&child)?;
            continue;
        }
        if id >= count || !remove_bit(&mut records, id) {
            return Err(bad("missing, repeated or cyclic NTFS file reference"));
        }
        // Only the reserved metadata directory can own these records.
        let system = number(child.parent) == 11;
        let pos = id * shape.record;
        let bytes = table.read(ix, pos, shape.record)?;
        let record = Record::parse(ix, shape, id, bytes, system)?;
        Key::of(&record)?.check(&child)?;
        claim(ix, shape, &record, &mut clusters)?;
        if system {
            if record.directory
                || !matches!(
                    text(&child.original)?.as_str(),
                    "$Quota" | "$ObjId" | "$Reparse" | "$UsnJrnl"
                )
            {
                return Err(ArchiveError::Unsupported(
                    "Unrecognized NTFS system file.".into(),
                ));
            }
            continue;
        }
        publish(ix, shape, table.offset(pos)?, record, child, &mut queue)?;
    }
    if reserved.iter().any(Option::is_some) {
        return Err(bad("missing NTFS system file name"));
    }
    for block in records.chunks(32768) {
        ix.check()?;
        if block.iter().any(|b| *b != 0) {
            return Err(bad("unreachable NTFS file record or directory cycle"));
        }
    }
    Ok(())
}

/// Validate system keys too. They leave the queue only after matching
/// their file records, even though no system file becomes an entry.
struct Key {
    reference: u64,
    parent: u64,
    name: Vec<u8>,
}
impl Key {
    fn of(record: &Record) -> Result<Self, ArchiveError> {
        let key = record.get(0x30, "")?.inline()?;
        let name = directory::filename(key)?.to_vec();
        Ok(Self {
            reference: record.reference,
            parent: le64(key, 0),
            name,
        })
    }

    fn check(&self, child: &Child) -> Result<(), ArchiveError> {
        if self.reference != child.reference {
            return Err(bad("stale NTFS index reference"));
        }
        if self.parent != child.parent {
            return Err(bad("NTFS file name has a different parent"));
        }
        if self.name != child.original {
            return Err(bad("NTFS file name disagrees with index"));
        }
        Ok(())
    }
}

/// Consume each allocation bit once, including system files. Subsequent
/// runs cannot claim metadata, another file's extent or a free cluster.
fn claim(
    ix: &Index<'_>,
    shape: &Shape,
    record: &Record,
    bitmap: &mut [u8],
) -> Result<(), ArchiveError> {
    for attr in &record.attrs {
        let Data::Mapped(map) = &attr.data else {
            continue;
        };
        for area in map.sources() {
            for id in area.at / shape.unit..area.end() / shape.unit {
                if id.is_multiple_of(4096) {
                    ix.check()?
                }
                if !remove_bit(bitmap, id) {
                    return Err(bad("unallocated or overlapping NTFS cluster"));
                }
            }
        }
    }
    Ok(())
}

fn publish(
    ix: &mut Index<'_>,
    shape: &Shape,
    at: u64,
    mut record: Record,
    child: Child,
    queue: &mut VecDeque<Child>,
) -> Result<(), ArchiveError> {
    let name = text(&child.original)?;
    let path = filesystem::path(&child.folder, &name)?;
    let info = record.get(0x10, "")?.inline()?;
    if info.len() < 48 {
        return Err(bad("short NTFS standard information"));
    }
    let flags = le32(info, 32);
    if flags & 0x400 != 0 || flags & 0x800 != 0 || flags & 0x4000 != 0 {
        return Err(ArchiveError::Unsupported(
            "NTFS reparse points, compressed files and encrypted files are unsupported.".into(),
        ));
    }
    let t = le64(info, 8);
    let time = ModifiedTime {
        utc_seconds: (t != 0).then_some((t / 10_000_000) as i64 - 11_644_473_600),
        dos_seconds: None,
    };
    let modified = time.in_zone(&jiff::tz::TimeZone::UTC);
    let directory = record.directory;
    let parts = if directory {
        if record.attrs.iter().any(|f| f.kind == 0x80) {
            return Err(ArchiveError::Unsupported(
                "A data stream on an NTFS directory is unsupported.".into(),
            ));
        }
        directory::enqueue(ix, shape, &record, &path, queue)?;
        vec![]
    } else {
        record.take(0x80, "")?.parts()
    };
    let details = vec![
        FormatDetail::new("MFT record", number(child.reference).to_string()),
        FormatDetail::new("Sequence number", (child.reference >> 48).to_string()),
        FormatDetail::new("NTFS attributes", format!("0x{flags:08X}")),
    ];
    Node {
        path,
        original: &child.original,
        at,
        directory,
        time,
        modified,
        details,
    }
    .publish(ix, parts)
}
