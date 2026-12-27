//! Trees and files use logical addresses. Chunks say on which device and where
//! each range of them is, and how many times.
use super::super::super::index::{Span, bad, le16, le64};
use super::ArchiveError;

/// The most copies that a profile has.
const COPIES: usize = 4;

/// The part of the image that is a device of the volume.
#[derive(Debug)]
pub(super) struct Device {
    pub id: u64,
    pub area: Span,
}

/// How a chunk uses its stripes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Layout {
    /// Each one has all of the data.
    Copies,
    /// The data goes round over groups of this many copies.
    Stripes(usize),
    /// The same, with this many stripes of parity that move from device to
    /// device.
    Parity(usize),
}

#[derive(Debug)]
pub(super) struct Chunk {
    pub start: u64,
    len: u64,
    /// What it is for, and its profile.
    pub kind: u64,
    stripe: u64,
    layout: Layout,
    /// The device and the place on it, for each stripe.
    places: Vec<(u64, u64)>,
}

const PROFILES: [(u64, &str); 8] = [
    (8, "RAID0"),
    (16, "RAID1"),
    (32, "DUP"),
    (64, "RAID10"),
    (128, "RAID5"),
    (256, "RAID6"),
    (512, "RAID1C3"),
    (1024, "RAID1C4"),
];
const PROFILE_BITS: u64 = 0x7f8;

/// The profile of a chunk of this type, as the tools of Btrfs name it.
pub(super) fn profile(kind: u64) -> &'static str {
    let mut profiles = PROFILES.iter();
    let found = profiles.find(|(bit, _)| kind & PROFILE_BITS == *bit);
    found.map_or("single", |(_, name)| name)
}

impl Chunk {
    const HEADER: usize = 0x30;
    const STRIPE: usize = 0x20;

    /// The size of the item at the start of `bytes`.
    pub fn size(bytes: &[u8]) -> Option<usize> {
        let header = bytes.get(..Self::HEADER)?;
        Some(Self::HEADER + le16(header, 0x2c) as usize * Self::STRIPE)
    }

    pub fn parse(start: u64, item: &[u8]) -> Result<Self, ArchiveError> {
        let wrong = || bad("a chunk of the volume has wrong values");
        if Self::size(item) != Some(item.len()) {
            return Err(wrong());
        }
        let (len, stripe) = (le64(item, 0), le64(item, 0x10));
        let kind = le64(item, 0x18);
        let places = item[Self::HEADER..].as_chunks::<{ Self::STRIPE }>().0;
        let places: Vec<_> = places.iter().map(|p| (le64(p, 0), le64(p, 8))).collect();
        let count = places.len();
        let group = le16(item, 0x2e) as usize;
        let (layout, fits) = match kind & PROFILE_BITS {
            0 => (Layout::Copies, count == 1),
            16 | 32 => (Layout::Copies, count == 2),
            512 => (Layout::Copies, count == 3),
            1024 => (Layout::Copies, count == 4),
            8 => (Layout::Stripes(1), count > 0),
            64 => {
                let fits = (1..=COPIES).contains(&group) && count > 0;
                (Layout::Stripes(group), fits && count.is_multiple_of(group))
            }
            128 => (Layout::Parity(1), count > 1),
            256 => (Layout::Parity(2), count > 2),
            _ => return Err(wrong()),
        };
        if !fits || len == 0 || start.checked_add(len).is_none() || !stripe.is_power_of_two() {
            return Err(wrong());
        }
        Ok(Self {
            start,
            len,
            kind,
            stripe,
            layout,
            places,
        })
    }

    pub fn memory(&self) -> u64 {
        (size_of::<Self>() + self.places.len() * size_of::<(u64, u64)>()) as u64
    }

    /// Which stripes have the byte `at` of the chunk, where in them, and how
    /// many bytes behind it are there as well.
    fn stripes(&self, at: u64) -> (std::ops::Range<usize>, u64, u64) {
        let count = self.places.len() as u64;
        let (number, within) = (at / self.stripe, at % self.stripe);
        let (first, copies, row) = match self.layout {
            Layout::Copies => return (0..self.places.len(), at, self.len - at),
            Layout::Stripes(copies) => {
                let groups = count / copies as u64;
                let group = number % groups;
                (group * copies as u64, copies, number / groups)
            }
            Layout::Parity(parity) => {
                let data = count - parity as u64;
                let row = number / data;
                ((number % data + row) % count, 1, row)
            }
        };
        let first = first as usize;
        let rest = (self.stripe - within).min(self.len - at);
        (first..first + copies, row * self.stripe + within, rest)
    }
}

/// Where a logical address is.
pub(super) struct Place {
    /// How many bytes from there on are in one piece.
    pub len: u64,
    /// The places in the image. Others are on a device that is not there.
    pub copies: Vec<u64>,
    /// A copy is behind the end of the image.
    pub cut: bool,
}

#[derive(Debug)]
pub(super) struct Map {
    chunks: Vec<Chunk>,
    pub devices: Vec<Device>,
}

impl Map {
    pub fn new(mut chunks: Vec<Chunk>, devices: Vec<Device>) -> Result<Self, ArchiveError> {
        chunks.sort_by_key(|chunk| chunk.start);
        let mut pairs = chunks.windows(2);
        if pairs.any(|pair| pair[0].start + pair[0].len > pair[1].start) {
            return Err(bad("two chunks of the volume have the same addresses"));
        }
        Ok(Self { chunks, devices })
    }

    pub fn chunks(&self) -> &[Chunk] {
        &self.chunks
    }

    pub fn into_devices(self) -> Vec<Device> {
        self.devices
    }

    /// Where the bytes from the address `at` on are.
    pub fn locate(&self, at: u64) -> Result<Place, ArchiveError> {
        let after = self.chunks.partition_point(|chunk| chunk.start <= at);
        let chunk = after.checked_sub(1).map(|n| &self.chunks[n]);
        let chunk = chunk
            .filter(|chunk| at - chunk.start < chunk.len)
            .ok_or_else(|| bad("an address is in no chunk of the volume"))?;
        let (stripes, within, len) = chunk.stripes(at - chunk.start);
        let mut place = Place {
            len,
            copies: Vec::with_capacity(stripes.len()),
            cut: false,
        };
        for (id, start) in &chunk.places[stripes] {
            let Some(device) = self.devices.iter().find(|device| device.id == *id) else {
                continue;
            };
            let start = start.checked_add(within);
            match start.filter(|start| *start < device.area.len) {
                Some(start) => {
                    // The end of a device ends its last piece.
                    place.len = place.len.min(device.area.len - start);
                    place.copies.push(device.area.at + start);
                }
                None => place.cut = true,
            }
        }
        Ok(place)
    }
}

impl Place {
    /// Why there is no copy to read.
    pub fn missing(&self) -> ArchiveError {
        if self.cut {
            bad("a part of it is past the end of the image")
        } else {
            ArchiveError::Unsupported(
                "A part of it is on a device of the volume that is not in this image.".into(),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(kind: u64, group: u16, places: &[(u64, u64)]) -> Chunk {
        let mut item = vec![0; Chunk::HEADER];
        item[..8].copy_from_slice(&(1_u64 << 20).to_le_bytes());
        item[0x10..0x18].copy_from_slice(&65536_u64.to_le_bytes());
        item[0x18..0x20].copy_from_slice(&kind.to_le_bytes());
        item[0x2c..0x2e].copy_from_slice(&(places.len() as u16).to_le_bytes());
        item[0x2e..0x30].copy_from_slice(&group.to_le_bytes());
        for (device, at) in places {
            item.extend(device.to_le_bytes());
            item.extend(at.to_le_bytes());
            item.extend([0; 16]);
        }
        Chunk::parse(1 << 30, &item).unwrap()
    }

    #[test]
    fn each_profile_has_its_places() {
        const K: u64 = 1024;
        let places = [(1, 0), (2, 0), (3, 0), (4, 0)];
        let devices = |present: &[u64]| {
            let device = |id: &u64| Device {
                id: *id,
                area: Span {
                    at: id * 1000 * K * K,
                    len: 900 * K * K,
                },
            };
            present.iter().map(device).collect::<Vec<_>>()
        };
        let all = [1, 2, 3, 4];
        // The profile, its stripes, the present devices and an address, and
        // then the copies with their devices, and how far each one goes.
        type Case<'a> = (u64, u16, usize, &'a [u64], u64, &'a [(u64, u64)], u64);
        let cases: [Case<'_>; 9] = [
            (0, 1, 1, &all, 5, &[(1, 5)], 1024 * K - 5),
            (32, 1, 2, &all, 70 * K, &[(1, 70 * K), (2, 70 * K)], 954 * K),
            (16, 1, 2, &[2], 70 * K, &[(2, 70 * K)], 954 * K),
            (
                8,
                1,
                4,
                &all,
                64 * K * 5 + 1,
                &[(2, 64 * K + 1)],
                64 * K - 1,
            ),
            (
                64,
                2,
                4,
                &all,
                64 * K * 3,
                &[(3, 64 * K), (4, 64 * K)],
                64 * K,
            ),
            (128, 1, 4, &all, 64 * K * 3, &[(2, 64 * K)], 64 * K),
            (128, 1, 4, &all, 64 * K * 5, &[(4, 64 * K)], 64 * K),
            (256, 1, 4, &all, 64 * K * 7, &[(1, 64 * 3 * K)], 64 * K),
            (8, 1, 4, &[1], 64 * K, &[], 64 * K),
        ];
        for (kind, group, count, present, at, wanted, len) in cases {
            let chunk = chunk(kind, group, &places[..count]);
            let map = Map::new(vec![chunk], devices(present)).unwrap();
            let place = map.locate((1 << 30) + at).unwrap();
            let wanted: Vec<u64> = wanted
                .iter()
                .map(|(device, at)| device * 1000 * K * K + at)
                .collect();
            assert_eq!((place.copies, place.len), (wanted, len), "{kind} {at}");
        }
    }
}
