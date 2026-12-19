//! The tree of one image while it is made or changed, and its metadata
//! resource.
//!
//! A file or folder of an image being changed is written from its own bytes,
//! so what ArcForge does not read, such as an object ID, stays. Only the place
//! of its list, its name and, for a replaced file, its time and hash are set.

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::SystemTime;

use super::super::ArchiveError;
use super::blobs::{NO_HASH, Sha1Hash};
use super::header::{u32_at, u64_at};
use super::listing::component;
use super::metadata::{
    ARCHIVE, DIRECTORY, Dentry, ENTRY_FIXED, Metadata, STREAM_FIXED, align8, security_data,
};
use super::write::mismatch;
use super::xml::Totals;

/// The longest name Windows gives a file, in UTF-16 code units.
const MAX_NAME_UNITS: usize = 255;

/// Where a file or folder of the tree comes from.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Origin {
    /// This entry of the image's metadata.
    Kept(usize),
    /// Made by this change.
    New { directory: bool },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Item {
    pub origin: Origin,
    pub parent: usize,
    pub children: Vec<usize>,
    /// UTF-16 code units; empty for the root.
    pub name: Box<[u16]>,
    /// The name is another than the image's metadata has.
    pub renamed: bool,
    /// The data and modification time that replace the ones of a kept file,
    /// or the ones of a new file or folder.
    pub written: Option<Written>,
}

/// What a file or folder from disk gives an image.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Written {
    pub hash: Sha1Hash,
    /// A FILETIME.
    pub time: u64,
}

/// The files and folders of one image. Item 0 is the root.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Tree {
    pub items: Vec<Item>,
}

/// A FILETIME, in 100 ns steps since 1601. Times before it read as 0, which
/// WIM takes for no time.
pub(super) fn filetime(time: SystemTime) -> u64 {
    const TO_1970: u64 = 11_644_473_600 * 10_000_000;
    let steps = |duration: std::time::Duration| {
        u64::try_from(duration.as_nanos() / 100).unwrap_or(u64::MAX - TO_1970)
    };
    match time.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(after) => TO_1970.saturating_add(steps(after)),
        Err(before) => TO_1970.saturating_sub(steps(before.duration())),
    }
}

/// `name` as a WIM stores it, or why it cannot.
pub(super) fn stored_name(name: &str) -> Result<Box<[u16]>, ArchiveError> {
    let units: Box<[u16]> = name.encode_utf16().collect();
    let refused = |reason: &str| {
        Err(ArchiveError::Unsupported(format!(
            "“{name}” cannot be a name in a WIM: {reason}"
        )))
    };
    if units.is_empty() || matches!(name, "." | "..") {
        return refused("it names no file");
    }
    if let Some(character) = name
        .chars()
        .find(|c| matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || *c < ' ')
    {
        return refused(&format!(
            "Windows does not allow the character {character:?}"
        ));
    }
    if name.ends_with(['.', ' ']) {
        return refused("Windows does not allow a period or a space at its end");
    }
    if units.len() > MAX_NAME_UNITS {
        return refused("it is longer than 255 characters");
    }
    Ok(units)
}

impl Tree {
    /// A tree with a root only.
    pub(super) fn empty(time: u64) -> Self {
        Self {
            items: vec![Item {
                origin: Origin::New { directory: true },
                parent: 0,
                children: Vec::new(),
                name: Box::default(),
                renamed: false,
                written: Some(Written {
                    hash: NO_HASH,
                    time,
                }),
            }],
        }
    }

    /// The tree of `metadata`, with item numbers equal to its entries'.
    pub(super) fn of(metadata: &Metadata) -> Self {
        let mut items: Vec<Item> = metadata
            .entries
            .iter()
            .enumerate()
            .map(|(index, entry)| Item {
                origin: Origin::Kept(index),
                parent: entry.parent,
                children: Vec::new(),
                name: entry.name.clone(),
                renamed: false,
                written: None,
            })
            .collect();
        for index in 1..items.len() {
            let parent = items[index].parent;
            items[parent].children.push(index);
        }
        Self { items }
    }

    /// Add a file or folder to `parent`.
    pub(super) fn add(
        &mut self,
        parent: usize,
        name: Box<[u16]>,
        directory: bool,
        written: Written,
    ) -> usize {
        let index = self.items.len();
        self.items.push(Item {
            origin: Origin::New { directory },
            parent,
            children: Vec::new(),
            name,
            renamed: false,
            written: Some(written),
        });
        self.items[parent].children.push(index);
        index
    }

    /// Take items out of their folders. What they hold goes with them.
    pub(super) fn detach(&mut self, items: &HashSet<usize>) {
        let parents: HashSet<usize> = items.iter().map(|&item| self.items[item].parent).collect();
        for parent in parents {
            self.items[parent]
                .children
                .retain(|child| !items.contains(child));
        }
    }

    /// Put a detached item into `parent`.
    pub(super) fn attach(&mut self, index: usize, parent: usize) {
        self.items[index].parent = parent;
        self.items[parent].children.push(index);
    }

    /// The root and every item under it, folder by folder, each list as it is
    /// written.
    pub(super) fn walk(&self) -> Vec<usize> {
        let mut order = vec![0];
        let mut next = 0;
        while next < order.len() {
            order.extend_from_slice(&self.items[order[next]].children);
            next += 1;
        }
        order
    }

    /// Put the items of each changed folder in the order Windows lists them.
    pub(super) fn sort(&mut self, folders: impl IntoIterator<Item = usize>) {
        for folder in folders {
            let mut children = std::mem::take(&mut self.items[folder].children);
            children.sort_by_cached_key(|&child| {
                let name = &self.items[child].name;
                (upper(name), name.clone())
            });
            self.items[folder].children = children;
        }
    }

    /// The path of an item inside its image, as the list shows it.
    pub(super) fn path(&self, mut index: usize) -> String {
        let mut names = Vec::new();
        while index != 0 {
            names.push(component(&self.items[index].name).0);
            index = self.items[index].parent;
        }
        names.reverse();
        names.join("/")
    }
}

fn upper(name: &[u16]) -> Vec<u16> {
    char::decode_utf16(name.iter().copied())
        .flat_map(|unit| match unit {
            Ok(character) => {
                let mut upper = character.to_uppercase();
                // A character that becomes several has no upper case here.
                match (upper.next(), upper.next()) {
                    (Some(one), None) => one,
                    _ => character,
                }
                .encode_utf16(&mut [0; 2])
                .to_vec()
            }
            Err(error) => vec![error.unpaired_surrogate()],
        })
        .collect()
}

/// The image a tree is written for: its own metadata, or none for a new one.
pub(super) struct Base<'a> {
    pub metadata: &'a Metadata,
    /// The bytes it was read from.
    pub bytes: &'a [u8],
}

impl Tree {
    /// The folder the item is in the written image.
    pub(super) fn is_directory(&self, index: usize, base: Option<&Metadata>) -> bool {
        match (&self.items[index].origin, base) {
            (Origin::New { directory }, _) => *directory,
            (Origin::Kept(entry), Some(base)) => base.entries[*entry].is_directory(),
            (Origin::Kept(_), None) => false,
        }
    }

    /// The entry of the image's metadata an item is written from.
    fn kept<'m>(&self, index: usize, base: Option<&'m Metadata>) -> Option<&'m Dentry> {
        match (&self.items[index].origin, base) {
            (Origin::Kept(entry), Some(base)) => Some(&base.entries[*entry]),
            _ => None,
        }
    }

    /// Count the hashes the tree names, once for each place that names one,
    /// as the blob table counts them.
    pub(super) fn count(&self, base: Option<&Metadata>, uses: &mut HashMap<Sha1Hash, u64>) {
        for index in self.walk() {
            let kept = self.kept(index, base);
            let written = self.items[index].written;
            // A replaced file names its new data in place of the old.
            let mut old = written.and(kept.and_then(Dentry::data));
            for hash in kept.into_iter().flat_map(Dentry::references) {
                if old == Some(hash) {
                    old = None;
                } else {
                    *uses.entry(hash).or_default() += 1;
                }
            }
            if let Some(written) = written.filter(|written| written.hash != NO_HASH) {
                *uses.entry(written.hash).or_default() += 1;
            }
        }
    }

    /// Compare `read`, the metadata read back, with the tree it was written
    /// from. Returns each item with its entry in `read`.
    pub(super) fn check(
        &self,
        base: Option<&Metadata>,
        read: &Metadata,
    ) -> Result<Vec<(usize, usize)>, ArchiveError> {
        let found = Self::of(read);
        let (planned, found_order) = (self.walk(), found.walk());
        let differs = |index: usize, what: &str| {
            Err(mismatch(&format!("the {what} of “{}”", self.path(index))))
        };
        if planned.len() != found_order.len()
            || base.is_some_and(|base| base.security != read.security)
        {
            return Err(mismatch("the number of files or the security descriptors"));
        }
        let mut places = vec![0; found.items.len()];
        for (place, &entry) in found_order.iter().enumerate() {
            places[entry] = place;
        }
        let mut pairs = Vec::with_capacity(planned.len());
        for (&index, &entry) in planned.iter().zip(&found_order) {
            let item = &self.items[index];
            let entry_read = &read.entries[entry];
            let parent = planned[places[entry_read.parent]];
            if item.name != entry_read.name || item.parent != parent {
                return differs(index, "name or folder");
            }
            let expected = match self.kept(index, base) {
                Some(kept) => {
                    let mut expected = kept.clone();
                    if item.renamed {
                        expected.short_name = Box::default();
                    }
                    if let Some(written) = item.written {
                        expected.written = written.time;
                        expected.links = 0;
                        match main_stream(kept) {
                            Some(stream) => expected.streams[stream].hash = written.hash,
                            None => expected.hash = written.hash,
                        }
                    }
                    expected
                }
                None => {
                    let directory = matches!(item.origin, Origin::New { directory: true });
                    let written = item.written.unwrap_or(Written {
                        hash: NO_HASH,
                        time: 0,
                    });
                    Dentry {
                        at: 0,
                        parent: 0,
                        depth: 0,
                        name: Box::default(),
                        short_name: Box::default(),
                        attributes: if directory { DIRECTORY } else { ARCHIVE },
                        security: None,
                        created: written.time,
                        accessed: written.time,
                        written: written.time,
                        hash: written.hash,
                        reparse: None,
                        links: 0,
                        streams: Box::default(),
                    }
                }
            };
            let expected = Dentry {
                at: entry_read.at,
                parent: entry_read.parent,
                depth: entry_read.depth,
                name: entry_read.name.clone(),
                ..expected
            };
            if expected != *entry_read {
                return differs(index, "recorded attributes, times or data");
            }
            pairs.push((index, entry));
        }
        Ok(pairs)
    }

    /// The totals of the image, with the size of the data behind a hash. They
    /// follow DISM: the root is no folder here, and named streams and link
    /// targets are not in the bytes.
    pub(super) fn totals(
        &self,
        base: Option<&Metadata>,
        size: &dyn Fn(&Sha1Hash) -> u64,
    ) -> Totals {
        let mut totals = Totals::default();
        let mut linked: HashMap<u64, u64> = HashMap::new();
        for index in self.walk().into_iter().skip(1) {
            let item = &self.items[index];
            let kept = self.kept(index, base);
            let reparse = kept.is_some_and(|kept| kept.reparse.is_some());
            if self.is_directory(index, base) && !reparse {
                totals.folders += 1;
                continue;
            }
            totals.files += 1;
            if reparse {
                continue;
            }
            let bytes = match (item.written, kept) {
                (Some(written), _) => size(&written.hash),
                (None, Some(kept)) => kept.data().map_or(0, |hash| size(&hash)),
                (None, None) => 0,
            };
            totals.bytes += bytes;
            // A replaced file is no link of the others any more.
            let group = kept.map_or(0, |kept| kept.links);
            if group != 0
                && item.written.is_none()
                && let Some(earlier) = linked.insert(group, bytes)
            {
                totals.linked += earlier;
            }
        }
        totals
    }

    /// The metadata resource of the tree.
    pub(super) fn metadata(&self, base: Option<&Base<'_>>) -> Result<Vec<u8>, ArchiveError> {
        let mut bytes = match base {
            Some(base) => {
                let (_, end) = security_data(base.bytes)?;
                base.bytes[..end].to_vec()
            }
            None => [8_u32.to_le_bytes(), [0; 4]].concat(),
        };
        bytes.resize(align8(bytes.len()), 0);
        // The root has a list of its own, then each folder in turn. A folder
        // gets the place of its list when that is written.
        let mut folders = VecDeque::new();
        self.entry(0, base, &mut bytes, &mut folders)?;
        bytes.extend_from_slice(&[0; 8]);
        while let Some((folder, place)) = folders.pop_front() {
            let at = bytes.len() as u64;
            bytes[place..place + 8].copy_from_slice(&at.to_le_bytes());
            for &child in &self.items[folder].children {
                self.entry(child, base, &mut bytes, &mut folders)?;
            }
            bytes.extend_from_slice(&[0; 8]);
        }
        Ok(bytes)
    }

    /// Write one entry, and note where a folder wants the place of its list.
    fn entry(
        &self,
        index: usize,
        base: Option<&Base<'_>>,
        bytes: &mut Vec<u8>,
        folders: &mut VecDeque<(usize, usize)>,
    ) -> Result<(), ArchiveError> {
        let at = bytes.len();
        let item = &self.items[index];
        match (&item.origin, base) {
            (Origin::Kept(entry), Some(base)) => {
                kept_entry(item, &base.metadata.entries[*entry], base.bytes, bytes)?;
            }
            (Origin::New { directory }, _) => new_entry(item, *directory, bytes),
            (Origin::Kept(_), None) => {
                return Err(ArchiveError::InvalidArchive(
                    "a new image has an entry of no image".into(),
                ));
            }
        }
        let metadata = base.map(|base| base.metadata);
        // A junction and a symbolic link to a folder hold no list.
        let link = self.kept(index, metadata).is_some_and(Dentry::is_link);
        if self.is_directory(index, metadata) && !link {
            folders.push_back((index, at + 0x10));
        }
        Ok(())
    }
}

fn put_name(entry: &mut Vec<u8>, name: &[u16]) {
    if !name.is_empty() {
        entry.extend(name.iter().flat_map(|unit| unit.to_le_bytes()));
        entry.extend_from_slice(&[0; 2]);
    }
}

fn new_entry(item: &Item, directory: bool, bytes: &mut Vec<u8>) {
    let written = item.written.unwrap_or(Written {
        hash: NO_HASH,
        time: 0,
    });
    let mut entry = vec![0; ENTRY_FIXED];
    let attributes = if directory { DIRECTORY } else { ARCHIVE };
    entry[0x08..0x0c].copy_from_slice(&attributes.to_le_bytes());
    // No security descriptor: what applies the image gives the file one.
    entry[0x0c..0x10].copy_from_slice(&u32::MAX.to_le_bytes());
    for at in [0x28, 0x30, 0x38] {
        entry[at..at + 8].copy_from_slice(&written.time.to_le_bytes());
    }
    entry[0x40..0x54].copy_from_slice(&written.hash);
    entry[0x64..0x66].copy_from_slice(&((item.name.len() * 2) as u16).to_le_bytes());
    put_name(&mut entry, &item.name);
    finish_entry(entry, bytes);
}

fn finish_entry(mut entry: Vec<u8>, bytes: &mut Vec<u8>) {
    entry.resize(align8(entry.len()), 0);
    let length = entry.len() as u64;
    entry[..8].copy_from_slice(&length.to_le_bytes());
    bytes.extend_from_slice(&entry);
}

/// The extra stream that holds the data of a file, when its entry does not
/// name the data itself. Windows writes a file with named streams that way,
/// with an unnamed stream even for an empty file.
fn main_stream(entry: &Dentry) -> Option<usize> {
    if entry.hash != NO_HASH {
        return None;
    }
    let unnamed = |known: bool| {
        entry
            .streams
            .iter()
            .position(|stream| stream.name.is_empty() && (stream.hash != NO_HASH) == known)
    };
    unnamed(true).or_else(|| unnamed(false))
}

/// The entry `known` as its image stores it, with the changes of `item`.
fn kept_entry(
    item: &Item,
    known: &Dentry,
    source: &[u8],
    bytes: &mut Vec<u8>,
) -> Result<(), ArchiveError> {
    let damaged = || ArchiveError::SourceChanged;
    let start = usize::try_from(known.at).map_err(|_| damaged())?;
    let rest = source.get(start..).filter(|rest| rest.len() >= ENTRY_FIXED);
    let length = rest.map_or(0, |rest| u64_at(rest, 0)) as usize;
    let mut entry = rest
        .and_then(|rest| rest.get(..length))
        .filter(|entry| entry.len() >= ENTRY_FIXED)
        .ok_or_else(damaged)?
        .to_vec();
    if u32_at(&entry, 0x08) != known.attributes {
        return Err(damaged());
    }
    let mut streams_at = align8(start + length);
    let main_stream = main_stream(known);
    if let Some(written) = item.written {
        entry[0x38..0x40].copy_from_slice(&written.time.to_le_bytes());
        if main_stream.is_none() {
            entry[0x40..0x54].copy_from_slice(&written.hash);
        }
        // The other names of a hard link keep the data they had.
        if known.reparse.is_none() {
            entry[0x58..0x60].fill(0);
        }
    }
    if item.renamed {
        // Windows makes a short name from the long one, so it goes with it.
        let after = |units: usize| if units == 0 { 0 } else { 2 * units + 2 };
        let named = ENTRY_FIXED + after(known.name.len()) + after(known.short_name.len());
        let more = entry.get(align8(named)..).unwrap_or_default().to_vec();
        entry.truncate(ENTRY_FIXED);
        entry[0x62..0x64].fill(0);
        entry[0x64..0x66].copy_from_slice(&((item.name.len() * 2) as u16).to_le_bytes());
        put_name(&mut entry, &item.name);
        if !more.is_empty() {
            entry.resize(align8(entry.len()), 0);
            entry.extend_from_slice(&more);
        }
        finish_entry(entry, bytes);
    } else {
        bytes.extend_from_slice(&entry);
        bytes.resize(align8(bytes.len()), 0);
    }
    for index in 0..known.streams.len() {
        let length = source
            .get(streams_at..)
            .filter(|rest| rest.len() >= STREAM_FIXED)
            .map_or(0, |rest| u64_at(rest, 0)) as usize;
        let raw = streams_at
            .checked_add(length)
            .and_then(|end| source.get(streams_at..end))
            .filter(|raw| raw.len() >= STREAM_FIXED)
            .ok_or_else(damaged)?;
        let at = bytes.len();
        bytes.extend_from_slice(raw);
        bytes.resize(align8(bytes.len()), 0);
        if let Some(written) = item.written
            && main_stream == Some(index)
        {
            bytes[at + 0x10..at + 0x24].copy_from_slice(&written.hash);
        }
        streams_at = align8(streams_at + length);
    }
    Ok(())
}
