//! Read NTFS through the volume's own master file table and the indexes of
//! its folders. No device handle, mount, journal replay or repair.
mod directory;
mod files;
mod log;
mod packed;
mod record;
mod reparse;
mod runs;

use super::super::super::ArchiveError;
use super::super::index::{Index, Piece, Span, bad, le16, le32, le64};
use super::claims::{Claims, SYSTEM};
use log::Log;
pub(in crate::archive::views) use packed::Packed;
use record::{File, LIST, Stream};
use runs::{Extent, Runs};

/// The sizes that the boot record gives.
struct Shape {
    /// Where the volume starts in the image, and how much of it is there.
    start: u64,
    end: u64,
    sector: u64,
    unit: u64,
    clusters: u64,
    record: u64,
}

fn number(reference: u64) -> u64 {
    reference & 0x0000_ffff_ffff_ffff
}

/// UTF-16 as text. “�” stands for what is none.
fn text(raw: &[u8]) -> String {
    let units = raw.as_chunks::<2>().0.iter().copied();
    char::decode_utf16(units.map(u16::from_le_bytes))
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

/// The size of a record or an index block: a count of clusters, or a power
/// of two of bytes when it is negative.
fn block_size(value: u8, unit: u64) -> Result<u64, ArchiveError> {
    match value as i8 {
        n @ 1..=64 if value.is_power_of_two() => Ok(n as u64 * unit),
        n @ -16..=-9 => Ok(1 << (-n)),
        _ => Err(bad("the boot record of the NTFS volume has wrong sizes")),
    }
}

impl Shape {
    /// The sizes, and where the master file table and its copy start.
    fn boot(ix: &mut Index<'_>, image: Span, b: &[u8]) -> Result<(Self, [u64; 2]), ArchiveError> {
        let wrong = || bad("the boot record of the NTFS volume has wrong sizes");
        let sector = le16(b, 11);
        // Clusters of more than 128 sectors are written as a negative power.
        let sectors = match b[13] {
            n @ 0..=128 => u64::from(n),
            n => 1u64.checked_shl(u32::from(n.wrapping_neg())).unwrap_or(0),
        };
        let unit = sector.saturating_mul(sectors);
        if !(256..=4096).contains(&sector)
            || !sector.is_power_of_two()
            || !unit.is_power_of_two()
            || !(512..=2 << 20).contains(&unit)
        {
            return Err(wrong());
        }
        let length = le64(b, 40).checked_mul(sector).ok_or_else(wrong)?;
        let shape = Self {
            start: image.at,
            end: image.at + length.min(image.len),
            sector,
            unit,
            clusters: length / unit,
            record: block_size(b[64], unit)?,
        };
        if !(512..=65536).contains(&shape.record) || !shape.record.is_multiple_of(512) {
            return Err(wrong());
        }
        let place = |at| {
            le64(b, at)
                .checked_mul(unit)
                .filter(|at| *at > 0 && *at < length)
                .ok_or_else(|| bad("the boot record points to no master file table"))
        };
        let places = [place(48)?, place(56).unwrap_or(0)];
        // No file can be in the sectors after the last whole cluster, and a copy
        // that Windows makes of a volume in use does not have them.
        if shape.clusters * unit > image.len {
            ix.damaged(format!(
                "The image ends after {} of the {length} bytes of its NTFS volume. Items that are past the end cannot be read.",
                image.len
            ));
        }
        Ok((shape, places))
    }

    /// `area`, if the image has it.
    fn present(&self, area: Span) -> Result<Span, ArchiveError> {
        if area.end() > self.end {
            return Err(bad("a part of it is past the end of the image"));
        }
        Ok(area)
    }
}

/// What is read at a time from the table: files that were made together
/// have neighboring records.
const WINDOW: u64 = 16384;
const WINDOWS: usize = 32;

/// The master file table.
struct Master {
    runs: Runs,
    count: u64,
    windows: Vec<(u64, Vec<u8>)>,
    oldest: usize,
}

impl Master {
    /// Find the whole table. Its first record describes it, and the records
    /// that continue that one are in the parts of it that are known so far.
    fn open(ix: &mut Index<'_>, shape: &Shape, places: [u64; 2]) -> Result<Self, ArchiveError> {
        let first = |ix: &mut Index<'_>, at: u64| {
            let place = shape.present(Span {
                at: shape.start + at,
                len: shape.record,
            })?;
            let bytes = ix.read(place)?;
            File::parse(shape, 0, bytes.clone()).map(|file| (bytes, file))
        };
        let (bytes, file) = match first(ix, places[0]) {
            Err(error @ ArchiveError::InvalidArchive(_)) if places[1] > 0 => {
                let copy = first(ix, places[1]).map_err(|_| error)?;
                ix.note(
                    "The first record of the master file table is damaged. ArcForge read its copy."
                        .into(),
                );
                copy
            }
            result => result?,
        };
        let mut runs = Runs::join(shape, Extent::known(file.extents(ix, record::DATA)?))?;
        if file.stream(ix, shape, LIST, "")?.is_some() {
            // Each round knows more of the table, until nothing is new.
            loop {
                let mut file = File::parse(shape, 0, bytes.clone())?;
                file.collect(ix, shape, &mut |ix, id| {
                    let at = id.saturating_mul(shape.record);
                    runs.read(ix, shape, at, shape.record)
                })?;
                let known = runs.mapped();
                runs = Runs::join(shape, Extent::known(file.extents(ix, record::DATA)?))?;
                if runs.mapped() <= known {
                    break;
                }
            }
        }
        if runs.mapped() < runs.size {
            ix.damaged(
                "A part of the map of the master file table is missing. Items whose records are there cannot be read."
                    .into(),
            );
        }
        Ok(Self {
            count: runs.size / shape.record,
            runs,
            windows: Vec::new(),
            oldest: 0,
        })
    }

    /// Where a record is in the image.
    fn place(&self, shape: &Shape, id: u64) -> u64 {
        let part = self.runs.parts(id * shape.record, shape.record).next();
        part.and_then(|(_, area)| area).map_or(0, |area| area.at)
    }

    fn record(
        &mut self,
        ix: &mut Index<'_>,
        shape: &Shape,
        id: u64,
    ) -> Result<Vec<u8>, ArchiveError> {
        if id >= self.count {
            return Err(bad(&format!("the volume has no file record {id}")));
        }
        let at = id * shape.record;
        if shape.record >= WINDOW {
            return self.runs.read(ix, shape, at, shape.record);
        }
        let start = at / WINDOW * WINDOW;
        let from = (at - start) as usize;
        let to = from + shape.record as usize;
        // The last part of the table can be shorter than the record.
        if let Some((_, bytes)) = self.windows.iter().find(|(at, _)| *at == start)
            && let Some(record) = bytes.get(from..to)
        {
            return Ok(record.to_vec());
        }
        let len = WINDOW.min(self.runs.valid.saturating_sub(start));
        let bytes = match self.runs.read(ix, shape, start, len) {
            Ok(bytes) if bytes.len() >= to => bytes,
            // One record can be there when its neighbors are not.
            _ => return self.runs.read(ix, shape, at, shape.record),
        };
        let record = bytes[from..to].to_vec();
        if self.windows.len() < WINDOWS {
            ix.retain(len)?;
            self.windows.push((start, bytes));
        } else {
            self.windows[self.oldest] = (start, bytes);
            self.oldest = (self.oldest + 1) % WINDOWS;
        }
        Ok(record)
    }
}

pub(super) fn read(ix: &mut Index<'_>, image: Span, b: &[u8]) -> Result<(), ArchiveError> {
    let (shape, places) = Shape::boot(ix, image, b)?;
    // At most a file with its own records and one index block for each level
    // are live at a time.
    ix.with_scratch(64 * shape.record + (1 << 20), |ix| {
        let mut master = Master::open(ix, &shape, places)?;
        let mut claims = Claims::default();
        master.runs.claim(ix, &shape, &mut claims, SYSTEM)?;
        let version = facts(ix, &shape, &mut master)?;
        ix.info
            .insert(0, crate::archive::FormatDetail::new("File system", version));
        ix.fact("Cluster size", shape.unit.to_string());
        ix.fact("File record size", shape.record.to_string());
        files::list(ix, &shape, &mut master, claims)
    })
}

/// Read what the volume says about itself, and return its version.
fn facts(ix: &mut Index<'_>, shape: &Shape, master: &mut Master) -> Result<String, ArchiveError> {
    const VOLUME: u64 = 3;
    let file = match File::read(ix, shape, master, VOLUME) {
        Ok(file) => file,
        Err(ArchiveError::InvalidArchive(_)) => {
            ix.damaged(
                "The record with the name, version and state of the volume is damaged.".into(),
            );
            return Ok("NTFS".into());
        }
        Err(error) => return Err(error),
    };
    if let Some(name) = file.values(0x60).next()
        && !name.is_empty()
    {
        ix.fact("Volume name", text(name));
    }
    let Some(info) = file.values(0x70).next().filter(|info| info.len() >= 12) else {
        ix.note("The volume does not say its NTFS version.".into());
        return Ok("NTFS".into());
    };
    let version = (info[8], info[9]);
    if !matches!(version, (1, 2) | (3, 0..=1)) {
        return Err(ArchiveError::Unsupported(format!(
            "This volume has NTFS version {}.{}. ArcForge reads versions 1.2 to 3.1.",
            version.0, version.1
        )));
    }
    let flags = le16(info, 10);
    let mut text = Vec::new();
    if flags & 0x4000 != 0 {
        text.push("A repair by Windows (chkdsk) did not finish.");
    }
    if flags & 1 != 0 {
        text.push("Marked as dirty: not unmounted cleanly, or Windows found a problem.");
    }
    match log::state(ix, shape, master)? {
        Log::Closed => {}
        Log::Open => {
            text.push("Not unmounted cleanly: the log is open, as on a volume that is in use.");
        }
        Log::Unreadable => {
            text.push("The log cannot be read, so the volume may not have been unmounted cleanly.");
        }
    }
    if text.is_empty() {
        ix.fact("State", "Clean");
    } else {
        text.push("ArcForge does not replay the log. Files and folders that changed last can be missing, or have old names, sizes and contents, and a file can have the data of another file.");
        let text = text.join(" ");
        ix.note(text.clone());
        ix.fact("State", text);
    }
    Ok(format!("NTFS {}.{}", version.0, version.1))
}
