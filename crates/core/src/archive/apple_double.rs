//! AppleDouble members: the `._name` files that macOS stores beside a file
//! or folder to carry its Finder info, resource fork and extended
//! attributes when the file system or archive cannot hold them. macOS tar
//! writes one before each member that has such metadata, and `._.` for the
//! folder the archive was made from.
//!
//! The record layout is [RFC 1740](https://www.rfc-editor.org/rfc/rfc1740).
//! The extended attributes follow the 32 bytes of Finder info, under the
//! `ATTR` header that Apple's copyfile writes. Every count, offset and
//! length comes from the member, so each is checked before it is used.
//!
//! A member counts as metadata only when every byte in it is accounted
//! for: no data fork or unknown record, no records that overlap, nothing
//! but zero padding between and after the records or inside the Finder
//! info record. Anything else may be a user's file that happens to start
//! like AppleDouble, so it is extracted as an ordinary file, never dropped.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::EntryId;

/// The first bytes of an AppleDouble version 2 file: magic and version.
pub(crate) const HEADER: [u8; 8] = [0x00, 0x05, 0x16, 0x07, 0x00, 0x02, 0x00, 0x00];

/// The largest member read as macOS metadata. A resource fork holds at most
/// 16 MiB; a larger `._` file is an ordinary file.
pub(crate) const MAX_BYTES: u64 = 32 * 1024 * 1024;

/// The magic and version, the 16-byte filler and the record count.
const TABLE_START: usize = 26;
const RECORD_BYTES: usize = 12;
/// RFC 1740 defines 15 record IDs, each at most once.
const MAX_RECORDS: usize = 32;
const RESOURCE_FORK: u32 = 2;
const FINDER_INFO: u32 = 9;
const FINDER_INFO_BYTES: usize = 32;
/// copyfile pads the Finder info by two bytes before its `ATTR` header.
const ATTR_PAD: usize = 2;
const ATTR_MAGIC: &[u8; 4] = b"ATTR";
/// Magic, debug tag, total size, data start, data length, three reserved
/// words, flags and the attribute count.
const ATTR_HEADER_BYTES: usize = 36;
/// Offset, length, flags and name length, before the name.
const ATTR_ENTRY_BYTES: usize = 11;
/// `XATTR_MAXNAMELEN` on macOS, without the terminating NUL.
const MAX_NAME_BYTES: usize = 127;

pub(crate) const FINDER_INFO_NAME: &str = "com.apple.FinderInfo";
pub(crate) const RESOURCE_FORK_NAME: &str = "com.apple.ResourceFork";

/// What extraction does with the AppleDouble members it selects (#494).
/// A `._` file that holds more than metadata is not a member and is an
/// ordinary file whatever the choice.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AppleDoubleChoice {
    /// Apply each member as the metadata of the item it describes, and
    /// write no `._` file. Only macOS stores this metadata.
    Apply,
    /// Write each member as an ordinary `._` file with its exact bytes,
    /// under the checks, conflict choices and placement of any other file.
    Keep,
    /// Neither apply nor write the members.
    Skip,
}

impl AppleDoubleChoice {
    /// The choices this system offers: Apply only on macOS, which stores
    /// the metadata.
    #[cfg(target_os = "macos")]
    pub const AVAILABLE: &'static [Self] = &[Self::Apply, Self::Keep, Self::Skip];
    #[cfg(not(target_os = "macos"))]
    pub const AVAILABLE: &'static [Self] = &[Self::Keep, Self::Skip];

    /// Whether this system offers the choice.
    pub fn is_available(self) -> bool {
        Self::AVAILABLE.contains(&self)
    }

    /// The name in settings, the command line and JSON.
    pub fn key(self) -> &'static str {
        match self {
            Self::Apply => "apply",
            Self::Keep => "keep",
            Self::Skip => "skip",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        [Self::Apply, Self::Keep, Self::Skip]
            .into_iter()
            .find(|choice| choice.key() == key)
    }
}

impl Default for AppleDoubleChoice {
    /// Apply on macOS, as macOS tar and Finder's Archive Utility do; leave
    /// out elsewhere, where the metadata has no place.
    fn default() -> Self {
        if cfg!(target_os = "macos") {
            Self::Apply
        } else {
            Self::Skip
        }
    }
}

/// What an AppleDouble member describes.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "entry_id")]
pub enum AppleDoubleOf {
    /// The file or folder beside the member, `name` for `._name`.
    Entry(EntryId),
    /// The folder the archive was made from, for `._.` at its top: the
    /// folder extraction writes into.
    Root,
}

/// What an extraction will do with one AppleDouble member.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct AppleDoubleItem {
    pub entry_id: EntryId,
    /// The member's path in the archive, such as `Notes/._a.txt`.
    pub path: String,
    /// The output it describes; empty for the folder extraction writes
    /// into.
    pub describes: String,
    #[serde(flatten)]
    pub action: AppleDoubleAction,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum AppleDoubleAction {
    /// Apply the member as the extended attributes, Finder info and
    /// resource fork of the item it describes (macOS).
    Apply,
    /// Write the member as an ordinary file at `written`, its output path.
    Keep { written: String },
    /// Neither apply nor write the member.
    Skip { reason: AppleDoubleSkip },
}

/// Why an AppleDouble member was neither applied nor written as a file.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AppleDoubleSkip {
    /// Leave Out was chosen for the members.
    LeftOut,
    /// Keep as `._` Files was chosen, but the member is `._.`, a name that
    /// ends in a dot, which the path policy refuses for any file.
    TrailingDot,
    /// Keep as `._` Files was chosen, but its file was not written: it was
    /// skipped because of what exists, left out by the layout, or the
    /// extraction stopped first.
    FileNotWritten,
    /// The item it describes is not part of this extraction: not selected,
    /// left out by the layout, or itself a member that is not written.
    NotExtracted,
    /// The item it describes is a link or a special file, which takes no
    /// metadata from the archive.
    NotAFileOrFolder,
    /// The item it describes was not written: it was skipped because of
    /// what exists, or the extraction stopped first.
    NotWritten,
    /// The folder it describes existed before the extraction and keeps its
    /// own metadata.
    Existed,
    /// The member no longer reads as AppleDouble metadata, though it did
    /// when the archive was listed. A warning gives the reason.
    Malformed,
    /// The metadata that waits for items stored later in the archive is
    /// over the size extraction holds in memory.
    TooLarge,
}

impl AppleDoubleSkip {
    /// A clause for a report line.
    pub fn label(self) -> &'static str {
        match self {
            Self::LeftOut => "Leave Out is chosen for macOS metadata",
            Self::TrailingDot => "a name that ends in a dot cannot be written",
            Self::FileNotWritten => "its ._ file was not written",
            Self::NotExtracted => "the item it describes is not extracted",
            Self::NotAFileOrFolder => "the item it describes is a link or special file",
            Self::NotWritten => "the item it describes was not written",
            Self::Existed => "the folder it describes existed before and keeps its own metadata",
            Self::Malformed => "it changed after the archive was opened",
            Self::TooLarge => "more macOS metadata waits for later items than ArcForge holds",
        }
    }
}

/// What an extraction did with one AppleDouble member.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct AppleDoubleOutcome {
    pub entry_id: EntryId,
    /// The member's path in the archive.
    pub path: String,
    /// The output it describes, as written: a Keep Both copy's new name.
    /// Empty for the folder extraction writes into.
    pub describes: String,
    #[serde(flatten)]
    pub result: AppleDoubleResult,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum AppleDoubleResult {
    /// The metadata in `applied` is on the item; `not_applied` names the
    /// rest and why.
    Applied {
        applied: Vec<String>,
        not_applied: Vec<NotAppliedMetadata>,
    },
    /// The member was written as an ordinary file at `written`.
    Kept {
        written: String,
    },
    Skipped {
        reason: AppleDoubleSkip,
    },
}

/// One piece of an applied member's metadata that the item did not get.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct NotAppliedMetadata {
    /// An extended attribute's name, or a record such as `comment`.
    pub name: String,
    pub reason: String,
}

/// The name of an AppleDouble record ID, as the portable cleanup review and
/// the extraction report show it.
pub(crate) fn record_label(id: u32) -> &'static str {
    match id {
        1 => "data fork",
        2 => "resource fork",
        3 => "original filename",
        4 => "comment",
        5 | 6 => "icon",
        8 => "file dates",
        9 => "Finder info and associated attributes",
        10 => "Macintosh file info",
        11 => "ProDOS file info",
        12 => "MS-DOS file info",
        13 => "AFP short name",
        14 => "AFP file info",
        15 => "AFP directory ID",
        _ => "unknown field",
    }
}

/// Whether `data` starts with the AppleDouble version 2 header.
pub(crate) fn has_header(data: &[u8]) -> bool {
    data.starts_with(&HEADER)
}

/// Whether the record ID names metadata: RFC 1740's IDs other than the
/// data fork (1), which only AppleSingle uses, and the unassigned 7.
fn metadata_id(id: u32) -> bool {
    matches!(id, 2..=6 | 8..=15)
}

/// Check that `ranges`, sorted, do not overlap and that every byte of
/// `data[from..to]` outside them is zero padding.
fn only_padding_besides(
    data: &[u8],
    from: usize,
    to: usize,
    ranges: &mut [(usize, usize)],
) -> Result<(), &'static str> {
    ranges.sort_unstable();
    let mut covered = from;
    for &(start, end) in ranges.iter() {
        if start < covered {
            return Err("two of its parts overlap");
        }
        if data[covered..start].iter().any(|&byte| byte != 0) {
            return Err("it holds bytes outside its records that are not padding");
        }
        covered = end;
    }
    if data[covered..to].iter().any(|&byte| byte != 0) {
        return Err("it holds bytes outside its records that are not padding");
    }
    Ok(())
}

/// What an AppleDouble member that holds only metadata carries, by kind
/// and size: what entry properties and the inspector say about it before
/// its values are shown.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct AppleDoubleSummary {
    /// Finder info with at least one byte set.
    pub finder_info: bool,
    /// The resource fork's size; 0 when there is none.
    pub resource_fork_bytes: u64,
    /// Each extended attribute, in the member's order.
    pub attributes: Vec<AttributeSize>,
    /// Other records, such as a comment or file dates, by name. macOS
    /// keeps no extended attribute for them.
    pub other_records: Vec<String>,
}

impl AppleDoubleSummary {
    /// Whether the member holds nothing but attributes the system manages,
    /// as macOS `tar` stores for every file, folder and link.
    pub(crate) fn is_system_managed(&self) -> bool {
        !self.finder_info
            && self.resource_fork_bytes == 0
            && self.other_records.is_empty()
            && self
                .attributes
                .iter()
                .all(|attribute| is_system_managed(&attribute.name))
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct AttributeSize {
    pub name: String,
    pub bytes: u64,
}

/// The metadata an AppleDouble member holds, borrowed from its bytes.
#[derive(Debug, Default, Eq, PartialEq)]
pub(crate) struct Metadata<'a> {
    /// The 32 bytes of Finder info, when any is set.
    pub finder_info: Option<&'a [u8]>,
    /// The resource fork, when it is not empty.
    pub resource_fork: Option<&'a [u8]>,
    pub attributes: Vec<Attribute<'a>>,
    /// Other records, such as a comment or file dates, by ID. macOS keeps
    /// no extended attribute for them.
    pub other_records: Vec<u32>,
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct Attribute<'a> {
    pub name: &'a str,
    pub value: &'a [u8],
}

impl Metadata<'_> {
    pub(crate) fn summary(&self) -> AppleDoubleSummary {
        AppleDoubleSummary {
            finder_info: self.finder_info.is_some(),
            resource_fork_bytes: self.resource_fork.map_or(0, |fork| fork.len() as u64),
            attributes: self
                .attributes
                .iter()
                .map(|attribute| AttributeSize {
                    name: attribute.name.to_owned(),
                    bytes: attribute.value.len() as u64,
                })
                .collect(),
            other_records: self
                .other_records
                .iter()
                .map(|&id| record_label(id).to_owned())
                .collect(),
        }
    }
}

fn be16(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(
        data.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}

fn be32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        data.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

/// The byte range `offset..offset + length` when it lies within `limit`.
fn range(offset: u32, length: u32, limit: usize) -> Option<(usize, usize)> {
    let start = usize::try_from(offset).ok()?;
    let end = start.checked_add(usize::try_from(length).ok()?)?;
    (end <= limit).then_some((start, end))
}

/// Read an AppleDouble member that holds only metadata. The error is a
/// clause that says what is wrong or what else the member holds.
pub(crate) fn parse(data: &[u8]) -> Result<Metadata<'_>, &'static str> {
    if data.get(..4) != Some(&HEADER[..4]) {
        return Err("the AppleDouble header is missing");
    }
    if data.get(4..8) != Some(&HEADER[4..]) {
        return Err("only AppleDouble version 2 is read");
    }
    let count = usize::from(be16(data, 24).ok_or("the record table is missing")?);
    if count == 0 {
        return Err("the record table is empty");
    }
    if count > MAX_RECORDS {
        return Err("the record table has too many records");
    }
    let table_end = TABLE_START + count * RECORD_BYTES;
    let table = data
        .get(TABLE_START..table_end)
        .ok_or("the record table runs past the end")?;
    let mut metadata = Metadata::default();
    let mut ids = BTreeSet::new();
    let mut finder = None;
    let mut ranges = Vec::with_capacity(count);
    for record in table.as_chunks::<RECORD_BYTES>().0 {
        let id = be32(record, 0).ok_or("the record table is damaged")?;
        let offset = be32(record, 4).ok_or("the record table is damaged")?;
        let length = be32(record, 8).ok_or("the record table is damaged")?;
        let (start, end) =
            range(offset, length, data.len()).ok_or("a record lies outside the member")?;
        if start < table_end {
            return Err("a record overlaps the record table");
        }
        if id == 0 {
            return Err("a record has the invalid ID 0");
        }
        if id == 1 {
            return Err("it holds a data fork");
        }
        if !metadata_id(id) {
            return Err("it holds a record of unknown kind");
        }
        if !ids.insert(id) {
            return Err("a record appears twice");
        }
        ranges.push((start, end));
        match id {
            FINDER_INFO => finder = Some((start, end)),
            RESOURCE_FORK => metadata.resource_fork = (end > start).then(|| &data[start..end]),
            _ => metadata.other_records.push(id),
        }
    }
    if let Some((start, end)) = finder {
        finder_info(data, start, end, &mut metadata)?;
    }
    only_padding_besides(data, table_end, data.len(), &mut ranges)?;
    // The portable cleanup's test, which the checks above imply: a member
    // that passes one passes the other.
    if metadata_only_records(data).is_none() {
        return Err("it holds more than metadata");
    }
    Ok(metadata)
}

/// Read the Finder info record at `start..end` and the extended attributes
/// that copyfile stores after it.
fn finder_info<'a>(
    data: &'a [u8],
    start: usize,
    end: usize,
    metadata: &mut Metadata<'a>,
) -> Result<(), &'static str> {
    if end - start < FINDER_INFO_BYTES {
        return Err("the Finder info is shorter than 32 bytes");
    }
    let info = &data[start..start + FINDER_INFO_BYTES];
    metadata.finder_info = info.iter().any(|&byte| byte != 0).then_some(info);
    let header = start + FINDER_INFO_BYTES + ATTR_PAD;
    let rest = &data[start + FINDER_INFO_BYTES..end];
    if data.get(header..header + ATTR_MAGIC.len()) != Some(&ATTR_MAGIC[..])
        || header + ATTR_HEADER_BYTES > end
    {
        // Padding after the Finder info is allowed; anything else is not
        // a layout this reader knows.
        return if rest.iter().all(|&byte| byte == 0) {
            Ok(())
        } else {
            Err("the Finder info record holds data that is not an attribute header")
        };
    }
    let attributes = be16(data, header + ATTR_HEADER_BYTES - 2).ok_or("damaged")?;
    let mut cursor = header + ATTR_HEADER_BYTES;
    let mut names = BTreeSet::new();
    // The parts of the record the attributes account for, past the Finder
    // info and its padding.
    let mut parts = vec![(header, header + ATTR_HEADER_BYTES)];
    for _ in 0..attributes {
        let fixed = data
            .get(cursor..cursor + ATTR_ENTRY_BYTES)
            .filter(|_| cursor + ATTR_ENTRY_BYTES <= end)
            .ok_or("an extended attribute entry runs past its header")?;
        let offset = be32(fixed, 0).ok_or("damaged")?;
        let length = be32(fixed, 4).ok_or("damaged")?;
        let name_bytes = usize::from(fixed[10]);
        let name_start = cursor + ATTR_ENTRY_BYTES;
        let name_end = name_start + name_bytes;
        if name_end > end {
            return Err("an extended attribute name runs past its header");
        }
        let name = match &data[name_start..name_end] {
            [name @ .., 0] if !name.is_empty() && !name.contains(&0) => name,
            _ => return Err("an extended attribute name is empty or not terminated"),
        };
        if name.len() > MAX_NAME_BYTES {
            return Err("an extended attribute name is longer than 127 bytes");
        }
        let name =
            std::str::from_utf8(name).map_err(|_| "an extended attribute name is not UTF-8")?;
        if name == FINDER_INFO_NAME || name == RESOURCE_FORK_NAME {
            return Err("an extended attribute repeats the Finder info or resource fork");
        }
        if !names.insert(name) {
            return Err("an extended attribute appears twice");
        }
        let (value_start, value_end) = range(offset, length, data.len())
            .ok_or("an extended attribute value lies outside the member")?;
        if value_start < header + ATTR_HEADER_BYTES || value_end > end {
            return Err("an extended attribute value lies outside the Finder info record");
        }
        parts.push((cursor, name_end));
        parts.push((value_start, value_end));
        metadata.attributes.push(Attribute {
            name,
            value: &data[value_start..value_end],
        });
        // Entries are aligned to four bytes.
        cursor = (name_end + 3) & !3;
    }
    // Nothing else may hide in the record: the attribute entries and
    // values must not overlap, and the rest is zero padding.
    only_padding_besides(data, start + FINDER_INFO_BYTES, end, &mut parts)
}

/// The record IDs of a member that holds only metadata, for the portable
/// cleanup: a valid table without the data fork or unknown IDs, whose
/// unclaimed bytes are all padding. `None` keeps the member.
pub(crate) fn metadata_only_records(data: &[u8]) -> Option<Vec<u32>> {
    if data.get(..8)? != HEADER {
        return None;
    }
    let count = usize::from(be16(data, 24)?);
    if !(1..=13).contains(&count) {
        return None;
    }
    let table_end = TABLE_START + count * RECORD_BYTES;
    let mut ranges = Vec::with_capacity(count);
    let mut ids = BTreeSet::new();
    for record in data
        .get(TABLE_START..table_end)?
        .as_chunks::<RECORD_BYTES>()
        .0
    {
        let id = be32(record, 0)?;
        let offset = usize::try_from(be32(record, 4)?).ok()?;
        let end = offset.checked_add(usize::try_from(be32(record, 8)?).ok()?)?;
        // RFC 1740 reserves data-fork ID 1 for AppleSingle. An unknown ID
        // can carry arbitrary application data, so keep the entire file.
        if !matches!(id, 2..=6 | 8..=15)
            || !ids.insert(id)
            || offset < table_end
            || end > data.len()
        {
            return None;
        }
        ranges.push((offset, end));
    }
    ranges.sort_unstable();
    // Modern AppleDouble may have padding between entries. Unclaimed bytes
    // must be padding, so a header cannot mask a user payload or appendage.
    let mut end = table_end;
    for (start, next_end) in ranges {
        if data.get(end..start)?.iter().any(|&byte| byte != 0) {
            return None;
        }
        end = next_end;
    }
    data[end..]
        .iter()
        .all(|&byte| byte == 0)
        .then(|| ids.into_iter().collect())
}

/// Extended attributes an AppleDouble member may carry that extraction
/// never applies, and why.
const NOT_APPLIED: &[(&str, &str)] = &[
    (
        "com.apple.quarantine",
        "the download mark comes only from the archive file",
    ),
    ("com.apple.acl.text", "ACLs are never applied"),
    ("com.apple.provenance", SYSTEM_MANAGED),
    ("com.apple.rootless", SYSTEM_MANAGED),
    ("com.apple.macl", SYSTEM_MANAGED),
];
const SYSTEM_MANAGED: &str = "the system manages it";

/// Whether the system gives a file the extended attribute `name` itself, so
/// that a file without the archive's value has lost nothing.
pub(crate) fn is_system_managed(name: &str) -> bool {
    refused(name) == Some(SYSTEM_MANAGED)
}

/// Why extraction leaves out the extended attribute `name`, when it does.
pub(crate) fn not_applied_reason(name: &str) -> Option<&'static str> {
    refused(name)
}

fn refused(name: &str) -> Option<&'static str> {
    NOT_APPLIED
        .iter()
        .find(|(refused, _)| *refused == name)
        .map(|(_, reason)| *reason)
}

/// Apply `metadata` to an item this extraction wrote, through `set`, which
/// sets one extended attribute on it. Returns the names applied and the
/// pieces left out, with why.
pub(crate) fn apply(
    metadata: &Metadata<'_>,
    folder: bool,
    mut set: impl FnMut(&str, &[u8]) -> std::io::Result<()>,
) -> (Vec<String>, Vec<NotAppliedMetadata>) {
    let mut applied = Vec::new();
    let mut not_applied = Vec::new();
    let mut put = |name: &str, value: &[u8]| match set(name, value) {
        Ok(()) => applied.push(name.to_owned()),
        Err(error) => not_applied.push(NotAppliedMetadata {
            name: name.to_owned(),
            reason: format!("could not be set: {error}"),
        }),
    };
    let mut skipped = Vec::new();
    for attribute in &metadata.attributes {
        match refused(attribute.name) {
            Some(reason) => skipped.push(NotAppliedMetadata {
                name: attribute.name.to_owned(),
                reason: reason.to_owned(),
            }),
            None => put(attribute.name, attribute.value),
        }
    }
    if let Some(info) = metadata.finder_info {
        put(FINDER_INFO_NAME, info);
    }
    if let Some(fork) = metadata.resource_fork {
        if folder {
            skipped.push(NotAppliedMetadata {
                name: RESOURCE_FORK_NAME.to_owned(),
                reason: "a folder has no resource fork".to_owned(),
            });
        } else {
            put(RESOURCE_FORK_NAME, fork);
        }
    }
    for &id in &metadata.other_records {
        skipped.push(NotAppliedMetadata {
            name: record_label(id).to_owned(),
            reason: "macOS keeps no extended attribute for it".to_owned(),
        });
    }
    not_applied.extend(skipped);
    (applied, not_applied)
}

/// The start of an AppleDouble member laid out as copyfile writes it: the
/// header, the Finder info, then the ATTR header and its entries, which
/// copyfile writes even for no attributes. The attribute values follow in
/// order, then the resource fork, so that a file system image can append
/// them from its own extents.
pub(crate) fn layout(
    finder_info: [u8; 32],
    attributes: &[(&str, u64)],
    resource_fork: u64,
) -> Result<Vec<u8>, &'static str> {
    if attributes.len() > usize::from(u16::MAX) {
        return Err("The number of extended attributes exceeds 65,535.");
    }
    if attributes
        .iter()
        .any(|(name, _)| name.is_empty() || name.len() > MAX_NAME_BYTES)
    {
        return Err("An extended attribute name is empty or longer than 127 bytes.");
    }
    let mut data = HEADER.to_vec();
    data.extend_from_slice(b"Mac OS X        ");
    data.extend_from_slice(&2_u16.to_be_bytes());
    let finder_start = TABLE_START + 2 * RECORD_BYTES;
    let entries: usize = attributes
        .iter()
        .map(|(name, _)| (ATTR_ENTRY_BYTES + name.len() + 1 + 3) & !3)
        .sum();
    let data_start = finder_start + FINDER_INFO_BYTES + ATTR_PAD + ATTR_HEADER_BYTES + entries;
    const TOO_LARGE: &str = "The AppleDouble member must be smaller than 4 GiB.";
    let narrow = |n: u64| u32::try_from(n).map_err(|_| TOO_LARGE);
    let data_length = attributes.iter().try_fold(0_u64, |sum, (_, value)| {
        sum.checked_add(*value).ok_or(TOO_LARGE)
    })?;
    let attributes_end = narrow(
        (data_start as u64)
            .checked_add(data_length)
            .ok_or(TOO_LARGE)?,
    )?;
    let finder_end = attributes_end;
    let fork_end = finder_end
        .checked_add(narrow(resource_fork)?)
        .ok_or(TOO_LARGE)?;
    for (id, start, end) in [
        (FINDER_INFO, finder_start as u32, finder_end),
        (RESOURCE_FORK, finder_end, fork_end),
    ] {
        data.extend_from_slice(&id.to_be_bytes());
        data.extend_from_slice(&start.to_be_bytes());
        data.extend_from_slice(&(end - start).to_be_bytes());
    }
    data.extend_from_slice(&finder_info);
    data.extend_from_slice(&[0; ATTR_PAD]);
    data.extend_from_slice(ATTR_MAGIC);
    data.extend_from_slice(&0_u32.to_be_bytes());
    data.extend_from_slice(&attributes_end.to_be_bytes());
    data.extend_from_slice(&(data_start as u32).to_be_bytes());
    data.extend_from_slice(&narrow(data_length)?.to_be_bytes());
    data.extend_from_slice(&[0; 12]);
    data.extend_from_slice(&0_u16.to_be_bytes());
    data.extend_from_slice(&(attributes.len() as u16).to_be_bytes());
    let mut value_at = data_start as u64;
    for (name, value) in attributes {
        let entry_start = data.len();
        data.extend_from_slice(&narrow(value_at)?.to_be_bytes());
        data.extend_from_slice(&narrow(*value)?.to_be_bytes());
        data.extend_from_slice(&0_u16.to_be_bytes());
        data.push((name.len() + 1) as u8);
        data.extend_from_slice(name.as_bytes());
        data.push(0);
        while !(data.len() - entry_start).is_multiple_of(4) {
            data.push(0);
        }
        value_at += value;
    }
    debug_assert_eq!(data.len(), data_start);
    Ok(data)
}

/// AppleDouble members laid out as copyfile writes them, for tests on
/// every system.
#[cfg(test)]
pub(crate) fn build(
    finder_info: [u8; 32],
    attributes: &[(&str, &[u8])],
    resource_fork: &[u8],
) -> Vec<u8> {
    let sizes: Vec<(&str, u64)> = attributes
        .iter()
        .map(|(name, value)| (*name, value.len() as u64))
        .collect();
    let mut data = layout(finder_info, &sizes, resource_fork.len() as u64).expect("a small member");
    for (_, value) in attributes {
        data.extend_from_slice(value);
    }
    data.extend_from_slice(resource_fork);
    data
}

/// Members that start like AppleDouble and hold more than metadata, with
/// what `parse` says about each.
#[cfg(test)]
pub(crate) fn more_than_metadata() -> Vec<(Vec<u8>, &'static str)> {
    let mut info = [0; FINDER_INFO_BYTES];
    info[..4].copy_from_slice(b"TEXT");
    let good = build(info, &[("com.example.a", b"one")], b"fork");
    // Record 2, the resource fork, is the second in the table.
    let fork_id = TABLE_START + RECORD_BYTES;
    let fork_offset = fork_id + 4;
    let with = |at: usize, bytes: &[u8]| {
        let mut data = good.clone();
        data[at..at + bytes.len()].copy_from_slice(bytes);
        data
    };
    let mut trailing = good.clone();
    trailing.extend_from_slice(&b"USER PAYLOAD ".repeat(1000));
    let mut between = good.clone();
    // Move the resource fork 4 bytes on and put data in the gap.
    let fork_at = u32::from_be_bytes(between[fork_offset..fork_offset + 4].try_into().unwrap());
    between[fork_offset..fork_offset + 4].copy_from_slice(&(fork_at + 4).to_be_bytes());
    between.splice(fork_at as usize..fork_at as usize, *b"DATA");
    let finder_start = u32::from_be_bytes(good[30..34].try_into().unwrap());
    // The Finder info record grows by 8 bytes that hold data, after the
    // attribute values; the resource fork moves after them.
    let mut inside = good.clone();
    let finder_length = u32::from_be_bytes(inside[34..38].try_into().unwrap());
    inside[34..38].copy_from_slice(&(finder_length + 8).to_be_bytes());
    inside[fork_offset..fork_offset + 4].copy_from_slice(&(fork_at + 8).to_be_bytes());
    inside.splice(fork_at as usize..fork_at as usize, *b"HIDDEN!!");
    let mut empty = good[..TABLE_START].to_vec();
    empty[24..26].copy_from_slice(&[0, 0]);
    vec![
        (trailing, "not padding"),
        (between, "not padding"),
        (inside, "not padding"),
        (with(fork_id, &1_u32.to_be_bytes()), "data fork"),
        (with(fork_id, &7_u32.to_be_bytes()), "unknown kind"),
        (with(fork_id, &16_u32.to_be_bytes()), "unknown kind"),
        // The resource fork starts inside the Finder info.
        (
            with(fork_offset, &(finder_start + 4).to_be_bytes()),
            "overlap",
        ),
        (empty, "record table is empty"),
    ]
}

#[cfg(test)]
#[path = "apple_double_tests.rs"]
mod tests;
