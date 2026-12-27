//! Places inside a stream where a decode can start later. The decode that
//! lists a compressed TAR remembers some of them, so that a file near the end
//! does not need everything before it again.

use std::sync::{Mutex, MutexGuard, PoisonError};

use super::inflate::Restart;

/// The least decoded data between two points.
const SPACING: u64 = 4 << 20;
/// The most data that the points hold, in units of 32 KiB: 8 MiB of memory.
const MOST_WITH_DATA: usize = 256;
/// The most points of a format that needs a few bytes for each.
const MOST: usize = 4096;

/// One place, at `output` bytes of the decoded data.
#[derive(Clone, Debug)]
pub(in crate::archive) struct Point {
    pub output: u64,
    /// The first byte of the stream to read.
    pub input: u64,
    pub(super) place: Place,
}

/// What a decoder needs besides the stream's bytes.
#[derive(Clone, Debug)]
// A build without the other formats makes only the first two.
#[cfg_attr(arcforge_variant = "unpacker-free", allow(dead_code))]
pub(super) enum Place {
    /// A gzip or lzip member or a Zstandard or LZ4 frame starts here.
    Member,
    /// A Deflate block of a gzip member.
    Deflate(Box<Restart>),
    /// A bzip2 block. `crc` is the CRC of the blocks before it.
    Bzip2 { bit: u8, level: u8, crc: u32 },
    /// An XZ block, the first after `blocks` others of its stream.
    Xz { check: u8, blocks: usize },
    /// A block of an LZ4 frame.
    #[cfg(not(arcforge_variant = "unpacker-free"))]
    Lz4(Box<super::codecs::Lz4Block>),
    /// A block of an lzop file. None refers to another one.
    #[cfg(not(arcforge_variant = "unpacker-free"))]
    Lzop(super::codecs::LzopBlocks),
}

impl Place {
    /// The data it holds, in units of 32 KiB.
    fn data(&self) -> usize {
        match self {
            Self::Deflate(_) => 1,
            #[cfg(not(arcforge_variant = "unpacker-free"))]
            Self::Lz4(block) => block.history().div_ceil(32 * 1024),
            #[cfg(not(arcforge_variant = "unpacker-free"))]
            Self::Lzop(_) => 0,
            Self::Member | Self::Bzip2 { .. } | Self::Xz { .. } => 0,
        }
    }
}

/// The points of one stream, in order.
#[derive(Debug, Default)]
pub(in crate::archive) struct Points(Mutex<Kept>);

#[derive(Debug)]
struct Kept {
    points: Vec<Point>,
    /// The least decoded data between two of them now.
    spacing: u64,
}

impl Default for Kept {
    fn default() -> Self {
        Self {
            points: Vec::new(),
            spacing: SPACING,
        }
    }
}

impl Kept {
    fn due(&self, output: u64) -> bool {
        let last = self.points.last().map_or(0, |point| point.output);
        output.saturating_sub(last) >= self.spacing
    }

    fn add(&mut self, point: Point) {
        if !self.due(point.output) {
            return;
        }
        self.points.push(point);
        let data: usize = self.points.iter().map(|point| point.place.data()).sum();
        if self.points.len() <= MOST && data <= MOST_WITH_DATA {
            return;
        }
        // Twice the distance leaves about half of them.
        self.spacing *= 2;
        let (spacing, mut last) = (self.spacing, 0);
        self.points.retain(|point| {
            let keep = point.output - last >= spacing;
            last = if keep { point.output } else { last };
            keep
        });
    }
}

impl Points {
    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether a point at `output` would be kept.
    pub(super) fn due(&self, output: u64) -> bool {
        self.kept().due(output)
    }

    pub(super) fn add(&self, point: Point) {
        self.kept().add(point);
    }

    /// The last point at or before `output`.
    pub(in crate::archive) fn before(&self, output: u64) -> Option<Point> {
        let kept = self.kept();
        let count = kept.points.partition_point(|point| point.output <= output);
        kept.points[..count].last().cloned()
    }

    /// Where [`Self::before`] would start: 0 is the start of the stream.
    pub(in crate::archive) fn start_before(&self, output: u64) -> u64 {
        let kept = self.kept();
        let count = kept.points.partition_point(|point| point.output <= output);
        kept.points[..count].last().map_or(0, |point| point.output)
    }

    /// Points closer together, for a small stream.
    #[cfg(test)]
    pub(in crate::archive) fn every(spacing: u64) -> Self {
        let points = Vec::new();
        Self(Mutex::new(Kept { points, spacing }))
    }

    #[cfg(test)]
    pub(in crate::archive) fn count(&self) -> usize {
        self.kept().points.len()
    }

    /// Make every point wrong.
    #[cfg(test)]
    pub(in crate::archive) fn spoil(&self) {
        for point in &mut self.kept().points {
            point.input += 1000;
        }
    }
}

#[cfg(test)]
mod tests;
