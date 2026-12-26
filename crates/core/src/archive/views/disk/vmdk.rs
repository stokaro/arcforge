//! VMware disks. A descriptor names the extents of a disk, in a file of its
//! own or inside the one extent. An extent is a plain part of the disk or has
//! tables of grains, which can be compressed.
use super::super::index::{le16, le64};
use super::areas::Areas;
use super::clusters::{Cluster, Form, GRAIN};
use super::{ArchiveError, Guest, Index, Mapping, Span, bad, le32};

const SECTOR: u64 = 512;
/// No parent.
const BASE: u32 = u32::MAX;
/// A descriptor is a page of text. One of a disk of many parts is longer.
pub(super) const MAX_DESCRIPTOR: u64 = 1 << 20;
/// The largest compressed grain that is decoded as a whole.
const MAX_GRAIN: u64 = 2 << 20;
/// Where the grain directory is when the writer could not go back to say it.
const AT_END: u64 = u64::MAX;

/// Flags of an extent with grains.
const REDUNDANT: u64 = 2;
const ZEROED: u64 = 4;
const COMPRESSED: u64 = 1 << 16;

fn offset(sector: u64) -> Result<u64, ArchiveError> {
    sector
        .checked_mul(SECTOR)
        .ok_or_else(|| bad("VMDK sector offset overflow"))
}

/// A descriptor in a file of its own.
pub(super) fn is_descriptor(prefix: &[u8]) -> bool {
    const FIRST: &[u8] = b"# Disk DescriptorFile";
    let text = prefix.strip_prefix(b"\xef\xbb\xbf").unwrap_or(prefix);
    text.len() >= FIRST.len() && text[..FIRST.len()].eq_ignore_ascii_case(FIRST)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// Tables of grains.
    Sparse,
    /// The bytes of the disk.
    Flat,
    /// Zeros without a file.
    Zero,
}

/// One line of a descriptor.
#[derive(Debug)]
pub(super) struct Extent {
    pub kind: Kind,
    pub sectors: u64,
    /// The file as the descriptor names it, and where the extent starts in it.
    pub name: String,
    pub start: u64,
}

#[derive(Debug)]
pub(super) struct Descriptor {
    pub form: String,
    pub id: u32,
    pub parent: Option<(u32, String)>,
    pub extents: Vec<Extent>,
}

/// The value of a line without its quotation marks.
fn unquoted(value: &str) -> &str {
    let value = value.trim();
    value
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
        .unwrap_or(value)
}

fn decode(data: &[u8]) -> String {
    if let Ok(text) = std::str::from_utf8(data) {
        return text.to_owned();
    }
    let label = data.split(|b| matches!(b, b'\n' | b'\r')).find_map(|line| {
        let (key, value) = line.split_at_checked(8)?;
        key.eq_ignore_ascii_case(b"encoding")
            .then(|| value.trim_ascii_start().strip_prefix(b"="))
            .flatten()
            .map(|value| value.trim_ascii().trim_ascii_end())
            .map(|value| value.strip_prefix(b"\"").unwrap_or(value))
            .map(|value| value.strip_suffix(b"\"").unwrap_or(value))
    });
    label
        .and_then(encoding_rs::Encoding::for_label)
        .unwrap_or(encoding_rs::WINDOWS_1252)
        .decode_without_bom_handling(data)
        .0
        .into_owned()
}

impl Descriptor {
    pub fn parse(data: &[u8]) -> Result<Self, ArchiveError> {
        // An embedded one has room for more text.
        let end = data.iter().position(|b| *b == 0).unwrap_or(data.len());
        let text = decode(
            data[..end]
                .strip_prefix(b"\xef\xbb\xbf")
                .unwrap_or(&data[..end]),
        );
        let mut form = None;
        let mut id = None;
        let mut parent = None;
        let mut hint = None;
        let mut extents = Vec::new();
        for line in text.lines().map(str::trim) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(extent) = extent(line)? {
                extents.push(extent);
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = unquoted(value);
            let number = || {
                u32::from_str_radix(value, 16).map_err(|_| bad("invalid VMDK parent identifier"))
            };
            match key.trim().to_ascii_lowercase().as_str() {
                "cid" => id = Some(number()?),
                "parentcid" => parent = Some(number()?),
                "parentfilenamehint" => hint = Some(value.to_owned()),
                "createtype" => form = Some(value.to_owned()),
                _ => {}
            }
        }
        let (Some(form), Some(id)) = (form, id) else {
            return Err(bad("incomplete VMDK descriptor"));
        };
        if extents.is_empty() {
            return Err(bad("a VMDK descriptor without an extent"));
        }
        let parent = match (parent.unwrap_or(BASE), hint.filter(|hint| !hint.is_empty())) {
            (BASE, None) => None,
            // Without the parent, what the disk leaves to it would be zeros.
            (BASE, Some(hint)) => {
                return Err(bad(&format!(
                    "the VMDK disk is based on “{hint}”, but the identifier of that disk is missing"
                )));
            }
            (parent, Some(hint)) => Some((parent, hint)),
            _ => return Err(bad("a VMDK descriptor does not name the parent disk")),
        };
        Ok(Self {
            form,
            id,
            parent,
            extents,
        })
    }
}

/// `RW 4192256 SPARSE "disk-s001.vmdk"`, with the first sector of a flat
/// extent behind the name.
fn extent(line: &str) -> Result<Option<Extent>, ArchiveError> {
    let mut rest = line;
    let mut word = || {
        let (word, behind) = rest
            .trim_start()
            .split_once(char::is_whitespace)
            .unwrap_or((rest.trim_start(), ""));
        rest = behind;
        word
    };
    let access = word().to_ascii_uppercase();
    if !matches!(access.as_str(), "RW" | "RDONLY" | "NOACCESS") {
        return Ok(None);
    }
    let invalid = || bad("invalid VMDK extent");
    let sectors: u64 = word().parse().map_err(|_| invalid())?;
    offset(sectors)?;
    let name = word().to_ascii_uppercase();
    let kind = match name.as_str() {
        "SPARSE" | "VMFSSPARSE" => Kind::Sparse,
        "FLAT" | "VMFS" => Kind::Flat,
        "ZERO" => Kind::Zero,
        "" => return Err(invalid()),
        other => {
            return Err(ArchiveError::Unsupported(format!(
                "ArcForge does not read VMDK extents of the type {other}."
            )));
        }
    };
    if kind == Kind::Zero {
        return Ok(Some(Extent {
            kind,
            sectors,
            name: String::new(),
            start: 0,
        }));
    }
    let (name, start) = rest
        .trim()
        .strip_prefix('"')
        .and_then(|rest| rest.rsplit_once('"'))
        .ok_or_else(invalid)?;
    let start = match start.split_whitespace().next() {
        None => 0,
        Some(start) => start.parse().map_err(|_| invalid())?,
    };
    if name.is_empty() {
        return Err(invalid());
    }
    Ok(Some(Extent {
        kind,
        sectors,
        name: name.to_owned(),
        start: offset(start)?,
    }))
}

/// The header of an extent with grains.
pub(super) struct Sparse {
    flags: u64,
    pub sectors: u64,
    grain: u64,
    /// Where the embedded descriptor is, and its length.
    pub descriptor: Option<(u64, u64)>,
    /// Entries of a grain table.
    slots: u64,
    directory: u64,
    second: u64,
    pub unclean: bool,
}

impl Sparse {
    pub fn read(h: &[u8]) -> Result<Self, ArchiveError> {
        if h.starts_with(b"COWD") && h.len() >= 40 {
            return Self::read_server(h);
        }
        if h.len() < 512 || !h.starts_with(b"KDMV") {
            return Err(bad("a VMDK extent without its header"));
        }
        let version = le32(h, 4);
        if !(1..=3).contains(&version) {
            return Err(ArchiveError::Unsupported(format!(
                "VMDK version {version} is unknown."
            )));
        }
        let flags = le32(h, 8);
        if flags & 1 != 0 && &h[73..77] != b"\n \r\n" {
            return Err(bad("VMDK line ending check failed"));
        }
        let method = le16(h, 77);
        if flags & COMPRESSED != 0 && method != 1 {
            return Err(ArchiveError::Unsupported(format!(
                "VMDK compression method {method} is unknown."
            )));
        }
        let (at, count) = (le64(h, 28), le64(h, 36));
        let descriptor = if at != 0 && count != 0 {
            let place = offset(at).and_then(|at| Ok((at, offset(count)?)));
            Some(place.map_err(|_| bad("VMDK descriptor offset overflow"))?)
        } else {
            None
        };
        let sparse = Self {
            flags,
            sectors: le64(h, 12),
            grain: le64(h, 20),
            descriptor,
            slots: le32(h, 44),
            directory: le64(h, 56),
            second: le64(h, 48),
            unclean: h[72] != 0,
        };
        sparse.check()
    }

    /// The extent of ESX servers, with numbers of 32 bits.
    fn read_server(h: &[u8]) -> Result<Self, ArchiveError> {
        Self {
            flags: 0,
            sectors: le32(h, 12),
            grain: le32(h, 16),
            descriptor: None,
            slots: 4096,
            directory: le32(h, 20),
            second: 0,
            unclean: false,
        }
        .check()
    }

    fn check(self) -> Result<Self, ArchiveError> {
        let compressed = self.flags & COMPRESSED != 0;
        if self.sectors == 0
            || !self.grain.is_power_of_two()
            || !(1..=1 << 20).contains(&self.slots)
            || offset(self.sectors).is_err()
            || self.grain > 1 << 20
        {
            return Err(bad("invalid VMDK grain geometry"));
        }
        if compressed && self.grain * SECTOR > MAX_GRAIN {
            return Err(ArchiveError::Unsupported(
                "ArcForge reads compressed VMDK grains of up to 2 MiB.".into(),
            ));
        }
        Ok(self)
    }
}

/// The disk that a descriptor describes, extent by extent.
pub(super) struct Disk<'a> {
    pub map: Mapping,
    pub below: Option<&'a Mapping>,
}

impl Disk<'_> {
    fn absent(&mut self, ix: &mut Index<'_>, len: u64) -> Result<(), ArchiveError> {
        match self.below {
            Some(below) => self.map.copy(ix, below, self.map.len, len),
            None => self.map.hole(ix, len),
        }
    }

    pub fn zero(&mut self, ix: &mut Index<'_>, sectors: u64) -> Result<(), ArchiveError> {
        self.map.hole(ix, offset(sectors)?)
    }

    pub fn flat(
        &mut self,
        ix: &mut Index<'_>,
        file: Span,
        extent: &Extent,
    ) -> Result<(), ArchiveError> {
        let area = file
            .part(extent.start, offset(extent.sectors)?)
            .map_err(|_| bad(&format!("the extent “{}” is too short", extent.name)))?;
        self.map.data(ix, area)
    }

    /// Add an extent with grains. `sectors` is its length in the descriptor.
    pub fn sparse(
        &mut self,
        ix: &mut Index<'_>,
        file: Span,
        sectors: u64,
    ) -> Result<(), ArchiveError> {
        let head = ix.read(file.part(0, SECTOR.min(file.len))?)?;
        let mut sparse = Sparse::read(&head)?;
        if sparse.directory == AT_END {
            let last = footer(ix, file)?;
            sparse = Sparse::read(&last)?;
        }
        // The header can have the size in whole grains.
        if sparse.sectors != sectors && sparse.sectors != sectors.next_multiple_of(sparse.grain) {
            return Err(bad("VMDK extent length disagrees with the header"));
        }
        Grains {
            file,
            compressed: sparse.flags & COMPRESSED != 0,
            zeroed: sparse.flags & ZEROED != 0,
            unit: sparse.grain * SECTOR,
            end: self.map.len + offset(sectors)?,
            first: self.map.clusters_mut().len(),
            claims: Areas::default(),
            sparse,
            disk: self,
        }
        .read(ix)
    }
}

/// The header that a stream has at its end: behind a marker, and before the
/// marker of the end.
fn footer(ix: &mut Index<'_>, file: Span) -> Result<Vec<u8>, ArchiveError> {
    // Programs can fill up the file.
    for back in 2..=128 {
        let Some(at) = file.len.checked_sub(back * SECTOR) else {
            break;
        };
        let head = ix.read(file.part(at, SECTOR)?)?;
        if head.starts_with(b"KDMV") && le64(&head, 56) != AT_END {
            return Ok(head);
        }
    }
    Err(bad(
        "the VMDK stream ends before the list of its grains, so a part of it is missing",
    ))
}

struct Grains<'a, 'b> {
    disk: &'a mut Disk<'b>,
    file: Span,
    sparse: Sparse,
    compressed: bool,
    zeroed: bool,
    unit: u64,
    /// Where the extent ends on the disk.
    end: u64,
    /// The compressed clusters that the map had before.
    first: usize,
    claims: Areas,
}

impl Grains<'_, '_> {
    fn read(mut self, ix: &mut Index<'_>) -> Result<(), ArchiveError> {
        let slots = self.sparse.slots;
        let size = self.end - self.disk.map.len;
        let count = size.div_ceil(self.unit).div_ceil(slots);
        self.claims.add(ix, self.file.part(0, SECTOR)?)?;
        let first = self.directory(self.sparse.directory, count)?;
        self.claims.add(ix, first)?;
        // The second list is a copy for repairs. What is wrong with it does
        // not stop the first one.
        let has_copy = self.sparse.flags & REDUNDANT != 0 && self.sparse.second != 0;
        let second = has_copy.then(|| self.directory(self.sparse.second, count).ok());
        let mut differs = second == Some(None);
        let second = second.flatten();
        if self.compressed {
            self.disk.map.starts_grains(ix)?;
        }
        ix.with_scratch(2 * (4096 + slots * 4), |ix| {
            for at in (0..first.len).step_by(4096) {
                let part = (first.len - at).min(4096);
                let rows = ix.read(first.part(at, part)?)?;
                let copy = match second {
                    Some(second) => Some(ix.read(second.part(at, part)?)?),
                    None => None,
                };
                for (n, row) in rows.as_chunks::<4>().0.iter().enumerate() {
                    let area = self.table(le32(row, 0))?;
                    let table = match area {
                        Some(area) => {
                            self.claims.add_table(ix, area)?;
                            Some(ix.read(area)?)
                        }
                        None => None,
                    };
                    if let Some(copy) = copy.as_ref().filter(|_| !differs) {
                        differs = match self.table(le32(copy, n * 4)) {
                            Ok(Some(area)) => Some(ix.read(area)?) != table,
                            Ok(None) => table.is_some(),
                            Err(_) => true,
                        };
                    }
                    match table {
                        Some(table) => self.grains(ix, &table)?,
                        None => {
                            let left = self.end - self.disk.map.len;
                            self.disk.absent(ix, left.min(self.unit * slots))?;
                        }
                    }
                }
            }
            Ok(())
        })?;
        if differs {
            ix.note(
                "The two copies of the grain tables of the VMDK disk are different. ArcForge read the first one."
                    .into(),
            );
        }
        let used = self.claims.finish(ix)?;
        // Only the grain itself says how long its data is. What follows it in
        // the file is a limit.
        let area = self.file.at..self.file.end();
        for cluster in &mut self.disk.map.clusters_mut()[self.first..] {
            if area.contains(&cluster.at) {
                let next = used.partition_point(|(at, _)| *at <= cluster.at);
                let next = used.get(next).map_or(area.end, |(at, _)| *at);
                cluster.len = cluster
                    .len
                    .min((next - cluster.at).min(u32::MAX.into()) as u32);
            }
        }
        self.disk.map.recount();
        Ok(())
    }

    fn directory(&self, sector: u64, count: u64) -> Result<Span, ArchiveError> {
        self.file
            .table(offset(sector)?, count, 4)
            .map_err(|_| bad("the VMDK grain directory is outside the file"))
    }

    /// A grain table, or `None` where nothing in its range was written.
    fn table(&self, sector: u64) -> Result<Option<Span>, ArchiveError> {
        if sector == 0 {
            return Ok(None);
        }
        self.file
            .table(offset(sector)?, self.sparse.slots, 4)
            .map(Some)
            .map_err(|_| bad("a VMDK grain table is outside the file"))
    }

    fn grains(&mut self, ix: &mut Index<'_>, table: &[u8]) -> Result<(), ArchiveError> {
        for (n, slot) in table.as_chunks::<4>().0.iter().enumerate() {
            if n % 4096 == 0 {
                ix.check()?;
            }
            let len = (self.end - self.disk.map.len).min(self.unit);
            if len == 0 {
                break;
            }
            let sector = le32(slot, 0);
            if sector == 0 {
                self.disk.absent(ix, len)?;
            } else if sector == 1 && self.zeroed {
                self.disk.map.hole(ix, len)?;
            } else if self.compressed {
                self.packed(ix, offset(sector)?, len)?;
            } else {
                // The last grain of a file can end with the disk.
                let at = offset(sector)?;
                let area = self
                    .file
                    .part(at, self.unit)
                    .or_else(|_| self.file.part(at, len))
                    .map_err(|_| bad("a VMDK grain is outside the file"))?;
                self.claims.add(ix, area)?;
                self.disk.map.data(ix, area.part(0, len)?)?;
            }
        }
        Ok(())
    }

    fn packed(&mut self, ix: &mut Index<'_>, at: u64, len: u64) -> Result<(), ArchiveError> {
        let head = self
            .file
            .part(at, GRAIN.into())
            .map_err(|_| bad("a VMDK grain is outside the file"))?;
        // Data that does not get smaller grows a little.
        let most = (u64::from(GRAIN) + self.unit + self.unit / 8 + 64).min(self.file.len - at);
        self.claims.add(ix, head)?;
        let cluster = Cluster::new(head.at, most, self.unit, Form::Grain)?;
        self.disk.map.packed(ix, cluster, len)
    }
}

/// Whether the descriptor stands for a disk of the machine.
pub(super) fn is_device(form: &str) -> bool {
    let form = form.to_ascii_lowercase();
    form.contains("device") || form.contains("raw")
}

/// What the descriptor says about the whole disk.
pub(super) fn guest(map: Mapping, form: &str) -> Guest {
    let variant = match form.to_ascii_lowercase().as_str() {
        "monolithicsparse" => "VMDK monolithicSparse",
        "monolithicflat" => "VMDK monolithicFlat",
        "twogbmaxextentsparse" => "VMDK twoGbMaxExtentSparse",
        "twogbmaxextentflat" => "VMDK twoGbMaxExtentFlat",
        "streamoptimized" => "VMDK streamOptimized",
        "vmfs" => "VMDK vmfs",
        "vmfssparse" => "VMDK vmfsSparse",
        _ => "VMDK",
    };
    Guest {
        size: map.len,
        map,
        variant,
    }
}
