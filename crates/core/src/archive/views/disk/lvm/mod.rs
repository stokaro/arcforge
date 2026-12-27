//! Volume groups of LVM. A partition is a physical volume with a label, and
//! it has the description of the whole group as text. A logical volume is one
//! entry that opens, as a partition is. The layout is the one that `pvck
//! --dump` of LVM 2.03 shows; no source of LVM was read.
mod map;
mod raid;
mod text;
mod thin;

use super::super::super::source::{Beside, SetSource};
use super::super::index::{Index, Piece, Span, bad, le32, le64};
use super::filesystem::{Problem, apart};
use super::image::Mapping;
use crate::archive::registry::SignatureProbe;
use crate::archive::{ArchiveError, FormatDetail};
use std::sync::Arc;
use text::{Section, Value};

const SECTOR: u64 = 512;
/// The sectors that can have the label.
pub(super) const LABELS: u64 = 4;
/// What LVM starts its checksums with, before the last inversion.
const SEED: u32 = 0xf597_a6cf;
/// A description of thousands of volumes has a few megabytes.
const MOST_TEXT: u64 = 64 << 20;

fn checksum(bytes: &[u8]) -> u64 {
    let mut hasher = crc32fast::Hasher::new_with_initial(!SEED);
    hasher.update(bytes);
    (!hasher.finalize()).into()
}

/// Only the start of each sector is read, because every file that is opened is
/// looked at. Opening checks the rest.
pub(super) const PROBES: [SignatureProbe; LABELS as usize] =
    [probe::<0>(), probe::<1>(), probe::<2>(), probe::<3>()];

const fn probe<const NUMBER: u64>() -> SignatureProbe {
    SignatureProbe {
        offset: NUMBER * SECTOR,
        length: 32,
        identify: |start| {
            let is_label = start.starts_with(b"LABELONE")
                && le64(start, 8) == NUMBER
                && start[24..32] == *b"LVM2 001";
            is_label.then_some(super::LVM)
        },
    }
}

/// Whether this sector is the label of a physical volume.
pub(super) fn identify(sector: &[u8]) -> bool {
    sector.len() >= SECTOR as usize
        && sector.starts_with(b"LABELONE")
        && sector[24..32] == *b"LVM2 001"
        && checksum(&sector[20..SECTOR as usize]) == le32(sector, 16)
}

/// A physical volume of the group that is in the image.
struct Physical {
    id: String,
    /// Where it starts in what the index reads.
    area: Span,
    /// The newest description that it has.
    group: Option<(u64, Section)>,
    /// What is wrong with its descriptions.
    problem: Option<Problem>,
}

/// An ID without the dashes that the text has.
fn plain(id: &str) -> String {
    id.replace('-', "")
}

impl Physical {
    fn read(ix: &mut Index<'_>, area: Span) -> Result<Option<Self>, ArchiveError> {
        let mut found = None;
        for number in 0..LABELS {
            let Ok(place) = area.part(number * SECTOR, SECTOR) else {
                break;
            };
            let sector = ix.read(place)?;
            if identify(&sector) && le64(&sector, 8) == number {
                found = Some(sector);
                break;
            }
        }
        let Some(sector) = found else {
            return Ok(None);
        };
        let header = usize::try_from(le32(&sector, 20)).unwrap_or(usize::MAX);
        let header = sector
            .get(header..)
            .filter(|header| header.len() >= 40)
            .ok_or_else(|| bad("the label of the physical volume has a wrong size"))?;
        let mut volume = Self {
            id: String::from_utf8_lossy(&header[..32]).into_owned(),
            area,
            group: None,
            problem: None,
        };
        // Two lists of places, each up to an empty one: of the data, and of the
        // descriptions.
        let mut places = header[40..].as_chunks::<16>().0.iter();
        let mut list = || {
            let list = places
                .by_ref()
                .map(|place| (le64(place, 0), le64(place, 8)));
            list.take_while(|(at, _)| *at != 0).collect::<Vec<_>>()
        };
        list();
        for (at, len) in list() {
            let group = area
                .part(at, len)
                .map_err(|_| bad("a description of the volume group is past the end of the image"))
                .and_then(|place| describe(ix, place));
            match apart(group)? {
                Ok(Some(group)) if volume.group.as_ref().is_none_or(|old| old.0 < group.0) => {
                    volume.group = Some(group);
                }
                Ok(_) => {}
                Err(problem) => {
                    volume.problem.get_or_insert(problem);
                }
            }
        }
        Ok(Some(volume))
    }
}

/// The description in one area, with its number. `None` when it is not in use.
fn describe(ix: &mut Index<'_>, area: Span) -> Result<Option<(u64, Section)>, ArchiveError> {
    const HEADER: u64 = SECTOR;
    /// The computer that wrote it does not read this copy.
    const IGNORED: u64 = 1;
    let header = ix.read(area.part(0, HEADER)?)?;
    if checksum(&header[4..]) != le32(&header, 0)
        || header[4..20] != *b" LVM2 x[5A%r0N*>"
        || le32(&header, 20) != 1
    {
        return Err(bad(
            "the header of a description of the volume group is damaged",
        ));
    }
    let (at, len) = (le64(&header, 40), le64(&header, 48));
    if at == 0 || len == 0 || le32(&header, 60) & IGNORED != 0 {
        return Ok(None);
    }
    if len > MOST_TEXT.min(area.len) {
        return Err(bad(
            "the description of the volume group has a wrong length",
        ));
    }
    // The area is a ring behind its header.
    let first = len.min(area.len.saturating_sub(at));
    let mut text = ix.read(area.part(at, first)?)?;
    text.extend(ix.read(area.part(HEADER, len - first)?)?);
    if checksum(&text) != le32(&header, 56) {
        return Err(bad(
            "the checksum of the description of the volume group is wrong",
        ));
    }
    // The parts of the text and their places in the lists.
    ix.retain(4 * len)?;
    let section = Section::parse(&text)?;
    let number = section
        .sections
        .first()
        .and_then(|(_, group)| group.number("seqno"))
        .ok_or_else(|| bad("the description of the volume group has no number"))?;
    Ok(Some((number, section)))
}

/// A physical volume as the description has it.
struct Member {
    /// What the logical volumes call it.
    key: String,
    id: String,
    /// Where its extents start, and how many it has.
    start: u64,
    count: u64,
    area: Option<Span>,
}

struct Group {
    name: String,
    /// The size of an extent in bytes.
    extent: u64,
    members: Vec<Member>,
    volumes: Vec<(String, Section)>,
}

impl Group {
    fn parse(section: Section) -> Result<(Self, Section), ArchiveError> {
        let missing = || bad("the description of the volume group lacks a part");
        let (name, mut group) = section.sections.into_iter().next().ok_or_else(missing)?;
        let extent = group
            .number("extent_size")
            .filter(|sectors| *sectors != 0)
            .and_then(|sectors| sectors.checked_mul(SECTOR))
            .ok_or_else(missing)?;
        let mut take = |name: &str| {
            let at = group.sections.iter().position(|(key, _)| key == name);
            at.map(|at| group.sections.remove(at).1.sections)
        };
        let volumes = take("logical_volumes").unwrap_or_default();
        let members = take("physical_volumes").unwrap_or_default();
        let members = members.into_iter().map(|(key, member)| {
            let start = member.number("pe_start")?.checked_mul(SECTOR)?;
            Some(Member {
                key,
                id: plain(member.text("id")?),
                start,
                count: member.number("pe_count")?,
                area: None,
            })
        });
        let members = members.collect::<Option<Vec<_>>>().ok_or_else(missing)?;
        let found = Self {
            name,
            extent,
            members,
            volumes,
        };
        Ok((found, group))
    }

    fn has(section: &Section, id: &str) -> bool {
        let group = section.sections.first().map(|(_, group)| group);
        group
            .and_then(|group| group.section("physical_volumes"))
            .is_some_and(|members| {
                let mut ids = members.sections.iter().filter_map(|(_, m)| m.text("id"));
                ids.any(|other| plain(other) == id)
            })
    }
}

/// List the logical volumes of the group that the physical volume in `whole`
/// belongs to. The others can be `beside` it, in partitions of the same disk.
pub(super) fn read(
    ix: &mut Index<'_>,
    whole: Span,
    beside: &Beside<'_>,
) -> Result<(), ArchiveError> {
    let own = Physical::read(ix, whole)?.ok_or_else(|| bad("missing label of LVM"))?;
    let mut found = vec![own];
    let count = |volume: &Physical| {
        let group = volume.group.as_ref();
        group
            .and_then(|(_, section)| section.sections.first()?.1.section("physical_volumes"))
            .map_or(2, |members| members.sections.len())
    };
    if count(&found[0]) > 1 {
        let own = ix.disc_input();
        let mut set = SetSource::new(&own)?;
        set.push(own)?;
        let mut others = Vec::new();
        for other in beside.partitions()? {
            let at = set.push(Arc::clone(&other))?;
            others.push(Span {
                at,
                len: other.len(),
            });
        }
        if !others.is_empty() {
            ix.replace_source(Arc::new(set));
            for area in others {
                if let Ok(Some(volume)) = apart(Physical::read(ix, area))? {
                    found.push(volume);
                }
            }
        }
    }
    let id = found[0].id.clone();
    // The newest description counts. A volume can be without one.
    let newest = found
        .iter_mut()
        .filter(|volume| {
            let group = volume.group.as_ref();
            group.is_some_and(|(_, section)| Group::has(section, &id))
        })
        .max_by_key(|volume| volume.group.as_ref().map(|(number, _)| *number));
    let Some((number, section)) = newest.and_then(|volume| volume.group.take()) else {
        if let Some(problem) = found[0].problem.take() {
            return Err(ArchiveError::InvalidArchive(problem.reason));
        }
        ix.fact("Physical volume", dashed(&id));
        ix.note(
            "This physical volume of LVM belongs to no volume group that is in the image.".into(),
        );
        return Ok(());
    };
    let (mut group, section) = Group::parse(section)?;
    for member in &mut group.members {
        let volume = found.iter().find(|volume| volume.id == member.id);
        member.area = volume.map(|volume| volume.area);
    }
    ix.fact("Volume group", group.name.clone());
    ix.fact("Volume group ID", section.text("id").unwrap_or_default());
    ix.fact("Version of its description", number.to_string());
    ix.fact("Extent size", format!("{} bytes", group.extent));
    let members = group.members.iter().map(|member| {
        let state = if member.area.is_some() {
            ""
        } else {
            ", not in the image"
        };
        format!("{} ({}{state})", member.key, dashed(&member.id))
    });
    let members = members.collect();
    ix.info
        .push(FormatDetail::list("Physical volumes", members));
    let missing = group.members.iter().filter(|m| m.area.is_none()).count();
    if missing != 0 {
        let count = group.members.len();
        ix.note(format!(
            "The volume group has {count} physical volumes, and {missing} of them are not in this image. Volumes with data there are not read."
        ));
    }
    map::list(ix, &group)
}

/// An ID as LVM shows it.
fn dashed(id: &str) -> String {
    let mut text = String::new();
    for (at, c) in id.chars().enumerate() {
        if matches!(at, 6 | 10 | 14 | 18 | 22 | 26) {
            text.push('-');
        }
        text.push(c);
    }
    text
}
