//! The entries of a WIM: one image as the files it holds, several as one
//! folder each, and what Info says about every file.
//!
//! Entry IDs follow the folders. Where data is in solid resources, files come
//! after all folders in the order of their data, so a read in ID order decodes
//! each part of the solid data once.

use std::collections::HashMap;
use std::fmt::Write as _;

use super::super::container::EntryChecksum;
use super::super::{
    ArchiveEntry, ArchiveError, CancellationToken, EntryFacts, EntryId, EntryKind, EntryLink,
    FormatDetail, ModifiedTime, NameProvenance, NameResolution, NameState, OpenPhase, OpenProgress,
    OpenProgressSink,
};
use super::blobs::{NO_HASH, Sha1Hash};
use super::metadata::{Dentry, ENCRYPTED, JUNCTION_TAG, Metadata, SYMLINK_TAG};
use super::resource::Decoding;
use super::set::{Place, WimSet, hex};

/// The longest path of an entry, as for files in a disk image.
const MAX_PATH_BYTES: usize = 4095;
/// Windows keeps at most this much data in a reparse point.
const MAX_REPARSE_BYTES: u64 = 16 * 1024;

/// An image's number, name and time, and its metadata or why it cannot be
/// read.
pub(super) type ReadImage = (u32, String, Option<u64>, Result<Metadata, String>);

/// One image of the file.
#[derive(Debug)]
pub(super) struct Image {
    /// Its number, from 1.
    pub number: u32,
    /// Its name in the XML, which can be empty.
    pub name: String,
    /// The folder that stands for it, when the file has several.
    pub folder: Option<String>,
    pub modified: Option<u64>,
    /// Its files, or why they cannot be listed.
    pub metadata: Result<Metadata, String>,
}

/// What an entry of the list stands for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Node {
    pub image: u32,
    /// The directory entry in the image's metadata, 0 for its root.
    pub dentry: u32,
}

/// The images and the entries made of them.
#[derive(Debug)]
pub(super) struct Listing {
    pub images: Vec<Image>,
    pub nodes: Vec<Node>,
    /// How many directory entries share each file that has several.
    links: HashMap<(u32, u64), u32>,
}

/// The target of a symbolic link or junction.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::archive) struct Target {
    /// With `/` between components.
    pub text: String,
    /// As Windows shows it.
    pub shown: String,
}

/// The target in `data`, the reparse data of a link with `tag`.
pub(in crate::archive) fn link_target(tag: u32, data: &[u8]) -> Option<Target> {
    let field = |at: usize| {
        Some(usize::from(u16::from_le_bytes(
            *data.get(at..)?.first_chunk()?,
        )))
    };
    // A symbolic link has flags between the name offsets and the names.
    let names = match tag {
        SYMLINK_TAG => 12,
        JUNCTION_TAG => 8,
        _ => return None,
    };
    let text = |offset: usize, length: usize| -> Option<String> {
        let start = names + offset;
        let bytes = data.get(start..start.checked_add(length)?)?;
        let units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|unit| u16::from_le_bytes(*unit))
            .collect();
        String::from_utf16(&units).ok()
    };
    let substitute = text(field(0)?, field(2)?)?;
    let print = text(field(4)?, field(6)?).unwrap_or_default();
    let plain = substitute.strip_prefix(r"\??\").unwrap_or(&substitute);
    if plain.is_empty() {
        return None;
    }
    Some(Target {
        text: plain.replace('\\', "/"),
        shown: if print.is_empty() {
            plain.to_owned()
        } else {
            print
        },
    })
}

/// The folder for image `number`, called `name`: a name every system accepts.
fn image_folder(number: u32, name: &str) -> String {
    /// Long enough for the names Windows editions have.
    const MOST: usize = 80;
    let name: String = name
        .chars()
        .map(|character| match character {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            character if character.is_control() => '_',
            character => character,
        })
        .take(MOST)
        .collect();
    let name = name.trim().trim_end_matches(['.', ' ']);
    if name.is_empty() {
        format!("Image {number}")
    } else {
        format!("Image {number} - {name}")
    }
}

/// A name as text. Units that are no Unicode text are spelled as the bytes of
/// their UTF-8-like encoding, and the name is not valid.
pub(super) fn component(units: &[u16]) -> (String, bool) {
    let mut text = String::with_capacity(units.len());
    let mut valid = true;
    for character in char::decode_utf16(units.iter().copied()) {
        match character {
            Ok(character) => text.push(character),
            Err(error) => {
                valid = false;
                let unit = u32::from(error.unpaired_surrogate());
                for byte in [
                    0xe0 | unit >> 12,
                    0x80 | unit >> 6 & 0x3f,
                    0x80 | unit & 0x3f,
                ] {
                    let _ = write!(text, "\\x{byte:02x}");
                }
            }
        }
    }
    (text, valid)
}

fn units_hex(units: &[u16]) -> String {
    let bytes: Vec<u8> = units.iter().flat_map(|unit| unit.to_le_bytes()).collect();
    hex(&bytes)
}

/// Seconds since 1970 of a FILETIME, which 0 leaves unset.
pub(super) fn unix_seconds(time: u64) -> Option<i64> {
    (time != 0).then(|| (time / 10_000_000) as i64 - 11_644_473_600)
}

fn time_text(time: u64) -> Option<String> {
    let seconds = unix_seconds(time)?;
    Some(
        jiff::Timestamp::from_second(seconds)
            .ok()?
            .strftime("%Y-%m-%d %H:%M:%S")
            .to_string(),
    )
}

/// The names of file attributes.
pub(in crate::archive) fn attribute_names(attributes: u32) -> String {
    const NAMES: [(u32, &str); 17] = [
        (0x1, "Read-only"),
        (0x2, "Hidden"),
        (0x4, "System"),
        (0x10, "Folder"),
        (0x20, "Archive"),
        (0x40, "Device"),
        (0x80, "Normal"),
        (0x100, "Temporary"),
        (0x200, "Sparse"),
        (0x400, "Reparse point"),
        (0x800, "Compressed"),
        (0x1000, "Offline"),
        (0x2000, "Not indexed"),
        (0x4000, "Encrypted"),
        (0x8000, "Integrity stream"),
        (0x2_0000, "No scrub"),
        (0x10_0000, "Unpinned"),
    ];
    let names: Vec<&str> = NAMES
        .into_iter()
        .filter(|(bit, _)| attributes & bit != 0)
        .map(|(_, name)| name)
        .collect();
    let known = NAMES.iter().fold(0, |all, (bit, _)| all | bit);
    let mut text = if names.is_empty() {
        "None".to_owned()
    } else {
        names.join(", ")
    };
    if attributes & !known != 0 {
        let _ = write!(text, " ({:#x})", attributes);
    }
    text
}

/// A security identifier as text, from the start of `bytes`.
fn sid(bytes: &[u8]) -> Option<String> {
    let count = usize::from(*bytes.get(1)?);
    let parts = bytes.get(8..8 + 4 * count)?;
    let authority = bytes[2..8]
        .iter()
        .fold(0_u64, |value, byte| value << 8 | u64::from(*byte));
    let mut text = format!("S-{}-{authority}", bytes[0]);
    for part in parts.as_chunks::<4>().0 {
        let _ = write!(text, "-{}", u32::from_le_bytes(*part));
    }
    Some(text)
}

/// What a self-relative security descriptor says, in short: the owner, the
/// group and how many access rules it has.
fn security_text(descriptor: &[u8]) -> String {
    let field = |at: usize| {
        descriptor.get(at..at + 4).map_or(0, |field| {
            u32::from_le_bytes(field.try_into().expect("four bytes")) as usize
        })
    };
    let named = |at: usize| {
        (at != 0)
            .then(|| descriptor.get(at..).and_then(sid))
            .flatten()
            .unwrap_or_else(|| "not given".into())
    };
    let rules = |at: usize| {
        (at != 0)
            .then(|| descriptor.get(at + 4..at + 6))
            .flatten()
            .map_or(0, |count| u16::from_le_bytes([count[0], count[1]]))
    };
    format!(
        "owner {}, group {}, {} access rules",
        named(field(4)),
        named(field(8)),
        rules(field(16))
    )
}

impl Listing {
    pub(super) fn node(&self, id: EntryId) -> Result<Node, ArchiveError> {
        usize::try_from(id)
            .ok()
            .and_then(|index| self.nodes.get(index))
            .copied()
            .ok_or(ArchiveError::EntryNotFound(id))
    }

    /// The data that the files and their alternate data streams name.
    pub(super) fn data(&self) -> impl Iterator<Item = Sha1Hash> + '_ {
        self.images
            .iter()
            .filter_map(|image| image.metadata.as_ref().ok())
            .flat_map(|metadata| &metadata.entries)
            .flat_map(|entry| {
                let streams = entry.named_streams().map(|stream| stream.hash);
                entry.data().into_iter().chain(streams)
            })
            .filter(|hash| *hash != NO_HASH)
    }

    pub(super) fn image(&self, node: Node) -> &Image {
        &self.images[node.image as usize]
    }

    /// The directory entry of `node`, which an image that cannot be listed
    /// does not have.
    pub(super) fn dentry(&self, node: Node) -> Option<&Dentry> {
        self.image(node)
            .metadata
            .as_ref()
            .ok()?
            .entries
            .get(node.dentry as usize)
    }

    /// The entries of `images`, with the targets of links that can be read
    /// without decoding solid data.
    pub(super) fn new(
        images: Vec<ReadImage>,
        set: &WimSet,
        decoding: &mut Decoding<'_>,
        (cancel, progress): (&CancellationToken, &OpenProgressSink),
    ) -> Result<(Self, Vec<ArchiveEntry>), ArchiveError> {
        let several = images.len() > 1;
        let images: Vec<Image> = images
            .into_iter()
            .map(|(number, name, modified, metadata)| Image {
                number,
                folder: several.then(|| image_folder(number, &name)),
                name,
                modified,
                metadata,
            })
            .collect();
        let nodes = nodes(&images, set);
        let mut listing = Self {
            images,
            nodes,
            links: HashMap::new(),
        };
        for (image, node) in listing.images.iter().enumerate() {
            for dentry in node.metadata.iter().flat_map(|data| &data.entries) {
                if dentry.links != 0 && !dentry.is_directory() {
                    *listing
                        .links
                        .entry((image as u32, dentry.links))
                        .or_default() += 1;
                }
            }
        }
        listing.links.retain(|_, count| *count > 1);
        let entries = listing.entries(set, decoding, cancel, progress)?;
        Ok((listing, entries))
    }

    fn entries(
        &self,
        set: &WimSet,
        decoding: &mut Decoding<'_>,
        cancel: &CancellationToken,
        progress: &OpenProgressSink,
    ) -> Result<Vec<ArchiveEntry>, ArchiveError> {
        let total = self.nodes.len() as u64;
        let mut entries: Vec<ArchiveEntry> = Vec::with_capacity(self.nodes.len());
        // Where each folder is in the list, to continue its path.
        let mut places: Vec<Vec<u32>> = self
            .images
            .iter()
            .map(|image| {
                vec![u32::MAX; image.metadata.as_ref().map_or(1, |data| data.entries.len())]
            })
            .collect();
        // The first entry of each file that has several, and the hash of its
        // data.
        let mut first: HashMap<(u32, u64), (EntryId, Option<Sha1Hash>)> = HashMap::new();
        for (index, node) in self.nodes.iter().enumerate() {
            if index % 1024 == 0 {
                cancel.check()?;
                progress.report(OpenProgress::entries(
                    OpenPhase::Listing,
                    index as u64,
                    Some(total),
                ));
            }
            let id = index as EntryId;
            let parent = self.dentry(*node).and_then(|dentry| {
                let place = places[node.image as usize][dentry.parent];
                (node.dentry != 0)
                    .then(|| entries.get(place as usize))
                    .flatten()
            });
            let parent = parent.map(|entry| (entry.name.display.clone(), entry.name.state));
            let mut entry = self.entry(*node, id, parent, set, decoding)?;
            if let Some(dentry) = self.dentry(*node) {
                if dentry.is_directory() {
                    places[node.image as usize][node.dentry as usize] = index as u32;
                } else if dentry.links != 0
                    && entry.kind == EntryKind::File
                    && self.links.contains_key(&(node.image, dentry.links))
                {
                    let hash = dentry.data();
                    match first.get(&(node.image, dentry.links)) {
                        Some((source, same)) if *same == hash => {
                            entry.link = Some(EntryLink::HardLink { source: *source });
                        }
                        Some((source, _)) => entry.warnings.push(format!(
                            "The image says this is the same file as entry {source}, and their data is different: it is read as a file of its own."
                        )),
                        None => {
                            first.insert((node.image, dentry.links), (id, hash));
                        }
                    }
                }
            }
            entries.push(entry);
        }
        self.mark_repeated_names(&mut entries);
        cancel.check()?;
        progress.finish(OpenProgress::entries(
            OpenPhase::Listing,
            total,
            Some(total),
        ));
        Ok(entries)
    }

    /// Warn about names that occur twice in one folder, which Windows cannot
    /// make.
    fn mark_repeated_names(&self, entries: &mut [ArchiveEntry]) {
        let mut seen: HashMap<(u32, usize, &[u16]), EntryId> = HashMap::new();
        for (index, node) in self.nodes.iter().enumerate() {
            let Some(dentry) = self.dentry(*node).filter(|_| node.dentry != 0) else {
                continue;
            };
            match seen.get(&(node.image, dentry.parent, &*dentry.name)) {
                Some(earlier) => entries[index].warnings.push(format!(
                    "The name also occurs at entry {earlier}. Neither replaces the other: extracting both to one folder gives one of them a new name."
                )),
                None => {
                    seen.insert((node.image, dentry.parent, &dentry.name), index as EntryId);
                }
            }
        }
    }

    fn entry(
        &self,
        node: Node,
        id: EntryId,
        parent: Option<(String, NameState)>,
        set: &WimSet,
        decoding: &mut Decoding<'_>,
    ) -> Result<ArchiveEntry, ArchiveError> {
        let image = self.image(node);
        let dentry = self.dentry(node);
        let mut warnings = Vec::new();
        let (display, valid, raw) = match (node.dentry, dentry) {
            (0, _) => (
                image.folder.clone().unwrap_or_default(),
                true,
                String::new(),
            ),
            (_, Some(dentry)) => {
                let (name, valid) = component(&dentry.name);
                (name, valid, units_hex(&dentry.name))
            }
            (_, None) => unreachable!("only an image's folder has no directory entry"),
        };
        let (display, state) = match parent {
            Some((parent, state)) => (format!("{parent}{display}"), state),
            None => (display, NameState::Resolved),
        };
        let state = if valid { state } else { NameState::Invalid };
        if display.len() > MAX_PATH_BYTES {
            return Err(ArchiveError::Unsupported(format!(
                "an image has a path longer than {MAX_PATH_BYTES} bytes"
            )));
        }
        let mut entry = ArchiveEntry {
            id,
            name: NameResolution {
                display,
                encoding: None,
                provenance: if state == NameState::Invalid {
                    NameProvenance::EscapedBytes
                } else {
                    NameProvenance::SourceName
                },
                state,
                diagnostics: if valid {
                    Vec::new()
                } else {
                    vec!["The stored name is not valid UTF-16 text.".into()]
                },
                candidates: Vec::new(),
                selected_candidate: None,
            },
            raw_local_name_hex: raw.clone(),
            raw_name_hex: raw,
            raw_extra_hex: String::new(),
            raw_comment_hex: String::new(),
            raw_local_extra_hex: String::new(),
            flags: 0,
            local_flags: 0,
            compressed_size: 0,
            size: 0,
            compression_method: 0,
            crc32: 0,
            kind: EntryKind::Directory,
            unix_mode: None,
            posix_permissions: None,
            is_directory: true,
            encrypted: false,
            local_header_offset: dentry.map_or(0, |dentry| dentry.at),
            modified: None,
            modified_time: ModifiedTime::default(),
            warnings: Vec::new(),
            container: EntryFacts::default(),
            link: None,
        };
        if let Err(problem) = &image.metadata {
            warnings.push(format!("The image cannot be read: {problem}."));
        }
        let time = dentry.map(|dentry| dentry.written).or(image.modified);
        if let Some(time) = time {
            entry.modified = time_text(time);
            entry.modified_time.utc_seconds = unix_seconds(time);
        }
        if let Some(dentry) = dentry {
            self.describe(&mut entry, dentry, set, decoding, &mut warnings)?;
        }
        if entry.is_directory {
            entry.name.display.push('/');
        }
        entry.warnings = warnings;
        Ok(entry)
    }

    /// Set what depends on the kind of the directory entry: its data, a link's
    /// target, and what extraction leaves out.
    fn describe(
        &self,
        entry: &mut ArchiveEntry,
        dentry: &Dentry,
        set: &WimSet,
        decoding: &mut Decoding<'_>,
        warnings: &mut Vec<String>,
    ) -> Result<(), ArchiveError> {
        let blob = dentry.data().map(|hash| (hash, set.find(&hash)));
        let found = blob
            .and_then(|(_, index)| index)
            .map(|index| &set.blobs[index]);
        if let Some((hash, None)) = blob {
            warnings.push(format!("The file cannot be read: {}.", missing(set, &hash)));
        }
        if dentry.is_directory() && !dentry.is_link() {
            if let Some(tag) = dentry.reparse {
                warnings.push(format!(
                    "The folder has a reparse point of type {tag:#010x}. Extraction makes a plain folder."
                ));
            }
        } else {
            entry.is_directory = false;
            entry.kind = EntryKind::File;
            entry.size = found.map_or(0, |blob| blob.size);
            entry.container = EntryFacts {
                size: match blob {
                    None => Some(0),
                    Some(_) => found.map(|blob| blob.size),
                },
                packed_size: match blob {
                    None => Some(0),
                    Some(_) => found.and_then(|blob| set.stored(blob)),
                },
                checksums: blob
                    .map(|(hash, _)| EntryChecksum::sha1(&hash))
                    .into_iter()
                    .collect(),
                codec: match blob {
                    None => Some("stored".into()),
                    Some(_) => found.map(|blob| set.codec(blob).id().to_owned()),
                },
            };
            entry.compressed_size = entry.container.packed_size.unwrap_or(0);
        }
        match dentry.reparse {
            Some(tag @ (SYMLINK_TAG | JUNCTION_TAG)) => {
                entry.kind = EntryKind::Symlink;
                // What a read of the link gives is its target as text, whose
                // size is known once the target is.
                entry.container.size = None;
                entry.container.packed_size = None;
                entry.compressed_size = 0;
                let mut target = None;
                if let Some(blob) = found
                    && matches!(blob.place, Place::Own { .. })
                    && blob.size <= MAX_REPARSE_BYTES
                {
                    let mut data = Vec::new();
                    let read = set.copy(decoding, blob, &mut |_| {}, &mut |bytes| {
                        data.extend_from_slice(bytes);
                        Ok(())
                    });
                    match read {
                        Ok(()) => target = link_target(tag, &data),
                        Err(ArchiveError::InvalidArchive(_) | ArchiveError::Unsupported(_)) => {}
                        Err(error) => return Err(error),
                    }
                }
                if let Some(target) = &target {
                    entry.size = target.text.len() as u64;
                    entry.container.size = Some(entry.size);
                    warnings.push(format!("Link to {}.", target.shown));
                }
                entry.link = Some(EntryLink::Symbolic {
                    target: target.map(|target| target.text),
                    directory: Some(dentry.is_directory()),
                    junction: tag == JUNCTION_TAG,
                });
            }
            Some(tag) if !entry.is_directory => {
                entry.kind = EntryKind::Special;
                warnings.push(format!(
                    "A reparse point of type {tag:#010x}, which only the system that made it can follow. Extraction leaves it out."
                ));
            }
            _ => {}
        }
        if dentry.attributes & ENCRYPTED != 0 && entry.kind == EntryKind::File {
            entry.kind = EntryKind::Special;
            warnings.push(
                "Encrypted by the Encrypting File System (EFS), whose key the image does not hold. Extraction leaves it out."
                    .into(),
            );
        }
        let streams = dentry.named_streams().count();
        if streams > 0 {
            warnings.push(format!(
                "{streams} alternate data {} left out by extraction.",
                if streams == 1 {
                    "stream is"
                } else {
                    "streams are"
                }
            ));
        }
        Ok(())
    }

    /// What Info shows for an entry.
    pub(super) fn details(&self, set: &WimSet, id: EntryId) -> Vec<FormatDetail> {
        let Ok(node) = self.node(id) else {
            return Vec::new();
        };
        let image = self.image(node);
        let mut details = vec![FormatDetail::new(
            "Image",
            if image.name.is_empty() {
                image.number.to_string()
            } else {
                format!("{}, {}", image.number, image.name)
            },
        )];
        let Some(dentry) = self.dentry(node) else {
            return details;
        };
        details.push(FormatDetail::new(
            "Attributes",
            attribute_names(dentry.attributes),
        ));
        if !dentry.short_name.is_empty() {
            details.push(FormatDetail::new(
                "Short name",
                String::from_utf16_lossy(&dentry.short_name),
            ));
        }
        for (label, time) in [
            ("Created", dentry.created),
            ("Accessed", dentry.accessed),
            ("Written", dentry.written),
        ] {
            if let Some(time) = time_text(time) {
                details.push(FormatDetail::new(label, format!("{time} UTC")));
            }
        }
        let descriptors = image
            .metadata
            .as_ref()
            .map(|data| &data.security[..])
            .unwrap_or_default();
        if let Some(index) = dentry.security {
            details.push(FormatDetail::new(
                "Security descriptor",
                match descriptors.get(index as usize) {
                    Some(descriptor) => format!("{index}: {}", security_text(descriptor)),
                    None => format!("{index}, which the image does not have"),
                },
            ));
        }
        if let Some(tag) = dentry.reparse {
            details.push(FormatDetail::new(
                "Reparse point",
                match tag {
                    SYMLINK_TAG => "Symbolic link".into(),
                    JUNCTION_TAG => "Junction".into(),
                    tag => format!("Type {tag:#010x}"),
                },
            ));
        }
        if let Some(count) = self.links.get(&(node.image, dentry.links)) {
            details.push(FormatDetail::new(
                "Hard links",
                format!("{count} names of this file in the image"),
            ));
        }
        let streams: Vec<String> = dentry
            .named_streams()
            .map(|stream| {
                let name = String::from_utf16_lossy(&stream.name);
                if stream.hash == NO_HASH {
                    return format!("{name}, 0 bytes");
                }
                match set.find(&stream.hash) {
                    Some(index) => format!("{name}, {} bytes", set.blobs[index].size),
                    None => format!("{name}, whose data is not in the file"),
                }
            })
            .collect();
        if !streams.is_empty() {
            details.push(FormatDetail::list("Alternate data streams", streams));
        }
        if let Some(hash) = dentry.data() {
            details.push(FormatDetail::new("SHA-1", hex(&hash)));
            if let Some(index) = set.find(&hash) {
                let blob = &set.blobs[index];
                details.push(FormatDetail::new("Stored", self.stored_text(set, blob)));
            }
        }
        details
    }

    fn stored_text(&self, set: &WimSet, blob: &super::set::Blob) -> String {
        let mut text = match blob.place {
            Place::Own { resource, .. } => {
                format!("{}, {} bytes", set.codec(blob).label(), resource.stored)
            }
            Place::Solid { offset, .. } => format!(
                "{}, with other files, at byte {offset} of their data",
                set.codec(blob).label()
            ),
        };
        if set.parts.len() > 1 {
            let _ = write!(text, ", in “{}”", set.parts[set.part_of(blob)].file.name());
        }
        if blob.references > 1 {
            let _ = write!(text, ", used {} times", blob.references);
        }
        text
    }
}

/// Why the data with `hash` cannot be found.
pub(super) fn missing(set: &WimSet, hash: &Sha1Hash) -> String {
    if set.is_partial() {
        format!(
            "its data is in another part of the split image, which is not open (SHA-1 {})",
            hex(hash)
        )
    } else {
        format!("its data is not in this file (SHA-1 {})", hex(hash))
    }
}

/// The order of the entries: the folders of each image before what they hold.
fn nodes(images: &[Image], set: &WimSet) -> Vec<Node> {
    let solid = !set.solids.is_empty();
    let mut nodes = Vec::new();
    let mut files = Vec::new();
    for (image, data) in images.iter().enumerate() {
        let image = image as u32;
        if data.folder.is_some() {
            nodes.push(Node { image, dentry: 0 });
        }
        let Ok(metadata) = &data.metadata else {
            continue;
        };
        for (dentry, entry) in metadata.entries.iter().enumerate().skip(1) {
            let node = Node {
                image,
                dentry: dentry as u32,
            };
            if solid && !entry.is_directory() {
                let order = entry
                    .data()
                    .and_then(|hash| set.find(&hash))
                    .map(|index| set.order(&set.blobs[index]));
                files.push((order, node));
            } else {
                nodes.push(node);
            }
        }
    }
    // Equal keys keep the order of the images and their folders.
    files.sort_by_key(|(order, _)| *order);
    nodes.extend(files.into_iter().map(|(_, node)| node));
    nodes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_folders_have_names_every_system_accepts() {
        assert_eq!(image_folder(1, ""), "Image 1");
        assert_eq!(
            image_folder(2, "Windows 11 Pro"),
            "Image 2 - Windows 11 Pro"
        );
        assert_eq!(image_folder(3, "a/b\\c:d?. "), "Image 3 - a_b_c_d_");
        assert_eq!(image_folder(4, "Черновики"), "Image 4 - Черновики");
        assert_eq!(image_folder(5, ".."), "Image 5");
        assert!(image_folder(6, &"x".repeat(500)).len() < 100);
    }

    #[test]
    fn a_name_that_is_not_text_is_escaped() {
        assert_eq!(
            component(&[0x61, 0xd800, 0x62]),
            ("a\\xed\\xa0\\x80b".into(), false)
        );
        assert_eq!(component(&[0xd83d, 0xde00]), ("😀".into(), true));
    }

    #[test]
    fn link_targets_are_read_from_reparse_data() {
        let data = |tag, substitute: &str, print: &str| {
            let bytes = |text: &str| -> Vec<u8> {
                text.encode_utf16().flat_map(u16::to_le_bytes).collect()
            };
            let (substitute, print) = (bytes(substitute), bytes(print));
            let mut data = Vec::new();
            for field in [0, substitute.len(), substitute.len(), print.len()] {
                data.extend_from_slice(&(field as u16).to_le_bytes());
            }
            if tag == SYMLINK_TAG {
                data.extend_from_slice(&1_u32.to_le_bytes());
            }
            data.extend(substitute);
            data.extend(print);
            data
        };
        let target = link_target(SYMLINK_TAG, &data(SYMLINK_TAG, r"..\a\b", r"..\a\b")).unwrap();
        assert_eq!(
            (target.text.as_str(), target.shown.as_str()),
            ("../a/b", r"..\a\b")
        );
        let target = link_target(JUNCTION_TAG, &data(JUNCTION_TAG, r"\??\C:\Docs", "")).unwrap();
        assert_eq!(
            (target.text.as_str(), target.shown.as_str()),
            ("C:/Docs", r"C:\Docs")
        );
        assert_eq!(link_target(SYMLINK_TAG, &[0, 0, 200, 0, 0, 0, 0, 0]), None);
        assert_eq!(link_target(SYMLINK_TAG, &[]), None);
        assert_eq!(link_target(1, &[0; 32]), None);
    }
}
