//! A WIM file, or the parts of a split one, as one store of data: the images'
//! metadata resources, and the resources files name by their SHA-1.
//!
//! Part 1 of a split image holds the metadata of every image, and each part
//! lists the resources it stores. The parts are named after the first:
//! `name.swm`, `name2.swm`, `name3.swm`.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use sha1::{Digest, Sha1};

use super::super::cab::bytes::{CabinetFile as WimFile, part_cabinet};
use super::super::source::{PartFile, Parts, SidecarAccess, SidecarKind, SidecarReference};
use super::super::{ArchiveError, CancellationToken};
use super::Charges;
use super::blobs::{self, NO_HASH, Record, Sha1Hash};
use super::codec::{Codec, decoder_memory};
use super::header::{HEADER_BYTES, Header, Resource};
use super::resource::{Decoding, Sink, Solid};

/// One part, open for reading.
#[derive(Debug)]
pub(super) struct Part {
    pub file: WimFile,
    pub header: Header,
    /// A digest of the blob table, which binds every hash in it.
    pub table: [u8; 32],
}

/// Where the data of a blob is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Place {
    /// A resource of its own, in this part.
    Own { part: usize, resource: Resource },
    /// This far into the run of this part's solid resources.
    Solid { part: usize, offset: u64 },
}

/// Data that files name by its hash.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Blob {
    pub hash: Sha1Hash,
    pub size: u64,
    pub references: u32,
    pub place: Place,
}

/// The parts that are open and what they hold together.
#[derive(Debug)]
pub(super) struct WimSet {
    pub parts: Vec<Part>,
    /// How many parts the image has, open or not. The files after them are those
    /// that the image is based on.
    pub total: u16,
    pub blobs: Vec<Blob>,
    by_hash: HashMap<Sha1Hash, u32>,
    pub solids: Vec<Solid>,
    /// The metadata resource of each image, with the part that stores it.
    pub images: Vec<(usize, Record)>,
    /// Problems that did not keep the rest from being read.
    pub damage: Vec<String>,
    /// The files that the user chose for the image to be based on, as `parts` has
    /// them after its own.
    pub bases: Vec<Arc<PartFile>>,
}

pub(super) fn hex(hash: &[u8]) -> String {
    use std::fmt::Write as _;
    hash.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

impl WimSet {
    pub(super) fn first(&self) -> &Part {
        &self.parts[0]
    }

    /// Whether parts of a split image are not open.
    pub(super) fn is_partial(&self) -> bool {
        self.parts.len() < usize::from(self.total)
    }

    pub(super) fn find(&self, hash: &Sha1Hash) -> Option<usize> {
        self.by_hash.get(hash).map(|index| *index as usize)
    }

    /// The error for data that is in none of the files, which another file can have.
    /// It names what the user can choose that one under.
    pub(super) fn needs_base(&self) -> ArchiveError {
        let number = u16::try_from(self.bases.len()).unwrap_or(u16::MAX);
        let name = base_name(number.saturating_add(1));
        ArchiveError::MissingSidecar {
            kind: SidecarKind::BaseWim.label(),
            reference: name.to_string_lossy().into_owned(),
            searched: Vec::new(),
            native: Box::new(name),
        }
    }

    /// Whether a file that was chosen has none of the `used` data while some is still
    /// missing: it is the wrong one.
    pub(super) fn check_bases(
        &self,
        used: impl Iterator<Item = Sha1Hash>,
    ) -> Result<(), ArchiveError> {
        let own = usize::from(self.total);
        let (mut missing, mut from) = (false, vec![false; self.bases.len()]);
        for hash in used {
            match self.find(&hash) {
                None => missing = true,
                Some(index) => {
                    let part = self.part_of(&self.blobs[index]);
                    if let Some(from) = part.checked_sub(own).and_then(|base| from.get_mut(base)) {
                        *from = true;
                    }
                }
            }
        }
        let wrong = from.iter().position(|has| !has).filter(|_| missing);
        let refusal = wrong.and_then(|base| {
            self.bases[base].refused_choice(
                "has none of the data that the archive leaves out, so it is not the one that the archive is based on",
            )
        });
        refusal.map_or(Ok(()), Err)
    }

    fn coding(&self, part: usize) -> (Codec, u32) {
        let header = &self.parts[part].header;
        (header.codec, header.chunk)
    }

    /// The codec a blob's data is stored with.
    pub(super) fn codec(&self, blob: &Blob) -> Codec {
        match blob.place {
            Place::Own { part, resource } if resource.is_compressed() => {
                self.parts[part].header.codec
            }
            Place::Own { .. } => Codec::Stored,
            Place::Solid { .. } => {
                let solids = self.solids_of(blob);
                self.solids
                    .get(solids.start)
                    .map_or(Codec::Lzms, |solid| solid.codec)
            }
        }
    }

    /// The bytes stored for a blob, when they hold nothing else.
    pub(super) fn stored(&self, blob: &Blob) -> Option<u64> {
        match blob.place {
            Place::Own { resource, .. } => Some(resource.stored),
            Place::Solid { .. } => None,
        }
    }

    pub(super) fn part_of(&self, blob: &Blob) -> usize {
        match blob.place {
            Place::Own { part, .. } | Place::Solid { part, .. } => part,
        }
    }

    /// A key that sorts blobs as they are stored.
    pub(super) fn order(&self, blob: &Blob) -> (usize, u64) {
        match blob.place {
            Place::Own { part, resource } => (part, resource.offset),
            Place::Solid { part, offset } => (part, offset),
        }
    }

    /// The solid resources a blob's data is in: one, unless it goes on in the
    /// next.
    fn solids_of(&self, blob: &Blob) -> Range<usize> {
        let Place::Solid { part, offset } = blob.place else {
            return 0..0;
        };
        let start = self
            .solids
            .partition_point(|solid| (solid.part, solid.end()) <= (part, offset));
        let end = start
            + self.solids[start..]
                .partition_point(|solid| (solid.part, solid.start) < (part, offset + blob.size));
        start..end
    }

    /// The chunks that hold a blob's data in solid resources: their number,
    /// the bytes stored for them and the bytes they decode to.
    pub(super) fn solid_cost(&self, blob: &Blob) -> (u64, u64) {
        let Place::Solid { offset, .. } = blob.place else {
            return (0, 0);
        };
        let mut cost = (0_u64, 0_u64);
        for solid in &self.solids[self.solids_of(blob)] {
            let from = offset.max(solid.start) - solid.start;
            let to = (offset + blob.size).min(solid.end()) - solid.start;
            let chunk = u64::from(solid.chunk);
            cost.0 += solid.stored_range(from, to);
            cost.1 += (to.div_ceil(chunk) * chunk).min(solid.size) - from / chunk * chunk;
        }
        cost
    }

    /// The memory reading a blob takes.
    pub(super) fn decoder_memory(&self, blob: &Blob) -> u64 {
        match blob.place {
            Place::Own { part, resource } => {
                let (codec, chunk) = self.coding(part);
                decoder_memory(codec, resource.original.min(chunk.into()))
            }
            Place::Solid { .. } => self.solids[self.solids_of(blob)]
                .iter()
                .map(Solid::decoder_memory)
                .max()
                .unwrap_or(0),
        }
    }

    /// Copy a blob's data to `sink` and compare its SHA-1. `passed` hears the
    /// bytes decoded before the data starts.
    pub(super) fn copy(
        &self,
        decoding: &mut Decoding<'_>,
        blob: &Blob,
        passed: &mut dyn FnMut(u64),
        sink: Sink<'_>,
    ) -> Result<(), ArchiveError> {
        let mut hasher = Sha1::new();
        let mut check = |data: &[u8]| {
            hasher.update(data);
            sink(data)
        };
        let part = self.part_of(blob);
        let file = &self.parts[part].file;
        match blob.place {
            Place::Own { part, resource } => {
                decoding.copy_resource(file, self.coding(part), resource, &mut check)?;
            }
            Place::Solid { offset, .. } => {
                let mut at = offset;
                let end = offset + blob.size;
                for id in self.solids_of(blob) {
                    let solid = &self.solids[id];
                    let chunk = u64::from(solid.chunk);
                    while at < end && at < solid.end() {
                        let inside = at - solid.start;
                        let (index, skip) = (inside / chunk, (inside % chunk) as usize);
                        let fresh = !decoding.holds(id, index);
                        let data = decoding.solid_chunk(file, id, solid, index)?;
                        let take = (data.len() - skip).min((end - at) as usize);
                        if fresh && skip > 0 {
                            passed(skip as u64);
                        }
                        check(&data[skip..skip + take])?;
                        at += take as u64;
                    }
                }
                if at < end {
                    return Err(ArchiveError::InvalidArchive(format!(
                        "the solid data of “{}” ends before the {} bytes at {offset} in it",
                        file.name(),
                        blob.size
                    )));
                }
            }
        }
        let hash: Sha1Hash = hasher.finalize().into();
        if hash != blob.hash {
            return Err(ArchiveError::InvalidArchive(format!(
                "the data is damaged: its SHA-1 is {}, and the image records {}",
                hex(&hash),
                hex(&blob.hash)
            )));
        }
        Ok(())
    }

    /// The metadata of image `index`, counted from 0, decoded and compared
    /// with its SHA-1.
    pub(super) fn image_metadata(
        &self,
        decoding: &mut Decoding<'_>,
        index: usize,
        most: u64,
    ) -> Result<Vec<u8>, ArchiveError> {
        let (part, record) = &self.images[index];
        let bytes = decoding.whole(
            &self.parts[*part].file,
            self.coding(*part),
            record.resource,
            most,
        )?;
        let hash: Sha1Hash = Sha1::digest(&bytes).into();
        if hash != record.hash {
            return Err(ArchiveError::InvalidArchive(format!(
                "its metadata has the SHA-1 {}, and the blob table records {}",
                hex(&hash),
                hex(&record.hash)
            )));
        }
        Ok(bytes)
    }

    /// The bytes of a table of a part, such as its XML, within `most`.
    pub(super) fn table(
        &self,
        decoding: &mut Decoding<'_>,
        part: usize,
        resource: Resource,
        most: u64,
    ) -> Result<Vec<u8>, ArchiveError> {
        decoding.whole(&self.parts[part].file, self.coding(part), resource, most)
    }

    pub(super) fn check_unchanged(&self) -> Result<(), ArchiveError> {
        for part in &self.parts {
            part.file.check_unchanged()?;
        }
        Ok(())
    }
}

/// What opening a set needs besides its files.
pub(super) struct Opening<'a> {
    pub parts: Option<(&'a Arc<Parts>, &'a SidecarAccess)>,
    pub cancel: &'a CancellationToken,
    pub charges: &'a Charges<'a>,
}

fn read_header(file: &WimFile) -> Result<Header, ArchiveError> {
    let mut raw = [0; HEADER_BYTES as usize];
    if file.len() < HEADER_BYTES {
        return Err(ArchiveError::InvalidArchive(format!(
            "“{}” ends inside its header",
            file.name()
        )));
    }
    file.read_exact_at(0, &mut raw)?;
    Header::parse(&raw, file.name())
}

/// The name of part `number` of the split image whose first part has the stem
/// and extension given.
fn part_name(stem: &OsStr, extension: Option<&OsStr>, number: u16) -> OsString {
    let mut name = stem.to_owned();
    if number > 1 {
        name.push(number.to_string());
    }
    if let Some(extension) = extension {
        name.push(".");
        name.push(extension);
    }
    name
}

/// The stem of part 1, from the path of part `number`.
fn first_stem(path: &Path, number: u16) -> Option<OsString> {
    let stem = path.file_stem()?;
    if number == 1 {
        return Some(stem.to_owned());
    }
    let stem = stem.to_str()?.strip_suffix(&number.to_string())?;
    (!stem.is_empty()).then(|| stem.into())
}

/// Why `header`, of the file called `name`, is not the part `number` of the
/// image `known` is a part of.
fn foreign(header: &Header, known: &Header, number: u16) -> Option<String> {
    if header.guid != known.guid {
        return Some("belongs to another split image: its identifier is different".into());
    }
    if (header.part, header.parts) != (number, known.parts) {
        return Some(format!(
            "says it is part {} of {}, and part {number} of {} is needed",
            header.part, header.parts, known.parts
        ));
    }
    if (header.codec, header.chunk) != (known.codec, known.chunk) {
        return Some("is compressed in another way than the other parts".into());
    }
    None
}

/// Find the other parts of the split image `selected`, a part of it at
/// `path`, belongs to, and put them in order.
fn join_parts(
    selected: (WimFile, Header),
    path: &Path,
    (parts, access): (&Arc<Parts>, &SidecarAccess),
    cancel: &CancellationToken,
) -> Result<Vec<(WimFile, Header)>, ArchiveError> {
    let (number, total) = (selected.1.part, selected.1.parts);
    let stem = first_stem(path, number).ok_or_else(|| {
        ArchiveError::InvalidArchive(format!(
            "“{}” is part {number} of {total} of a split image, and its name does not end in {number}, so the names of the other parts are not known. Name the parts as they were made, such as “install.swm” and “install{number}.swm”.",
            selected.0.name()
        ))
    })?;
    let mut chain = vec![access.selected];
    let mut joined = Vec::with_capacity(usize::from(total));
    let mut selected = Some(selected);
    let known = selected.as_ref().expect("just set").1.clone();
    for wanted in 1..=total {
        if wanted == number {
            joined.extend(selected.take());
            continue;
        }
        cancel.check()?;
        access.budget.check()?;
        let name = part_name(&stem, path.extension(), wanted);
        let shown = name.to_string_lossy().into_owned();
        let file: Arc<PartFile> = parts.resolve(
            SidecarKind::Volume {
                index: u64::from(wanted) - 1,
            },
            SidecarReference::Derived(name),
            &chain,
            &access.budget,
        )?;
        let refused = |problem: String| {
            file.refused_choice(&problem)
                .unwrap_or_else(|| ArchiveError::InvalidArchive(format!("“{shown}” {problem}")))
        };
        let wim = part_cabinet(Arc::clone(&file), &shown);
        let header = match read_header(&wim) {
            Ok(header) => header,
            Err(ArchiveError::InvalidArchive(problem)) => {
                return Err(refused(format!(
                    "is not the part {wanted} this split image needs: {problem}"
                )));
            }
            Err(error) => return Err(error),
        };
        if let Some(problem) = foreign(&header, &known, wanted) {
            return Err(refused(problem));
        }
        chain.push(file.key());
        joined.push((wim, header));
    }
    Ok(joined)
}

/// The name that file `number` from 1 is chosen under when an image is based on it.
/// A WIM of `wimlib-imagex capture --delta-from` has only what is new, and does not
/// say where the rest is.
fn base_name(number: u16) -> OsString {
    part_name("base".as_ref(), Some("wim".as_ref()), number)
}

/// The file as it was chosen, for an error, and what it is.
type Base = (Arc<PartFile>, WimFile, Header);

/// An error about the data of a chosen file, which has to name it.
fn refused(file: &PartFile, what: &str, error: ArchiveError) -> ArchiveError {
    match &error {
        ArchiveError::InvalidArchive(problem) => file
            .refused_choice(&format!("{what}: {problem}"))
            .unwrap_or(error),
        _ => error,
    }
}

/// The files that the user chose for the image to be based on: `base.wim`, then
/// `base2.wim` and so on when that is based on another one.
fn bases(
    (parts, access): (&Arc<Parts>, &SidecarAccess),
    cancel: &CancellationToken,
) -> Result<Vec<Base>, ArchiveError> {
    let mut chain = vec![access.selected];
    let mut bases = Vec::new();
    for number in 1..=u16::MAX {
        let name = base_name(number);
        let shown = name.to_string_lossy().into_owned();
        let reference = SidecarReference::Derived(name);
        if (parts.resolver().policy().chosen_path(&reference)).is_none() {
            break;
        }
        cancel.check()?;
        let file = parts.resolve(SidecarKind::BaseWim, reference, &chain, &access.budget)?;
        let wim = part_cabinet(Arc::clone(&file), &shown);
        let header =
            read_header(&wim).map_err(|error| refused(&file, "is not a WIM file", error))?;
        chain.push(file.key());
        bases.push((file, wim, header));
    }
    Ok(bases)
}

/// Open the WIM in `selected`, found at `path`, with the other parts of a
/// split image when `opening` can find them.
pub(super) fn open(
    selected: WimFile,
    path: &Path,
    opening: &Opening<'_>,
    decoding: &mut Decoding<'_>,
) -> Result<WimSet, ArchiveError> {
    let header = read_header(&selected)?;
    let (number, total) = (header.part, header.parts);
    let files = match opening.parts {
        Some(parts) if total > 1 => join_parts((selected, header), path, parts, opening.cancel)?,
        None if number > 1 => {
            return Err(ArchiveError::Unsupported(format!(
                "“{}” is part {number} of {total} of a split image. The list of files is in part 1: open that, with the other parts beside it.",
                selected.name()
            )));
        }
        _ => vec![(selected, header)],
    };
    let bases = match opening.parts {
        Some(parts) => bases(parts, opening.cancel)?,
        None => Vec::new(),
    };
    let mut set = WimSet {
        parts: Vec::with_capacity(files.len() + bases.len()),
        total,
        blobs: Vec::new(),
        by_hash: HashMap::new(),
        solids: Vec::new(),
        images: Vec::new(),
        damage: Vec::new(),
        bases: Vec::with_capacity(bases.len()),
    };
    let cancel = || opening.cancel.check();
    let own = files.len();
    for (part, (file, header)) in files.into_iter().enumerate() {
        read_part(&mut set, part, file, header, opening, decoding, &cancel)?;
    }
    for (number, (chosen, file, header)) in bases.into_iter().enumerate() {
        let part = own + number;
        read_part(&mut set, part, file, header, opening, decoding, &cancel)
            .map_err(|error| refused(&chosen, "is damaged", error))?;
        set.bases.push(chosen);
    }
    // Only the data of a base counts, and not the images in it.
    set.images.retain(|(part, _)| *part < usize::from(total));
    let declared = set.parts[0].header.images as usize;
    if declared != set.images.len() {
        set.damage.push(format!(
            "The header of “{}” says it has {declared} images, and its blob table lists the metadata of {}.",
            set.parts[0].file.name(),
            set.images.len()
        ));
    }
    if set.images.is_empty() && declared > 0 {
        return Err(ArchiveError::InvalidArchive(set.damage.join(" ")));
    }
    Ok(set)
}

fn read_part(
    set: &mut WimSet,
    part: usize,
    file: WimFile,
    header: Header,
    opening: &Opening<'_>,
    decoding: &mut Decoding<'_>,
    cancel: &dyn Fn() -> Result<(), ArchiveError>,
) -> Result<(), ArchiveError> {
    use sha2::{Digest as _, Sha256};
    let name = file.name().to_owned();
    opening.charges.charge(header.blobs.original)?;
    let table = decoding.whole(
        &file,
        (header.codec, header.chunk),
        header.blobs,
        opening.charges.limits.max_metadata_bytes,
    )?;
    let records = blobs::parse(&table, &name, cancel)?;
    // The records stay in memory, with the index of their hashes.
    opening
        .charges
        .charge(records.len() as u64 * RECORD_MEMORY)?;
    let mut run = 0_u64;
    for (index, record) in records.iter().enumerate() {
        if index % 4096 == 0 {
            cancel()?;
        }
        if record.is_solid_resource() {
            let room = opening.charges.room() / 8;
            let solid = decoding.solid(&file, part, record.resource, run, room)?;
            opening.charges.charge(solid.index_bytes())?;
            run = solid.end();
            set.solids.push(solid);
        }
    }
    for (index, record) in records.into_iter().enumerate() {
        if index % 4096 == 0 {
            cancel()?;
        }
        if record.is_solid_resource() {
            continue;
        }
        if record.resource.is_metadata() {
            // A writer that deletes an image can leave its metadata, with no
            // use counted.
            if record.references > 0 {
                set.images.push((part, record));
            }
            continue;
        }
        if record.hash == NO_HASH || set.by_hash.contains_key(&record.hash) {
            continue;
        }
        let place = if record.resource.is_solid() {
            Place::Solid {
                part,
                offset: record.resource.offset,
            }
        } else {
            Place::Own {
                part,
                resource: record.resource,
            }
        };
        let size = record.size();
        let end = match place {
            Place::Own { .. } => record.resource.end(),
            Place::Solid { offset, .. } => offset.checked_add(size),
        };
        let limit = match place {
            Place::Own { .. } => file.len(),
            Place::Solid { .. } => run,
        };
        if end.is_none_or(|end| end > limit) {
            let problem = format!(
                "The blob table of “{name}” places data past the end of the file (SHA-1 {}).",
                hex(&record.hash)
            );
            // One file cut short would give this for most of its data.
            if set.damage.len() < MAX_DAMAGE {
                set.damage.push(problem);
            }
            continue;
        }
        let index = u32::try_from(set.blobs.len())
            .map_err(|_| ArchiveError::LimitExceeded("WIM resources".into()))?;
        set.by_hash.insert(record.hash, index);
        set.blobs.push(Blob {
            hash: record.hash,
            size,
            references: record.references,
            place,
        });
    }
    set.parts.push(Part {
        file,
        header,
        table: Sha256::digest(&table).into(),
    });
    Ok(())
}

/// What a resource's record and index entry take in memory.
const RECORD_MEMORY: u64 = 128;
/// The problems told one by one.
const MAX_DAMAGE: usize = 8;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_are_named_after_the_first() {
        let name = |stem: &str, number| {
            part_name(stem.as_ref(), Some("swm".as_ref()), number)
                .into_string()
                .unwrap()
        };
        assert_eq!(name("install", 1), "install.swm");
        assert_eq!(name("install", 2), "install2.swm");
        assert_eq!(name("win11", 12), "win1112.swm");
        let stem = |name: &str, number| first_stem(Path::new(name), number);
        assert_eq!(stem("/a/win11.swm", 1), Some("win11".into()));
        assert_eq!(stem("/a/win1112.swm", 12), Some("win11".into()));
        assert_eq!(stem("/a/other.swm", 12), None);
        assert_eq!(stem("/a/2.swm", 2), None);
    }
}
