//! An inode has fixed fields, and behind them two areas: one with the map of
//! the data or the data itself, and one for extended attributes.
use super::super::filesystem::Problem;
use super::super::tree::Facts;
use super::{
    ArchiveError, FormatDetail, Index, Volume, attributes, bad, be16, be32, be64, is_sound,
};

/// How an area of an inode is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Form {
    Device,
    /// The bytes themselves.
    Local,
    /// A list of extents.
    Extents,
    /// The root of a tree of extents.
    Tree,
}

impl Form {
    fn of(byte: u8) -> Result<Self, ArchiveError> {
        Ok(match byte {
            0 => Self::Device,
            1 => Self::Local,
            2 => Self::Extents,
            3 => Self::Tree,
            _ => return Err(bad("its inode has an unknown form")),
        })
    }
}

/// An area of an inode.
#[derive(Clone, Copy)]
pub(super) struct Fork<'a> {
    pub form: Form,
    pub bytes: &'a [u8],
    /// How many extents it has in all.
    pub extents: u64,
}

/// An inode whose fixed fields were checked.
pub(super) struct Inode {
    pub number: u64,
    /// Its offset in the image.
    at: u64,
    data: Vec<u8>,
    pub mode: u32,
    pub size: u64,
    flags: u64,
    flags2: u64,
    /// Where the areas start.
    core: usize,
    attributes: Vec<String>,
    /// Why not all attributes are shown.
    problem: Option<String>,
}

const REALTIME: u64 = 1;
const REFLINK: u64 = 2;
const BIG_TIME: u64 = 8;
const BIG_COUNTS: u64 = 16;

impl Inode {
    pub fn read(ix: &mut Index<'_>, v: &mut Volume, number: u64) -> Result<Self, ArchiveError> {
        let (at, data) = v.inode(ix, number)?;
        let version = data[4];
        if data[..2] != *b"IN" || !matches!((v.is_v5, version), (true, 3) | (false, 1 | 2)) {
            return Err(bad("its inode has a wrong header"));
        }
        if v.is_v5
            && (!is_sound(&data, 100) || be64(&data, 152) != number || data[160..176] != v.uuid)
        {
            return Err(bad("the checksum of its inode is wrong"));
        }
        let mode = be16(&data, 2) as u32;
        let links = if version == 1 {
            be16(&data, 6)
        } else {
            be32(&data, 16)
        };
        if mode == 0 || links == 0 {
            return Err(bad("its inode is marked as deleted"));
        }
        if !matches!(
            mode & 0xf000,
            0x8000 | 0x4000 | 0xa000 | 0x1000 | 0x2000 | 0x6000 | 0xc000
        ) {
            return Err(bad("its inode has an unknown file type"));
        }
        let core = if version == 3 { 176 } else { 100 };
        if core + usize::from(data[82]) * 8 > data.len() {
            return Err(bad("its inode has areas of a wrong size"));
        }
        let mut inode = Self {
            number,
            at,
            mode,
            size: be64(&data, 56),
            flags: be16(&data, 90),
            flags2: if version == 3 { be64(&data, 120) } else { 0 },
            core,
            data,
            attributes: Vec::new(),
            problem: None,
        };
        inode.data()?;
        if inode.size > i64::MAX as u64 {
            return Err(bad("its size is more than a file can have"));
        }
        (inode.attributes, inode.problem) = attributes::list(ix, v, &inode)?;
        Ok(inode)
    }

    /// The area with the data or its map.
    pub fn data(&self) -> Result<Fork<'_>, ArchiveError> {
        let end = match usize::from(self.data[82]) * 8 {
            0 => self.data.len(),
            fork => self.core + fork,
        };
        Ok(Fork {
            form: Form::of(self.data[5])?,
            bytes: &self.data[self.core..end],
            extents: if self.flags2 & BIG_COUNTS != 0 {
                be64(&self.data, 24)
            } else {
                be32(&self.data, 76)
            },
        })
    }

    /// The area with the extended attributes.
    pub fn more(&self) -> Result<Option<Fork<'_>>, ArchiveError> {
        let start = match usize::from(self.data[82]) * 8 {
            0 => return Ok(None),
            fork => self.core + fork,
        };
        Ok(Some(Fork {
            form: Form::of(self.data[83])?,
            bytes: &self.data[start..],
            extents: if self.flags2 & BIG_COUNTS != 0 {
                be32(&self.data, 76)
            } else {
                be16(&self.data, 80)
            },
        }))
    }

    /// Whether another file can have its blocks.
    pub fn shares(&self, v: &Volume) -> bool {
        v.shares && self.flags2 & REFLINK != 0
    }

    /// Seconds since 1970 and nanoseconds.
    fn modified(&self) -> (i64, u32) {
        const SECOND: u64 = 1_000_000_000;
        if self.flags2 & BIG_TIME != 0 {
            let time = be64(&self.data, 40);
            let seconds = (time / SECOND) as i64 + i64::from(i32::MIN);
            return (seconds, (time % SECOND) as u32);
        }
        let part = be32(&self.data, 44) as u32;
        let seconds = i64::from(be32(&self.data, 40) as i32);
        (seconds, if u64::from(part) < SECOND { part } else { 0 })
    }

    pub fn facts(&self, _: &Volume) -> Facts {
        let kind = self.mode & 0xf000;
        let device = matches!(kind, 0x2000 | 0x6000).then(|| {
            let number = be32(&self.data, self.core);
            (number >> 18, number & 0x3_ffff)
        });
        let mut details = Vec::new();
        if !self.attributes.is_empty() {
            details.push(FormatDetail::list(
                "Extended attributes",
                self.attributes.clone(),
            ));
        }
        Facts {
            at: self.at,
            mode: self.mode,
            uid: be32(&self.data, 8) as u32,
            gid: be32(&self.data, 12) as u32,
            links: if self.data[4] == 1 {
                be16(&self.data, 6)
            } else {
                be32(&self.data, 16)
            },
            size: self.size,
            modified: self.modified(),
            device,
            details,
            unread: (kind == 0x8000 && self.flags & REALTIME != 0 && self.size != 0).then(|| {
                Problem::unsupported(
                    "Its data is in the area for real time, which ArcForge does not read.",
                )
            }),
            warnings: self
                .problem
                .iter()
                .map(|problem| format!("Not all of its attributes can be shown: {problem}."))
                .collect(),
        }
    }
}
