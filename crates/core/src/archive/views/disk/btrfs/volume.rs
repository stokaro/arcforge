//! The superblock, the devices and the subvolumes of a volume.
use super::super::super::super::source::{Beside, SetSource};
use super::super::super::index::{Index, Span, bad, le16, le32, le64};
use super::data::Shared;
use super::map::{Chunk, Device, Map, profile};
use super::nodes::{Cache, Form, Items, Root, Trees, location, soft};
use super::sums::Kind;
use super::{ArchiveError, FormatDetail};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

/// The first superblock, and its copies on devices that are long enough.
const SUPERBLOCKS: [u64; 3] = [64 << 10, 64 << 20, 256 << 30];
const SUPERBLOCK: u64 = 4096;
/// Where the signature is on a device.
pub(super) const MAGIC: u64 = SUPERBLOCKS[0] + 64;
/// What the nodes of the trees take while the volume is opened.
pub(super) const CACHE: u64 = 16 << 20;

const ROOT_ITEM: u8 = 0x84;
const ROOT_REF: u8 = 0x9c;
const DIR_ITEM: u8 = 0x54;
const CHUNK_ITEM: u8 = 0xe4;

const SUMS_TREE: u64 = 7;
/// The subvolume that has all others.
pub(super) const TOP: u64 = 5;
/// The first inode of a file tree, which is its top folder.
pub(super) const FIRST: u64 = 256;
const LAST: u64 = -256_i64 as u64;

/// What a volume can use so that older programs do not read it. The names are
/// those of `btrfs inspect-internal dump-super`.
const FEATURES: [(u64, &str); 14] = [
    (0x1, "mixed_backref"),
    (0x2, "default_subvol"),
    (0x4, "mixed_groups"),
    (0x8, "compress_lzo"),
    (0x10, "compress_zstd"),
    (0x20, "big_metadata"),
    (0x40, "extended_iref"),
    (0x80, "raid56"),
    (0x100, "skinny_metadata"),
    (0x200, "no_holes"),
    (0x400, "metadata_uuid"),
    (0x800, "raid1c34"),
    (0x1000, "zoned"),
    (0x10000, "simple_quota"),
];
const OWN_UUID: u64 = 0x400;
const ZONED: u64 = 0x1000;

/// Which item of the volume it is: the inode numbers of each subvolume start
/// from the same one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Id {
    pub tree: u64,
    pub inode: u64,
    /// The place in its folder of a subvolume that a snapshot does not have.
    pub gone: u64,
}

pub(super) struct Subvolume {
    pub root: Root,
    pub read_only: bool,
    uuid: [u8; 16],
    /// The one that it is a snapshot of.
    parent: [u8; 16],
}

pub(super) struct Volume {
    pub shared: Arc<Shared>,
    cache: Cache,
    pub subvolumes: BTreeMap<u64, Subvolume>,
    /// The folder and the name of each subvolume that is in another one.
    pub names: HashMap<(u64, u64), (u64, Vec<u8>)>,
    /// The subvolume that Linux mounts.
    pub default: u64,
}

pub(in super::super) fn identify(magic: &[u8]) -> bool {
    magic.starts_with(b"_BHRfS_M")
}

/// The checked superblock of a device, and whether it is a copy.
fn superblock(ix: &mut Index<'_>, area: Span) -> Result<(Vec<u8>, bool), ArchiveError> {
    let mut problem = bad("missing superblock of Btrfs");
    for (n, at) in SUPERBLOCKS.into_iter().enumerate() {
        let Ok(place) = area.part(at, SUPERBLOCK) else {
            break;
        };
        let s = ix.read(place)?;
        if !identify(&s[64..]) || le64(&s, 0x30) != at {
            continue;
        }
        let number = le16(&s, 0xc4);
        let Some(sums) = Kind::of(number) else {
            problem = ArchiveError::Unsupported(format!(
                "This Btrfs volume has checksums of the kind {number}, which ArcForge does not know."
            ));
            continue;
        };
        if sums.matches(&s[32..], &s[..32]) {
            return Ok((s, n > 0));
        }
        problem = bad("the checksum of the superblock of Btrfs is wrong");
    }
    Err(problem)
}

fn uuid(bytes: &[u8]) -> [u8; 16] {
    let mut uuid = [0; 16];
    uuid.copy_from_slice(&bytes[..16]);
    uuid
}

/// A UUID as the tools of Linux show it.
fn dashed(uuid: &[u8]) -> String {
    let mut text = String::new();
    for (at, byte) in uuid.iter().enumerate() {
        if matches!(at, 4 | 6 | 8 | 10) {
            text.push('-');
        }
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

impl Volume {
    pub fn read(
        ix: &mut Index<'_>,
        whole: Span,
        beside: &Beside<'_>,
    ) -> Result<Self, ArchiveError> {
        let (mut s, is_copy) = superblock(ix, whole)?;
        if is_copy {
            ix.damaged(
                "The superblock of the volume is damaged. ArcForge uses its copy at 64 MiB.".into(),
            );
        }
        let id = le64(&s, 0xc9);
        let mut devices = vec![Device { id, area: whole }];
        let count = le64(&s, 0x88);
        if count > 1 {
            for (area, other) in others(ix, beside)? {
                let id = le64(&other, 0xc9);
                if other[0x20..0x30] == s[0x20..0x30] && devices.iter().all(|d| d.id != id) {
                    devices.push(Device { id, area });
                    // A device that was away for a time has old roots.
                    if le64(&other, 0x48) > le64(&s, 0x48) {
                        s = other;
                    }
                }
            }
        }
        let form = form(&s)?;
        ix.fact("File system", "Btrfs");
        let name = s[0x12b..0x22b].split(|byte| *byte == 0).next();
        if let Some(name) = name.filter(|name| !name.is_empty()) {
            ix.fact("Volume name", String::from_utf8_lossy(name));
        }
        ix.fact("Block size", form.sector.to_string());
        ix.fact("Node size", form.size.to_string());
        ix.fact("Checksums", form.sums.name());
        let features = FEATURES.iter().filter(|(bit, _)| le64(&s, 0xbc) & bit != 0);
        let features = features.map(|(_, name)| (*name).to_owned()).collect();
        ix.info.push(FormatDetail::list("Features", features));
        let mut cache = Cache::new(CACHE, &form);
        let map = chunks(ix, &s, &form, &mut cache, devices)?;
        about_devices(ix, &s, &map, count);
        if le64(&s, 0x60) == 0 {
            ix.fact("State", "Clean");
        } else {
            let state = "The volume was not unmounted. The newest changes of some files can be in its log, which ArcForge does not read.";
            ix.note(state.into());
            ix.fact("State", state);
        }
        let own = Cache::new(Shared::MEMORY, &form);
        ix.retain(Shared::MEMORY)?;
        let mut volume = Self {
            shared: Arc::new(Shared {
                map,
                form,
                sums: None,
                cache: Mutex::new(own),
            }),
            cache,
            subvolumes: BTreeMap::new(),
            names: HashMap::new(),
            default: TOP,
        };
        let root = Root {
            at: le64(&s, 0x50),
            level: s[0xc6],
            generation: le64(&s, 0x48),
        };
        let sums = volume.roots(ix, root, le64(&s, 0x80))?;
        if let Some(shared) = Arc::get_mut(&mut volume.shared) {
            shared.sums = sums;
        }
        Ok(volume)
    }

    pub fn trees<'a, 'i>(&'a mut self, ix: &'a mut Index<'i>) -> Trees<'a, Index<'i>> {
        Trees {
            map: &self.shared.map,
            form: &self.shared.form,
            cache: &mut self.cache,
            input: ix,
        }
    }

    /// Read the tree with the roots of all others. The result is the root of
    /// the tree with the checksums.
    fn roots(
        &mut self,
        ix: &mut Index<'_>,
        root: Root,
        folder: u64,
    ) -> Result<Option<Root>, ArchiveError> {
        let mut sums = None;
        let mut items = Items::new(root, (0, 0, 0), (u64::MAX, u8::MAX, u64::MAX));
        let mut problem = None;
        loop {
            let item = match items.next(&mut self.trees(ix))? {
                Ok(Some(item)) => item,
                Ok(None) => break,
                Err(error) => {
                    problem.get_or_insert(error);
                    continue;
                }
            };
            let (object, kind, offset) = item.key;
            let b = item.bytes();
            match kind {
                ROOT_ITEM if b.len() >= 239 => {
                    let root = Root {
                        at: le64(b, 176),
                        level: b[238],
                        generation: le64(b, 160),
                    };
                    let is_whole = le32(b, 216) != 0;
                    if object == SUMS_TREE {
                        sums = Some(root);
                    } else if object == TOP || (FIRST..=LAST).contains(&object) && is_whole {
                        // Volumes of old kernels have no UUIDs there.
                        let ids = b.get(247..279).unwrap_or(&[0; 32]);
                        ix.retain(2 * size_of::<Subvolume>() as u64 + 64)?;
                        let subvolume = Subvolume {
                            root,
                            read_only: le64(b, 208) & 1 != 0,
                            uuid: uuid(ids),
                            parent: uuid(&ids[16..]),
                        };
                        self.subvolumes.insert(object, subvolume);
                    }
                }
                ROOT_REF if b.len() >= 18 => {
                    let name = b[18..].to_vec();
                    ix.retain(2 * name.len() as u64 + 128)?;
                    self.names.insert((object, offset), (le64(b, 0), name));
                }
                // It has one name, "default".
                DIR_ITEM if object == folder && b.len() >= 17 => {
                    self.default = location(b).0;
                }
                _ => {}
            }
        }
        if let Some(problem) = problem {
            let problem = super::reason(problem);
            if self.subvolumes.is_empty() {
                return Err(ArchiveError::InvalidArchive(problem));
            }
            ix.damaged(format!(
                "The list of the subvolumes is damaged, and some of them can be missing: {problem}."
            ));
        }
        if !self.subvolumes.contains_key(&self.default) {
            self.default = TOP;
        }
        Ok(sums)
    }

    /// The name of a subvolume in the one that has it.
    pub fn name(&self, tree: u64) -> Option<String> {
        let mut names = self.names.iter();
        let (_, (_, name)) = names.find(|((_, child), _)| *child == tree)?;
        Some(String::from_utf8_lossy(name).into_owned())
    }

    /// What Info says about the folder of a subvolume.
    pub fn about(&self, tree: u64) -> Vec<FormatDetail> {
        let Some(subvolume) = self.subvolumes.get(&tree) else {
            return Vec::new();
        };
        let mut text = format!("Number {tree}");
        if subvolume.parent != [0; 16] {
            let mut all = self.subvolumes.iter();
            let parent = all.find(|(_, other)| other.uuid == subvolume.parent);
            text.push_str(&match parent {
                Some((number, _)) => format!(", a snapshot of number {number}"),
                None => ", a snapshot of one that is not there any more".into(),
            });
        }
        if subvolume.read_only {
            text.push_str(", read-only");
        }
        vec![FormatDetail::new("Subvolume", text)]
    }
}

/// The superblocks of the partitions beside the volume that are Btrfs, too.
fn others(ix: &mut Index<'_>, beside: &Beside<'_>) -> Result<Vec<(Span, Vec<u8>)>, ArchiveError> {
    let others = beside.partitions()?;
    if others.is_empty() {
        return Ok(Vec::new());
    }
    let own = ix.disc_input();
    let mut set = SetSource::new(&own)?;
    set.push(own)?;
    let mut areas = Vec::new();
    for other in others {
        let at = set.push(Arc::clone(&other))?;
        let len = other.len();
        areas.push(Span { at, len });
    }
    ix.replace_source(Arc::new(set));
    let mut found = Vec::new();
    for area in areas {
        if let Ok((s, _)) = soft(superblock(ix, area))? {
            found.push((area, s));
        }
    }
    Ok(found)
}

/// Check the sizes and the features in the superblock.
fn form(s: &[u8]) -> Result<Form, ArchiveError> {
    let features = le64(s, 0xbc);
    let known = FEATURES.iter().fold(ZONED, |all, (bit, _)| all | bit) & !ZONED;
    if features & !known != 0 {
        return Err(ArchiveError::Unsupported(if features & ZONED != 0 {
            "This Btrfs volume is for a disk with zones, which ArcForge does not read.".into()
        } else {
            format!(
                "This Btrfs volume uses features that ArcForge does not know: {:#x}.",
                features & !known
            )
        }));
    }
    let (sector, size) = (le32(s, 0x90), le32(s, 0x94));
    let is_size = |n: u64, least| n.is_power_of_two() && (least..=65536).contains(&n);
    if !is_size(sector, 2048) || !is_size(size, sector) {
        return Err(bad("the superblock of Btrfs has wrong sizes"));
    }
    let own = if features & OWN_UUID != 0 {
        0x23b
    } else {
        0x20
    };
    Ok(Form {
        size,
        sector,
        uuid: uuid(&s[own..]),
        sums: Kind::of(le16(s, 0xc4)).ok_or_else(|| bad("the superblock changed"))?,
    })
}

/// The chunks of the volume. The superblock has those with the tree of all
/// others.
fn chunks(
    ix: &mut Index<'_>,
    s: &[u8],
    form: &Form,
    cache: &mut Cache,
    devices: Vec<Device>,
) -> Result<Map, ArchiveError> {
    const KEY: usize = 17;
    let wrong = || bad("the superblock of Btrfs has a wrong list of chunks");
    let mut list = s[0x32b..0xb2b]
        .get(..le32(s, 0xa0) as usize)
        .ok_or_else(wrong)?;
    let mut first = Vec::new();
    while !list.is_empty() {
        let (key, rest) = list.split_at_checked(KEY).ok_or_else(wrong)?;
        let size = Chunk::size(rest).ok_or_else(wrong)?;
        let (item, rest) = rest.split_at_checked(size).ok_or_else(wrong)?;
        first.push(Chunk::parse(location(key).2, item)?);
        list = rest;
    }
    let map = Map::new(first, devices)?;
    let root = Root {
        at: le64(s, 0x58),
        level: s[0xc7],
        generation: le64(s, 0xa4),
    };
    let mut trees = Trees {
        map: &map,
        form,
        cache,
        input: ix,
    };
    let mut items = Items::new(root, (FIRST, CHUNK_ITEM, 0), (FIRST, CHUNK_ITEM, u64::MAX));
    let (mut all, mut problem) = (Vec::new(), None);
    loop {
        let chunk = match items.next(&mut trees)? {
            Ok(Some(item)) => soft(Chunk::parse(item.key.2, item.bytes()))?,
            Ok(None) => break,
            Err(error) => Err(error),
        };
        match chunk {
            Ok(chunk) => {
                trees.input.retain(2 * chunk.memory())?;
                all.push(chunk);
            }
            Err(error) => {
                problem.get_or_insert(error);
            }
        }
    }
    if let Some(problem) = problem {
        let problem = super::reason(problem);
        if all.is_empty() {
            return Err(ArchiveError::InvalidArchive(problem));
        }
        ix.damaged(format!(
            "The list of the chunks of the volume is damaged, and items in some of them cannot be read: {problem}."
        ));
    }
    Map::new(all, map.into_devices())
}

/// Say which devices and profiles the volume has.
fn about_devices(ix: &mut Index<'_>, s: &[u8], map: &Map, count: u64) {
    let mut profiles = Vec::new();
    for (bit, name) in [(1, "Data"), (4, "Metadata"), (2, "System")] {
        let mut names: Vec<_> = map
            .chunks()
            .iter()
            .filter(|chunk| chunk.kind & bit != 0)
            .map(|chunk| profile(chunk.kind))
            .collect();
        names.sort_unstable();
        names.dedup();
        if !names.is_empty() {
            profiles.push(format!("{name}: {}", names.join(" and ")));
        }
    }
    ix.info.push(FormatDetail::list("Profiles", profiles));
    ix.fact("Volume ID", dashed(&s[0x20..0x30]));
    let own = le64(s, 0xc9 + 8);
    let first = map.devices.iter().find(|device| device.id == le64(s, 0xc9));
    if let Some(device) = first.filter(|device| device.area.len < own) {
        ix.damaged(format!(
            "The image ends after {} of the {own} bytes of its Btrfs volume. Items that are past the end cannot be read.",
            device.area.len
        ));
    }
    if count > 1 {
        let found = map.devices.len() as u64;
        ix.fact("Devices", format!("{count}, {found} of them in this image"));
        if found < count {
            ix.note(format!(
                "The volume has {count} devices, and {} of them are not in this image. Items with all copies of their data there are not read.",
                count - found
            ));
        }
    }
}
