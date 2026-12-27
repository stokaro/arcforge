//! What every package format opens as: its members, where their data is,
//! and the entries a listing shows for them.
//!
//! A format's reader fills [`Contents`] and does nothing else. Names, links,
//! duplicates and reads are the same for all of them. The entries of a TAR
//! inside a Debian package come from the TAR provider
//! ([`TarPart`](super::super::tar::part::TarPart)).

use std::collections::HashMap;
use std::sync::Arc;

use super::super::code_page;
use super::super::names;
use super::super::stream::StreamFormat;
use super::super::tar::part::{self, TarPart, TarPartEntries};
use super::super::{
    AppleDoubleContent, ArchiveEntry, ArchiveError, CancellationToken, EntryFacts, EntryId,
    EntryKind, EntryLink, FilenamePolicy, FormatDetail, ModifiedTime, NameProvenance,
    NameResolution, NameState, OpenPhase, OpenProgress, OpenProgressSink, SkipReason,
};
use super::digest::Check;
use super::input::{Layer, Part, Window};
use crate::settings::hex_encode;

/// The folder that holds what a package has besides the files it installs:
/// control files, scripts, headers and receipts. `docs/packages.md` records
/// why they are in one folder with a name of our own.
pub(super) const PACKAGE_DATA: &str = "Package Data/";

/// A path longer than this is no name of any of these formats.
pub(super) const MAX_NAME: u64 = 64 * 1024;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Kind {
    File,
    Directory,
    Symlink,
    CharDevice,
    BlockDevice,
    Fifo,
    Socket,
    /// A type the format records and this reader does not know.
    Other(Box<str>),
}

impl Kind {
    /// The kind the type bits of a POSIX mode name.
    pub(super) fn of_mode(mode: u32) -> Self {
        match mode & 0o170_000 {
            0o100_000 => Self::File,
            0o040_000 => Self::Directory,
            0o120_000 => Self::Symlink,
            0o020_000 => Self::CharDevice,
            0o060_000 => Self::BlockDevice,
            0o010_000 => Self::Fifo,
            0o140_000 => Self::Socket,
            other => Self::Other(format!("{other:06o}").into()),
        }
    }

    const fn type_bits(&self) -> u32 {
        match self {
            Self::File => 0o100_000,
            Self::Directory => 0o040_000,
            Self::Symlink => 0o120_000,
            Self::CharDevice => 0o020_000,
            Self::BlockDevice => 0o060_000,
            Self::Fifo => 0o010_000,
            Self::Socket => 0o140_000,
            Self::Other(_) => 0,
        }
    }

    fn label(&self) -> String {
        match self {
            Self::File => "File".to_owned(),
            Self::Directory => "Folder".to_owned(),
            Self::Symlink => "Symbolic link".to_owned(),
            Self::CharDevice => "Character device (not created)".to_owned(),
            Self::BlockDevice => "Block device (not created)".to_owned(),
            Self::Fifo => "FIFO (not created)".to_owned(),
            Self::Socket => "Socket (not created)".to_owned(),
            Self::Other(name) => format!("{name} (not read)"),
        }
    }
}

/// How a XAR stores one member's data.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Encoding {
    Stored,
    /// `application/x-gzip`, which the xar tools write as a zlib stream and
    /// other writers as gzip: the first bytes say which.
    Gzip,
    Bzip2,
    /// `application/x-lzma`, an `.lzma` or an XZ stream.
    Lzma,
    Xz,
    /// One ArcForge does not read, by the name the archive gives it.
    Other(Box<str>),
}

impl Encoding {
    /// The decoder for data that starts with `head`.
    pub(super) fn layers(&self, head: &[u8]) -> Result<Vec<Layer>, ArchiveError> {
        let format = match self {
            Self::Stored => return Ok(Vec::new()),
            Self::Gzip if head.starts_with(&[0x1f, 0x8b]) => StreamFormat::Gzip,
            Self::Gzip => StreamFormat::Zlib,
            Self::Bzip2 => StreamFormat::Bzip2,
            Self::Lzma if !head.starts_with(b"\xfd7zXZ\0") => StreamFormat::LzmaAlone,
            Self::Lzma | Self::Xz => StreamFormat::Xz,
            Self::Other(name) => {
                return Err(ArchiveError::Unsupported(format!(
                    "the member is stored as “{name}”, which ArcForge does not read"
                )));
            }
        };
        Ok(vec![Layer::Stream(format)])
    }

    pub(super) fn codec(&self) -> Option<&'static str> {
        Some(match self {
            Self::Stored => "stored",
            Self::Gzip => StreamFormat::Gzip.codec(),
            Self::Bzip2 => StreamFormat::Bzip2.codec(),
            Self::Lzma => StreamFormat::LzmaAlone.codec(),
            Self::Xz => StreamFormat::Xz.codec(),
            Self::Other(_) => return None,
        })
    }
}

/// Where a member's data is.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Body {
    /// A folder, a link or a device.
    None,
    /// `size` bytes at `offset` of a part's content.
    Range { part: usize, offset: u64 },
    /// A window of its own, encoded on its own.
    Alone { window: Window, encoding: Encoding },
    /// Data that cannot be read, and why: damage.
    Missing(Box<str>),
    /// Data that cannot be read, and why: a form this build does not read.
    Unsupported(Box<str>),
}

/// The owner's number and name.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct Owner {
    pub id: Option<u64>,
    pub name: Option<Arc<str>>,
}

impl Owner {
    pub(super) fn id(id: u64) -> Self {
        Self {
            id: Some(id),
            name: None,
        }
    }

    fn label(&self) -> Option<String> {
        match (&self.id, &self.name) {
            (None, None) => None,
            (Some(id), None) => Some(id.to_string()),
            (None, Some(name)) => Some(name.to_string()),
            (Some(id), Some(name)) => Some(format!("{name} ({id})")),
        }
    }
}

/// A code page of Windows, by its number.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct CodePage {
    pub number: u32,
    pub reason: CodePageReason,
}

/// What speaks for a code page.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum CodePageReason {
    /// Only that it is the most common one.
    MostCommon,
    /// It fits what the archive says about the computer that made it.
    Computer,
    /// One of the languages of the archive. Others have another one.
    OneLanguage,
    /// Every language of the archive.
    Languages,
}

/// A run of the file itself, with changes: what an installer copies from its
/// own program when it writes the uninstaller.
#[derive(Debug)]
pub(super) struct Lead {
    pub window: Window,
    /// Offsets in the window and the bytes that go there, in this order.
    pub patches: Vec<(u64, Vec<u8>)>,
}

impl Lead {
    /// Make the changes to `bytes`, which are those at `at` in the window.
    pub(super) fn patch(&self, at: u64, bytes: &mut [u8]) {
        let end = at + bytes.len() as u64;
        for (offset, new) in &self.patches {
            let from = at.max(*offset);
            let to = end.min(offset + new.len() as u64);
            if from < to {
                bytes[(from - at) as usize..(to - at) as usize]
                    .copy_from_slice(&new[(from - offset) as usize..(to - offset) as usize]);
            }
        }
    }
}

/// One member.
#[derive(Clone, Debug)]
pub(super) struct Item {
    /// The name as stored, without a leading `./`.
    pub name: Vec<u8>,
    /// The format declares the name as UTF-8.
    pub utf8: bool,
    /// Makes the path that the list shows from the decoded name, for a format
    /// whose names are not paths of an archive.
    pub path: Option<fn(&str) -> String>,
    /// The folder the document shows it in, with a slash at the end.
    pub folder: Option<Arc<str>>,
    pub kind: Kind,
    /// A symbolic link's target.
    pub target: Vec<u8>,
    /// The member of the same list whose data this hard link shares.
    pub shares: Option<usize>,
    /// What the data starts with, when that is not in the part of the body.
    pub lead: Option<Arc<Lead>>,
    /// Another member has the same data in a solid part, so a pass keeps it
    /// for the next one.
    pub repeated: bool,
    /// The whole data, the lead included.
    pub size: u64,
    /// Bytes the data takes in the file, where the member has its own.
    pub packed: Option<u64>,
    pub mode: Option<u32>,
    pub modified: Option<i64>,
    /// The time on the clock of the packager, as if it were UTC, for a format
    /// that does not record the zone.
    pub clock: Option<i64>,
    pub owner: Owner,
    pub group: Owner,
    pub device: Option<(u32, u32)>,
    /// Where its header is, in the file or in the decoded payload.
    pub offset: u64,
    pub codec: Option<&'static str>,
    pub body: Body,
    pub check: Option<Check>,
    /// A digest of the archive covers the name, the kind and the link, and
    /// the open compared it. An entry without data has nothing else to
    /// check.
    pub attested: bool,
    /// The data was compared when the archive was opened, as part of
    /// something larger that a digest covers.
    pub compared: bool,
    /// The call filter of Inno Setup is to be undone.
    pub calls: bool,
    /// Facts of this format besides those above.
    pub facts: Vec<(&'static str, String)>,
    pub warnings: Vec<String>,
}

impl Item {
    pub(super) fn new(name: Vec<u8>, kind: Kind) -> Self {
        Self {
            name,
            utf8: false,
            path: None,
            folder: None,
            kind,
            target: Vec::new(),
            shares: None,
            lead: None,
            repeated: false,
            size: 0,
            packed: None,
            mode: None,
            modified: None,
            clock: None,
            owner: Owner::default(),
            group: Owner::default(),
            device: None,
            offset: 0,
            codec: None,
            body: Body::None,
            check: None,
            attested: false,
            compared: false,
            calls: false,
            facts: Vec::new(),
            warnings: Vec::new(),
        }
    }

    /// The same member shown in `folder`.
    pub(super) fn inside(mut self, folder: &Arc<str>) -> Self {
        self.folder = (!folder.is_empty()).then(|| Arc::clone(folder));
        self
    }

    /// What Info shows.
    pub(super) fn details(&self) -> Vec<FormatDetail> {
        let mut details = vec![FormatDetail::new("Member type", self.kind.label())];
        let mut push = |label, value| details.push(FormatDetail::new(label, value));
        if let Some(mode) = self.mode {
            push("Mode", format!("{mode:04o}"));
        }
        if let Some(owner) = self.owner.label() {
            push("Owner", owner);
        }
        if let Some(group) = self.group.label() {
            push("Group", group);
        }
        if let Some((major, minor)) = self.device {
            push("Device", format!("{major}, {minor}"));
        }
        if let Some(check) = &self.check {
            push(
                "Recorded check",
                format!("{}: {}", check.label(), check.value()),
            );
        }
        for (label, value) in &self.facts {
            push(label, value.clone());
        }
        push("Header offset", self.offset.to_string());
        details
    }
}

/// A list of members, in the order the document shows them.
#[derive(Debug)]
pub(super) enum Section {
    Items(Vec<Item>),
    /// The members of the TAR that is the content of `part`.
    Tar {
        part: usize,
        tar: Box<TarPart>,
        folder: Option<Arc<str>>,
        /// MD5 digests a package lists for its files, by member. Only a test
        /// compares them: they are the maintainer's list, not a check that
        /// the format makes.
        listed: HashMap<usize, Check>,
    },
}

/// Everything a format's reader found.
#[derive(Debug, Default)]
pub(super) struct Contents {
    /// Fingerprint of decoded tables when entry headers alone cannot
    /// identify the mapping from a displayed name to its stored data.
    pub index_digest: Option<[u8; 32]>,
    /// The code page of names that are not UTF-8, when something in the
    /// archive points to one.
    pub code_page: Option<CodePage>,
    /// Thin AR members or installer chunks read from companion files.
    pub external: Option<Box<super::external::Files>>,
    /// The password of an installer with encrypted files.
    pub protection: Option<Box<super::inno::Protection>>,
    pub parts: Vec<Part>,
    pub sections: Vec<Section>,
    /// What Info shows for the document.
    pub facts: Vec<FormatDetail>,
    /// What the open checked and what a read or a test checks, in words.
    pub checks: Vec<String>,
    pub warnings: Vec<String>,
    /// Those of the warnings that an extraction repeats: see
    /// `ArchiveSession::cautions`.
    pub cautions: Vec<String>,
    /// What is damaged, or missing from a cut file. The entries listed are
    /// read as they are.
    pub damage: Option<String>,
    /// Whether the damage can be in the data of any file: see
    /// `ArchiveSession::contents_in_doubt`.
    pub doubt: bool,
    /// Data in the file that is no part of what is listed.
    pub unlisted: Option<String>,
    /// The top folder is the top of the file system that this is unpacked to.
    pub from_top: bool,
}

impl Contents {
    pub(super) fn fact(&mut self, label: &'static str, value: impl Into<String>) {
        self.facts.push(FormatDetail::new(label, value.into()));
    }

    /// Note damage, keeping the first.
    pub(super) fn damaged(&mut self, reason: impl Into<String>) {
        let reason = reason.into();
        self.warn(sentence(&reason));
        self.damage.get_or_insert(reason);
    }

    /// Note data that is not listed, and `clause` for [`Self::unlisted`]. It is no
    /// damage, but the user can miss something in it.
    pub(super) fn other_data(&mut self, note: String, clause: String) {
        if self.warn(note.clone()) {
            self.cautions.push(note);
        }
        self.unlisted.get_or_insert(clause);
    }

    /// Add a warning, unless the last one says the same of the part before.
    fn warn(&mut self, warning: String) -> bool {
        let new = self.warnings.last() != Some(&warning);
        if new {
            self.warnings.push(warning);
        }
        new
    }

    pub(super) fn len(&self) -> u64 {
        self.sections
            .iter()
            .map(|section| match section {
                Section::Items(items) => items.len() as u64,
                Section::Tar { tar, .. } => tar.len() as u64,
            })
            .sum()
    }
}

/// `reason`, a clause, as a sentence for a warning.
fn sentence(reason: &str) -> String {
    let mut characters = reason.chars();
    let first = characters
        .next()
        .map(|first| first.to_uppercase().collect::<String>())
        .unwrap_or_default();
    format!("{first}{}.", characters.as_str())
}

/// Which member an entry is.
#[derive(Clone, Copy, Debug)]
pub(super) enum Place {
    Item {
        section: usize,
        item: usize,
    },
    /// `data` is the member whose data the entry reads.
    Tar {
        section: usize,
        member: usize,
        data: usize,
    },
}

pub(super) struct Built {
    pub entries: Vec<ArchiveEntry>,
    /// The member of each entry, by entry ID.
    pub places: Vec<Place>,
    pub skips: HashMap<EntryId, SkipReason>,
    pub apple_double: HashMap<EntryId, AppleDoubleContent>,
    pub warnings: Vec<String>,
}

/// The entries of `contents`, with names read by `policy`. `replaces` says
/// whether a later member of a name replaces an earlier one on extraction.
pub(super) fn build(
    contents: &Contents,
    replaces: bool,
    policy: &FilenamePolicy,
    (cancel, progress): (&CancellationToken, &OpenProgressSink),
) -> Result<Built, ArchiveError> {
    let mut built = Built {
        entries: Vec::new(),
        places: Vec::new(),
        skips: HashMap::new(),
        apple_double: HashMap::new(),
        warnings: Vec::new(),
    };
    let total = contents.len();
    // Duplicates are looked for across the lists; within a TAR its own
    // listing has found them.
    let mut seen: HashMap<String, EntryId> = HashMap::new();
    let with_items = contents
        .sections
        .iter()
        .any(|section| matches!(section, Section::Items(_)));
    for (section, list) in contents.sections.iter().enumerate() {
        match list {
            Section::Tar {
                part, tar, folder, ..
            } => {
                let outer = contents.parts[*part]
                    .layers
                    .last()
                    .and_then(|layer| match layer {
                        Layer::Stream(format) => Some(*format),
                        Layer::Apple(_)
                        | Layer::SetupLzma
                        | Layer::SetupLzma2
                        | Layer::NsisBzip2
                        | Layer::NsisDeflate => None,
                    });
                let first = built.entries.len() as EntryId;
                let TarPartEntries {
                    mut entries,
                    members,
                    data,
                    skips,
                    apple_double,
                } = tar.entries(policy, first, outer, (cancel, progress))?;
                for entry in &mut entries {
                    if let Some(folder) = folder {
                        entry.name.display.insert_str(0, folder);
                    }
                    if with_items {
                        seen.entry(entry.name.display.clone()).or_insert(entry.id);
                    }
                }
                built.entries.append(&mut entries);
                built
                    .places
                    .extend(
                        members
                            .into_iter()
                            .zip(data)
                            .map(|(member, data)| Place::Tar {
                                section,
                                member,
                                data,
                            }),
                    );
                built.skips.extend(skips);
                built.apple_double.extend(apple_double);
            }
            Section::Items(items) => {
                let first = built.entries.len() as EntryId;
                let mut names = 0;
                for (index, item) in items.iter().enumerate() {
                    names += item.name.len();
                    if index % 1024 == 0 || names > 1024 * 1024 {
                        names = 0;
                        cancel.check()?;
                        progress.report(OpenProgress::entries(
                            OpenPhase::Listing,
                            built.entries.len() as u64,
                            Some(total),
                        ));
                    }
                    let id = built.entries.len() as EntryId;
                    let source = item.shares.map(|shared| first + shared as EntryId);
                    let mut entry = entry(contents, item, id, source, policy);
                    if matches!(item.kind, Kind::Other(_)) {
                        built.skips.insert(id, SkipReason::UnknownType);
                    }
                    match seen.get(&entry.name.display) {
                        // A folder that comes again is the same folder.
                        Some(&earlier)
                            if replaces
                                && entry.is_directory
                                && built.entries[earlier as usize].is_directory => {}
                        Some(earlier) if replaces => entry.warnings.push(format!(
                            "The name also occurs at entry {earlier}; extracting both writes the later one."
                        )),
                        Some(earlier) => entry.warnings.push(format!(
                            "The name also occurs at entry {earlier}. Neither replaces the other: extracting both to one folder gives one of them a new name."
                        )),
                        None => {
                            seen.insert(entry.name.display.clone(), id);
                        }
                    }
                    built.entries.push(entry);
                    built.places.push(Place::Item {
                        section,
                        item: index,
                    });
                }
            }
        }
    }
    cancel.check()?;
    progress.finish(OpenProgress::entries(
        OpenPhase::Listing,
        total,
        Some(total),
    ));
    Ok(built)
}

fn in_code_page(raw: &[u8], page: CodePage) -> Option<NameResolution> {
    if raw.is_ascii() {
        return None;
    }
    let number = page.number;
    let encoding = code_page::filename_encoding(number)?;
    Some(NameResolution {
        display: names::decode(raw, encoding)?,
        encoding: Some(encoding),
        provenance: NameProvenance::DetectedEncoding,
        state: match page.reason {
            CodePageReason::Languages => NameState::Resolved,
            CodePageReason::MostCommon | CodePageReason::Computer | CodePageReason::OneLanguage => {
                NameState::Provisional
            }
        },
        diagnostics: vec![format!(
            "The archive does not say how its names are encoded. This one is read in Windows code page {number}, {}. If it is wrong, select a filename encoding.",
            match page.reason {
                CodePageReason::MostCommon => "the most common one",
                CodePageReason::Computer => "which fits the computer that made the archive",
                CodePageReason::OneLanguage =>
                    "which belongs to one of the languages of the archive",
                CodePageReason::Languages => "which belongs to the language of the archive",
            }
        )],
        candidates: Vec::new(),
        selected_candidate: None,
    })
}

fn entry(
    contents: &Contents,
    item: &Item,
    id: EntryId,
    source: Option<EntryId>,
    policy: &FilenamePolicy,
) -> ArchiveEntry {
    let choice = policy.choice_for(id);
    let mut name = contents
        .code_page
        .filter(|_| !item.utf8 && choice.encoding.is_none())
        .and_then(|page| in_code_page(&item.name, page))
        .unwrap_or_else(|| part::resolve(&item.name, item.utf8, choice));
    if let Some(path) = item.path
        && name.provenance != NameProvenance::EscapedBytes
    {
        name.display = path(&name.display);
    }
    if item.kind == Kind::Directory
        && name.provenance != NameProvenance::EscapedBytes
        && !name.display.ends_with('/')
    {
        name.display.push('/');
    }
    if let Some(folder) = &item.folder {
        name.display.insert_str(0, folder);
    }
    let kind = match item.kind {
        Kind::File => EntryKind::File,
        Kind::Directory => EntryKind::Directory,
        Kind::Symlink => EntryKind::Symlink,
        _ => EntryKind::Special,
    };
    let link = match (&item.kind, source) {
        (Kind::Symlink, _) => Some(EntryLink::Symbolic {
            target: Some(part::resolve(&item.target, item.utf8, choice).display),
            directory: None,
            junction: false,
        }),
        (Kind::File, Some(source)) => Some(EntryLink::HardLink { source }),
        _ => None,
    };
    // A hard link has no size of its own, as in a TAR: the data counts once.
    let size = match (kind, source) {
        (EntryKind::File, None) => item.size,
        _ => 0,
    };
    // A shared compressed part has no length per file. Independent
    // chunks may record their own packed size, including codec properties.
    let (packed, codec) = match &item.body {
        Body::Range { part, .. } => {
            let part = &contents.parts[*part];
            let packed = item
                .packed
                .or_else(|| part.is_stored().then_some(item.size));
            (packed, Some(part.codec()))
        }
        Body::Alone { window, encoding } => (Some(window.length), encoding.codec()),
        _ => (item.packed, item.codec),
    };
    let permissions = item.mode.map(|mode| mode & 0o7777);
    let raw = hex_encode(&item.name);
    ArchiveEntry {
        id,
        raw_name_hex: raw.clone(),
        raw_extra_hex: String::new(),
        raw_comment_hex: String::new(),
        flags: 0,
        raw_local_name_hex: raw,
        raw_local_extra_hex: String::new(),
        local_flags: 0,
        compressed_size: packed.unwrap_or(0),
        size,
        compression_method: 0,
        crc32: 0,
        kind,
        // Extraction tells a device by its type, whatever mode it has.
        unix_mode: match (permissions, kind) {
            (None, EntryKind::Special) => Some(item.kind.type_bits()),
            (permissions, _) => permissions.map(|mode| item.kind.type_bits() | mode),
        }
        .filter(|mode| *mode != 0),
        posix_permissions: matches!(kind, EntryKind::File | EntryKind::Directory)
            .then_some(permissions)
            .flatten(),
        is_directory: kind == EntryKind::Directory,
        encrypted: matches!(item.body, Body::Range { part, .. } if contents.parts[part].encrypted),
        local_header_offset: item.offset,
        modified: item.modified.or(item.clock).and_then(part::utc_text),
        modified_time: ModifiedTime {
            utc_seconds: item.modified,
            dos_seconds: item.clock,
        },
        warnings: item.warnings.clone(),
        container: EntryFacts {
            size: Some(size),
            packed_size: packed,
            checksums: Vec::new(),
            codec: codec.map(Into::into),
        },
        link,
        name,
    }
}
