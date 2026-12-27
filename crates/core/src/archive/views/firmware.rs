//! UEFI firmware, inspected as inert bytes: images with several volumes, one
//! volume, or one file of a volume. What is wrong with one item is said there,
//! and the others are read.
mod sections;
mod tiano;
mod variables;
mod volume;

use super::super::{ArchiveError, EntryId, FormatDetail};
use super::disk::{Problem, apart};
use super::index::{Index, Piece, Span};
use std::collections::BTreeMap;
use std::sync::Arc;
use volume::Header;

pub(super) const CODECS: [&str; 4] = ["stored", "lzma", "brotli", "tiano"];
/// How many volumes and sections can be inside each other.
const DEPTH: u32 = 32;
/// How much of an image is searched for a volume at a time.
const PART: u64 = 1 << 20;
/// The first place after the start where an image with an empty beginning is
/// looked at. The next ones are twice as far each.
const PROBED: u64 = 4096;
/// What a volume header without its block map takes.
pub(super) const HEADER: usize = 72;

fn invalid(why: &str) -> ArchiveError {
    ArchiveError::InvalidArchive(format!("Invalid UEFI file: {why}"))
}

/// The number of up to eight bytes at `at`, if `b` has them.
fn number<const N: usize>(b: &[u8], at: usize) -> Option<u64> {
    let bytes = b.get(at..)?.first_chunk::<N>()?;
    let high = bytes.iter().rev();
    Some(high.fold(0, |value, byte| value << 8 | u64::from(*byte)))
}
fn word(b: &[u8], at: usize) -> Option<usize> {
    number::<2>(b, at).map(|value| value as usize)
}
fn size24(b: &[u8], at: usize) -> Option<usize> {
    number::<3>(b, at).map(|value| value as usize)
}
fn dword(b: &[u8], at: usize) -> Option<u32> {
    number::<4>(b, at).map(|value| value as u32)
}
fn qword(b: &[u8], at: usize) -> Option<u64> {
    number::<8>(b, at)
}
/// The GUID at the start of `b`, if there are enough bytes.
fn guid(b: &[u8]) -> Option<String> {
    b.get(..16).map(super::index::guid)
}
fn sum(b: &[u8]) -> u8 {
    b.iter().copied().fold(0, u8::wrapping_add)
}

pub(super) fn recognizes(prefix: &[u8]) -> bool {
    starts_volume(prefix) || volume::is_file(prefix)
}

fn starts_volume(prefix: &[u8]) -> bool {
    Header::parse(prefix).is_ok_and(|header| header.is_likely())
}

/// Whether the first sector has nothing but a jump, as in an image for ARM, or
/// nothing at all. Then the volumes can come later.
pub(super) fn begins_empty(prefix: &[u8]) -> bool {
    let Some((first, rest)) = prefix.get(16..512).and_then(<[u8]>::split_first) else {
        return false;
    };
    matches!(first, 0 | 0xff) && rest.iter().all(|byte| byte == first)
}

/// Where such an image is looked at for a volume.
pub(super) fn probes() -> impl Iterator<Item = u64> {
    (0..12).map(|step| PROBED << step)
}

pub(super) fn probe(header: &[u8]) -> bool {
    starts_volume(header)
}

/// Bytes to read, and where they came from.
#[derive(Clone, Copy)]
struct Region<'a> {
    buf: &'a Arc<Vec<u8>>,
    at: usize,
    len: usize,
    from: From,
}

#[derive(Clone, Copy)]
enum From {
    /// The buffer is a part of the input that starts there.
    Input(u64),
    /// The buffer is a section after this kind of decoding. The section starts
    /// at the offset in the input.
    Decoded(&'static str, u64),
}

impl<'a> Region<'a> {
    fn whole(buf: &'a Arc<Vec<u8>>, from: From) -> Self {
        Self {
            buf,
            at: 0,
            len: buf.len(),
            from,
        }
    }

    fn part(self, at: usize, len: usize) -> Result<Self, ArchiveError> {
        if at > self.len || len > self.len - at {
            return Err(invalid("range outside its parent"));
        }
        Ok(Self {
            at: self.at + at,
            len,
            ..self
        })
    }

    fn rest(self, at: usize) -> Self {
        let at = at.min(self.len);
        Self {
            at: self.at + at,
            len: self.len - at,
            ..self
        }
    }

    fn bytes(self) -> &'a [u8] {
        &self.buf[self.at..self.at + self.len]
    }

    /// The place in the input. What was decoded has the one of its section.
    fn origin(self) -> u64 {
        match self.from {
            From::Input(start) => start + self.at as u64,
            From::Decoded(_, section) => section,
        }
    }
}

/// The list of an image while it is made.
struct Reader<'i, 'a> {
    ix: &'i mut Index<'a>,
    volumes: u64,
    files: u64,
    /// Files that are marked as deleted or were never finished.
    unused: u64,
    /// Kinds of sections and files that are not known, with their number.
    unknown: BTreeMap<String, u64>,
    /// Compressed sections with more data behind the compressed ones.
    trailing: u64,
    /// Damaged items. The first ones are named.
    damaged: u64,
    /// The part of the image that was searched last, and where it starts.
    part: (u64, Vec<u8>),
}

/// How many damaged items are named in the warnings of the whole image.
const NAMED: u64 = 8;

impl Reader<'_, '_> {
    fn publish(
        &mut self,
        region: Region<'_>,
        path: String,
        mut details: Vec<FormatDetail>,
    ) -> Result<EntryId, ArchiveError> {
        let piece = match region.from {
            From::Input(_) => Piece::Source(Span {
                at: region.origin(),
                len: region.len as u64,
            }),
            From::Decoded(..) => {
                Piece::Shared(Arc::clone(region.buf), region.at..region.at + region.len)
            }
        };
        details.push(FormatDetail::new(
            "Source offset",
            region.origin().to_string(),
        ));
        let action = match region.from {
            From::Input(_) => "Original bytes".into(),
            From::Decoded(kind, _) => {
                details.push(FormatDetail::new(
                    "Offset after decoding",
                    region.at.to_string(),
                ));
                format!("{kind} decoded section")
            }
        };
        details.push(FormatDetail::new("Transformation", action));
        let name = path.clone();
        self.ix
            .add(path, name.as_bytes(), region.origin(), vec![piece], details)
    }

    /// Say that `item` is damaged. The original bytes are listed all the same.
    fn damage(&mut self, item: Option<EntryId>, path: &str, reason: &str) {
        if let Some(id) = item {
            let row = self.ix.row_mut(id);
            row.warnings.push(format!("Damaged: {reason}."));
        }
        self.damaged += 1;
        if self.damaged <= NAMED {
            self.ix.damaged(format!("“{path}” is damaged: {reason}."));
        }
    }

    fn count_unknown(&mut self, what: String) {
        *self.unknown.entry(what).or_default() += 1;
    }

    /// A volume with its header, files or variables under `root`, which is
    /// empty or ends with a slash.
    fn volume(
        &mut self,
        area: Region<'_>,
        header: &Header,
        root: &str,
        depth: u32,
    ) -> Result<(), ArchiveError> {
        self.volumes += 1;
        let area = Region {
            len: area.len.min(header.len),
            ..area
        };
        let path = format!("{root}Volume header.bin");
        let start = header.start.min(area.len);
        let id = self.publish(area.part(0, start)?, path.clone(), header.details())?;
        for reason in &header.wrong {
            self.damage(Some(id), &path, reason);
        }
        if area.len < header.len {
            self.damage(Some(id), &path, "the image ends before the volume does");
        }
        match header.kind {
            volume::Kind::Files { .. } => self.files(area, header, root, depth),
            volume::Kind::Variables => self.variables(area.rest(start), root),
            volume::Kind::Other => {
                self.count_unknown("volume with another file system".into());
                self.publish(area.rest(start), format!("{root}Data.bin"), Vec::new())
                    .map(drop)
            }
        }
    }

    fn report(&mut self) {
        if self.damaged > NAMED {
            self.ix
                .damaged(format!("{} more items are damaged.", self.damaged - NAMED));
        }
        for (what, count) in std::mem::take(&mut self.unknown) {
            self.ix.warnings.push(format!(
                "{count} {what}{} only as original bytes.",
                if count == 1 {
                    " is available"
                } else {
                    "s are available"
                }
            ));
        }
        if self.unused != 0 {
            self.ix.warnings.push(format!(
                "{} file{} marked as deleted or unfinished. ArcForge leaves such files out.",
                self.unused,
                if self.unused == 1 { " is" } else { "s are" }
            ));
        }
        if self.trailing != 0 {
            self.ix.warnings.push(format!(
                "{} other data behind the compressed data. It is only in the original bytes.",
                if self.trailing == 1 {
                    "One section has".into()
                } else {
                    format!("{} sections have", self.trailing)
                }
            ));
        }
        if self.volumes != 0 {
            self.ix.fact("Volumes", self.volumes.to_string());
        }
        self.ix.fact("Files", self.files.to_string());
    }
}

/// Read an image that starts with `head`.
pub(super) fn read(ix: &mut Index<'_>, whole: Span, head: &[u8]) -> Result<(), ArchiveError> {
    let mut reader = Reader {
        ix,
        volumes: 0,
        files: 0,
        unused: 0,
        unknown: BTreeMap::new(),
        trailing: 0,
        damaged: 0,
        part: (0, Vec::new()),
    };
    if !starts_volume(head) && volume::is_file(head) {
        reader.ix.fact("File system", "Standalone FFS");
        reader.standalone(whole)?;
    } else {
        reader.image(whole)?;
    }
    reader.report();
    Ok(())
}

impl Reader<'_, '_> {
    /// Search an image for volumes, and list what is between them.
    fn image(&mut self, whole: Span) -> Result<(), ArchiveError> {
        let mut at = 0;
        let mut found = false;
        while let Some((start, header)) = self.find(whole, at)? {
            if start != at {
                self.between(whole.part(at, start - at)?)?;
            }
            let end = whole.len.min(start.saturating_add(header.len as u64));
            // The usual names for a file that is one volume.
            let alone = start == 0 && end == whole.len;
            let root = if alone {
                let name = header.system();
                self.ix.fact("File system", name);
                String::new()
            } else {
                format!("0x{start:08X} {}/", header.name())
            };
            let span = whole.part(start, end - start)?;
            self.ix.retain(span.len)?;
            let bytes = Arc::new(self.ix.read(span)?);
            // The buffer starts at the volume, and entries name the place in
            // the input.
            let area = Region::whole(&bytes, From::Input(start));
            self.volume(area, &header, &root, 0)?;
            drop(bytes);
            self.ix.release(span.len);
            found = true;
            at = end;
        }
        if !found {
            return Err(invalid("no volume in the image"));
        }
        if at != whole.len {
            self.between(whole.part(at, whole.len - at)?)?;
        }
        Ok(())
    }

    /// The first volume from `from` on. Volumes start at a multiple of eight.
    fn find(&mut self, whole: Span, from: u64) -> Result<Option<(u64, Header)>, ArchiveError> {
        /// A header can be cut at the end of a part.
        const MARGIN: usize = 4096;
        let mut at = from;
        while at + HEADER as u64 <= whole.len {
            self.ix.check()?;
            // Many small volumes can be in one part.
            let (start, held) = (self.part.0, self.part.1.len() as u64);
            let is_last = start + held == whole.len;
            if at < start || at + MARGIN as u64 >= start + held && !(is_last && at < whole.len) {
                self.ix.release(held);
                let len = (whole.len - at).min(PART + MARGIN as u64);
                self.ix.retain(len)?;
                let mut part = Vec::with_capacity(len as usize);
                self.ix.visit_payload(whole.part(at, len)?, |bytes| {
                    part.extend_from_slice(bytes);
                })?;
                self.part = (at, part);
                continue;
            }
            let bytes = &self.part.1[(at - start) as usize..];
            let places = if is_last {
                bytes.len()
            } else {
                bytes.len() - MARGIN
            };
            for place in (0..places).step_by(8) {
                if bytes.get(place + 40..place + 44) != Some(b"_FVH") {
                    continue;
                }
                if let Ok(header) = Header::parse(&bytes[place..])
                    && header.is_likely()
                {
                    return Ok(Some((at + place as u64, header)));
                }
            }
            at += places.next_multiple_of(8) as u64;
        }
        Ok(None)
    }

    /// A part of an image without a volume.
    fn between(&mut self, span: Span) -> Result<(), ArchiveError> {
        let mut filled = None;
        let mut empty = true;
        let mut at = 0;
        while empty && at < span.len {
            let len = (span.len - at).min(PART);
            self.ix.visit_payload(span.part(at, len)?, |bytes| {
                let first = *filled.get_or_insert(bytes[0]);
                empty = matches!(first, 0 | 0xff) && bytes.iter().all(|byte| *byte == first);
            })?;
            at += len;
        }
        let (name, contents) = match filled {
            Some(byte) if empty => ("Empty space", format!("Only bytes 0x{byte:02X}")),
            _ => ("Other data", "Not a volume".into()),
        };
        let path = format!("0x{:08X} {name}.bin", span.at);
        self.ix.raw(
            path.clone(),
            path.as_bytes(),
            span,
            vec![
                FormatDetail::new("Contents", contents),
                FormatDetail::new("Source offset", span.at.to_string()),
            ],
        )?;
        Ok(())
    }
}
