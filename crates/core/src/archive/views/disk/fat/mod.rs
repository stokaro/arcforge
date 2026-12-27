//! FAT12, FAT16 and FAT32 on a single volume. The layout follows from its
//! geometry. A label in the boot sector alone cannot select a width. What is
//! wrong with one item is said there, and the others are read.
pub(super) mod links;
mod names;

use super::super::super::{ArchiveError, EntryId, FormatDetail, ModifiedTime, derived::dos_time};
use super::super::index::{Index, Piece, Ranges, Span, bad, le16, le32};
use super::super::names::first_guess;
use super::claims::Claims;
use super::filesystem::{self, Node, Problem, apart};
use links::Links;
use names::LongName;
use std::collections::VecDeque;

/// The owner of the clusters of the top folder.
const TOP: u64 = 1;
/// The owner of the clusters of entry 0.
const FIRST: u64 = 2;

pub(super) fn recognizes(b: &[u8]) -> bool {
    b.len() >= 512
        && b[510..512] == [0x55, 0xaa]
        && (b[0] == 0xe9 || (b[0] == 0xeb && b[2] == 0x90))
        && (matches!(&b[54..62], b"FAT12   " | b"FAT16   " | b"FAT     ")
            || &b[82..90] == b"FAT32   "
            // The type text is optional. A plausible BPB distinguishes a
            // volume from a partition table or an unrelated boot sector.
            || matches!(b[16], 1 | 2) && table_start(b).is_some())
}

/// Where the first allocation table is, for a boot sector that describes a
/// volume. One without the usual jump and mark, as on disks for the Atari, is a
/// FAT volume when [`is_table`] says so.
pub(super) fn table_start(b: &[u8]) -> Option<u64> {
    if b.len() < 512 {
        return None;
    }
    let sector = le16(b, 11);
    (matches!(sector, 512 | 1024 | 2048 | 4096)
        && b[13].is_power_of_two()
        && le16(b, 14) != 0
        && b[16] != 0
        && (le16(b, 19) == 0) != (le32(b, 32) == 0)
        && matches!(b[21], 0xf0 | 0xf8..=0xff)
        && (le16(b, 22) != 0 || le32(b, 36) != 0))
        .then(|| le16(b, 14) * sector)
}

/// The entry of cluster 0, which begins every allocation table.
pub(super) fn is_table(start: &[u8]) -> bool {
    matches!(start, [0xf0 | 0xf8..=0xff, 0xff, 0xff, ..])
}

/// How long the volume is whose boot sector is `b`.
pub(super) fn volume_size(b: &[u8]) -> Option<u64> {
    recognizes(b).then(|| le16(b, 19).max(le32(b, 32)) * le16(b, 11))
}

struct Folder {
    path: String,
    /// Its own entry in the list. The top folder has none.
    id: Option<EntryId>,
    areas: Vec<Span>,
}

struct Walk<'i, 'a> {
    ix: &'i mut Index<'a>,
    links: Links,
    /// Where the image ends, which can be before the volume does.
    end: u64,
    unit: u64,
    wide: bool,
    queue: VecDeque<Folder>,
    claims: Claims,
    /// The clusters of the folders. Each folder is listed once.
    folders: Ranges,
    /// Files whose data is behind the end of the image.
    cut: u64,
    /// The same for a part of a folder.
    cut_folder: bool,
    /// Files whose clusters are wrong.
    broken: u64,
    /// Long names that belong to no file.
    strays: u64,
    /// Long names that are not UTF-16.
    unreadable: u64,
}

pub(super) fn read(ix: &mut Index<'_>, image: Span, b: &[u8]) -> Result<(), ArchiveError> {
    let sector = le16(b, 11);
    let per = u64::from(b[13]);
    let reserved = le16(b, 14);
    let copies = u64::from(b[16]);
    let root_entries = le16(b, 17);
    let short = le16(b, 19);
    let sectors = if short == 0 { le32(b, 32) } else { short };
    let legacy = le16(b, 22);
    if !matches!(sector, 512 | 1024 | 2048 | 4096) || !per.is_power_of_two() {
        return Err(bad("invalid FAT cluster or sector size"));
    }
    if reserved == 0 || copies == 0 || sectors == 0 {
        return Err(bad("invalid FAT boot record"));
    }
    let volume = Span {
        at: image.at,
        len: sectors * sector,
    };
    let table_size = if legacy != 0 { legacy } else { le32(b, 36) };
    let first = volume.table(reserved * sector, table_size, sector)?;
    let tables = volume.table(reserved * sector, copies * table_size, sector)?;
    let start = tables.end() - volume.at;
    let root = volume.table(start, root_entries, 32)?;
    let data = volume.part(
        start + root.len.next_multiple_of(sector),
        volume
            .len
            .checked_sub(start + root.len.next_multiple_of(sector))
            .ok_or_else(|| bad("FAT volume without clusters"))?,
    )?;
    let unit = per * sector;
    // Only FAT32 has no table size of 16 bits. The number of clusters decides
    // between the others.
    let bits = match data.len / unit {
        _ if legacy == 0 => 32,
        0..4085 => 12,
        _ => 16,
    };
    let flags = if bits == 32 { le16(b, 40) } else { 0 };
    if bits == 32 && le16(b, 42) != 0 {
        return Err(ArchiveError::Unsupported(
            "ArcForge reads FAT32 version 0.".into(),
        ));
    }
    let copy = |n: u64| volume.part(first.at - volume.at + n * first.len, first.len);
    // FAT32 can say that only one copy of the table is in use.
    let (table, mirror) = if flags & 0x80 != 0 {
        let active = flags & 15;
        if active < copies {
            let text = format!("Only number {} of {copies} is in use", active + 1);
            ix.fact("Allocation table", text);
            (copy(active)?, None)
        } else {
            ix.damaged(format!(
                "The volume says that its allocation table number {} is in use, and it has {copies}. ArcForge reads the first one.",
                active + 1
            ));
            (first, None)
        }
    } else {
        (first, (copies > 1).then(|| copy(1)).transpose()?)
    };
    let end = image.end();
    let links = Links::new(
        ix,
        links::Layout::Classic(bits),
        data,
        table,
        mirror,
        unit,
        end,
    )?;
    ix.fact("File system", format!("FAT{bits}"));
    ix.fact("Sector size", sector.to_string());
    ix.fact("Cluster size", unit.to_string());
    let mut walk = Walk {
        ix,
        links,
        end,
        unit,
        wide: bits == 32,
        queue: VecDeque::new(),
        claims: Claims::default(),
        folders: Ranges::default(),
        cut: 0,
        cut_folder: false,
        broken: 0,
        strays: 0,
        unreadable: 0,
    };
    walk.state(b, bits)?;
    walk.top(root, (bits == 32).then(|| le32(b, 44)))?;
    while let Some(folder) = walk.queue.pop_front() {
        walk.ix.release(128 + folder.path.len() as u64);
        walk.list(&folder)?;
    }
    walk.report(volume)
}

/// Say what the volume records about its own state. None of it stops the
/// reader: every item is checked when it is read.
pub(super) fn state(ix: &mut Index<'_>, dirty: bool, errors: bool) {
    let mut text = Vec::new();
    if dirty {
        text.push("Not unmounted cleanly. Files and folders that changed last can be incomplete, and a file can have the data of another file.");
    }
    if errors {
        text.push("The system that used the volume had errors when it read or wrote it, so a part of the medium can be bad.");
    }
    if text.is_empty() {
        ix.fact("State", "Clean");
        return;
    }
    let text = text.join(" ");
    ix.note(text.clone());
    ix.fact("State", text);
}

impl Walk<'_, '_> {
    fn state(&mut self, b: &[u8], bits: u32) -> Result<(), ArchiveError> {
        let at = if bits == 32 { 65 } else { 37 };
        // The byte has this meaning only in an extended boot record.
        let boot = if matches!(b[at + 1], 0x28 | 0x29) {
            b[at]
        } else {
            0
        };
        // A bit that is not set says it in the table, which FAT12 has no room
        // for.
        let (clean, sound) = match bits {
            32 => (0x0800_0000, 0x0400_0000),
            16 => (0x8000, 0x4000),
            _ => (0, 0),
        };
        let entry = match apart(self.links.reserved(self.ix))? {
            Ok((_, entry)) if entry != 0 => entry,
            _ => u64::MAX,
        };
        state(
            self.ix,
            boot & 1 != 0 || entry & clean != clean,
            boot & 2 != 0 || entry & sound != sound,
        );
        Ok(())
    }

    /// The top folder has a place of its own, and in FAT32 a chain of clusters.
    fn top(&mut self, root: Span, cluster: Option<u64>) -> Result<(), ArchiveError> {
        let mut runs = Vec::new();
        let areas = match cluster {
            None => vec![root],
            Some(cluster) => {
                let found = apart(self.links.follow(self.ix, cluster, None, &mut runs))?;
                if let Err(problem) = found {
                    if runs.is_empty() {
                        return Err(bad("the FAT32 volume has no top folder"));
                    }
                    filesystem::damaged_folder(self.ix, "", None, clause(&problem));
                }
                self.links.spans(&runs, None)
            }
        };
        if areas.first().is_none_or(|area| area.at >= self.end) {
            return Err(bad("the image ends before the list of its files"));
        }
        self.claim(&runs, TOP)?;
        self.once(&runs);
        self.ix.retain(128 + 4096 + 520)?;
        self.queue.push_back(Folder {
            path: String::new(),
            id: None,
            areas,
        });
        Ok(())
    }

    fn claim(&mut self, runs: &[links::Run], owner: u64) -> Result<(), ArchiveError> {
        for &(first, count) in runs {
            self.claims.take(self.ix, first, count, owner)?;
        }
        Ok(())
    }

    /// Whether no other folder has these clusters.
    fn once(&mut self, runs: &[links::Run]) -> bool {
        runs.iter().fold(true, |free, &(at, len)| {
            self.folders.add(Span { at, len }).is_ok() && free
        })
    }

    fn list(&mut self, folder: &Folder) -> Result<(), ArchiveError> {
        let mut long = LongName::default();
        let mut hidden = 0;
        let mut wrong = 0;
        let mut begins = true;
        let mut foreign = false;
        'areas: for span in &folder.areas {
            let mut start = 0;
            while start < span.len {
                let run = span.part(start, (span.len - start).min(4096))?;
                start += run.len;
                if run.end() > self.end {
                    self.cut_folder = true;
                    let reason = "the image ends before its end";
                    filesystem::damaged_folder(self.ix, &folder.path, folder.id, reason);
                    break 'areas;
                }
                let data = match apart(self.ix.read(run))? {
                    Ok(data) => data,
                    Err(problem) => {
                        let reason = clause(&problem);
                        filesystem::damaged_folder(self.ix, &folder.path, folder.id, reason);
                        break 'areas;
                    }
                };
                let records = data.as_chunks::<32>().0;
                if std::mem::take(&mut begins) && folder.id.is_some() && !is_folder(records) {
                    let reason = "it does not begin as a folder does";
                    filesystem::damaged_folder(self.ix, &folder.path, folder.id, reason);
                    // Another file or a bad place of the medium. Its bytes
                    // would become names that no one gave.
                    if self.is_foreign(&records[..records.len().min(PER_SECTOR)]) {
                        break 'areas;
                    }
                }
                for (i, record) in records.iter().enumerate() {
                    if i % PER_SECTOR == 0 {
                        let end = records.len().min(i + PER_SECTOR);
                        foreign = self.is_foreign(&records[i..end]);
                    }
                    match (record[0], record[11]) {
                        _ if foreign => {
                            wrong += u64::from(!matches!(record[0], 0 | 0xe5));
                            long = LongName::default();
                        }
                        (0, _) => break 'areas,
                        (0xe5, _) => long = LongName::default(),
                        (_, attributes) if attributes & 0x3f == 0x0f => long.push(record),
                        // The label of the volume, and the two records that lead
                        // to the folder itself and to the one above.
                        _ if is_label(record) => long = LongName::default(),
                        (b'.', _) if matches!(&record[1..11], b"          " | b".         ") => {
                            long = LongName::default();
                        }
                        _ if !self.is_possible(record) => {
                            wrong += 1;
                            long = LongName::default();
                        }
                        _ => {
                            let at = run.at + 32 * i as u64;
                            let long = std::mem::take(&mut long);
                            if !self.item(folder, record, at, long)? {
                                hidden += 1;
                            }
                        }
                    }
                }
            }
        }
        if wrong != 0 {
            let reason = if wrong == 1 {
                "one of its records cannot be right and is left out".to_owned()
            } else {
                format!("{wrong} of its records cannot be right and are left out")
            };
            filesystem::damaged_folder(self.ix, &folder.path, folder.id, &reason);
        }
        if hidden != 0 {
            filesystem::long_paths(self.ix, folder.id, hidden)?;
        }
        Ok(())
    }

    /// Whether a record can be the one of a file or folder. A FAT volume has
    /// no checksums, so a damaged sector shows only in what it says. One odd
    /// field alone can be the habit of a program.
    fn is_possible(&self, s: &[u8; 32]) -> bool {
        let high = if self.wide { le16(s, 20) } else { 0 };
        let cluster = high << 16 | le16(s, 26);
        let (time, date) = (le16(s, 22), le16(s, 24));
        let is_date = (1..=12).contains(&(date >> 5 & 15)) && date & 31 != 0;
        let is_time = time >> 11 < 24 && time >> 5 & 63 < 60 && time & 31 < 30;
        let odd = [
            !names::is_possible(&s[..11]),
            s[11] & 0xc0 != 0,
            s[12] & !0x18 != 0,
            date != 0 && !is_date || !is_time,
            cluster != 0 && !self.links.has(cluster),
        ];
        odd.iter().filter(|is| **is).count() < 2
    }

    /// Whether the records of a sector are other data: more of them cannot be
    /// right than can. Then the others are right only by accident.
    fn is_foreign(&self, records: &[[u8; 32]]) -> bool {
        let used = records
            .iter()
            .take_while(|record| record[0] != 0)
            .filter(|record| record[0] != 0xe5 && record[0] != b'.' && !is_label(record));
        let (possible, wrong) = used.fold((0, 0), |(possible, wrong), record| {
            if self.is_possible(record) {
                (possible + 1, wrong)
            } else {
                (possible, wrong + 1)
            }
        });
        wrong > possible
    }

    /// List one file or folder. `false` when its path is too long.
    fn item(
        &mut self,
        folder: &Folder,
        s: &[u8; 32],
        at: u64,
        long: LongName,
    ) -> Result<bool, ArchiveError> {
        let directory = s[11] & 16 != 0;
        let high = if self.wide { le16(s, 20) } else { 0 };
        let cluster = high << 16 | le16(s, 26);
        let size = le32(s, 28);
        let had_long = long.pending();
        let mut undeclared = None;
        let (text, original) = if let Some(name) = long.finish(s) {
            self.unreadable += u64::from(!name.whole);
            (name.text, name.raw)
        } else {
            self.strays += u64::from(had_long);
            let (raw, shape) = names::short(s);
            let text = match std::str::from_utf8(&raw) {
                Ok(text) if raw.is_ascii() => shape(text),
                _ => {
                    let text = first_guess(&raw, shape, &self.ix.policy);
                    undeclared = Some((raw, shape));
                    text
                }
            };
            (text, s[..11].to_vec())
        };
        self.ix.check_count(1)?;
        let path = match filesystem::unix_path(&folder.path, &filesystem::text_component(&text)) {
            Err(ArchiveError::Unsupported(_)) => return Ok(false),
            path => path?,
        };
        let mut runs = Vec::new();
        let need = (!directory).then(|| size.div_ceil(self.unit));
        let followed = if need == Some(0) {
            Ok(())
        } else {
            apart(self.links.follow(self.ix, cluster, need, &mut runs))?
        };
        let areas = self.links.spans(&runs, (!directory).then_some(size));
        let parts = match &followed {
            _ if directory => Vec::new(),
            Err(problem) => {
                self.broken += 1;
                vec![problem.clone().piece(Some(size))]
            }
            Ok(()) if areas.iter().any(|area| area.end() > self.end) => {
                self.cut += 1;
                vec![Piece::NotRead {
                    reason: "The image ends before the end of this file.".into(),
                    size: Some(size),
                    damaged: true,
                }]
            }
            Ok(()) => areas.iter().copied().map(Piece::Source).collect(),
        };
        let (dos_seconds, modified) = dos_time(le16(s, 24) as u16, le16(s, 22) as u16);
        let id = Node {
            path: path.clone(),
            original: &original,
            at,
            directory,
            time: ModifiedTime {
                utc_seconds: None,
                dos_seconds,
            },
            modified,
            details: vec![
                FormatDetail::new("First cluster", cluster.to_string()),
                FormatDetail::new("Directory record", at.to_string()),
                FormatDetail::new("FAT attributes", format!("0x{:02X}", s[11])),
            ],
        }
        .publish(self.ix, parts)?;
        self.ix.place(id, folder.id)?;
        if s[11] & 8 != 0 {
            let row = self.ix.row_mut(id);
            row.warnings.push(
                "The record also has the mark of a volume label. Other systems do not show such a file."
                    .into(),
            );
        }
        if let Some((raw, shape)) = undeclared {
            self.ix.undeclared(id, raw, shape, true)?;
        }
        self.claim(&runs, id + FIRST)?;
        if directory {
            if let Err(problem) = &followed {
                filesystem::damaged_folder(self.ix, &path, Some(id), clause(problem));
            }
            if !self.once(&runs) {
                let reason = "its clusters belong to another folder as well";
                filesystem::damaged_folder(self.ix, &path, Some(id), reason);
            } else if !runs.is_empty() {
                self.ix.retain(128 + path.len() as u64)?;
                self.queue.push_back(Folder {
                    path,
                    id: Some(id),
                    areas,
                });
            }
        }
        Ok(true)
    }

    /// Say what is true for the volume and not only for one item.
    fn report(self, volume: Span) -> Result<(), ArchiveError> {
        let files = |count: u64| if count == 1 { "file" } else { "files" };
        let ix = &mut *self.ix;
        if self.cut != 0 {
            ix.damaged(format!(
                "The disk image ends before the data of {} {}.",
                self.cut,
                files(self.cut)
            ));
        } else if volume.end() > self.end && !self.cut_folder {
            ix.warnings.push("The disk image is shorter than its volume. The part that is missing has no data of a listed file.".into());
        }
        if self.broken != 0 {
            ix.damaged(format!(
                "The clusters of {} {} are wrong in the allocation table.",
                self.broken,
                files(self.broken)
            ));
        }
        if self.links.differ {
            ix.note("The copies of the allocation table are not the same. ArcForge reads the first one, as other systems do.".into());
        }
        if self.strays != 0 {
            ix.warnings.push(format!(
                "{} {} a long name that belongs to no file, so the short name is shown. A program that knows only short names leaves that.",
                self.strays,
                if self.strays == 1 { "file has" } else { "files have" }
            ));
        }
        filesystem::note_names(ix, self.unreadable, "UTF-16");
        let count = ix.count();
        let room = count * size_of::<(EntryId, u64)>() as u64;
        ix.with_list(room, |ix| {
            let items: Vec<_> = (0..count).map(|id| (id, id + FIRST)).collect();
            self.claims.mark(ix, &items, TOP, "clusters")
        })
    }
}

/// Whether a record is a part of a long name or the label of the volume. A file
/// can have the mark of a label by mistake, and then it has data.
fn is_label(record: &[u8; 32]) -> bool {
    let attributes = record[11];
    let has_data = le16(record, 26) != 0 || le32(record, 28) != 0;
    attributes & 0x3f == 0x0f || attributes & 0x18 == 8 && !has_data
}

/// How many records a sector has. Damage has at least this size.
const PER_SECTOR: usize = 16;

/// Whether the records are the start of a folder below the top one: first the
/// ones that lead to the folder itself and to the one above. `mcopy -b` writes
/// them with wrong clusters, but it writes them. A folder without any record is
/// empty.
fn is_folder(records: &[[u8; 32]]) -> bool {
    let leads = |number: usize, name: &[u8]| {
        records
            .get(number)
            .is_some_and(|record| record.starts_with(name))
    };
    records.first().is_none_or(|record| record[0] == 0)
        || leads(0, b".          ")
        || leads(1, b"..         ")
}

/// The reason of a problem as a part of a sentence.
fn clause(problem: &Problem) -> &str {
    let reason = problem.reason.trim_start_matches("Damaged: ");
    reason.trim_end_matches('.')
}
