//! Where the clusters of an attribute are. An attribute of many fragments
//! has its map in several parts, each in a record of its own.
use super::super::claims::Claims;
use super::{ArchiveError, Index, Piece, Shape, Span, bad, le16, le64};
use crate::archive::source::ReadSource;

/// One part of a map: `(clusters, first cluster)`, `None` for a hole.
pub(super) struct Extent {
    /// The first cluster of the attribute that this part maps.
    pub first: u64,
    runs: Vec<(u64, Option<u64>)>,
    size: u64,
    valid: u64,
    /// The size of a compression unit, as a power of two of clusters.
    shift: u8,
}

impl Extent {
    /// Read the part that the attribute record `a` holds.
    pub fn decode(ix: &mut Index<'_>, a: &[u8]) -> Result<Self, ArchiveError> {
        let malformed = || bad("a run list is malformed");
        if a.len() < 64 {
            return Err(malformed());
        }
        let first = le64(a, 16);
        let end = le64(a, 24).wrapping_add(1); // -1 for no clusters at all.
        let mut at = le16(a, 32) as usize;
        let mut runs = Vec::new();
        let mut cluster = 0u64;
        let mut total = 0u64;
        loop {
            let spec = *a.get(at).ok_or_else(malformed)?;
            if spec == 0 {
                break;
            }
            at += 1;
            let width = usize::from(spec & 15);
            let delta = usize::from(spec >> 4);
            let bytes = a.get(at..at + width + delta).ok_or_else(malformed)?;
            if !(1..=8).contains(&width) || delta > 8 {
                return Err(malformed());
            }
            at += width + delta;
            let mut field = [0; 8];
            field[..width].copy_from_slice(&bytes[..width]);
            let count = u64::from_le_bytes(field);
            total = total
                .checked_add(count)
                .filter(|total| count > 0 && *total <= end.wrapping_sub(first))
                .ok_or_else(malformed)?;
            let start = if delta == 0 {
                None
            } else {
                let sign = if bytes[width + delta - 1] & 128 == 0 {
                    0
                } else {
                    0xff
                };
                let mut offset = [sign; 8];
                offset[..delta].copy_from_slice(&bytes[width..]);
                cluster = cluster
                    .checked_add_signed(i64::from_le_bytes(offset))
                    .ok_or_else(malformed)?;
                Some(cluster)
            };
            ix.retain(2 * size_of::<Run>() as u64)?;
            runs.push((count, start));
        }
        if end.wrapping_sub(first) != total {
            return Err(bad(
                "a run list maps another number of clusters than it says",
            ));
        }
        Ok(Self {
            first,
            runs,
            size: le64(a, 48),
            valid: le64(a, 56),
            shift: a[34],
        })
    }
}

impl Extent {
    /// The parts from the start on, in order, up to the first gap.
    pub fn known(mut parts: Vec<Self>) -> Vec<Self> {
        parts.sort_by_key(|part| part.first);
        let mut end = 0;
        let mut whole = 0;
        for part in &parts {
            if part.first != end {
                break;
            }
            end += part.runs.iter().map(|(count, _)| count).sum::<u64>();
            whole += 1;
        }
        parts.truncate(whole);
        parts
    }
}

#[derive(Debug)]
struct Run {
    /// Where the run ends in the attribute.
    end: u64,
    /// The bytes of the volume behind it.
    source: Option<Span>,
}

/// The whole map of an attribute that is not in its record.
#[derive(Debug)]
pub(super) struct Runs {
    pub size: u64,
    /// How much was written so far. The rest reads as zeros.
    pub valid: u64,
    /// The bytes of a compression unit, or 0.
    pub unit: u64,
    runs: Vec<Run>,
}

impl Runs {
    /// Put the parts together. They may be in any order.
    pub fn join(shape: &Shape, mut parts: Vec<Extent>) -> Result<Self, ArchiveError> {
        parts.sort_by_key(|part| part.first);
        let head = parts.first().ok_or_else(|| bad("a map has no parts"))?;
        let (size, valid) = (head.size, head.valid.min(head.size));
        if head.shift > 16 {
            return Err(bad("a compression unit has a wrong size"));
        }
        let mut whole = Self {
            size,
            valid,
            unit: if head.shift == 0 {
                0
            } else {
                shape.unit << head.shift
            },
            runs: Vec::new(),
        };
        let mut clusters = 0u64;
        for part in parts {
            if part.first != clusters {
                return Err(bad("a part of its map is missing"));
            }
            for (count, start) in part.runs {
                let source = start
                    .map(|start| {
                        if start
                            .checked_add(count)
                            .is_none_or(|end| end > shape.clusters)
                        {
                            return Err(bad("a run is outside the volume"));
                        }
                        Ok(Span {
                            at: shape.start + start * shape.unit,
                            len: count * shape.unit,
                        })
                    })
                    .transpose()?;
                clusters = clusters
                    .checked_add(count)
                    .filter(|clusters| clusters.checked_mul(shape.unit).is_some())
                    .ok_or_else(|| bad("a map is longer than any volume"))?;
                let end = clusters * shape.unit;
                match (whole.runs.last_mut(), source) {
                    (Some(last), Some(more))
                        if last.source.is_some_and(|area| area.end() == more.at) =>
                    {
                        last.end = end;
                        last.source.as_mut().expect("checked").len += more.len;
                    }
                    (Some(last), None) if last.source.is_none() => last.end = end,
                    _ => whole.runs.push(Run { end, source }),
                }
            }
        }
        Ok(whole)
    }

    /// The map, if it reaches to the end of the data.
    pub fn complete(self) -> Result<Self, ArchiveError> {
        if self.mapped() < self.size {
            return Err(bad("its map ends before its data does"));
        }
        Ok(self)
    }

    /// The bytes that the map covers.
    pub fn mapped(&self) -> u64 {
        self.runs.last().map_or(0, |run| run.end)
    }

    /// The bytes that are stored.
    pub fn stored(&self) -> u64 {
        self.runs
            .iter()
            .filter_map(|run| run.source)
            .map(|s| s.len)
            .sum()
    }

    /// Whether some of its bytes have no place on the volume.
    pub fn has_holes(&self) -> bool {
        self.stored() < self.mapped()
    }

    /// Whether the volume has no data for a part of the file. The hole after
    /// the data of a `compressed` unit is not one.
    pub fn has_gaps(&self, compressed: bool) -> bool {
        let unit = if compressed { self.unit.max(1) } else { 1 };
        let mut start = 0u64;
        self.runs.iter().any(|run| {
            // The first unit that starts in the hole.
            let first = start.checked_next_multiple_of(unit).unwrap_or(u64::MAX);
            start = run.end;
            let end = first.saturating_add(unit).min(self.mapped());
            run.source.is_none() && first < self.size && end <= run.end
        })
    }

    /// Check that the image has all of its clusters.
    pub fn present(&self, shape: &Shape) -> Result<(), ArchiveError> {
        self.runs
            .iter()
            .filter_map(|run| run.source)
            .try_for_each(|area| shape.present(area).map(drop))
    }

    /// Record in `claims` that the clusters belong to `owner`.
    pub fn claim(
        &self,
        ix: &mut Index<'_>,
        shape: &Shape,
        claims: &mut Claims,
        owner: u64,
    ) -> Result<(), ArchiveError> {
        for area in self.runs.iter().filter_map(|run| run.source) {
            let first = (area.at - shape.start) / shape.unit;
            claims.take(ix, first, area.len / shape.unit, owner)?;
        }
        Ok(())
    }

    /// The parts of `at..at + len`, from the run that holds `at` on.
    pub fn parts(&self, at: u64, len: u64) -> impl Iterator<Item = (u64, Option<Span>)> + '_ {
        let first = self.runs.partition_point(|run| run.end <= at);
        let end = at.saturating_add(len);
        let mut start = first.checked_sub(1).map_or(0, |i| self.runs[i].end);
        let mut at = at;
        self.runs[first..].iter().map_while(move |run| {
            let stop = run.end.min(end);
            if at >= stop {
                return None;
            }
            let part = run.source.map(|area| Span {
                at: area.at + (at - start),
                len: stop - at,
            });
            let len = stop - at;
            (at, start) = (stop, run.end);
            Some((len, part))
        })
    }

    /// Read metadata, which has no holes.
    pub fn read(
        &self,
        ix: &mut Index<'_>,
        shape: &Shape,
        at: u64,
        len: u64,
    ) -> Result<Vec<u8>, ArchiveError> {
        if at.checked_add(len).is_none_or(|end| end > self.valid) {
            return Err(bad("metadata is outside its attribute"));
        }
        let mut out = Vec::new();
        for (_, area) in self.parts(at, len) {
            let area = area.ok_or_else(|| bad("metadata was never written"))?;
            shape.present(area)?;
            out.extend_from_slice(&ix.read(area)?);
        }
        if out.len() as u64 != len {
            return Err(bad("metadata is outside its map"));
        }
        Ok(out)
    }

    /// The data as pieces: holes and what was never written are zeros.
    pub fn pieces(&self, ix: &mut Index<'_>, shape: &Shape) -> Result<Vec<Piece>, ArchiveError> {
        let mut pieces = Vec::new();
        for (len, area) in self.parts(0, self.valid) {
            ix.retain(size_of::<Piece>() as u64)?;
            pieces.push(match area {
                Some(area) => Piece::Source(shape.present(area)?),
                None => Piece::Zero(len),
            });
        }
        if self.valid < self.size {
            pieces.push(Piece::Zero(self.size - self.valid));
        }
        Ok(pieces)
    }

    /// Fill `buf` with the bytes from `at` on, zeros for holes. Return how
    /// many of them are stored.
    pub fn copy(
        &self,
        source: &dyn ReadSource,
        at: u64,
        mut buf: &mut [u8],
        charged: &mut u64,
    ) -> Result<u64, ArchiveError> {
        let mut stored = 0;
        for (len, area) in self.parts(at, buf.len() as u64) {
            let (now, rest) = buf.split_at_mut(len as usize);
            buf = rest;
            let Some(area) = area else {
                now.fill(0);
                continue;
            };
            let mut done = 0;
            while done < now.len() {
                let n = source.read_counted(area.at + done as u64, &mut now[done..], charged)?;
                if n == 0 {
                    return Err(bad("a cluster is past the end of the image"));
                }
                done += n;
            }
            stored += len;
        }
        buf.fill(0);
        Ok(stored)
    }
}
