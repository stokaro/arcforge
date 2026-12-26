//! The bytes of the chunks: behind the setup program, or in the data files
//! beside it, which the author calls slices.
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::Path;
use std::sync::Arc;

use super::super::external::{Span, Spans};
use super::super::input::{Part, PartInput, Window};
use super::super::opening::read_sized;
use super::layout::Layout;
use super::{ArchiveError, Opening, bad, range, u32_at};
use crate::archive::source::{PartFile, Parts, SidecarAccess, SidecarKind, SidecarReference};

pub(super) struct Slices<'a> {
    parts: Option<(Arc<Parts>, &'a SidecarAccess)>,
    /// The name of the installer without its extension.
    stem: OsString,
    per_disk: u32,
    layout: Layout,
    files: BTreeMap<u32, Arc<PartFile>>,
}

pub(super) enum Payload<'a> {
    Inside { base: u64, end: u64 },
    Slices(Box<Slices<'a>>),
}

/// Where a chunk is, as its locations say.
#[derive(Clone, Copy)]
pub(super) struct Place {
    pub first: u32,
    pub last: u32,
    pub start: u64,
    pub packed: u64,
}

/// What stands in front of a chunk's data, and where the data is.
pub(super) struct Found {
    pub head: Vec<u8>,
    pub window: Window,
    /// The data file it is in. `None` for the setup program itself.
    pub file: Option<Arc<PartFile>>,
    pub spans: Option<Spans>,
}

impl<'a> Slices<'a> {
    pub(super) fn new(
        opening: &Opening<'_>,
        path: &Path,
        access: Option<&'a SidecarAccess>,
        layout: Layout,
        per_disk: u32,
    ) -> Result<Self, ArchiveError> {
        // The last letter of a name counts the files of a disk.
        if !(1..=26).contains(&per_disk) {
            return Err(bad("wrong number of data files for each disk"));
        }
        let stem = path.file_stem().ok_or_else(|| bad("no installer stem"))?;
        Ok(Self {
            parts: access.map(|access| {
                let parts = Parts::new(
                    Arc::clone(&access.resolver),
                    opening.meter.counter(),
                    &access.budget,
                );
                (parts, access)
            }),
            stem: stem.to_os_string(),
            per_disk,
            layout,
            files: BTreeMap::new(),
        })
    }

    fn reference(&self, index: u32) -> SidecarReference {
        let mut name = self.stem.clone();
        name.push(format!("-{}", u64::from(index / self.per_disk) + 1));
        if self.per_disk > 1 {
            let letter = b'a' + (index % self.per_disk) as u8;
            name.push(char::from(letter).to_string());
        }
        name.push(".bin");
        SidecarReference::Derived(name)
    }

    fn header(&self) -> u64 {
        if self.layout.slice().1 { 16 } else { 12 }
    }

    /// Open a data file once, and compare its header with its length.
    fn file(&mut self, opening: &Opening<'_>, index: u32) -> Result<Arc<PartFile>, ArchiveError> {
        if let Some(file) = self.files.get(&index) {
            return Ok(Arc::clone(file));
        }
        opening.cancel.check()?;
        let reference = self.reference(index);
        let kind = SidecarKind::Volume {
            index: u64::from(index),
        };
        let Some((parts, access)) = &self.parts else {
            return Err(ArchiveError::MissingSidecar {
                kind: kind.label(),
                reference: reference.display(),
                searched: Vec::new(),
                native: Box::new(reference.native()),
            });
        };
        let file = parts.resolve(kind, reference, &[access.selected], &access.budget)?;
        let header = read(opening, &file, range(0, self.header(), file.len())?)?;
        let (signature, wide) = self.layout.slice();
        let length = if wide {
            u64::from(u32_at(&header, 8)) | u64::from(u32_at(&header, 12)) << 32
        } else {
            u64::from(u32_at(&header, 8))
        };
        if &header[..8] != signature || length != file.len() {
            return Err(bad(&format!(
                "data file {} has a wrong signature or length",
                u64::from(index) + 1
            )));
        }
        self.files.insert(index, Arc::clone(&file));
        Ok(file)
    }

    fn find(
        &mut self,
        opening: &Opening<'_>,
        place: Place,
        head: u64,
    ) -> Result<Found, ArchiveError> {
        let first = self.file(opening, place.first)?;
        let front = range(place.start, head, first.len())?;
        let bytes = read(opening, &first, front)?;
        let inside = first.len() - front.end();
        if place.packed <= inside {
            return Ok(Found {
                head: bytes,
                window: range(front.end(), place.packed, first.len())?,
                file: Some(first),
                spans: None,
            });
        }
        // The chunk goes on after the header of the next file.
        let mut spans = vec![Span {
            file: Arc::clone(&first),
            start: front.end(),
            length: inside,
        }];
        let mut left = place.packed - inside;
        let mut index = place.first;
        while left > 0 {
            super::poll(opening)?;
            if index >= place.last {
                return Err(bad("a chunk goes past its last data file"));
            }
            index += 1;
            opening.charge(size_of::<Span>() as u64)?;
            let file = self.file(opening, index)?;
            let length = left.min(file.len() - self.header());
            spans.push(Span {
                file,
                start: self.header(),
                length,
            });
            left -= length;
        }
        Ok(Found {
            head: bytes,
            window: range(0, place.packed, place.packed)?,
            file: Some(first),
            spans: Some(spans.into()),
        })
    }

    /// How many data files the chunks are in.
    pub(super) fn count(&self) -> u32 {
        u32::try_from(self.files.len()).unwrap_or(u32::MAX)
    }

    pub(super) fn into_parts(self) -> Option<Arc<Parts>> {
        self.parts.map(|(parts, _)| parts)
    }
}

impl Payload<'_> {
    /// Find a chunk, and read the `head` bytes in front of its data.
    pub(super) fn find(
        &mut self,
        opening: &Opening<'_>,
        place: Place,
        head: u64,
    ) -> Result<Found, ArchiveError> {
        match self {
            Self::Inside { base, end } => {
                if place.first != 0 {
                    return Err(bad("a chunk names a data file that the setup does not use"));
                }
                let start = base
                    .checked_add(place.start)
                    .ok_or_else(|| bad("a field extends past its container"))?;
                let front = range(start, head, *end)?;
                Ok(Found {
                    head: opening.read(front)?,
                    window: range(front.end(), place.packed, *end)?,
                    file: None,
                    spans: None,
                })
            }
            Self::Slices(slices) => slices.find(opening, place, head),
        }
    }
}

/// Use the same read accounting and access checks for the header of a data
/// file as for a file inside it.
fn read(
    opening: &Opening<'_>,
    file: &Arc<PartFile>,
    window: Window,
) -> Result<Vec<u8>, ArchiveError> {
    opening.charge(window.length)?;
    let mut input = PartInput::sidecar(file, &Part::stored(window), &opening.budget(), false)?;
    read_sized(input.input(), window.length)
}
