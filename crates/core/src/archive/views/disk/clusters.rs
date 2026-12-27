//! Compressed clusters of a virtual disk. Reads come in any order and in
//! small parts, so the data of the last clusters stays.
use super::super::index::{bad, le32, le64};
use super::ArchiveError;
use super::decoder::Decoder;
use super::packed::Codec;
use crate::archive::source::ReadSource;
use std::collections::VecDeque;

/// How a cluster is stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Form {
    /// The compressed data, and then the rest of a sector (QCOW2).
    Bare(Codec),
    /// Raw Deflate data of QCOW version 1. QEMU can write longer data to the
    /// place of a cluster and leave its length, which then ends before the end
    /// mark.
    Unmarked,
    /// A grain of VMDK: its first sector on the disk, the length of the
    /// zlib data, and the data.
    Grain,
}

/// The header of a grain.
pub(super) const GRAIN: u32 = 12;

/// A large disk has millions of them, so each takes 16 bytes.
#[derive(Clone, Copy, Debug)]
pub(super) struct Cluster {
    /// Where it is, and the most that it takes there.
    pub at: u64,
    pub len: u32,
    /// The order of the size of its data, which is a power of two.
    order: u8,
    pub form: Form,
}

impl Cluster {
    pub fn new(at: u64, len: u64, size: u64, form: Form) -> Result<Self, ArchiveError> {
        let len = u32::try_from(len).ok().filter(|_| size.is_power_of_two());
        Ok(Self {
            at,
            len: len.ok_or_else(|| bad("invalid compressed cluster"))?,
            order: size.ilog2() as u8,
            form,
        })
    }

    /// The size of its data.
    pub fn size(&self) -> u64 {
        1 << self.order
    }

    fn codec(&self) -> Codec {
        match self.form {
            Form::Bare(codec) => codec,
            Form::Unmarked => Codec::Deflate,
            Form::Grain => Codec::Zlib,
        }
    }

    pub fn workspace(&self) -> u64 {
        let size = self.size();
        u64::from(self.len) + size + self.codec().workspace(size)
    }

    /// The share of its stored bytes that `len` bytes of data have.
    pub fn stored(&self, len: u64) -> u64 {
        (u64::from(self.len) * len).div_ceil(self.size())
    }
}

#[derive(Debug, Default)]
pub(super) struct Cache {
    decoder: Decoder,
    packed: Vec<u8>,
    /// The data of clusters by their position, the last one used at the end.
    kept: VecDeque<(u64, Vec<u8>)>,
}

impl Cache {
    /// What the clusters that stay take.
    pub const MEMORY: u64 = 8 << 20;

    /// The data of `cluster`. Every byte read is added to `charged`. A grain
    /// says which sector it is, and `fits` whether that is its place.
    pub fn data(
        &mut self,
        cluster: &Cluster,
        fits: impl Fn(u64) -> bool,
        source: &dyn ReadSource,
        charged: &mut u64,
    ) -> Result<&[u8], ArchiveError> {
        if let Some(found) = self.kept.iter().position(|(at, _)| *at == cluster.at) {
            // A run of small reads stays in the last cluster.
            if found + 1 != self.kept.len()
                && let Some(kept) = self.kept.remove(found)
            {
                self.kept.push_back(kept);
            }
        } else {
            let mut data = self.room(cluster.size());
            self.read(cluster, fits, source, charged, &mut data)?;
            self.kept.push_back((cluster.at, data));
        }
        Ok(self.kept.back().map_or(&[], |(_, data)| data))
    }

    /// Drop clusters until one of `size` bytes fits, and reuse a buffer.
    fn room(&mut self, size: u64) -> Vec<u8> {
        let mut held: u64 = self.kept.iter().map(|(_, d)| d.capacity() as u64).sum();
        let mut buffer = Vec::new();
        while held + size > Self::MEMORY {
            let Some((_, old)) = self.kept.pop_front() else {
                break;
            };
            held -= old.capacity() as u64;
            buffer = old;
        }
        buffer
    }

    fn read(
        &mut self,
        cluster: &Cluster,
        fits: impl Fn(u64) -> bool,
        source: &dyn ReadSource,
        charged: &mut u64,
        data: &mut Vec<u8>,
    ) -> Result<(), ArchiveError> {
        self.packed.resize(cluster.len as usize, 0);
        let mut filled = 0;
        while filled < self.packed.len() {
            let at = cluster.at + filled as u64;
            let count = source.read_counted(at, &mut self.packed[filled..], charged)?;
            if count == 0 {
                return Err(bad("short compressed cluster"));
            }
            filled += count;
        }
        let packed = match cluster.form {
            Form::Bare(_) | Form::Unmarked => &self.packed[..],
            Form::Grain => {
                let head = self.packed.get(..GRAIN as usize);
                if head.is_some_and(|head| !fits(le64(head, 0))) {
                    return Err(bad("a VMDK grain belongs to another place of the disk"));
                }
                let len = head.map_or(0, |head| le32(head, 8) as usize);
                self.packed
                    .get(GRAIN as usize..)
                    .and_then(|rest| rest.get(..len))
                    .filter(|data| !data.is_empty())
                    .ok_or_else(|| bad("a VMDK grain is longer than its place"))?
            }
        };
        let size = cluster.size() as usize;
        if cluster.form == Form::Unmarked {
            self.decoder.inflate_unmarked(packed, data, size)?;
        } else {
            self.decoder.decode(cluster.codec(), packed, data, size)?;
        }
        // The last grain of a disk can end with the disk.
        if data.len() as u64 != cluster.size() && cluster.form != Form::Grain {
            return Err(bad("wrong compressed cluster length"));
        }
        Ok(())
    }
}
