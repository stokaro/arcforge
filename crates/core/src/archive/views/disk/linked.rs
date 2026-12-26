//! Virtual disks that can need other files: the image that an overlay was
//! made from, the extents of a split disk, and the data of an image that only
//! keeps tables. All of them are read as one source, one behind the other, so
//! a change to any of them ends the document, and one map leads to all bytes.
use super::super::index::{Index, Span, bad};
use super::image::{Guest, Mapping};
use super::stored::Stored;
use super::{
    ArchiveError, QCOW, QCOW2, RAW, VDI, VHD, VHDX, VMDK, qcow, signature, vdi, vhd, vhdx, vmdk,
};
use crate::archive::EntryId;
use crate::archive::source::{
    Beside, Named, Neighbor, PartFile, ReadSource, SetSource, SidecarAccess, SidecarKind,
    SidecarResolver, SourceSlice, named_file,
};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

/// How many disks can be based on each other.
const LEVELS: usize = 64;

/// The name of another disk, as the image has it.
#[derive(Clone, Debug)]
pub(super) struct Reference {
    pub name: String,
    pub format: Option<String>,
}

pub(in crate::archive::views) fn is_linked(format: &str) -> bool {
    matches!(format, VMDK | QCOW | QCOW2)
}

/// Let the resolver also find the disk that an image is based on, by its plain
/// name beside the image, as it finds the parts of an image.
pub(super) fn access(given: &SidecarAccess) -> SidecarAccess {
    let mut policy = given.resolver.policy().clone();
    policy.backing_files_in_roots = true;
    SidecarAccess {
        resolver: Arc::new(SidecarResolver::new(policy)),
        budget: given.budget.clone(),
        selected: given.selected,
    }
}

/// One file of the set.
#[derive(Clone)]
struct Part {
    source: Arc<dyn ReadSource>,
    /// Where it is in the set.
    span: Span,
    /// The folder of the file, from the one of the selected image or from the
    /// root of the archive around it.
    folder: Vec<String>,
    /// The name for messages. The selected image has none.
    name: Option<String>,
    /// The file outside an archive, and the entry in one.
    file: Option<Arc<PartFile>>,
    entry: Option<EntryId>,
    /// What to say when its content shows that another file is meant.
    mistaken: Option<Box<ArchiveError>>,
}

impl Part {
    /// Whether the user chose the file. It can be in any folder then.
    fn chosen(&self) -> bool {
        self.file.as_ref().is_some_and(|file| file.chosen())
    }

    /// The name in a sentence, or `selected` for the selected image.
    fn title(&self, selected: &str) -> String {
        self.name
            .as_ref()
            .map_or_else(|| selected.into(), |name| format!("“{name}”"))
    }

    fn is(&self, other: &Neighbor) -> bool {
        match (&self.file, &other.file) {
            (Some(one), Some(other)) => one.key() == other.key(),
            _ => self.entry.is_some() && self.entry == other.entry,
        }
    }

    /// Only the bytes that the options of the name give.
    fn within(mut self, stored: &Stored) -> Result<Self, ArchiveError> {
        for (at, len) in &stored.windows {
            let outside = || {
                bad(&format!(
                    "the options for “{}” lead outside the file",
                    stored.path
                ))
            };
            let len = match len {
                Some(len) => *len,
                None => self.span.len.checked_sub(*at).ok_or_else(outside)?,
            };
            self.span = self.span.part(*at, len).map_err(|_| outside())?;
            self.source = Arc::new(SourceSlice::new(self.source, *at, len)?);
        }
        Ok(self)
    }
}

/// One disk of a chain.
enum Layer {
    Qcow {
        file: Span,
        header: Box<qcow::Header>,
        data: Option<Span>,
    },
    Vmdk {
        descriptor: vmdk::Descriptor,
        /// The file of each extent, in their order.
        files: Vec<Option<Span>>,
    },
    /// A disk that needs no other file.
    Plain { file: Span, format: &'static str },
}

struct Set<'a> {
    beside: Beside<'a>,
    files: Vec<Part>,
    length: u64,
    /// The files that were opened, by the path from the selected image, and
    /// the path that the image has for each.
    known: HashMap<Vec<String>, (usize, String)>,
    /// What was used for another path.
    notes: Vec<(SidecarKind, String)>,
    /// For Info: the names of the files by what they are.
    disks: Vec<String>,
    extents: usize,
    data: Option<String>,
}

/// List the disk of the image that `ix` reads.
pub(super) fn read(
    ix: &mut Index<'_>,
    beside: Beside<'_>,
    format: &'static str,
) -> Result<(), ArchiveError> {
    let selected = ix.disc_input();
    let mut set = Set {
        beside,
        files: Vec::new(),
        length: 0,
        known: HashMap::new(),
        notes: Vec::new(),
        disks: Vec::new(),
        extents: 0,
        data: None,
    };
    let first = set.beside.itself(Arc::clone(&selected));
    let first = Part {
        folder: set.beside.folder(),
        ..set.add(first, None, None)?
    };
    let mut layers = Vec::new();
    // The files that the disk itself has.
    let mut own = 0;
    let mut next = Some((first, format, None));
    while let Some((file, format, id)) = next {
        if layers.len() > LEVELS {
            return Err(ArchiveError::Unsupported(format!(
                "ArcForge follows a disk image through {LEVELS} other images at most."
            )));
        }
        let (layer, parent) = set.layer(ix, &file, format, id)?;
        if layers.is_empty() {
            own = set.files.len();
        }
        layers.push(layer);
        next = match parent {
            None => None,
            Some((reference, id)) => {
                let (file, format) = set.parent(ix, &reference, &file)?;
                Some((file, format, id))
            }
        };
    }
    // A disk that others are based on is not a part of this image.
    let mut joined = SetSource::with_companions(&selected, own)?;
    for file in &set.files {
        joined.push(Arc::clone(&file.source))?;
    }
    ix.replace_source(Arc::new(joined));
    let mut below: Option<Mapping> = None;
    while let Some(layer) = layers.pop() {
        let facts = ix.info.len();
        let guest = layer.read(ix, below.as_ref())?;
        if layers.is_empty() {
            set.facts(ix);
            set.note(ix);
            return guest.publish(ix);
        }
        ix.info.truncate(facts);
        if let Some(gone) = below.replace(guest.map) {
            gone.leave(ix);
        }
    }
    Ok(())
}

impl Layer {
    fn read(&self, ix: &mut Index<'_>, below: Option<&Mapping>) -> Result<Guest, ArchiveError> {
        match self {
            Self::Qcow { file, header, data } => qcow::read(ix, *file, header, *data, below),
            Self::Vmdk { descriptor, files } => {
                let mut disk = vmdk::Disk {
                    map: Mapping::above(below),
                    below,
                };
                for (extent, file) in descriptor.extents.iter().zip(files) {
                    match (extent.kind, *file) {
                        (vmdk::Kind::Sparse, Some(file)) => {
                            disk.sparse(ix, file, extent.sectors)?;
                        }
                        (vmdk::Kind::Flat, Some(file)) => disk.flat(ix, file, extent)?,
                        _ => disk.zero(ix, extent.sectors)?,
                    }
                }
                Ok(vmdk::guest(disk.map, &descriptor.form))
            }
            Self::Plain { file, format } => {
                let head = ix.read(file.part(0, 512.min(file.len))?)?;
                match *format {
                    VDI => vdi::read(ix, *file, &head),
                    VHD => vhd::read(ix, *file, &head),
                    VHDX => vhdx::read(ix, *file),
                    _ => {
                        let mut map = Mapping::new();
                        map.data(ix, *file)?;
                        Ok(Guest {
                            size: map.len,
                            map,
                            variant: "Raw",
                        })
                    }
                }
            }
        }
    }
}

/// A disk that `layer` is based on, and the identifier that it must have.
type Parent = (Reference, Option<u32>);

impl Set<'_> {
    fn add(
        &mut self,
        found: Neighbor,
        path: Option<&[String]>,
        mistaken: Option<Box<ArchiveError>>,
    ) -> Result<Part, ArchiveError> {
        let part = Part {
            span: Span {
                at: self.length,
                len: found.source.len(),
            },
            source: found.source,
            folder: path.map_or_else(Vec::new, |path| path[..path.len() - 1].to_vec()),
            name: path.map(|path| path.join("/")),
            file: found.file,
            entry: found.entry,
            mistaken,
        };
        self.length = self
            .length
            .checked_add(part.span.len)
            .ok_or_else(|| ArchiveError::LimitExceeded("a set of more than 2^64 bytes".into()))?;
        self.files.push(part.clone());
        Ok(part)
    }

    /// Open a file that `from` names.
    fn find(
        &mut self,
        ix: &Index<'_>,
        kind: SidecarKind,
        stored: &Stored,
        from: &Part,
    ) -> Result<Part, ArchiveError> {
        ix.check()?;
        // The user can answer for the whole path, too.
        let whole = [stored.path.clone()];
        let exact = if stored.path != stored.name && self.beside.is_chosen(&stored.path) {
            Some(whole.to_vec())
        } else if from.chosen() {
            None
        } else {
            stored.below(&from.folder)
        };
        let beside = [&from.folder[..], std::slice::from_ref(&stored.name)].concat();
        let mut looked = false;
        if let Some(path) = exact {
            if let Some((known, _)) = self.known.get(&path) {
                let known = &self.files[*known];
                if kind == SidecarKind::BackingFile {
                    return Err(repeated(&path.join("/")));
                }
                return known.clone().within(stored);
            }
            let selected = self.beside.selected_key();
            match self.beside.find(kind, &path, selected.as_slice()) {
                // A folder above the image can be one of another computer, and
                // QEMU stores the path of a data file from the folder that it
                // ran in. A folder below the image was copied with it, or its
                // file is missing.
                Err(ArchiveError::MissingSidecar { .. })
                    if path != beside && (kind == SidecarKind::Data || stored.leaves()) =>
                {
                    looked = true;
                }
                found => {
                    let found = found?;
                    // The same file can have two names.
                    if self.files.iter().any(|file| file.is(&found)) {
                        return Err(repeated(&path.join("/")));
                    }
                    let mistaken = wrong_choice(&found);
                    return self.keep(found, &path, stored, mistaken);
                }
            }
        }
        self.find_by_name(kind, stored, from, &beside, looked)
    }

    /// Open the file that has the name of the wanted one and is beside the
    /// image, where images are copied together with their base. It can be
    /// another file, which must not go unnoticed. `looked` says that there is
    /// no file at the path that `from` has.
    fn find_by_name(
        &mut self,
        kind: SidecarKind,
        stored: &Stored,
        from: &Part,
        path: &[String],
        looked: bool,
    ) -> Result<Part, ArchiveError> {
        if let Some((known, name)) = self.known.get(path) {
            if kind != SidecarKind::BackingFile && *name == stored.path {
                return self.files[*known].clone().within(stored);
            }
            return Err(self.refused(kind, stored, from, path, "already belongs to this disk"));
        }
        let found = self.beside.find(kind, path, &[])?;
        if self.files[0].is(&found) {
            return Err(self.refused(kind, stored, from, path, "is the image itself"));
        }
        if self.files.iter().any(|file| file.is(&found)) {
            return Err(self.refused(kind, stored, from, path, "already belongs to this disk"));
        }
        if let Some(mistaken) = wrong_choice(&found) {
            return self.keep(found, path, stored, Some(mistaken));
        }
        let named = match (&stored.parts, &from.file, &found.file) {
            _ if looked => Named::Nothing,
            (Some(parts), Some(from), Some(file)) => {
                let folder = from.path().parent().unwrap_or(Path::new(""));
                named_file(folder, parts, file.key())
            }
            _ => Named::Unknown,
        };
        let (who, what) = (from.title("The image"), kind.label());
        let (wanted, shown) = (&stored.path, path.join("/"));
        match named {
            Named::Same => {}
            Named::Other => return Err(self.refused(kind, stored, from, path, "is another one")),
            Named::Nothing => self.notes.push((
                kind,
                format!(
                    "{who} names “{wanted}” as its {what}, where no file is. ArcForge used “{shown}” from the folder of the image."
                ),
            )),
            Named::Unknown => self.notes.push((
                kind,
                format!(
                    "{who} names “{wanted}” as its {what}. ArcForge does not look there and used “{shown}” from the folder of the image."
                ),
            )),
        }
        let mistaken = self.refused(
            kind,
            stored,
            from,
            path,
            "is another one: it has another identifier or another format",
        );
        self.keep(found, path, stored, Some(mistaken))
    }

    fn keep(
        &mut self,
        found: Neighbor,
        path: &[String],
        stored: &Stored,
        mistaken: Option<ArchiveError>,
    ) -> Result<Part, ArchiveError> {
        self.known
            .insert(path.to_vec(), (self.files.len(), stored.path.clone()));
        self.add(found, Some(path), mistaken.map(Box::new))?
            .within(stored)
    }

    /// The file at `path` is not the one that `from` names. The user can
    /// choose the right one.
    fn refused(
        &self,
        kind: SidecarKind,
        stored: &Stored,
        from: &Part,
        path: &[String],
        what: &str,
    ) -> ArchiveError {
        let mut name = path.join("/");
        // Another image of the chain can have used up the plain name.
        if self.beside.is_chosen(&name) {
            name.clone_from(&stored.path);
        }
        ArchiveError::SidecarDenied {
            kind: kind.label(),
            reason: format!(
                "{} names “{}”, and the file with this name beside the image {what}",
                from.title("the image"),
                stored.path
            ),
            selectable: self.beside.asks() && !self.beside.is_chosen(&name),
            native: Box::new(name.clone().into()),
            reference: name,
        }
    }

    /// Say which files were used for other paths.
    fn note(&self, ix: &mut Index<'_>) {
        let of_disk = |kind: &SidecarKind| *kind == SidecarKind::Extent;
        let extents = self.notes.iter().filter(|(kind, _)| of_disk(kind)).count();
        let mut first = true;
        for (kind, text) in &self.notes {
            let mut text = text.clone();
            if of_disk(kind) {
                if !std::mem::take(&mut first) {
                    continue;
                }
                match extents - 1 {
                    0 => {}
                    1 => text.push_str(" The same is true of 1 more part of the disk."),
                    more => text.push_str(&format!(
                        " The same is true of {more} more parts of the disk."
                    )),
                }
            }
            ix.note(text);
        }
    }

    fn layer(
        &mut self,
        ix: &mut Index<'_>,
        file: &Part,
        format: &'static str,
        id: Option<u32>,
    ) -> Result<(Layer, Option<Parent>), ArchiveError> {
        match format {
            QCOW | QCOW2 => self.qcow(ix, file),
            VMDK => self.vmdk(ix, file, id),
            _ => {
                let file = file.span;
                Ok((Layer::Plain { file, format }, None))
            }
        }
    }

    fn qcow(
        &mut self,
        ix: &mut Index<'_>,
        file: &Part,
    ) -> Result<(Layer, Option<Parent>), ArchiveError> {
        let whole = Span::whole(file.span.len);
        let head = ix.read_other(&file.source, whole.part(0, 512.min(whole.len))?)?;
        let length = qcow::Header::length(&head)?.min(whole.len);
        let head = ix.read_other(&file.source, whole.part(0, length)?)?;
        let mut header = qcow::Header::read(&head)?;
        let data = match header.data.take() {
            None => None,
            Some(name) => {
                let data = self.find(ix, SidecarKind::Data, &Stored::read(&name, None)?, file)?;
                self.data = self.data.take().or(data.name);
                Some(data.span)
            }
        };
        let parent = header.backing.take().map(|reference| (reference, None));
        let layer = Layer::Qcow {
            file: file.span,
            header: Box::new(header),
            data,
        };
        Ok((layer, parent))
    }

    fn vmdk(
        &mut self,
        ix: &mut Index<'_>,
        file: &Part,
        id: Option<u32>,
    ) -> Result<(Layer, Option<Parent>), ArchiveError> {
        let whole = Span::whole(file.span.len);
        let head = ix.read_other(&file.source, whole.part(0, 512.min(whole.len))?)?;
        let alone = vmdk::is_descriptor(&head);
        let area = if alone {
            whole
        } else {
            let sparse = vmdk::Sparse::read(&head)?;
            if sparse.unclean {
                ix.note(
                    "The VMDK disk was not closed cleanly. The last changes to it can be missing."
                        .into(),
                );
            }
            let (at, len) = sparse.descriptor.ok_or_else(part_of_split)?;
            whole
                .part(at, len)
                .map_err(|_| bad("invalid VMDK descriptor region"))?
        };
        if area.len > vmdk::MAX_DESCRIPTOR {
            return Err(ArchiveError::Unsupported(
                "The VMDK descriptor exceeds 1 MiB.".into(),
            ));
        }
        let text = ix.read_other(&file.source, area)?;
        if text.first().is_none_or(|first| *first == 0) {
            return Err(part_of_split());
        }
        let descriptor = vmdk::Descriptor::parse(&text)?;
        if id.is_some_and(|id| id != descriptor.id) {
            return Err(match &file.mistaken {
                Some(mistaken) => (**mistaken).clone(),
                None => {
                    bad("the parent of the VMDK disk was changed after the disk was made from it")
                }
            });
        }
        if vmdk::is_device(&descriptor.form) {
            return Err(ArchiveError::Unsupported(
                "This VMDK stands for a physical disk. It has no data of its own.".into(),
            ));
        }
        let mut files = Vec::with_capacity(descriptor.extents.len());
        for (n, extent) in descriptor.extents.iter().enumerate() {
            files.push(match extent.kind {
                vmdk::Kind::Zero => None,
                // The name inside a file can be older than the name of the
                // file.
                _ if n == 0 && !alone => Some(file.span),
                _ => {
                    self.extents += 1;
                    let stored = Stored::read(&extent.name, None)?;
                    Some(self.find(ix, SidecarKind::Extent, &stored, file)?.span)
                }
            });
        }
        let parent = descriptor.parent.clone().map(|(id, name)| {
            let format = Some(VMDK.to_owned());
            (Reference { name, format }, Some(id))
        });
        Ok((Layer::Vmdk { descriptor, files }, parent))
    }

    /// Open the disk that `from` is based on.
    fn parent(
        &mut self,
        ix: &mut Index<'_>,
        reference: &Reference,
        from: &Part,
    ) -> Result<(Part, &'static str), ArchiveError> {
        let stored = Stored::read(&reference.name, reference.format.as_deref())?;
        let file = self.find(ix, SidecarKind::BackingFile, &stored, from)?;
        let shown = file.name.clone().unwrap_or_default();
        let format = match stored.format.as_deref() {
            Some("raw") => RAW,
            Some(name) => {
                let name = if name == "vpc" { VHD } else { name };
                let format = [QCOW2, QCOW, VMDK, VDI, VHD, VHDX]
                    .into_iter()
                    .find(|known| *known == name)
                    .ok_or_else(|| match name {
                        "luks" => encrypted_base(&shown),
                        _ => not_a_base(&shown, name),
                    })?;
                let found = detected(ix, &file)?;
                if found != format && found != RAW {
                    return Err(match file.mistaken {
                        Some(mistaken) => *mistaken,
                        None => ArchiveError::Unsupported(format!(
                            "The image is based on “{shown}” as a disk of the format {}, and that file is a disk of the format {}.",
                            format.to_uppercase(),
                            found.to_uppercase()
                        )),
                    });
                }
                format
            }
            None => detected(ix, &file)?,
        };
        self.disks.push(shown);
        Ok((file, format))
    }

    fn facts(&self, ix: &mut Index<'_>) {
        if !self.disks.is_empty() {
            ix.fact("Based on", self.disks.join(", "));
        }
        if self.extents != 0 {
            ix.fact("Extent files", self.extents.to_string());
        }
        if let Some(name) = &self.data {
            ix.fact("Data file", name.clone());
        }
    }
}

/// An extent has no descriptor, or only the room for one.
fn part_of_split() -> ArchiveError {
    ArchiveError::Unsupported(
        "This file is one part of a split VMware disk. Open the small .vmdk file that lists the parts."
            .into(),
    )
}

fn repeated(name: &str) -> ArchiveError {
    bad(&format!(
        "the image is based on “{name}”, which leads back to a file that was already read"
    ))
}

/// What to say when the file that the user chose turns out to be another one.
fn wrong_choice(found: &Neighbor) -> Option<ArchiveError> {
    found
        .file
        .as_ref()?
        .refused_choice("is another one: it has another identifier or another format")
}

fn encrypted_base(name: &str) -> ArchiveError {
    ArchiveError::Unsupported(format!(
        "The image is based on “{name}”, a disk that is encrypted with LUKS. ArcForge does not decrypt virtual disks."
    ))
}

fn not_a_base(name: &str, format: &str) -> ArchiveError {
    ArchiveError::Unsupported(format!(
        "The image is based on “{name}”, a disk of the format {format}, which ArcForge does not read."
    ))
}

/// Disks of other programs, which are no raw data.
const FOREIGN: [(&[u8], &str); 5] = [
    (b"QED\0", "QED"),
    (b"WithoutFreeSpace", "Parallels"),
    (b"WithouFreSpacExt", "Parallels"),
    (b"Bochs Virtual HD Image", "Bochs"),
    (b"#!/bin/sh\n#V2.0 Format\n", "cloop"),
];

/// The format of a disk by its content.
fn detected(ix: &mut Index<'_>, file: &Part) -> Result<&'static str, ArchiveError> {
    let whole = Span::whole(file.span.len);
    let head = ix.read_other(&file.source, whole.part(0, 512.min(whole.len))?)?;
    let name = file.name.as_deref().unwrap_or_default();
    if head.starts_with(b"LUKS\xba\xbe") {
        return Err(encrypted_base(name));
    }
    if let Some((_, format)) = FOREIGN.iter().find(|(start, _)| head.starts_with(start)) {
        return Err(not_a_base(name, format));
    }
    if let Some(format) = signature(&head).filter(|format| super::is_virtual(format)) {
        return Ok(format);
    }
    if let Some(at) = whole.len.checked_sub(512) {
        let tail = ix.read_other(&file.source, whole.part(at, 512)?)?;
        if tail.starts_with(b"conectix") {
            return Ok(VHD);
        }
        if tail.starts_with(b"koly") {
            return Err(not_a_base(name, "DMG"));
        }
    }
    Ok(RAW)
}
