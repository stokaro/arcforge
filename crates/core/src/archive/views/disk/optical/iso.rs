//! ISO 9660 with Joliet, the ISO 9660:1999 descriptor, Rock Ridge and
//! zisofs. The volume descriptors select one directory tree; nothing
//! merges names from different trees.
mod disc;
use super::super::super::index::{Index, Piece, Span, bad, le16, le32};
use super::super::{filesystem, packed::Block};
use super::rock::{self, Rock};
use super::{Item, Kind, LINK_LIMIT, SECTOR};
use crate::archive::{ArchiveError, FormatDetail};
use disc::Disc;
use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

/// A volume descriptor set longer than this is not an optical image.
const DESCRIPTORS: u64 = 64;
const ZISOFS: &[u8; 8] = b"\x37\xe4\x53\x96\xc9\xdb\xd6\x07";

#[derive(Clone, Copy, PartialEq)]
enum Names {
    Plain,
    Revised,
    Joliet,
    RockRidge,
}

struct Tree {
    root: Vec<u8>,
    volume: Vec<u8>,
    names: Names,
}

/// `base` is the disc sector of the image's first 2048-byte sector, for a
/// data track of a CD image.
pub(super) fn read(ix: &mut Index<'_>, whole: Span, base: u64) -> Result<(), ArchiveError> {
    let on_disc = ix.disc_sector().is_some();
    let mut primary = None;
    let mut joliet = None;
    let mut revised = None;
    let mut torito = false;
    let mut terminated = false;
    for i in 0..DESCRIPTORS {
        let d = ix.read(whole.part((super::FIRST + i) * SECTOR, SECTOR)?)?;
        if &d[1..6] != b"CD001" {
            break;
        }
        match (d[0], d[6]) {
            (0, _) => torito |= d[7..30] == *b"EL TORITO SPECIFICATION",
            (1, 1) if primary.is_none() => primary = Some(d),
            (2, 1) if joliet.is_none() && matches!(&d[88..91], b"%/@" | b"%/C" | b"%/E") => {
                joliet = Some(d)
            }
            (2, 2) if revised.is_none() => revised = Some(d),
            (255, _) => {
                terminated = true;
                break;
            }
            _ => {}
        }
    }
    if !terminated {
        return Err(bad("unterminated ISO 9660 volume descriptor set"));
    }
    let primary = primary.ok_or_else(|| bad("missing ISO 9660 primary volume descriptor"))?;
    let block = le16(&primary, 128);
    if !matches!(block, 512 | 1024 | 2048) {
        return Err(bad("invalid ISO 9660 logical block size"));
    }
    let disc = Disc::open(ix)?;
    let (volume, base) = disc.as_ref().map_or((whole, base), |view| (view.iso, 0));
    let mut walk = Walk {
        ix,
        volume,
        disc,
        block,
        base: base
            .checked_mul(SECTOR / block)
            .ok_or_else(|| bad("ISO 9660 track position overflow"))?,
        on_disc,
        outside: 0,
        beyond: 0,
        skip: None,
        names: Names::Plain,
        directories: HashSet::new(),
        associated: false,
    };
    // Rock Ridge names on the primary tree are the most complete. A tree
    // with SUSP entries but no NM entries (hdiutil) keeps Joliet names.
    let root = primary[156..190].to_vec();
    let first = walk.first_record(le32(&root, 2), le32(&root, 10))?;
    let tree = if let Some(skip) = rock::sharing(&first)
        && walk.has_names(&root, skip)?
    {
        Tree {
            root,
            volume: primary.clone(),
            names: Names::RockRidge,
        }
    } else if let Some(d) = joliet.as_ref() {
        Tree {
            root: d[156..190].to_vec(),
            volume: d.clone(),
            names: Names::Joliet,
        }
    } else if let Some(d) = revised.as_ref() {
        Tree {
            root: d[156..190].to_vec(),
            volume: d.clone(),
            names: Names::Revised,
        }
    } else {
        Tree {
            root,
            volume: primary.clone(),
            names: Names::Plain,
        }
    };
    walk.names = tree.names;
    let first = walk.first_record(le32(&tree.root, 2), le32(&tree.root, 10))?;
    walk.skip = rock::sharing(&first);
    walk.list(&tree.root)?;
    let associated = walk.associated;
    let outside = walk.outside;
    let beyond = walk.beyond;
    facts(ix, &primary, &tree, joliet.is_some(), torito);
    if beyond != 0 {
        ix.damaged(format!(
            "The disc image ends before the data of {beyond} {}, which ArcForge leaves out.",
            if beyond == 1 { "file" } else { "files" }
        ));
    }
    if outside != 0 {
        ix.warnings.push(format!(
            "ArcForge skipped {outside} {} because the required disc sectors are missing or have a different format.", if outside==1 { "file" } else { "files" }
        ));
    }
    if associated {
        ix.warnings.push(
            "ArcForge skipped ISO 9660 associated files, such as Apple resource forks.".into(),
        );
    }
    Ok(())
}

fn facts(ix: &mut Index<'_>, primary: &[u8], tree: &Tree, joliet: bool, torito: bool) {
    ix.fact("File system", "ISO 9660");
    ix.fact(
        "Names",
        match tree.names {
            Names::RockRidge => "Rock Ridge",
            Names::Joliet => "Joliet",
            Names::Revised => "ISO 9660:1999",
            Names::Plain => "ISO 9660",
        },
    );
    let mut extensions = Vec::new();
    if joliet {
        extensions.push("Joliet");
    }
    if tree.names == Names::RockRidge {
        extensions.push("Rock Ridge");
    }
    if torito {
        extensions.push("El Torito boot record");
    }
    if !extensions.is_empty() {
        ix.fact("Extensions", extensions.join(", "));
    }
    let name = if tree.names == Names::Joliet {
        joliet_text(&tree.volume[40..72]).unwrap_or_default()
    } else {
        latin(&tree.volume[40..72])
    };
    let name = name.trim_end().to_owned();
    if !name.is_empty() {
        ix.fact("Volume name", name);
    }
    ix.fact("Block size", le16(primary, 128).to_string());
    ix.fact("Volume blocks", le32(primary, 80).to_string());
    for (label, range) in [("Publisher", 318..446), ("Application", 574..702)] {
        let text = latin(&primary[range]);
        if !text.trim().is_empty() {
            ix.fact(label, text.trim().to_owned());
        }
    }
    if let Some(t) = rock::long(&primary[813..830])
        && let Ok(t) = jiff::Timestamp::from_second(t)
    {
        ix.fact("Created", t.strftime("%Y-%m-%d %H:%M:%S").to_string());
    }
}

struct Walk<'a, 'b> {
    ix: &'a mut Index<'b>,
    volume: Span,
    disc: Option<Arc<Disc>>,
    block: u64,
    /// The logical block of the volume's first byte, counted from the
    /// start of the disc.
    base: u64,
    /// Whether the volume is one track of a disc image, so files may lie
    /// in its other tracks.
    on_disc: bool,
    /// Files without a complete range of sectors in the declared format.
    outside: u64,
    /// Those of them whose sectors would be after the end of the whole disc.
    beyond: u64,
    skip: Option<usize>,
    names: Names,
    directories: HashSet<u64>,
    associated: bool,
}

/// One directory record, already checked against its sector.
struct Record {
    bytes: Vec<u8>,
    at: u64,
}

impl Record {
    fn extent(&self) -> u64 {
        le32(&self.bytes, 2)
    }
    fn size(&self) -> u64 {
        le32(&self.bytes, 10)
    }
    fn flags(&self) -> u8 {
        self.bytes[25]
    }
    fn name(&self) -> &[u8] {
        &self.bytes[33..33 + usize::from(self.bytes[32])]
    }
    // CD-ROM XA stores a big-endian attribute word at offset 4 of
    // the 14-byte System Use record after the padded file identifier.
    fn form2(&self) -> bool {
        let start = (33 + self.name().len()).next_multiple_of(2);
        self.bytes.get(start..start + 14).is_some_and(|xa| {
            &xa[6..8] == b"XA" && u16::from_be_bytes([xa[4], xa[5]]) & 0x1000 != 0
        })
    }
    fn special(&self) -> bool {
        matches!(self.name(), [0] | [1])
    }
}

impl Walk<'_, '_> {
    /// Whether the whole disc is there, and it ends before these sectors do.
    fn is_beyond(&self, extent: u64, len: u64) -> bool {
        self.disc.is_some()
            && extent
                .saturating_sub(self.base)
                .checked_mul(self.block)
                .and_then(|at| at.checked_add(len))
                .is_none_or(|end| end > self.volume.len)
    }

    fn span(&self, extent: u64, len: u64) -> Result<Span, ArchiveError> {
        let at = extent
            .checked_sub(self.base)
            .ok_or_else(|| bad("ISO 9660 extent before its track"))?
            .checked_mul(self.block)
            .ok_or_else(|| bad("ISO 9660 extent overflow"))?;
        let area = self.volume.part(at, len)?;
        self.disc
            .as_ref()
            .map_or(Ok(area), |disc| disc.checked(area))
    }

    /// Records of one directory extent. A record never crosses a 2048-byte
    /// logical sector; a zero length byte pads to the next one.
    fn records(&mut self, extent: u64, size: u64) -> Result<Vec<Record>, ArchiveError> {
        let span = self.span(extent, size)?;
        let mut out = Vec::new();
        let mut at = span.at;
        while at < span.end() {
            let end = ((at / SECTOR + 1) * SECTOR).min(span.end());
            let sector = self.ix.read(Span { at, len: end - at })?;
            let mut i = 0;
            while i < sector.len() && sector[i] != 0 {
                let len = usize::from(sector[i]);
                if len < 34 || i + len > sector.len() || 33 + usize::from(sector[i + 32]) > len {
                    return Err(bad("invalid ISO 9660 directory record"));
                }
                self.ix.check_count(1)?;
                out.push(Record {
                    bytes: sector[i..i + len].to_vec(),
                    at: at + i as u64,
                });
                i += len;
            }
            at = end;
        }
        Ok(out)
    }

    /// The "." record of a directory, which carries the SP entry and the
    /// directory's own extent.
    fn first_record(&mut self, extent: u64, size: u64) -> Result<Vec<u8>, ArchiveError> {
        let start = self.span(extent, 0)?.at - self.volume.at;
        let len = size.min(SECTOR).min(self.volume.len - start);
        if len < 34 {
            return Err(bad("invalid ISO 9660 directory size"));
        }
        let head = self.ix.read(self.span(extent, len)?)?;
        let len = usize::from(head[0]);
        if len < 34 || len > head.len() || head[32] != 1 || head[33] != 0 {
            return Err(bad("invalid ISO 9660 directory start"));
        }
        Ok(head[..len].to_vec())
    }

    fn has_names(&mut self, root: &[u8], skip: usize) -> Result<bool, ArchiveError> {
        for record in self.records(le32(root, 2), le32(root, 10))? {
            if !record.special()
                && Rock::parse(
                    self.ix,
                    self.volume,
                    self.block,
                    self.base,
                    &record.bytes,
                    skip,
                )?
                .name
                .is_some()
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn rock(&mut self, record: &Record) -> Result<Rock, ArchiveError> {
        match self.skip {
            Some(skip) => Rock::parse(
                self.ix,
                self.volume,
                self.block,
                self.base,
                &record.bytes,
                skip,
            ),
            None => Ok(Rock::default()),
        }
    }

    fn list(&mut self, root: &[u8]) -> Result<(), ArchiveError> {
        let start = le32(root, 2);
        self.directories.insert(start);
        let mut queue = VecDeque::from([(start, le32(root, 10), String::new())]);
        while let Some((extent, size, parent)) = queue.pop_front() {
            let records = self.records(extent, size)?;
            let mut pending: Option<(Vec<u8>, Vec<Piece>)> = None;
            for record in records.iter().filter(|r| !r.special()) {
                if record.bytes[26] != 0 || record.bytes[27] != 0 {
                    return Err(ArchiveError::Unsupported(
                        "ArcForge does not read interleaved ISO 9660 files.".into(),
                    ));
                }
                if record.flags() & 4 != 0 {
                    self.associated = true;
                    continue;
                }
                let rock = self.rock(record)?;
                if rock.relocated {
                    continue;
                }
                let original = match (&rock.name, self.names) {
                    (Some(name), Names::RockRidge) => name.clone(),
                    _ => record.name().to_vec(),
                };
                // A file larger than an extent continues in the next
                // records, which carry the same name.
                let extent_data = record.flags() & 2 == 0 && rock.child.is_none();
                if extent_data {
                    let ear = u64::from(record.bytes[1]);
                    let first = record.extent().saturating_add(ear);
                    let xa = record.form2();
                    let range = if xa {
                        self.disc
                            .as_ref()
                            .filter(|_| self.block == SECTOR)
                            .ok_or_else(|| bad("XA Form 2 data needs the original disc tracks"))
                            .and_then(|disc| disc.form2(first, record.size()))
                    } else {
                        self.span(first, record.size())
                    };
                    let part = match range {
                        Ok(span) => span,
                        Err(_) if (self.on_disc || xa) && record.size() == 0 => {
                            self.volume.part(0, 0)?
                        }
                        Err(_)
                            if (self.on_disc || xa)
                                && pending.is_none()
                                && record.flags() & 0x80 == 0 =>
                        {
                            if self.is_beyond(first, record.size()) {
                                self.beyond += 1;
                            } else {
                                self.outside += 1;
                            }
                            continue;
                        }
                        Err(e) => return Err(e),
                    };
                    let parts = match pending.take() {
                        Some((name, mut parts)) if name == original => {
                            parts.push(Piece::Source(part));
                            parts
                        }
                        Some(_) => return Err(bad("incomplete ISO 9660 multi-extent file")),
                        None => vec![Piece::Source(part)],
                    };
                    if record.flags() & 0x80 != 0 {
                        pending = Some((original, parts));
                        continue;
                    }
                    self.file(record, rock, &parent, original, parts)?;
                } else {
                    if pending.is_some() || record.flags() & 0x80 != 0 {
                        return Err(bad("incomplete ISO 9660 multi-extent file"));
                    }
                    if let Some(next) = self.directory(record, &rock, &parent, original)? {
                        queue.push_back(next);
                    }
                }
            }
            if pending.is_some() {
                return Err(bad("incomplete ISO 9660 multi-extent file"));
            }
        }
        Ok(())
    }

    fn name(&self, original: &[u8]) -> Result<String, ArchiveError> {
        match self.names {
            Names::RockRidge => {
                Ok(String::from_utf8(original.to_vec()).unwrap_or_else(|_| latin(original)))
            }
            Names::Joliet => Ok(strip(&joliet_text(original)?).to_owned()),
            Names::Plain | Names::Revised => Ok(strip(&latin(original)).to_owned()),
        }
    }

    fn item(
        &self,
        record: &Record,
        rock: &Rock,
        parent: &str,
        original: Vec<u8>,
        kind: Kind,
    ) -> Result<Item, ArchiveError> {
        let path = filesystem::unix_path(parent, &self.name(&original)?)?;
        let mut details = Vec::new();
        if let Some((high, low)) = rock.device {
            let device = (u64::from(high) << 32) | u64::from(low);
            details.push(FormatDetail::new("Device number", device.to_string()));
        }
        if record.flags() & 1 != 0 {
            details.push(FormatDetail::new("Hidden", "Yes".to_owned()));
        }
        Ok(Item {
            path,
            original,
            at: record.at,
            kind,
            mode: rock.owner.map(|(mode, ..)| mode),
            uid: rock.owner.map(|(_, uid, _)| uid),
            gid: rock.owner.map(|(.., gid)| gid),
            modified: rock.modified.or_else(|| rock::short(&record.bytes[18..25])),
            details,
        })
    }

    fn file(
        &mut self,
        record: &Record,
        rock: Rock,
        parent: &str,
        original: Vec<u8>,
        mut parts: Vec<Piece>,
    ) -> Result<(), ArchiveError> {
        let mode = rock.owner.map_or(0x8000, |(mode, ..)| mode & 0xf000);
        let kind = match mode {
            _ if rock.link.is_some() => Kind::Symlink,
            0xa000 => Kind::Symlink,
            0x1000 | 0x2000 | 0x6000 | 0xc000 => Kind::Special,
            _ => Kind::File,
        };
        if let Some(target) = &rock.link {
            parts = vec![Piece::Ready(target.clone())];
        } else if kind == Kind::Symlink {
            // hdiutil records the mode but keeps the target as the data.
            if super::total(&parts) > LINK_LIMIT || super::total(&parts) == 0 {
                return Err(bad("invalid ISO 9660 symbolic link data"));
            }
        } else if kind == Kind::Special {
            parts.clear();
        } else if let Some(z) = rock.zisofs {
            parts = self.zisofs(&parts, z)?;
        }
        let item = self.item(record, &rock, parent, original, kind)?;
        item.publish(self.ix, parts)
    }

    fn zisofs(&mut self, parts: &[Piece], z: rock::Zisofs) -> Result<Vec<Piece>, ArchiveError> {
        let [Piece::Source(file)] = parts else {
            return Err(ArchiveError::Unsupported(
                "ArcForge reads zisofs files in one extent.".into(),
            ));
        };
        if z.block > 1 << 17 || z.block < 1 << 15 || z.header < 16 {
            return Err(bad("invalid zisofs header"));
        }
        let head = self.ix.read(file.part(0, 16)?)?;
        if head[..8] != *ZISOFS || le32(&head, 8) != z.size || u64::from(head[12]) * 4 != z.header {
            return Err(bad("zisofs header disagrees with its ZF entry"));
        }
        let count = z.size.div_ceil(z.block);
        let table = self.ix.read(file.table(z.header, count + 1, 4)?)?;
        let pointers = table
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&c| u64::from(u32::from_le_bytes(c)))
            .collect::<Vec<_>>();
        let mut out = Vec::with_capacity(count as usize);
        let mut left = z.size;
        for pair in pointers.windows(2) {
            let (start, end) = (pair[0], pair[1]);
            let n = left.min(z.block);
            if end < start {
                return Err(bad("invalid zisofs block pointer"));
            }
            out.push(if start == end {
                Piece::Zero(n)
            } else {
                Piece::Packed(Block::new(file.part(start, end - start)?, n, 0, n)?)
            });
            left -= n;
        }
        Ok(out)
    }

    fn directory(
        &mut self,
        record: &Record,
        rock: &Rock,
        parent: &str,
        original: Vec<u8>,
    ) -> Result<Option<(u64, u64, String)>, ArchiveError> {
        let (extent, size) = match rock.child {
            // A deep directory lives in rr_moved; the CL entry points to it.
            Some(child) => {
                let first = self.first_record(child, SECTOR)?;
                if le32(&first, 2) != child {
                    return Err(bad("Rock Ridge child link to a non-directory"));
                }
                (child, le32(&first, 10))
            }
            None => (record.extent(), record.size()),
        };
        if parent.is_empty()
            && self.names == Names::RockRidge
            && self.moved(&original, extent, size)?
        {
            return Ok(None);
        }
        if !self.directories.insert(extent) {
            return Err(bad("cyclic or repeated ISO 9660 directory"));
        }
        let item = self.item(record, rock, parent, original, Kind::Directory)?;
        let path = item.path.clone();
        item.publish(self.ix, Vec::new())?;
        Ok(Some((extent, size, path)))
    }

    /// The relocation folder disappears when everything in it moved back.
    fn moved(&mut self, name: &[u8], extent: u64, size: u64) -> Result<bool, ArchiveError> {
        if !name.eq_ignore_ascii_case(b"rr_moved") {
            return Ok(false);
        }
        for record in self.records(extent, size)? {
            if !record.special() && !self.rock(&record)?.relocated {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

/// File identifiers end in ";version"; a name without an extension may
/// keep its separator dot.
fn strip(name: &str) -> &str {
    let name = name.rsplit_once(';').map_or(name, |(n, v)| {
        if !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()) {
            n
        } else {
            name
        }
    });
    match name.strip_suffix('.') {
        Some(n) if !n.is_empty() => n,
        _ => name,
    }
}

fn latin(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes.iter().map(|&b| char::from(b)).collect(),
    }
}

fn joliet_text(bytes: &[u8]) -> Result<String, ArchiveError> {
    if !bytes.len().is_multiple_of(2) {
        return Err(bad("invalid Joliet name length"));
    }
    let units = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_be_bytes(c));
    char::decode_utf16(units)
        .collect::<Result<String, _>>()
        .map_err(|_| bad("invalid UTF-16 Joliet name"))
}
