//! The files of an ASAR archive: from its list when it opens, and their data
//! from the archive or from the folder beside it later.

use std::collections::HashSet;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::sync::Arc;

use sha2::{Digest as _, Sha256};

use super::list::{self, Checksum, Kind, LENGTHS, Node, Sha256Sums};
use super::rewrite::EDITING;
use super::{FORMAT, NAME, STORED, invalid};
use crate::archive::derived;
use crate::archive::members::{
    CHUNK, Costs, Decoded, MemberEdits, MemberFormat, MemberSession, entries, hex,
};
use crate::archive::provider::BudgetReader;
use crate::archive::registry::{ArchiveContents, OpenedArchive};
use crate::archive::source::{
    Beside, HostFile, PartSource, Parts, ReadMeter, ReadSource, SetSource, SidecarKind,
    SidecarReference, SourceWindow,
};
use crate::archive::tar::part;
use crate::archive::{
    ArchiveEntry, ArchiveError, ArchiveLimits, CancellationToken, EntryChecksum, EntryId,
    EntryKind, EntryLink, FilenamePolicy, FormatDetail, OpenPhase, OpenProgress, OpenProgressSink,
    ProviderMetadataProperties,
};

/// Where the data of a file is.
#[derive(Debug)]
pub(super) enum Place {
    /// In the archive, or what is wrong with the place that the list gives.
    Inside(Result<u64, &'static str>),
    /// In a file of its own beside the archive: where it starts in the
    /// source, and its length.
    Beside { at: u64, length: u64 },
    /// Beside the archive, and why it is not read.
    Refused(String),
    /// A folder or a link has no data.
    None,
}

#[derive(Debug)]
pub(super) struct Archive {
    pub(super) nodes: Vec<Node>,
    pub(super) places: Vec<Place>,
    /// The length of the list.
    pub(super) list: u32,
    pub(super) data_at: u64,
    /// The folder with the files that are not in the archive.
    pub(super) folder: String,
    pub(super) facts: Facts,
    /// The archive and the files beside it, when it has some.
    set: Option<Arc<SetSource>>,
    beside: Option<Arc<Parts>>,
    pub(super) own: Option<Own>,
    pub(super) unpacked: Unpacked,
}

/// The file that is the whole archive. Without one there is nothing that a
/// save could replace.
#[derive(Debug)]
pub(super) struct Own {
    pub file: Arc<HostFile>,
    /// The SHA-256 of the list that was read.
    pub list: [u8; 32],
    pub revision: String,
}

/// What lies beside the archive and is not changed with it.
#[derive(Debug, Default)]
pub(super) struct Unpacked {
    /// The paths of the folders that the list marks.
    pub folders: HashSet<String>,
    /// For each entry, whether it or something in it is beside the archive.
    pub holds: Vec<bool>,
}

impl Unpacked {
    fn of(nodes: &[Node]) -> Self {
        let mut unpacked = Self {
            folders: HashSet::new(),
            holds: vec![false; nodes.len()],
        };
        for (index, node) in nodes.iter().enumerate().filter(|(_, node)| node.unpacked) {
            if node.kind == Kind::Folder {
                unpacked.folders.insert(list::path(nodes, index).join("/"));
                continue;
            }
            let mut at = Some(index);
            while let Some(index) = at.filter(|&index| !unpacked.holds[index]) {
                unpacked.holds[index] = true;
                at = nodes[index].parent.map(|parent| parent as usize);
            }
        }
        unpacked
    }
}

/// What Info and Test say of the whole archive.
#[derive(Debug, Default)]
pub(super) struct Facts {
    files: usize,
    checked: usize,
    beside: usize,
    /// Files beside the archive that cannot be read.
    pub refused: usize,
    /// Files whose data another file has too.
    shared: usize,
    /// Files whose data goes on past the end of the archive.
    pub cut: usize,
    /// Bytes that belong to no file.
    unlisted: u64,
}

/// What opening the archive needs.
pub(super) struct Opening<'a> {
    pub source: Arc<dyn ReadSource>,
    /// The same file, when it is the whole archive.
    pub own: Option<Arc<HostFile>>,
    pub name: &'a str,
    pub beside: Beside<'a>,
    pub meter: &'a ReadMeter,
    pub policy: &'a FilenamePolicy,
    pub limits: &'a ArchiveLimits,
    pub cancel: &'a CancellationToken,
    pub progress: &'a OpenProgressSink,
}

pub(super) fn open(opening: Opening<'_>) -> Result<OpenedArchive, ArchiveError> {
    let (contents, metadata_revision, session) = read(opening)?;
    let disabled = if session.format.edit_blocker().is_some() {
        EDITING.to_vec()
    } else {
        Vec::new()
    };
    Ok(OpenedArchive {
        format: FORMAT.into(),
        metadata_revision,
        contents,
        disabled,
        session: Arc::new(session),
    })
}

/// The entries of an archive, its revision and its session.
pub(super) fn read(
    opening: Opening<'_>,
) -> Result<(ArchiveContents, String, MemberSession<Archive>), ArchiveError> {
    let Opening {
        source,
        own,
        name,
        beside,
        meter,
        policy,
        limits,
        cancel,
        progress,
    } = opening;
    progress.report(OpenProgress::bytes(OpenPhase::Reading, 0, None));
    let mut reader =
        BudgetReader::over_source(Arc::clone(&source), Some(meter.clone()), limits, cancel);
    let length = source.len();
    let mut lengths = [0; LENGTHS + 1];
    if length < lengths.len() as u64 {
        return Err(invalid("it ends before its list"));
    }
    reader.read_exact(&mut lengths)?;
    let frame = list::frame(&lengths)
        .ok_or_else(|| invalid("the lengths at its start do not fit each other"))?;
    if frame.data_at > length {
        return Err(invalid("it ends inside its list"));
    }
    if u64::from(frame.list) > limits.max_metadata_bytes {
        return Err(ArchiveError::LimitExceeded("ASAR list bytes".into()));
    }
    let mut json = Vec::new();
    json.try_reserve_exact(frame.list as usize)
        .map_err(|_| ArchiveError::LimitExceeded("memory for the ASAR list".into()))?;
    json.resize(frame.list as usize, 0);
    reader.seek(SeekFrom::Start(LENGTHS as u64))?;
    for chunk in json.chunks_mut(CHUNK) {
        reader.read_exact(chunk)?;
    }
    let nodes = list::parse(&json, limits, cancel)?;
    let mut hash = Sha256::new();
    hash.update(b"ArcForge ASAR v1");
    hash.update(length.to_le_bytes());
    hash.update(&json);
    let own = own.map(|file| Own {
        file,
        list: Sha256::digest(&json).into(),
        revision: String::new(),
    });
    drop(json);

    let mut archive = Archive {
        places: Vec::with_capacity(nodes.len()),
        unpacked: Unpacked::of(&nodes),
        own,
        nodes,
        list: frame.list,
        data_at: frame.data_at,
        folder: format!("{name}.unpacked"),
        facts: Facts::default(),
        set: None,
        beside: None,
    };
    let source = archive.find(source, beside, &mut hash, cancel, progress)?;
    archive.facts = archive.count(length);
    let entries = entries(&archive, policy, cancel, progress)?;
    source.check_unchanged()?;
    let uncompressed_size = entries
        .iter()
        .fold(0_u64, |sum, entry| sum.saturating_add(entry.size));
    let revision = format!("{:x}", hash.finalize());
    if let Some(own) = &mut archive.own {
        own.revision.clone_from(&revision);
    }
    Ok((
        ArchiveContents {
            entries,
            compressed_size: length,
            uncompressed_size,
            comment_hex: String::new(),
            warnings: archive.warnings(),
        },
        revision,
        MemberSession {
            source,
            format: archive,
            opened_read: reader.bytes_read(),
        },
    ))
}

/// Read a session from `file`, which is its archive under another name.
pub(super) fn rebind(
    session: &mut MemberSession<Archive>,
    file: Arc<HostFile>,
) -> Result<(), ArchiveError> {
    let source: Arc<dyn ReadSource> = Arc::clone(&file) as _;
    session.source = match &session.format.set {
        Some(set) => {
            let set = Arc::new(set.rebound(source)?);
            session.format.set = Some(Arc::clone(&set));
            set
        }
        None => source,
    };
    if let Some(own) = &mut session.format.own {
        own.file = file;
    }
    Ok(())
}

impl Archive {
    /// Find where the data of each file is. Returns the source that has all
    /// of it: the archive, and after it the files beside it.
    fn find(
        &mut self,
        archive: Arc<dyn ReadSource>,
        beside: Beside<'_>,
        hash: &mut Sha256,
        cancel: &CancellationToken,
        progress: &OpenProgressSink,
    ) -> Result<Arc<dyn ReadSource>, ArchiveError> {
        let mut set = SetSource::with_companions(&archive)?;
        set.push(Arc::clone(&archive))?;
        let total = self.nodes.len() as u64;
        for index in 0..self.nodes.len() {
            if index % 256 == 0 {
                cancel.check()?;
                progress.report(OpenProgress::entries(
                    OpenPhase::Reading,
                    index as u64,
                    Some(total),
                ));
            }
            let place = match self.nodes[index].kind {
                Kind::Folder | Kind::Link { .. } => Place::None,
                Kind::File {
                    size,
                    offset: Some(offset),
                    ..
                } => Place::Inside(self.inside(offset, size, archive.len())),
                Kind::File { offset: None, .. } => {
                    let place = self.beside(index, &beside, &mut set)?;
                    if let Place::Beside { length, .. } = place {
                        hash.update(length.to_le_bytes());
                    }
                    place
                }
            };
            self.places.push(place);
        }
        if set.count() == 1 {
            return Ok(archive);
        }
        let set = Arc::new(set);
        self.set = Some(Arc::clone(&set));
        self.beside = beside.parts();
        Ok(set)
    }

    fn inside(&self, offset: u64, size: u64, length: u64) -> Result<u64, &'static str> {
        self.data_at
            .checked_add(offset)
            .filter(|at| at.checked_add(size).is_some_and(|end| end <= length))
            .ok_or("the data of the file goes on past the end of the archive")
    }

    /// Open the file that the list says is not in the archive. Its path in
    /// the folder is its path in the list. The resolver follows no link on
    /// the way, so the file is in that folder.
    fn beside(
        &self,
        index: usize,
        beside: &Beside<'_>,
        set: &mut SetSource,
    ) -> Result<Place, ArchiveError> {
        let folder = &self.folder;
        let refused =
            |reason: &str| Place::Refused(format!("the file is not in the archive: {reason}"));
        let Beside::Folder { access, parts, .. } = beside else {
            return Ok(refused(&format!(
                "the folder “{folder}” beside the archive has it. ArcForge looks there only when the archive is a file of its own"
            )));
        };
        let names = list::path(&self.nodes, index);
        let path = std::iter::once(folder.as_str())
            .chain(names)
            .map(str::to_owned)
            .collect();
        let found = parts.resolve(
            SidecarKind::Loose,
            SidecarReference::Below(path),
            &[access.selected],
            &access.budget,
        );
        match found {
            Ok(file) => {
                let file: Arc<dyn ReadSource> = Arc::new(PartSource::new(Arc::clone(parts), file));
                let length = file.len();
                Ok(Place::Beside {
                    at: set.push(file)?,
                    length,
                })
            }
            Err(ArchiveError::MissingSidecar { .. }) => Ok(refused(&format!(
                "it should be in the folder “{folder}” beside the archive, and it is not there"
            ))),
            Err(ArchiveError::SidecarDenied { reason, .. }) => Ok(refused(&format!(
                "it is in the folder “{folder}” beside the archive and is not read from there: {reason}"
            ))),
            Err(error) => Err(error),
        }
    }

    fn count(&self, length: u64) -> Facts {
        let mut facts = Facts::default();
        let mut data = Vec::new();
        for (index, node) in self.nodes.iter().enumerate() {
            let Kind::File { size, .. } = node.kind else {
                continue;
            };
            facts.files += 1;
            facts.checked += usize::from(self.sums(index).is_some());
            match self.places[index] {
                Place::Inside(Ok(at)) if size > 0 => data.push((at, at + size)),
                Place::Inside(Err(_)) => facts.cut += 1,
                Place::Beside { .. } => facts.beside += 1,
                Place::Refused(_) => {
                    facts.beside += 1;
                    facts.refused += 1;
                }
                Place::Inside(Ok(_)) | Place::None => {}
            }
        }
        data.sort_unstable();
        facts.shared = data
            .chunk_by(|a, b| a == b)
            .map(<[_]>::len)
            .filter(|&count| count > 1)
            .sum();
        let mut end = self.data_at;
        for (from, to) in data {
            facts.unlisted += from.saturating_sub(end);
            end = end.max(to);
        }
        // What is left of a file that is cut off is no unknown data.
        if facts.cut == 0 {
            facts.unlisted += length.saturating_sub(end);
        }
        facts
    }

    fn warnings(&self) -> Vec<String> {
        let mut warnings = Vec::new();
        if let Some(damage) = self.damage() {
            warnings.push(format!("The archive is damaged: {damage}."));
        }
        if let Some(unlisted) = self.unlisted() {
            warnings.push(format!("The file has {unlisted}."));
        }
        let folder = &self.folder;
        match self.facts.refused {
            0 => {}
            1 => warnings.push(format!(
                "1 file belongs to the folder “{folder}” beside the archive and cannot be read. Its details say why."
            )),
            count => warnings.push(format!(
                "{count} files belong to the folder “{folder}” beside the archive and cannot be read. Their details say why."
            )),
        }
        warnings
    }

    /// The length of the file that is the archive, without those beside it.
    pub(super) fn length(&self) -> u64 {
        self.own.as_ref().map_or(0, |own| own.file.len())
    }

    fn node(&self, id: EntryId) -> Option<(usize, &Node)> {
        let index = usize::try_from(id).ok()?;
        Some((index, self.nodes.get(index)?))
    }

    /// The size that the file has now. A program that signs the app can
    /// change a file beside the archive after the list was written.
    fn size(&self, index: usize) -> u64 {
        match (&self.nodes[index].kind, &self.places[index]) {
            (_, Place::Beside { length, .. }) => *length,
            (Kind::File { size, .. }, _) => *size,
            _ => 0,
        }
    }

    /// Whether a file beside the archive no longer has the size in the list.
    fn resized(&self, index: usize) -> Option<(u64, u64)> {
        match (&self.nodes[index].kind, &self.places[index]) {
            (Kind::File { size, .. }, Place::Beside { length, .. }) if size != length => {
                Some((*size, *length))
            }
            _ => None,
        }
    }

    /// The checksums that reading the file compares.
    pub(super) fn sums(&self, index: usize) -> Option<&Sha256Sums> {
        match &self.nodes[index].kind {
            Kind::File {
                checksum: Checksum::Sha256(sums),
                ..
            } if self.resized(index).is_none() => Some(sums),
            _ => None,
        }
    }

    /// What a link leads to, from the folder that it is in, as a system
    /// writes it. The list has it from the top of the archive.
    fn target(&self, index: usize, link: &str) -> String {
        target_from(&list::path(&self.nodes, index).join("/"), link)
    }
}

/// What `link`, a path from the top of the archive, is for a link at `path`.
pub(super) fn target_from(path: &str, link: &str) -> String {
    let mut folder: Vec<&str> = path.split('/').collect();
    folder.pop();
    relative(&folder, link)
}

/// `link`, a path from the top of the archive, from inside `folder`. An
/// archive made on Windows has backslashes in it. No name can have one there.
pub(super) fn relative(folder: &[&str], link: &str) -> String {
    if link.starts_with(['/', '\\']) {
        return link.to_owned();
    }
    let mut names: Vec<&str> = Vec::new();
    let mut above = 0;
    for name in link.split(['/', '\\']) {
        match name {
            "" | "." => {}
            ".." if names.pop().is_none() => above += 1,
            ".." => {}
            name => names.push(name),
        }
    }
    let same = if above == 0 {
        folder
            .iter()
            .zip(&names)
            .take_while(|(left, right)| left == right)
            .count()
    } else {
        0
    };
    let mut path = vec![".."; folder.len() - same + above];
    path.extend(&names[same..]);
    if path.is_empty() {
        return ".".into();
    }
    path.join("/")
}

/// Compares a file with its SHA-256 and with those of its blocks, which
/// Electron reads one at a time.
pub(super) struct Checking<'a> {
    sums: &'a Sha256Sums,
    whole: Sha256,
    /// The block being read, its hash, and what is left of it. `None` when
    /// the file has one block, whose checksum is that of the file.
    block: Option<(usize, Sha256, u64)>,
}

impl<'a> Checking<'a> {
    pub fn new(sums: &'a Sha256Sums, size: u64) -> Result<Self, ArchiveError> {
        let needed = if sums.block == 0 {
            0
        } else {
            size.div_ceil(sums.block).max(1)
        };
        // Older versions of the asar program add an empty block when the
        // size is a multiple of a block.
        let empty = Sha256::digest([]);
        let more = sums.blocks.len() as u64 == needed + 1
            && size > 0
            && size.is_multiple_of(sums.block)
            && sums.blocks.last().is_some_and(|last| empty[..] == last[..]);
        if !sums.blocks.is_empty() && sums.blocks.len() as u64 != needed && !more {
            return Err(invalid(
                "a file has more or fewer checksums than blocks of data",
            ));
        }
        if needed == 1 && sums.blocks.first().is_some_and(|only| *only != sums.whole) {
            return Err(invalid("the two SHA-256 of a file are not the same"));
        }
        Ok(Self {
            sums,
            whole: Sha256::new(),
            block: (needed > 1 && !sums.blocks.is_empty()).then(|| (0, Sha256::new(), sums.block)),
        })
    }

    pub fn update(&mut self, mut bytes: &[u8]) -> Result<(), ArchiveError> {
        self.whole.update(bytes);
        while let Some((_, hash, left)) = &mut self.block
            && !bytes.is_empty()
        {
            let count = (*left).min(bytes.len() as u64) as usize;
            hash.update(&bytes[..count]);
            *left -= count as u64;
            bytes = &bytes[count..];
            if *left == 0 {
                self.end_block()?;
            }
        }
        Ok(())
    }

    fn end_block(&mut self) -> Result<(), ArchiveError> {
        if let Some((index, hash, left)) = &mut self.block {
            let found = std::mem::take(hash).finalize();
            if self.sums.blocks.get(*index).map(|sum| &sum[..]) != Some(&found[..]) {
                return Err(invalid(format_args!(
                    "the SHA-256 of block {} of a file does not match",
                    *index + 1
                )));
            }
            *index += 1;
            *left = self.sums.block;
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<(), ArchiveError> {
        if let Some((_, _, left)) = &self.block
            && *left < self.sums.block
        {
            self.end_block()?;
        }
        if self.whole.finalize()[..] != self.sums.whole[..] {
            return Err(invalid("the SHA-256 of a file does not match"));
        }
        Ok(())
    }
}

impl MemberFormat for Archive {
    const NAME: &'static str = NAME;
    const CHECKSUMS: bool = true;
    type State = ();

    fn costs(&self, id: EntryId) -> Option<Costs> {
        let size = self.size(self.node(id)?.0);
        Some(Costs {
            size: Some(size),
            packed: size,
            memory: CHUNK as u64,
            before: 0,
        })
    }

    fn is_directory(&self, id: EntryId) -> bool {
        self.node(id)
            .is_some_and(|(_, node)| node.kind == Kind::Folder)
    }

    fn refusal(&self, id: EntryId) -> Option<&str> {
        match &self.places[self.node(id)?.0] {
            Place::Refused(reason) => Some(reason),
            _ => None,
        }
    }

    /// A folder and a link have no data that a checksum could be missing for.
    fn checked(&self, id: EntryId) -> bool {
        self.node(id).is_some_and(|(index, node)| {
            !matches!(node.kind, Kind::File { .. }) || self.sums(index).is_some()
        })
    }

    fn window(&self, id: EntryId) -> Option<SourceWindow> {
        let (index, node) = self.node(id)?;
        match (&node.kind, &self.places[index]) {
            (
                Kind::File {
                    size,
                    checksum: Checksum::None,
                    ..
                },
                Place::Inside(Ok(at)),
            ) => SourceWindow::new(*at, *size).ok(),
            _ => None,
        }
    }

    /// The archive can have thousands of files beside it. Only the one that
    /// was read is looked at after a read.
    fn check_source(&self, id: EntryId, source: &dyn ReadSource) -> Result<(), ArchiveError> {
        let Some(set) = &self.set else {
            return source.check_unchanged();
        };
        set.check_file_at(0)?;
        match self.node(id).map(|(index, _)| &self.places[index]) {
            Some(Place::Beside { at, length }) if *length > 0 => set.check_file_at(*at),
            _ => Ok(()),
        }
    }

    fn decode(
        &self,
        id: EntryId,
        (): &mut (),
        reader: &mut BudgetReader,
        output: &mut dyn Decoded,
    ) -> Result<(), ArchiveError> {
        let (index, node) = self.node(id).ok_or(ArchiveError::EntryNotFound(id))?;
        reader.check()?;
        let Kind::File { checksum, .. } = &node.kind else {
            return Ok(());
        };
        let at = match &self.places[index] {
            Place::Inside(Ok(at)) | Place::Beside { at, .. } => *at,
            Place::Inside(Err(problem)) => return Err(invalid(problem)),
            Place::Refused(reason) => return Err(ArchiveError::Unsupported(reason.clone())),
            Place::None => return Ok(()),
        };
        if let Checksum::Invalid(problem) = checksum {
            return Err(invalid(format_args!(
                "the list is wrong for a file: {problem}"
            )));
        }
        let size = self.size(index);
        let mut checking = self
            .sums(index)
            .map(|sums| Checking::new(sums, size))
            .transpose()?;
        reader.seek(SeekFrom::Start(at))?;
        let mut chunk = vec![0; CHUNK];
        let mut left = size;
        while left > 0 {
            let part = &mut chunk[..left.min(CHUNK as u64) as usize];
            reader.read_exact(part)?;
            if let Some(checking) = &mut checking {
                checking.update(part)?;
            }
            output.take(part)?;
            left -= part.len() as u64;
        }
        checking.map_or(Ok(()), Checking::finish)
    }

    fn properties(&self, entry: Option<EntryId>) -> ProviderMetadataProperties {
        let mut details = Vec::new();
        let mut detail = |label, value: String| details.push(FormatDetail::new(label, value));
        match entry {
            None => {
                let facts = &self.facts;
                detail("Length of the list", format!("{} bytes", self.list));
                if facts.shared > 0 {
                    detail("Files with shared data", facts.shared.to_string());
                }
                if facts.beside > 0 {
                    let mut text = format!("{}, in “{}”", facts.beside, self.folder);
                    if facts.refused > 0 {
                        text.push_str(&format!(". {} of them cannot be read", facts.refused));
                    }
                    detail("Files beside the archive", text);
                }
                detail("Checks", self.checks().join(" "));
            }
            Some(id) => {
                if let Some((index, node)) = self.node(id) {
                    match &node.kind {
                        Kind::Link { target, .. } => {
                            detail("Link in the archive", target.to_string());
                        }
                        Kind::File { checksum, .. } => {
                            match &self.places[index] {
                                Place::Beside { .. } | Place::Refused(_) => detail(
                                    "Data",
                                    format!("Beside the archive, in “{}”", self.folder),
                                ),
                                _ => detail("Data", "In the archive".into()),
                            }
                            if let Checksum::Sha256(sums) = checksum
                                && sums.blocks.len() > 1
                            {
                                detail(
                                    "Blocks with a SHA-256",
                                    format!("{} of {} bytes", sums.blocks.len(), sums.block),
                                );
                            }
                        }
                        Kind::Folder => {}
                    }
                }
            }
        }
        ProviderMetadataProperties {
            header_encrypted: entry.is_none().then_some(false),
            volume_count: entry.is_none().then_some(1),
            decoded_comment: None,
            comment_encoding: None,
            format_details: details,
        }
    }

    fn checks(&self) -> Vec<String> {
        let Facts { files, checked, .. } = self.facts;
        vec![if checked == files {
            "Each file has a SHA-256 of all of it and of its blocks. They are compared when the file is read.".into()
        } else if checked == 0 {
            "No file has a SHA-256 that can be compared, so only the sizes are.".into()
        } else {
            format!(
                "{checked} of the {files} files have a SHA-256, which is compared when the file is read. For the others only the size is."
            )
        }]
    }

    fn count(&self) -> usize {
        self.nodes.len()
    }

    fn entry(&self, id: EntryId, policy: &FilenamePolicy) -> Option<ArchiveEntry> {
        let (index, node) = self.node(id)?;
        let folder = node.kind == Kind::Folder;
        let at = match self.places[index] {
            Place::Inside(Ok(at)) => at,
            _ => 0,
        };
        let mut entry = derived::entry(
            id,
            String::new(),
            hex(node.name.as_bytes()),
            self.size(index),
            folder,
            at,
        );
        let mut path = list::path(&self.nodes, index).join("/");
        if folder {
            path.push('/');
        }
        // JSON is UTF-8.
        entry.name = part::resolve(path.as_bytes(), true, policy.choice_for(id));
        match &node.kind {
            Kind::Folder => entry.container.codec = None,
            Kind::Link { target, below } => {
                entry.kind = EntryKind::Symlink;
                entry.container.codec = None;
                entry.link = Some(EntryLink::Symbolic {
                    target: Some(self.target(index, target)),
                    directory: None,
                    junction: false,
                });
                if *below > 0 {
                    entry.warnings.push(format!(
                        "The list also has entries below this link ({below}). Electron does not use them: it looks where the link leads to."
                    ));
                }
            }
            Kind::File {
                executable,
                checksum,
                ..
            } => {
                entry.container.codec = Some(STORED.into());
                if *executable {
                    entry.unix_mode = Some(0o100_755);
                    entry.posix_permissions = Some(0o755);
                }
                match checksum {
                    Checksum::Sha256(sums) => entry
                        .container
                        .checksums
                        .push(EntryChecksum::sha256(&sums.whole)),
                    Checksum::Other(algorithm) => entry.warnings.push(format!(
                        "The list has a checksum of the file by “{algorithm}”, which ArcForge does not compare."
                    )),
                    Checksum::None | Checksum::Invalid(_) => {}
                }
            }
        }
        if let Some((listed, found)) = self.resized(index) {
            entry.warnings.push(format!(
                "The file beside the archive has {found} bytes and the list says {listed}. Signing an app changes its programs like this. The SHA-256 in the list is of the old file, so it is not compared."
            ));
        }
        match &self.places[index] {
            Place::Refused(reason) => entry.warnings.push(format!("Not read: {reason}.")),
            Place::Inside(Err(problem)) => entry.warnings.push(format!("Damaged: {problem}.")),
            _ => {}
        }
        Some(entry)
    }

    fn damage(&self) -> Option<String> {
        match self.facts.cut {
            0 => None,
            1 => Some("it ends before the end of 1 file in its list".into()),
            cut => Some(format!("it ends before the end of {cut} files in its list")),
        }
    }

    fn unlisted(&self) -> Option<String> {
        (self.facts.unlisted > 0)
            .then(|| format!("{} bytes that no file in the list has", self.facts.unlisted))
    }

    fn shared_inputs(&self) -> Option<&Parts> {
        self.beside.as_deref()
    }

    fn edits(&self) -> Option<&dyn MemberEdits> {
        Some(self)
    }
}
