//! QEMU disks. Version 1 stores its own L2 width. Versions 2 and 3 use a
//! cluster for each table. The active table alone gives the disk: reference
//! counts, snapshots and bitmaps are for programs that write.
use super::areas::Areas;
use super::clusters::{Cluster, Form};
use super::linked::Reference;
use super::packed::Codec;
use super::{ArchiveError, Guest, Index, Mapping, Span, bad, be16, be32, be64};

/// What the header of version 3 says about how to read the image.
const DIRTY: u64 = 1;
const CORRUPT: u64 = 2;
const EXTERNAL_DATA: u64 = 4;
const COMPRESSION_TYPE: u64 = 8;
const EXTENDED_L2: u64 = 16;
const KNOWN: u64 = DIRTY | CORRUPT | EXTERNAL_DATA | COMPRESSION_TYPE | EXTENDED_L2;

/// The longest name of a backing file.
const NAME: u64 = 1023;
/// Names of snapshots that Info shows.
const SHOWN: u64 = 8;

pub(super) struct Header {
    version: u64,
    size: u64,
    /// The image has a size that ends inside a sector.
    partial: bool,
    shift: u64,
    /// Entries in a level-two table.
    entries: u64,
    l1: (u64, u64),
    references: (u64, u64),
    snapshots: (u64, u64),
    features: u64,
    /// The order of the width of a reference count in bits.
    width: u64,
    codec: Codec,
    pub backing: Option<Reference>,
    pub data: Option<String>,
    /// The offsets of data are those on the disk.
    raw_data: bool,
}

impl Header {
    /// How much of the file [`Self::read`] needs: the first cluster holds the
    /// header, its extensions and the name of the backing file.
    pub fn length(h: &[u8]) -> Result<u64, ArchiveError> {
        if h.len() < 48 {
            return Err(bad("short QCOW header"));
        }
        Ok(match be32(h, 4) {
            1 => (be64(h, 8).saturating_add(be32(h, 16))).clamp(48, 1 << 21),
            2 | 3 if (9..=21).contains(&be32(h, 20)) => 1 << be32(h, 20),
            2 | 3 => return Err(bad("invalid QCOW cluster or table width")),
            version => {
                return Err(ArchiveError::Unsupported(format!(
                    "QCOW version {version} is unknown."
                )));
            }
        })
    }

    /// Read the header from the first cluster, or all of a shorter file.
    pub fn read(h: &[u8]) -> Result<Self, ArchiveError> {
        // The length was taken from an earlier read, and the file can change since.
        Self::length(h)?;
        let version = be32(h, 4);
        let minimum = match version {
            1 => 48,
            2 => 72,
            _ => 104,
        };
        if h.len() < minimum {
            return Err(bad("short QCOW header"));
        }
        let size = be64(h, 24) / 512 * 512;
        let backing = Self::backing_name(h, minimum as u64)?;
        let encryption = be32(h, if version == 1 { 36 } else { 32 });
        if encryption != 0 {
            let method = match encryption {
                1 => " with AES",
                2 => " with LUKS",
                _ => "",
            };
            return Err(ArchiveError::Unsupported(format!(
                "This QCOW disk is encrypted{method}. ArcForge does not decrypt virtual disks."
            )));
        }
        let mut header = Self {
            version,
            size,
            partial: be64(h, 24) != size,
            shift: be32(h, 20),
            entries: 0,
            l1: (be64(h, 40), 0),
            references: (0, 0),
            snapshots: (0, 0),
            features: 0,
            width: 4,
            codec: Codec::Deflate,
            backing: None,
            data: None,
            raw_data: false,
        };
        if version == 1 {
            if !(9..=16).contains(&h[32]) || !(6..=13).contains(&h[33]) {
                return Err(bad("invalid QCOW cluster or table width"));
            }
            header.shift = h[32].into();
            header.entries = 1 << h[33];
        } else {
            header.l1.1 = be32(h, 36);
            header.references = (be64(h, 48), be32(h, 56));
            header.snapshots = (be64(h, 64), be32(h, 60));
            let start = if version == 2 {
                72
            } else {
                header.version_3(h)?
            };
            let wide = u64::from(header.features & EXTENDED_L2 != 0);
            header.entries = 1 << (header.shift - 3 - wide);
            header.extensions(h, start)?;
        }
        let format = header.backing.take().and_then(|base| base.format);
        header.backing = backing.map(|name| Reference {
            name: String::from_utf8_lossy(name).into_owned(),
            format,
        });
        Ok(header)
    }

    /// The fields that version 3 added. The result is where they end.
    fn version_3(&mut self, h: &[u8]) -> Result<usize, ArchiveError> {
        self.features = be64(h, 72);
        self.width = be32(h, 96);
        let start = be32(h, 100) as usize;
        if start < 104 || start > h.len() || !start.is_multiple_of(8) {
            return Err(bad("invalid QCOW2 header length"));
        }
        let unknown = self.features & !KNOWN;
        if unknown != 0 {
            return Err(ArchiveError::Unsupported(format!(
                "This QCOW2 image needs a feature that ArcForge does not know: {}.",
                feature_names(&h[start..], unknown)
            )));
        }
        if self.width > 6 {
            return Err(bad("invalid width of QCOW2 reference counts"));
        }
        let method = if start > 104 { h[104] } else { 0 };
        self.codec = match method {
            0 => Codec::Deflate,
            1 => Codec::Zstd,
            _ => {
                return Err(ArchiveError::Unsupported(format!(
                    "QCOW2 compression type {method} is unknown."
                )));
            }
        };
        if self.features & EXTENDED_L2 != 0 && self.shift < 14 {
            return Err(bad("extended QCOW2 tables need clusters of 16 KiB"));
        }
        self.raw_data = be64(h, 88) & 2 != 0;
        Ok(start)
    }

    fn extensions(&mut self, h: &[u8], start: usize) -> Result<(), ArchiveError> {
        // The name of the backing file can follow the extensions.
        let end = match usize::try_from(be64(h, 8)) {
            Ok(at) if (start..h.len()).contains(&at) => at,
            _ => h.len(),
        };
        for (kind, data) in Extensions(&h[start..end]) {
            let text = || {
                String::from_utf8_lossy(data?)
                    .trim_end_matches('\0')
                    .to_owned()
                    .into()
            };
            match kind {
                _ if data.is_none() => return Err(bad("short QCOW2 header extension")),
                0xe279_2aca => {
                    let format: Option<String> = text();
                    self.backing = Some(Reference {
                        name: String::new(),
                        format,
                    });
                }
                0x4441_5441 => self.data = text(),
                // Others are for programs that write, or can be left out.
                _ => {}
            }
        }
        if self.features & EXTERNAL_DATA != 0 && self.data.is_none() {
            return Err(bad("the QCOW2 image does not name its data file"));
        }
        if self.features & EXTERNAL_DATA == 0 {
            self.data = None;
        }
        Ok(())
    }

    /// Where the name of the backing file is in the first cluster.
    fn backing_name(h: &[u8], minimum: u64) -> Result<Option<&[u8]>, ArchiveError> {
        let (at, len) = (be64(h, 8), be32(h, 16));
        if at == 0 || len == 0 {
            return Ok(None);
        }
        (at >= minimum && (1..=NAME).contains(&len))
            .then(|| Span::whole(h.len() as u64).part(at, len).ok())
            .flatten()
            .map(|name| Some(&h[name.at as usize..name.end() as usize]))
            .ok_or_else(|| bad("invalid QCOW backing file reference"))
    }

    fn variant(&self) -> &'static str {
        match self.version {
            1 => "QCOW version 1",
            2 => "QCOW2 version 2",
            _ => "QCOW2 version 3",
        }
    }
}

/// The type and data of each header extension. The data is absent where the
/// header ends before it.
struct Extensions<'a>(&'a [u8]);
impl<'a> Iterator for Extensions<'a> {
    type Item = (u64, Option<&'a [u8]>);
    fn next(&mut self) -> Option<Self::Item> {
        if self.0.len() < 8 || be32(self.0, 0) == 0 {
            return None;
        }
        let (kind, len) = (be32(self.0, 0), be32(self.0, 4) as usize);
        let rest = &self.0[8..];
        self.0 = rest.get(len.next_multiple_of(8)..).unwrap_or_default();
        Some((kind, rest.get(..len)))
    }
}

/// The names of incompatible features, which the image can have in a table.
fn feature_names(extensions: &[u8], bits: u64) -> String {
    let table = Extensions(extensions)
        .find(|(kind, _)| *kind == 0x6803_f857)
        .and_then(|(_, data)| data)
        .unwrap_or_default();
    let named = |bit: u32| {
        table
            .as_chunks::<48>()
            .0
            .iter()
            .find(|row| row[0] == 0 && u32::from(row[1]) == bit)
            .map(|row| {
                String::from_utf8_lossy(&row[2..])
                    .trim_end_matches('\0')
                    .to_owned()
            })
            .unwrap_or_else(|| format!("bit {bit}"))
    };
    let bits = (0..64).filter(|bit| bits >> bit & 1 == 1).map(named);
    bits.collect::<Vec<_>>().join(", ")
}

/// Read the disk of the image at `image`, whose data can be in a file of its
/// own. What the image leaves out comes from `below`.
pub(super) fn read(
    ix: &mut Index<'_>,
    image: Span,
    header: &Header,
    data: Option<Span>,
    below: Option<&Mapping>,
) -> Result<Guest, ArchiveError> {
    let mut reader = Reader {
        image,
        header,
        unit: 1 << header.shift,
        data: data.unwrap_or(image),
        below,
        map: Mapping::above(below),
        tables: Areas::default(),
        outside: data.map(|_| Areas::default()),
    };
    reader.tables(ix)?;
    let Reader {
        map,
        tables,
        outside,
        unit,
        ..
    } = reader;
    let used = tables.finish(ix)?;
    if let Some(outside) = outside {
        outside.finish(ix)?;
    }
    facts(ix, image, header, unit, &used)?;
    Ok(Guest {
        map,
        size: header.size,
        variant: header.variant(),
    })
}

struct Reader<'a> {
    image: Span,
    header: &'a Header,
    unit: u64,
    data: Span,
    below: Option<&'a Mapping>,
    map: Mapping,
    /// What the image itself holds, and what a data file does.
    tables: Areas,
    outside: Option<Areas>,
}

impl Reader<'_> {
    fn tables(&mut self, ix: &mut Index<'_>) -> Result<(), ArchiveError> {
        let Header {
            version,
            size,
            entries,
            l1,
            features,
            ..
        } = *self.header;
        let group = self.unit * entries;
        let count = size.div_ceil(group);
        if version != 1 && (count > l1.1 || !l1.0.is_multiple_of(self.unit)) {
            return Err(bad("invalid QCOW2 level-one table"));
        }
        let table = self.image.table(l1.0, count, 8)?;
        let head = if version == 1 { 48 } else { self.unit };
        self.tables
            .add(ix, self.image.part(0, head.min(self.image.len))?)?;
        self.tables.add(ix, table)?;
        let wide = features & EXTENDED_L2 != 0;
        let level = entries * if wide { 16 } else { 8 };
        ix.with_scratch(4096 + level, |ix| {
            for at in (0..table.len).step_by(4096) {
                let rows = ix.read(table.part(at, (table.len - at).min(4096))?)?;
                for pointer in rows.as_chunks::<8>().0 {
                    let field = be64(pointer, 0);
                    let left = size - self.map.len;
                    if field == 0 {
                        self.absent(ix, group.min(left))?;
                        continue;
                    }
                    let area = self.image.part(self.pointer(field, 0)?, level)?;
                    self.tables.add_table(ix, area)?;
                    let rows = ix.read(area)?;
                    if wide {
                        self.wide(ix, &rows)?;
                    } else {
                        self.plain(ix, &rows)?;
                    }
                }
            }
            Ok(())
        })
    }

    /// Clusters that the image does not have.
    fn absent(&mut self, ix: &mut Index<'_>, len: u64) -> Result<(), ArchiveError> {
        match self.below {
            Some(below) => self.map.copy(ix, below, self.map.len, len),
            None => self.map.hole(ix, len),
        }
    }

    /// The position in a pointer, whose lowest bits can have a meaning.
    fn pointer(&self, field: u64, low: u64) -> Result<u64, ArchiveError> {
        let version = self.header.version;
        let at = if version == 1 {
            field
        } else {
            field & 0x00ff_ffff_ffff_fe00
        };
        if !at.is_multiple_of(self.unit) || version != 1 && field & !(at | 1 << 63 | low) != 0 {
            return Err(bad("invalid QCOW table or data pointer"));
        }
        Ok(at)
    }

    fn plain(&mut self, ix: &mut Index<'_>, rows: &[u8]) -> Result<(), ArchiveError> {
        let version = self.header.version;
        for (i, row) in rows.as_chunks::<8>().0.iter().enumerate() {
            if i % 1024 == 0 {
                ix.check()?;
            }
            // The clusters behind the end of the disk are not part of it.
            let len = (self.header.size - self.map.len).min(self.unit);
            if len == 0 {
                break;
            }
            let entry = be64(row, 0);
            if entry == 0 {
                self.absent(ix, len)?;
            } else if entry >> (if version == 1 { 63 } else { 62 }) & 1 == 1 {
                self.compressed(ix, entry, len)?;
            } else {
                let zero = u64::from(version == 3);
                let at = self.pointer(entry, zero)?;
                if entry & zero != 0 {
                    if at != 0 {
                        self.claim(ix, at)?;
                    }
                    self.map.hole(ix, len)?;
                } else if at == 0 && self.outside.is_none() {
                    return Err(bad("invalid QCOW table or data pointer"));
                } else {
                    let area = self.claim(ix, at)?;
                    self.map.data(ix, area.part(0, len)?)?;
                }
            }
        }
        Ok(())
    }

    /// Each cluster has 32 parts, which are stored, zeros or absent.
    fn wide(&mut self, ix: &mut Index<'_>, rows: &[u8]) -> Result<(), ArchiveError> {
        let part = self.unit / 32;
        for (i, row) in rows.as_chunks::<16>().0.iter().enumerate() {
            if i % 1024 == 0 {
                ix.check()?;
            }
            let left = (self.header.size - self.map.len).min(self.unit);
            if left == 0 {
                break;
            }
            let (entry, zeros, stored) = (be64(row, 0), be32(row, 8), be32(row, 12));
            if zeros & stored != 0 {
                return Err(bad("conflicting QCOW2 subclusters"));
            }
            if entry >> 62 & 1 == 1 {
                if zeros | stored != 0 {
                    return Err(bad("conflicting QCOW2 subclusters"));
                }
                self.compressed(ix, entry, left)?;
                continue;
            }
            let at = self.pointer(entry, 0)?;
            let area = if entry != 0 {
                Some(self.claim(ix, at)?)
            } else {
                None
            };
            for n in 0..32 {
                let len = (self.header.size - self.map.len).min(part);
                if len == 0 {
                    break;
                }
                if stored >> n & 1 == 1 {
                    let area = area.ok_or_else(|| bad("a QCOW2 subcluster without data"))?;
                    self.map.data(ix, area.part(n * part, len)?)?;
                } else if zeros >> n & 1 == 1 {
                    self.map.hole(ix, len)?;
                } else {
                    self.absent(ix, len)?;
                }
            }
        }
        Ok(())
    }

    fn claim(&mut self, ix: &mut Index<'_>, at: u64) -> Result<Span, ArchiveError> {
        if self.outside.is_some() && self.header.raw_data && at != self.map.len {
            return Err(bad("the QCOW2 data file is not in the order of the disk"));
        }
        // A program writes only the parts of the last cluster that it needs.
        // A part that is read must be there.
        let left = self
            .data
            .len
            .checked_sub(at)
            .ok_or_else(|| bad("a QCOW cluster is outside the file"))?;
        let area = self.data.part(at, left.min(self.unit))?;
        self.outside
            .as_mut()
            .unwrap_or(&mut self.tables)
            .add(ix, area)?;
        Ok(area)
    }

    fn compressed(&mut self, ix: &mut Index<'_>, entry: u64, len: u64) -> Result<(), ArchiveError> {
        let shift = self.header.shift;
        if self.outside.is_some() {
            return Err(bad("compressed data in a QCOW2 data file"));
        }
        let (at, most) = if self.header.version == 1 {
            let bits = 63 - shift;
            let at = entry & ((1 << bits) - 1);
            (at, entry >> bits & (self.unit - 1))
        } else {
            let bits = 62 - (shift - 8);
            let at = entry & ((1 << bits) - 1);
            let sectors = (entry >> bits & ((1 << (shift - 8)) - 1)) + 1;
            (at, sectors * 512 - at % 512)
        };
        // The end of the last sector can be behind the end of the file.
        let most = most.min(self.image.len.saturating_sub(at));
        let area = self.image.part(at, most)?;
        if at == 0 || most == 0 {
            return Err(bad("invalid QCOW compressed cluster"));
        }
        self.tables.add_packed(ix, area)?;
        let form = match self.header.version {
            1 => Form::Unmarked,
            _ => Form::Bare(self.header.codec),
        };
        let cluster = Cluster::new(area.at, most, self.unit, form)?;
        self.map.packed(ix, cluster, len)
    }
}

/// What Info says about the image, and what a reader should know of it.
fn facts(
    ix: &mut Index<'_>,
    image: Span,
    header: &Header,
    unit: u64,
    used: &[(u64, u64)],
) -> Result<(), ArchiveError> {
    ix.fact("Cluster size", unit.to_string());
    if header.partial {
        ix.warnings.push(
            "The size of the disk in the image ends inside a sector. ArcForge leaves out that part, as QEMU does."
                .into(),
        );
    }
    if header.version == 1 {
        return Ok(());
    }
    if header.version == 3 {
        ix.fact(
            "Cluster compression",
            if header.codec == Codec::Zstd {
                "zstd"
            } else {
                "zlib"
            },
        );
    }
    if header.features & CORRUPT != 0 {
        ix.note(
            "QEMU marked this image as corrupt. ArcForge shows the disk as its tables describe it."
                .into(),
        );
    }
    if header.snapshots.1 != 0 {
        let names = snapshots(ix, image, header.snapshots);
        match names {
            Ok(text) => ix.fact("Snapshots", text),
            Err(ArchiveError::InvalidArchive(_)) => ix.warnings.push(
                "The list of snapshots in the image is damaged. The active disk is whole.".into(),
            ),
            Err(error) => return Err(error),
        }
    }
    if header.features & DIRTY != 0 {
        // The counts are then allowed to be old.
        ix.fact(
            "State",
            "Not closed cleanly. The reference counts can be old.",
        );
        return Ok(());
    }
    let missing = match uncounted(ix, image, header, unit, used) {
        Err(ArchiveError::InvalidArchive(_)) => None,
        other => Some(other?),
    };
    if missing != Some(0) {
        ix.warnings.push(
            "The reference counts of the image do not match its tables. The disk is readable; `qemu-img check` can repair the counts before a program writes to it.".into(),
        );
    }
    Ok(())
}

fn snapshots(
    ix: &mut Index<'_>,
    image: Span,
    (mut at, count): (u64, u64),
) -> Result<String, ArchiveError> {
    let mut names = Vec::new();
    for _ in 0..count.min(SHOWN) {
        let head = ix.read(image.part(at, 40)?)?;
        let (id, name, extra) = (be16(&head, 12), be16(&head, 14), be32(&head, 36));
        let start = at + 40 + extra + id;
        let text = ix.read(image.part(start, name)?)?;
        names.push(String::from_utf8_lossy(&text).escape_debug().to_string());
        at = (start + name).next_multiple_of(8);
    }
    let more = if count > SHOWN { ", …" } else { "" };
    Ok(format!("{count} ({}{more})", names.join(", ")))
}

/// How many clusters are in use without a reference to them.
fn uncounted(
    ix: &mut Index<'_>,
    image: Span,
    header: &Header,
    unit: u64,
    used: &[(u64, u64)],
) -> Result<u64, ArchiveError> {
    let (offset, clusters) = header.references;
    let table = image.table(offset, clusters, unit)?;
    let bits = 1 << header.width;
    let per_block = unit * 8 / bits;
    let mut missing = 0;
    let mut block = Vec::new();
    let mut loaded = u64::MAX;
    ix.with_scratch(unit, |ix| {
        for (n, (start, end)) in used.iter().enumerate() {
            if n % 4096 == 0 {
                ix.check()?;
            }
            for cluster in (start - image.at) / unit..(end - image.at).div_ceil(unit) {
                if cluster / per_block != loaded {
                    loaded = cluster / per_block;
                    let at = be64(&ix.read(table.part(loaded * 8, 8)?)?, 0);
                    block = if at == 0 {
                        Vec::new()
                    } else {
                        ix.read(image.part(at, unit)?)?
                    };
                }
                let index = cluster % per_block * bits;
                let counted = if bits < 8 {
                    block
                        .get((index / 8) as usize)
                        .is_some_and(|byte| byte >> (index % 8) & ((1 << bits) - 1) as u8 != 0)
                } else {
                    let (at, len) = ((index / 8) as usize, (bits / 8) as usize);
                    block
                        .get(at..at + len)
                        .is_some_and(|count| count.iter().any(|b| *b != 0))
                };
                missing += u64::from(!counted);
            }
        }
        Ok(())
    })?;
    Ok(missing)
}
