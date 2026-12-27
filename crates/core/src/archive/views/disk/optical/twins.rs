//! The files of the UDF tree of a disc, to compare with the ones in its ISO
//! tree. ISO 9660 has 32 bits for the size of a record, and genisoimage with
//! `-allow-limited-size` stores only these bits of a larger size. So the size
//! in the ISO tree is wrong without a sign, and UDF has the right one.
use super::super::super::index::{Index, Piece, Span};
use super::super::filesystem::{Problem, apart};
use super::{has_udf, udf};
use crate::archive::{ArchiveError, EntryKind};
use std::collections::{HashMap, HashSet};

/// The bits of a size that a record of ISO 9660 has no room for.
pub(super) const LOST: u64 = 1 << 32;
/// What hdiutil stores for each larger size. genisoimage stores the lower bits.
pub(super) const MOST: u64 = LOST - 1;

/// One file with data in UDF.
pub(super) struct Twin {
    pub size: u64,
    /// Where the data starts, when it is in the image as it is.
    place: Option<u64>,
    path: String,
    parts: Vec<Piece>,
}

impl Twin {
    /// The data, when it is in the image as it is.
    pub fn parts(&self) -> Option<Vec<Piece>> {
        let copy = |piece: &Piece| match piece {
            Piece::Source(span) => Some(Piece::Source(*span)),
            Piece::Zero(len) => Some(Piece::Zero(*len)),
            Piece::Ready(bytes) => Some(Piece::Ready(bytes.clone())),
            _ => None,
        };
        self.parts.iter().map(copy).collect()
    }

    /// Why the data cannot be read, if so.
    pub fn problem(&self) -> Option<Problem> {
        match self.parts.as_slice() {
            [
                Piece::NotRead {
                    reason, damaged, ..
                },
            ] => Some(Problem {
                reason: reason.clone(),
                damaged: *damaged,
            }),
            _ => None,
        }
    }
}

#[derive(Default)]
pub(super) struct Twins {
    files: Vec<Twin>,
    by_place: HashMap<u64, usize>,
    by_path: HashMap<String, usize>,
    /// The paths of the files without data.
    empty: HashSet<String>,
    /// What the ISO tree has, too.
    places: HashSet<u64>,
    paths: HashSet<usize>,
    /// UDF has a file whose size is a multiple of 4 GiB.
    lost: bool,
    /// Why files can be missing here.
    pub incomplete: Option<Problem>,
}

impl Twins {
    /// List the UDF tree of the disc, if it has one, without a trace in `ix`.
    pub fn read(ix: &mut Index<'_>, whole: Span, base: u64) -> Result<Self, ArchiveError> {
        let mut twins = Self::default();
        if !has_udf(ix, whole)? {
            return Ok(twins);
        }
        let found = match apart(ix.aside(|ix| udf::read(ix, whole, base)))? {
            Ok(found) => {
                twins.incomplete = found.damage.map(|reason| Problem {
                    reason,
                    damaged: true,
                });
                found.items
            }
            Err(problem) => {
                twins.incomplete = Some(problem);
                return Ok(twins);
            }
        };
        for (row, item) in found {
            if row.kind != EntryKind::File {
                continue;
            }
            let path = row.name.display;
            if item.size == 0 {
                ix.retain((size_of::<String>() + 16 + path.len()) as u64)?;
                twins.empty.insert(path);
                continue;
            }
            let pieces = item.parts.len() * size_of::<Piece>();
            ix.retain((size_of::<Twin>() + 128 + 2 * path.len() + pieces) as u64)?;
            let place = match item.parts.first() {
                Some(Piece::Source(span)) => Some(span.at),
                Some(Piece::NotRead { .. }) => Some(row.local_header_offset),
                _ => None,
            };
            twins.lost |= item.size.is_multiple_of(LOST);
            let number = twins.files.len();
            if let Some(place) = place {
                twins.by_place.entry(place).or_insert(number);
            }
            twins.by_path.entry(path.clone()).or_insert(number);
            twins.files.push(Twin {
                size: item.size,
                place,
                path,
                parts: item.parts,
            });
        }
        Ok(twins)
    }

    /// Note the file of the ISO tree at `path` with `size` bytes that start at
    /// `place`. The result is the same file in UDF, when that has more of it.
    ///
    /// Only a multiple of 4 GiB can be missing, or anything above the largest
    /// size. A program that changes a disc can write a new ISO tree and leave
    /// the UDF tree with the old files, so any other difference, and data in
    /// another place, is another file. The names in UDF can be shorter, so the
    /// path counts only without a place.
    pub fn whole(&mut self, place: Option<u64>, path: &str, size: u64) -> Option<&Twin> {
        let by_place = place.and_then(|place| self.by_place.get(&place).copied());
        let by_path = self.by_path.get(path).copied();
        self.paths.extend(by_place.into_iter().chain(by_path));
        self.places.extend(place);
        let number = if place.is_some() { by_place } else { by_path };
        self.files
            .get(number?)
            .filter(|twin| twin.size > size)
            .filter(|twin| size == MOST || (twin.size - size).is_multiple_of(LOST))
    }

    /// Whether UDF has a file whose size is zero in ISO 9660 and that the ISO
    /// tree has not, or has under another name.
    pub fn has_lost(&self) -> bool {
        self.lost && self.unknown().any(|file| file.size.is_multiple_of(LOST))
    }

    pub fn has_path(&self, path: &str) -> bool {
        self.by_path.contains_key(path) || self.empty.contains(path)
    }

    /// Whether UDF has a file whose size ISO 9660 would call zero.
    pub fn can_lose(&self) -> bool {
        self.lost
    }

    /// Whether a file that starts at `place` has a known size.
    pub fn has(&self, place: u64) -> bool {
        self.by_place.contains_key(&place)
    }

    /// The files that the ISO tree does not have. Several names in UDF can
    /// have the same data. A file that cannot be read has nothing to offer.
    pub fn missing(&self) -> impl Iterator<Item = &str> {
        self.unknown().map(|file| file.path.as_str())
    }

    fn unknown(&self) -> impl Iterator<Item = &Twin> {
        let files = self.files.iter().enumerate();
        files
            .filter(|(number, file)| {
                let known = file.place.is_some_and(|place| self.places.contains(&place));
                !known && !self.paths.contains(number) && file.problem().is_none()
            })
            .map(|(_, file)| file)
    }
}
