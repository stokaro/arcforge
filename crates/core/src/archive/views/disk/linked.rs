//! Virtual disks that can need other files: the image that an overlay was
//! made from, the extents of a split disk, and the data of an image that only
//! keeps tables. All of them are read as one source, one behind the other, so
//! a change to any of them ends the document, and one map leads to all bytes.
use super::super::index::{Index, Span, bad};
use super::image::{Guest, Mapping};
use super::{
    ArchiveError, QCOW, QCOW2, RAW, VDI, VHD, VHDX, VMDK, qcow, signature, vdi, vhd, vhdx, vmdk,
};
use crate::archive::source::{
    Beside, ReadSource, SetSource, SidecarAccess, SidecarKind, SidecarResolver,
};
use std::collections::HashMap;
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
    /// The folder of the file, below the one of the selected image.
    folder: Vec<String>,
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
    /// The files that were opened, by the path from the selected image.
    known: HashMap<Vec<String>, usize>,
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
        disks: Vec::new(),
        extents: 0,
        data: None,
    };
    let mut layers = Vec::new();
    let mut next = Some((set.add(Arc::clone(&selected), Vec::new())?, format, None));
    while let Some((file, format, id)) = next {
        if layers.len() == LEVELS {
            return Err(ArchiveError::Unsupported(format!(
                "ArcForge follows a disk image through {LEVELS} other images at most."
            )));
        }
        let (layer, parent) = set.layer(ix, &file, format, id)?;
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
    let mut joined = if layers.len() > 1 {
        SetSource::with_companions(&selected)?
    } else {
        SetSource::new(&selected)?
    };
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
            return guest.publish(ix);
        }
        ix.info.truncate(facts);
        below = Some(guest.map);
    }
    Ok(())
}

impl Layer {
    fn read(&self, ix: &mut Index<'_>, below: Option<&Mapping>) -> Result<Guest, ArchiveError> {
        match self {
            Self::Qcow { file, header, data } => qcow::read(ix, *file, header, *data, below),
            Self::Vmdk { descriptor, files } => {
                let mut disk = vmdk::Disk {
                    map: Mapping::new(),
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
        source: Arc<dyn ReadSource>,
        folder: Vec<String>,
    ) -> Result<Part, ArchiveError> {
        let part = Part {
            span: Span {
                at: self.length,
                len: source.len(),
            },
            source,
            folder,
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
        name: &str,
        from: &Part,
    ) -> Result<(Part, String), ArchiveError> {
        ix.check()?;
        let path = place(name, &from.folder)?;
        // QEMU stores the path of a data file from the folder that it ran in.
        let beside = [&from.folder[..], &path[path.len() - 1..]].concat();
        match self.find_at(kind, path.clone()) {
            Err(ArchiveError::MissingSidecar { .. }) if beside != path => {
                self.find_at(kind, beside)
            }
            found => found,
        }
    }

    fn find_at(
        &mut self,
        kind: SidecarKind,
        path: Vec<String>,
    ) -> Result<(Part, String), ArchiveError> {
        let shown = path.join("/");
        if let Some(known) = self.known.get(&path) {
            if kind == SidecarKind::BackingFile {
                return Err(repeated(&shown));
            }
            return Ok((self.files[*known].clone(), shown));
        }
        let source = self.beside.open(kind, &path)?;
        // The same file can have two names.
        let twice = self
            .files
            .iter()
            .any(|file| file.source.identity() == source.identity());
        if twice {
            return Err(repeated(&shown));
        }
        self.known.insert(path.clone(), self.files.len());
        let folder = path[..path.len() - 1].to_vec();
        Ok((self.add(source, folder)?, shown))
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
                let (data, shown) = self.find(ix, SidecarKind::Data, &name, file)?;
                self.data.get_or_insert(shown);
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
                ix.warnings.push(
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
            return Err(bad(
                "the parent of the VMDK disk was changed after the disk was made from it",
            ));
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
                    let (part, _) = self.find(ix, SidecarKind::Extent, &extent.name, file)?;
                    Some(part.span)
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
        let (file, shown) = self.find(ix, SidecarKind::BackingFile, &reference.name, from)?;
        let format = match reference.format.as_deref() {
            Some("raw") => RAW,
            Some("vpc") => VHD,
            Some(format) => [QCOW2, QCOW, VMDK, VDI, VHDX]
                .into_iter()
                .find(|known| *known == format)
                .ok_or_else(|| {
                    ArchiveError::Unsupported(format!(
                        "The image is based on “{shown}”, a disk of the format {format}, which ArcForge does not read."
                    ))
                })?,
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

/// The format of a disk that the image gives no format for.
fn detected(ix: &mut Index<'_>, file: &Part) -> Result<&'static str, ArchiveError> {
    let whole = Span::whole(file.span.len);
    let head = ix.read_other(&file.source, whole.part(0, 512.min(whole.len))?)?;
    if let Some(format) = signature(&head).filter(|format| super::is_virtual(format)) {
        return Ok(format);
    }
    if let Some(at) = whole.len.checked_sub(512)
        && ix
            .read_other(&file.source, whole.part(at, 512)?)?
            .starts_with(b"conectix")
    {
        return Ok(VHD);
    }
    Ok(RAW)
}

/// The path of a file from the folder of the selected image. A name with an
/// absolute path, or one that leaves the folder, comes from another computer:
/// the file is then looked for beside the image that names it.
fn place(name: &str, folder: &[String]) -> Result<Vec<String>, ArchiveError> {
    let unsupported = || {
        ArchiveError::Unsupported(format!(
            "The image is based on “{name}”, which is not a file name that ArcForge reads."
        ))
    };
    let stored;
    let path = if let Some(json) = name.strip_prefix("json:") {
        let value: serde_json::Value = serde_json::from_str(json).map_err(|_| unsupported())?;
        let file = [
            &value["file"]["filename"],
            &value["file.filename"],
            &value["filename"],
        ]
        .into_iter()
        .find_map(serde_json::Value::as_str);
        stored = file.ok_or_else(unsupported)?.to_owned();
        stored.as_str()
    } else {
        name.strip_prefix("file:").unwrap_or(name)
    };
    if path.contains("://") {
        return Err(unsupported());
    }
    let windows = path.contains('\\') && !path.contains('/');
    let mut parts: Vec<&str> = path
        .split(|c| c == '/' || windows && c == '\\')
        .filter(|part| !matches!(*part, "" | "."))
        .collect();
    let far = path.starts_with('/')
        || windows && path.starts_with('\\')
        || path.as_bytes().get(1) == Some(&b':')
        || parts.contains(&"..");
    if far {
        parts.drain(..parts.len().saturating_sub(1));
    }
    if parts.is_empty() || parts == [".."] {
        return Err(unsupported());
    }
    Ok(folder
        .iter()
        .cloned()
        .chain(parts.into_iter().map(String::from))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_leads_to_a_file_beside_or_below_the_image() {
        let folder = ["old".to_owned()];
        for (name, path) in [
            ("base.qcow2", "old/base.qcow2"),
            ("./base.qcow2", "old/base.qcow2"),
            ("more/base.qcow2", "old/more/base.qcow2"),
            ("/var/lib/images/base.qcow2", "old/base.qcow2"),
            ("../images/base.qcow2", "old/base.qcow2"),
            (r"C:\Disks\base.vmdk", "old/base.vmdk"),
            (r"Disks\base.vmdk", "old/Disks/base.vmdk"),
            ("file:base.img", "old/base.img"),
            (
                r#"json:{"driver":"raw","file":{"filename":"/x/base.img"}}"#,
                "old/base.img",
            ),
        ] {
            assert_eq!(place(name, &folder).unwrap().join("/"), path, "{name}");
        }
        for name in ["", "/", "..", "nbd://host/disk", "json:{}", "json:["] {
            assert!(place(name, &folder).is_err(), "{name}");
        }
    }
}
