//! Where the bytes of a logical volume are. It has segments, and each is on
//! extents of physical volumes or of volumes that are not shown.
use super::raid::Layout;
use super::{
    ArchiveError, FormatDetail, Group, Index, Mapping, Member, Piece, SECTOR, Section, Span, Value,
    apart, bad, le32, le64, thin,
};
use std::collections::HashMap;
use std::sync::Arc;

/// How many volumes one can be made of, one on the other.
const DEEPEST: usize = 8;

pub(super) fn list(ix: &mut Index<'_>, group: &Group) -> Result<(), ArchiveError> {
    let volumes = group.volumes.iter();
    let map = Map {
        group,
        volumes: volumes.map(|(name, volume)| (&**name, volume)).collect(),
    };
    let mut pools = Vec::new();
    for (name, volume) in &group.volumes {
        ix.check()?;
        if !volume.has("status", "VISIBLE") {
            continue;
        }
        let first = segments(volume).next();
        if matches!(
            first.map(kind_of),
            Some("thin-pool" | "cache-pool" | "vdo-pool")
        ) {
            pools.push(name.clone());
            continue;
        }
        // A snapshot has the name of the volume with its changes.
        let shown = first.and_then(|segment| segment.text("cow_store"));
        map.publish(ix, name, shown.unwrap_or(name), volume)?;
    }
    if !pools.is_empty() {
        ix.info.push(FormatDetail::list("Pools", pools));
    }
    Ok(())
}

/// The type of a segment, without what it says about versions.
fn kind_of(segment: &Section) -> &str {
    let kind = segment.text("type").unwrap_or_default();
    kind.split('+').next().unwrap_or(kind)
}

fn segments(volume: &Section) -> impl Iterator<Item = &Section> {
    let sections = volume.sections.iter();
    sections
        .filter(|(name, _)| name.starts_with("segment"))
        .map(|(_, segment)| segment)
}

struct Map<'a> {
    group: &'a Group,
    volumes: HashMap<&'a str, &'a Section>,
}

/// A run of extents that a segment is on.
#[derive(Clone, Copy)]
struct Area<'a> {
    on: On<'a>,
    /// Where it starts there, in bytes.
    start: u64,
}

#[derive(Clone, Copy)]
enum On<'a> {
    Physical(&'a Member),
    Logical(&'a str),
}

impl<'a> Map<'a> {
    fn publish(
        &self,
        ix: &mut Index<'_>,
        name: &'a str,
        shown: &str,
        volume: &'a Section,
    ) -> Result<(), ArchiveError> {
        let mut map = Mapping::new();
        let size = self.size(volume);
        let result = size.and_then(|size| self.volume(ix, &mut map, name, 0, size, 0));
        let mut details = vec![
            FormatDetail::new("Volume group", self.group.name.clone()),
            FormatDetail::new("Kind", kind(volume)),
            FormatDetail::new("Segments", segments(volume).count().to_string()),
        ];
        if let Some(id) = volume.text("id") {
            details.push(FormatDetail::new("Volume ID", id.into()));
        }
        if let Some(host) = volume.text("creation_host") {
            details.push(FormatDetail::new("Created on", host.into()));
        }
        let data = match apart(result)? {
            Ok(()) => Piece::Disk(Arc::new(map)),
            Err(problem) => {
                map.leave(ix);
                problem.piece(self.size(volume).ok())
            }
        };
        // Only the log of a mirror says how far its other copies were filled.
        let is_old = segments(volume).any(|segment| {
            let copies = self.areas(segment.list("mirrors"), true);
            let first = copies.ok().and_then(|copies| copies.first().copied());
            kind_of(segment) == "mirror" && first.is_some_and(|first| !self.is_there(first))
        });
        let is_read = matches!(data, Piece::Disk(_));
        let path = format!(
            "{}.img",
            super::super::super::index::component(shown.as_bytes())
        );
        let id = ix.add(path, shown.as_bytes(), 0, vec![data], details)?;
        if is_old && is_read {
            ix.row_mut(id).warnings.push(
                "The first copy of this mirror is not in the image. If the other one was still being filled, a part of it is old.".into(),
            );
        }
        Ok(())
    }

    fn bytes(&self, extents: u64) -> Result<u64, ArchiveError> {
        extents
            .checked_mul(self.group.extent)
            .filter(|bytes| *bytes < 1 << 62)
            .ok_or_else(|| bad("a volume is too long"))
    }

    fn size(&self, volume: &Section) -> Result<u64, ArchiveError> {
        let mut extents = 0;
        for segment in segments(volume) {
            let count = segment.number("extent_count").unwrap_or(0);
            if segment.number("start_extent") != Some(extents) || count == 0 {
                return Err(bad("the segments of the volume do not follow each other"));
            }
            extents = count
                .checked_add(extents)
                .ok_or_else(|| bad("a volume is too long"))?;
        }
        self.bytes(extents)
    }

    /// Add `len` bytes from `from` on of a logical volume.
    fn volume(
        &self,
        ix: &mut Index<'_>,
        map: &mut Mapping,
        name: &str,
        from: u64,
        len: u64,
        depth: usize,
    ) -> Result<(), ArchiveError> {
        if depth > DEEPEST {
            return Err(bad("the volume is made of too many others"));
        }
        // Volumes with many segments on each other take long to go through.
        ix.check()?;
        let volume = self
            .volumes
            .get(name)
            .copied()
            .ok_or_else(|| bad(&format!("it needs the volume “{name}”, which is not there")))?;
        let size = self.size(volume)?;
        if from.checked_add(len).is_none_or(|end| end > size) {
            return Err(bad(&format!(
                "it needs more of the volume “{name}” than there is"
            )));
        }
        let end = from + len;
        for segment in segments(volume) {
            let start = self.bytes(segment.number("start_extent").unwrap_or(0))?;
            let stop = start + self.bytes(segment.number("extent_count").unwrap_or(0))?;
            let (first, last) = (from.max(start), end.min(stop));
            if first < last {
                self.segment(ix, map, segment, first - start, last - first, depth)?;
            }
        }
        Ok(())
    }

    /// The areas in a list of names, each with its first extent when `numbered`.
    fn areas(&self, list: &'a [Value], numbered: bool) -> Result<Vec<Area<'a>>, ArchiveError> {
        let wrong = || bad("a segment of the volume has a wrong list of areas");
        let mut areas = Vec::new();
        let mut items = list.iter();
        while let Some(item) = items.next() {
            let Value::Text(name) = item else {
                return Err(wrong());
            };
            let first = match numbered.then(|| items.next()) {
                Some(Some(Value::Number(first))) => *first,
                None => 0,
                _ => return Err(wrong()),
            };
            let member = self.group.members.iter().find(|member| member.key == *name);
            areas.push(Area {
                on: member.map_or(On::Logical(name), On::Physical),
                start: self.bytes(first)?,
            });
        }
        if areas.is_empty() {
            return Err(wrong());
        }
        Ok(areas)
    }

    fn segment(
        &self,
        ix: &mut Index<'_>,
        map: &mut Mapping,
        segment: &'a Section,
        from: u64,
        len: u64,
        depth: usize,
    ) -> Result<(), ArchiveError> {
        let kind = kind_of(segment);
        let part = (from, len);
        match kind {
            "striped" | "linear" => {
                let areas = self.areas(segment.list("stripes"), true)?;
                self.stripes(ix, map, &areas, stripe_of(segment), part, depth)
            }
            "mirror" => {
                let copies = self.areas(segment.list("mirrors"), true)?;
                self.copy(ix, map, &copies, part, depth)
            }
            "raid1" => {
                let images = self.images(ix, segment, depth)?;
                self.copy(ix, map, &images, part, depth)
            }
            "snapshot" => self.snapshot(ix, map, segment, part, depth),
            "thin" => self.thin(ix, map, segment, part, depth),
            "cache" => {
                // Data that is only in the fast volume makes the other one old.
                let own = segment.text("cache_mode");
                let pool = segment
                    .text("cache_pool")
                    .and_then(|pool| self.volumes.get(pool));
                let pool = pool.and_then(|pool| segments(pool).next()?.text("cache_mode"));
                if !matches!(own.or(pool), Some("writethrough" | "passthrough")) {
                    return Err(ArchiveError::Unsupported(
                        "Some of its data can be only in its cache, which ArcForge does not read."
                            .into(),
                    ));
                }
                let origin = segment.text("origin").unwrap_or_default();
                self.volume(ix, map, origin, from, len, depth + 1)
            }
            "zero" => map.hole(ix, len),
            "raid0" => {
                let areas = self.areas(segment.list("raid0_lvs"), false)?;
                self.stripes(ix, map, &areas, stripe_of(segment), part, depth)
            }
            kind => {
                let copies = segment.number("data_copies").unwrap_or(1);
                let layout = Layout::of(kind, copies).ok_or_else(|| {
                    ArchiveError::Unsupported(format!(
                        "It is a volume of the kind “{kind}”, which ArcForge does not read."
                    ))
                })?;
                let images = self.images(ix, segment, depth)?;
                self.raid(
                    ix,
                    map,
                    layout,
                    &images,
                    (stripe_of(segment), from, len),
                    depth,
                )
            }
        }
    }

    /// The images of a RAID segment that are complete, in their order. The
    /// others are `None`: they are missing, or were being filled.
    fn images(
        &self,
        ix: &mut Index<'_>,
        segment: &'a Section,
        depth: usize,
    ) -> Result<Vec<Option<Area<'a>>>, ArchiveError> {
        // The layout is being changed, and one part of the data has the new one.
        if ["reshape_count", "delta_disks", "data_offset"]
            .iter()
            .any(|key| segment.number(key).is_some_and(|number| number != 0))
        {
            return Err(ArchiveError::Unsupported(
                "The layout of its RAID is being changed, which ArcForge does not read.".into(),
            ));
        }
        let areas = self.areas(segment.list("raids"), false)?;
        let mut images = Vec::new();
        for pair in areas.chunks(2) {
            let [about, image] = pair else {
                return Err(bad("a segment of the volume has a wrong list of areas"));
            };
            let state = match about.on {
                On::Logical(name) => apart(self.state(ix, name, depth))?.unwrap_or(None),
                On::Physical(_) => None,
            };
            images.push((*image, state));
        }
        // An image that was left out for a time has seen fewer events.
        let states = images.iter().filter_map(|(_, state)| *state);
        let newest = states.map(|(events, _)| events).max();
        let images = images.into_iter().map(|(image, state)| {
            // Without any state the volume was never used.
            let is_good = newest.is_none() || state == newest.map(|events| (events, true));
            (is_good && self.is_there(image)).then_some(image)
        });
        Ok(images.collect())
    }

    /// How many events the image has seen whose state this volume keeps, and
    /// whether it is complete.
    fn state(
        &self,
        ix: &mut Index<'_>,
        name: &str,
        depth: usize,
    ) -> Result<Option<(u64, bool)>, ArchiveError> {
        let place = self.place(ix, name, (0, SECTOR), depth)?;
        let state = ix.read(place)?;
        let is_state = state.starts_with(b"DmRd");
        Ok(is_state.then(|| (le64(&state, 16), le64(&state, 32) == u64::MAX)))
    }

    /// Whether the physical volumes of an area are in the image.
    fn is_there(&self, area: Area<'_>) -> bool {
        let name = match area.on {
            On::Physical(member) => return member.area.is_some(),
            On::Logical(name) => name,
        };
        self.volumes.get(name).is_some_and(|volume| {
            segments(volume).all(|segment| {
                // Reading a segment of another kind says what is wrong with it.
                let areas = self.areas(segment.list("stripes"), true);
                areas.map_or(true, |areas| {
                    let mut areas = areas.iter();
                    areas.all(|area| !matches!(area.on, On::Physical(on) if on.area.is_none()))
                })
            })
        })
    }

    /// Where a short part of a volume is, which must be in one piece.
    fn place(
        &self,
        ix: &mut Index<'_>,
        name: &str,
        (from, len): (u64, u64),
        depth: usize,
    ) -> Result<Span, ArchiveError> {
        let mut map = Mapping::new();
        let result = self.volume(ix, &mut map, name, from, len, depth + 1);
        let place = map.single();
        map.leave(ix);
        result?;
        place.ok_or_else(|| bad("a part of its metadata is in several pieces"))
    }

    /// The first of several copies that is there.
    fn copy<T: Copy + Into<Option<Area<'a>>>>(
        &self,
        ix: &mut Index<'_>,
        map: &mut Mapping,
        copies: &[T],
        (from, len): (u64, u64),
        depth: usize,
    ) -> Result<(), ArchiveError> {
        let mut copies = copies.iter().filter_map(|copy| (*copy).into());
        let copy = copies.find(|copy| self.is_there(*copy));
        let copy = copy.ok_or_else(no_copy)?;
        self.area(ix, map, copy, from, len, depth)
    }

    fn raid(
        &self,
        ix: &mut Index<'_>,
        map: &mut Mapping,
        layout: Layout,
        images: &[Option<Area<'a>>],
        (stripe, from, len): (u64, u64, u64),
        depth: usize,
    ) -> Result<(), ArchiveError> {
        if stripe == 0 || layout.data(images.len()).is_none() {
            return Err(bad("a segment of the volume has a wrong number of images"));
        }
        let (mut at, end) = (from, from + len);
        let mut done = 0u64;
        while at < end {
            if done.is_multiple_of(4096) {
                ix.check()?;
            }
            done += 1;
            let within = at % stripe;
            let part = (stripe - within).min(end - at);
            let mut places = layout.places(at / stripe, images.len());
            let place = places.find_map(|(image, piece)| Some((images[image]?, piece)));
            let (image, piece) = place.ok_or_else(no_copy)?;
            self.area(ix, map, image, piece * stripe + within, part, depth)?;
            at += part;
        }
        Ok(())
    }

    /// A snapshot has the blocks that changed since in another volume, behind a
    /// header and lists of them.
    fn snapshot(
        &self,
        ix: &mut Index<'_>,
        map: &mut Mapping,
        segment: &'a Section,
        (from, len): (u64, u64),
        depth: usize,
    ) -> Result<(), ArchiveError> {
        let origin = segment.text("origin").unwrap_or_default();
        let store = segment.text("cow_store").unwrap_or_default();
        let place = self.place(ix, store, (0, SECTOR), depth)?;
        let head = ix.read(place)?;
        let chunk = le32(&head, 12) * SECTOR;
        if !head.starts_with(b"SnAp") || le32(&head, 8) != 1 || !(4096..=1 << 20).contains(&chunk) {
            return Err(bad("the changes of the snapshot have a wrong header"));
        }
        if le32(&head, 4) == 0 {
            return Err(ArchiveError::Unsupported(
                "The snapshot is not valid any more. It had no room for more changes.".into(),
            ));
        }
        let mut changed = std::collections::BTreeMap::new();
        let per = chunk / 16;
        'lists: for list in 0.. {
            let place = self.place(ix, store, ((1 + list * (per + 1)) * chunk, chunk), depth)?;
            let list = ix.read(place)?;
            ix.retain(2 * chunk)?;
            for pair in list.as_chunks::<16>().0 {
                let (old, new) = (le64(pair, 0), le64(pair, 8));
                if new == 0 {
                    break 'lists;
                }
                changed.insert(old, new);
            }
        }
        let end = from + len;
        let mut at = from;
        while at < end {
            let number = at / chunk;
            let next = changed
                .range(number..)
                .next()
                .map(|(old, new)| (*old, *new));
            let (part, new) = match next {
                Some((old, new)) if old == number => ((number + 1) * chunk, Some(new)),
                Some((old, _)) => (old.saturating_mul(chunk), None),
                None => (end, None),
            };
            let part = part.min(end) - at;
            match new {
                Some(new) => {
                    let start = new
                        .checked_mul(chunk)
                        .ok_or_else(|| bad("a volume is too long"))?;
                    self.volume(ix, map, store, start + at % chunk, part, depth + 1)?;
                }
                None => self.volume(ix, map, origin, at, part, depth + 1)?,
            }
            at += part;
        }
        Ok(())
    }

    /// A thin volume has only the blocks that were written.
    fn thin(
        &self,
        ix: &mut Index<'_>,
        map: &mut Mapping,
        segment: &'a Section,
        (from, len): (u64, u64),
        depth: usize,
    ) -> Result<(), ArchiveError> {
        let pool = segment
            .text("thin_pool")
            .and_then(|pool| self.volumes.get(pool));
        let pool = pool.and_then(|pool| segments(pool).next());
        let pool = pool.ok_or_else(|| bad("the pool of the volume is not there"))?;
        let metadata = pool.text("metadata").unwrap_or_default();
        let data = pool.text("pool").unwrap_or_default();
        let locate =
            |ix: &mut Index<'_>, at: u64| self.place(ix, metadata, (at, thin::BLOCK), depth);
        let device = segment.number("device_id").unwrap_or(u64::MAX);
        let blocks = thin::blocks(ix, &locate, device)?;
        let origin = match segment.text("external_origin") {
            Some(name) => {
                let volume = self.volumes.get(name);
                let volume = volume.ok_or_else(|| bad("its original is not there"))?;
                Some((name, self.size(volume)?))
            }
            None => None,
        };
        // What was not written is from the original, or zeros.
        let rest = |ix: &mut Index<'_>, map: &mut Mapping, at: u64, len: u64| {
            let mut own = 0;
            if let Some((name, size)) = origin {
                own = len.min(size.saturating_sub(at));
                if own > 0 {
                    self.volume(ix, map, name, at, own, depth + 1)?;
                }
            }
            map.hole(ix, len - own)
        };
        let (mut at, end) = (from, from + len);
        for (number, place) in blocks.places {
            let start = number.saturating_mul(blocks.size);
            let stop = start.saturating_add(blocks.size).min(end);
            if stop <= at {
                continue;
            }
            if start > at {
                rest(ix, map, at, start.min(end) - at)?;
                at = start;
            }
            if at >= end {
                break;
            }
            let place = place
                .checked_mul(blocks.size)
                .ok_or_else(|| bad("a volume is too long"))?;
            self.volume(ix, map, data, place + (at - start), stop - at, depth + 1)?;
            at = stop;
        }
        if at < end {
            rest(ix, map, at, end - at)?;
        }
        Ok(())
    }

    /// Stripes that go round over `areas`.
    fn stripes(
        &self,
        ix: &mut Index<'_>,
        map: &mut Mapping,
        areas: &[Area<'a>],
        stripe: u64,
        (from, len): (u64, u64),
        depth: usize,
    ) -> Result<(), ArchiveError> {
        if let [area] = areas {
            return self.area(ix, map, *area, from, len, depth);
        }
        if stripe == 0 {
            return Err(bad("a segment of the volume has no size of its stripes"));
        }
        let count = areas.len() as u64;
        let (mut at, end) = (from, from + len);
        let mut done = 0u64;
        while at < end {
            if done.is_multiple_of(4096) {
                ix.check()?;
            }
            done += 1;
            let (number, within) = (at / stripe, at % stripe);
            let part = (stripe - within).min(end - at);
            let area = areas[(number % count) as usize];
            self.area(ix, map, area, number / count * stripe + within, part, depth)?;
            at += part;
        }
        Ok(())
    }

    fn area(
        &self,
        ix: &mut Index<'_>,
        map: &mut Mapping,
        area: Area<'a>,
        from: u64,
        len: u64,
        depth: usize,
    ) -> Result<(), ArchiveError> {
        let from = area.start + from;
        let member = match area.on {
            On::Logical(name) => return self.volume(ix, map, name, from, len, depth + 1),
            On::Physical(member) => member,
        };
        if from + len > self.bytes(member.count)? {
            return Err(bad(
                "it needs an extent that its physical volume does not have",
            ));
        }
        let Some(place) = member.area else {
            return Err(ArchiveError::Unsupported(format!(
                "It needs the physical volume {} ({}), which is not in this image.",
                member.key,
                super::dashed(&member.id)
            )));
        };
        let at = member
            .start
            .checked_add(from)
            .ok_or_else(|| bad("a physical volume is too long"))?;
        let place = place
            .part(at, len)
            .map_err(|_| bad("a part of it is past the end of the image"))?;
        map.data(ix, place)
    }
}

fn stripe_of(segment: &Section) -> u64 {
    let sectors = segment.number("stripe_size").unwrap_or(0);
    sectors.saturating_mul(SECTOR)
}

fn no_copy() -> ArchiveError {
    ArchiveError::Unsupported(
        "It needs a physical volume that is not in this image, or that is not complete.".into(),
    )
}

/// What a volume is, in words.
fn kind(volume: &Section) -> String {
    let Some(segment) = segments(volume).next() else {
        return "Empty".into();
    };
    let copies = |key| segment.number(key).unwrap_or(0);
    match kind_of(segment) {
        "striped" | "linear" if segment.number("stripe_count") == Some(1) => "Linear".into(),
        "striped" => format!("Striped over {} physical volumes", copies("stripe_count")),
        "mirror" => format!("Mirror with {} copies", copies("mirror_count")),
        "raid1" => format!("RAID 1 with {} copies", copies("device_count")),
        "snapshot" => {
            let origin = segment.text("origin").unwrap_or_default();
            format!("Snapshot of “{origin}”")
        }
        "thin" => "Thin".into(),
        "cache" => "With a cache".into(),
        kind => match kind.strip_prefix("raid") {
            Some(level) => format!("RAID {}", level.replace('_', " ")),
            None => kind.to_owned(),
        },
    }
}
