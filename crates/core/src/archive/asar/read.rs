//! The files of an ASAR archive: from its list when it opens, and their data
//! from the archive or from the folder beside it later.

use std::collections::HashMap;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::sync::Arc;

use arcforge_asar::{Checksum, Data, Entry, Header, Kind, Limits, relative_target};
use sha2::{Digest as _, Sha256};

use super::rewrite::EDITING;
use super::{FORMAT, NAME, STORED, failed, until_canceled};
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

/// A file whose data is not in the archive but beside it.
#[derive(Debug)]
enum Unpacked {
    /// Where it starts in the source, and its length.
    Found { at: u64, length: u64 },
    /// Why it is not read.
    Refused(String),
}

#[derive(Debug)]
pub(super) struct Archive {
    pub(super) list: arcforge_asar::Archive,
    /// The length of the list.
    list_bytes: usize,
    /// The files that are not in the archive, by the index of their entry.
    unpacked: HashMap<usize, Unpacked>,
    /// The folder with these files.
    pub(super) folder: String,
    pub(super) facts: Facts,
    /// The archive and the files beside it, when it has some.
    set: Option<Arc<SetSource>>,
    beside: Option<Arc<Parts>>,
    pub(super) own: Option<Own>,
}

/// The file that is the whole archive. Without one there is nothing that a
/// save could replace.
#[derive(Debug)]
pub(super) struct Own {
    pub file: Arc<HostFile>,
    pub revision: String,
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
    cut: usize,
    /// Entries of which the list does not say where their data is.
    damaged: usize,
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
    let list_limits = Limits::none()
        .with_max_list_bytes(limits.max_metadata_bytes)
        .with_max_entries(limits.max_entries);
    let header = Header::read(&mut reader, &list_limits).map_err(failed)?;
    let list = arcforge_asar::Archive::from_header(&header, &list_limits, until_canceled(cancel))
        .map_err(failed)?;
    let mut hash = Sha256::new();
    hash.update(b"ArcForge ASAR v1");
    hash.update(length.to_le_bytes());
    // The checksum of the list stands for the list.
    hash.update(list.header_sha256());

    let mut archive = Archive {
        list,
        list_bytes: header.json().len(),
        unpacked: HashMap::new(),
        folder: format!("{name}.unpacked"),
        facts: Facts::default(),
        set: None,
        beside: None,
        own: own.map(|file| Own {
            file,
            revision: String::new(),
        }),
    };
    drop(header);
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
        let total = self.list.entries().len();
        for index in 0..total {
            if index % 256 == 0 {
                cancel.check()?;
                progress.report(OpenProgress::entries(
                    OpenPhase::Reading,
                    index as u64,
                    Some(total as u64),
                ));
            }
            if self.list.data(index) == Some(Data::Unpacked) {
                let place = self.look_beside(index, &beside, &mut set)?;
                if let Unpacked::Found { length, .. } = place {
                    hash.update(length.to_le_bytes());
                }
                self.unpacked.insert(index, place);
            }
        }
        if set.count() == 1 {
            return Ok(archive);
        }
        let set = Arc::new(set);
        self.set = Some(Arc::clone(&set));
        self.beside = beside.parts();
        Ok(set)
    }

    /// Open the file that the list says is not in the archive. Its path in
    /// the folder is its path in the list. The resolver follows no link on
    /// the way, so the file is in that folder.
    fn look_beside(
        &self,
        index: usize,
        beside: &Beside<'_>,
        set: &mut SetSource,
    ) -> Result<Unpacked, ArchiveError> {
        let folder = &self.folder;
        let refused =
            |reason: &str| Unpacked::Refused(format!("the file is not in the archive: {reason}"));
        let Beside::Folder { access, parts, .. } = beside else {
            return Ok(refused(&format!(
                "the folder “{folder}” beside the archive has it. ArcForge looks there only when the archive is a file of its own"
            )));
        };
        let mut path: Vec<String> = self
            .lineage(index)
            .map(|entry| entry.name().to_owned())
            .collect();
        path.push(folder.clone());
        path.reverse();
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
                Ok(Unpacked::Found {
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

    /// An entry, the folder that it is in, the folder of that, and so on.
    fn lineage(&self, index: usize) -> impl Iterator<Item = &Entry> {
        let entries = self.list.entries();
        std::iter::successors(entries.get(index), |entry| entries.get(entry.parent()?))
    }

    fn count(&self, length: u64) -> Facts {
        let mut facts = Facts::default();
        let mut data = Vec::new();
        for (index, entry) in self.list.entries().iter().enumerate() {
            if !matches!(entry.kind(), Kind::File(_)) {
                continue;
            }
            facts.files += 1;
            facts.checked += usize::from(self.is_checked(index));
            match (self.list.data(index), self.unpacked.get(&index)) {
                (_, Some(place)) => {
                    facts.beside += 1;
                    facts.refused += usize::from(matches!(place, Unpacked::Refused(_)));
                }
                (Some(Data::Inside(place)), _) if !place.is_empty() => {
                    data.push((place.start, place.end));
                }
                (Some(Data::Cut), _) => facts.cut += 1,
                (Some(Data::Invalid(_)), _) => facts.damaged += 1,
                _ => {}
            }
        }
        data.sort_unstable();
        facts.shared = data
            .chunk_by(|a, b| a == b)
            .map(<[_]>::len)
            .filter(|&count| count > 1)
            .sum();
        // The data of a damaged entry, or of one that is not shown, would
        // look as if no file had it.
        let below_links = self
            .list
            .entries()
            .iter()
            .any(|entry| matches!(entry.kind(), Kind::Link(link) if link.hidden > 0));
        if facts.damaged > 0 || self.is_repeated() || below_links {
            return facts;
        }
        let mut end = self.list.data_start();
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

    /// Whether the list has a name twice in one folder.
    fn is_repeated(&self) -> bool {
        self.list
            .entries()
            .iter()
            .any(|entry| entry.overridden() > 0)
    }

    fn warnings(&self) -> Vec<String> {
        let mut warnings = Vec::new();
        if let Some(damage) = self.damage() {
            warnings.push(format!("The archive is damaged: {damage}."));
        }
        if let Some(unlisted) = self.unlisted() {
            warnings.push(format!("The file has {unlisted}."));
        }
        if self.is_repeated() {
            warnings.push(
                "The list has a name more than once in the same folder. Programs use only the last of these entries, so ArcForge shows only that one."
                    .into(),
            );
        }
        if self.list.entries().iter().any(is_not_unicode) {
            warnings.push(
                "The list has names that are not Unicode. “\u{fffd}” stands for what cannot be shown in them."
                    .into(),
            );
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

    fn node(&self, id: EntryId) -> Option<(usize, &Entry)> {
        let index = usize::try_from(id).ok()?;
        Some((index, self.list.entries().get(index)?))
    }

    /// The size that the file has now. A program that signs the app can
    /// change a file beside the archive after the list was written.
    fn size(&self, index: usize) -> u64 {
        match (self.unpacked.get(&index), self.list.entries()[index].kind()) {
            (Some(Unpacked::Found { length, .. }), _) => *length,
            (_, Kind::File(file)) => file.size,
            _ => 0,
        }
    }

    /// Whether a file beside the archive no longer has the size in the list.
    fn resized(&self, index: usize) -> Option<(u64, u64)> {
        match self.list.entries()[index].kind() {
            Kind::File(file) => {
                let found = self.size(index);
                (file.size != found).then_some((file.size, found))
            }
            _ => None,
        }
    }

    /// Whether reading the file compares a checksum.
    fn is_checked(&self, index: usize) -> bool {
        matches!(
            self.list.entries()[index].kind(),
            Kind::File(file) if matches!(file.checksum, Checksum::Sha256(_))
        ) && self.resized(index).is_none()
    }
}

/// Whether the list has half of a surrogate pair in the name, or bytes that
/// are not UTF-8.
fn is_not_unicode(entry: &Entry) -> bool {
    entry.raw_name() != entry.name().as_bytes()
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
            .is_some_and(|(_, entry)| *entry.kind() == Kind::Folder)
    }

    fn refusal(&self, id: EntryId) -> Option<&str> {
        match self.unpacked.get(&self.node(id)?.0)? {
            Unpacked::Refused(reason) => Some(reason),
            Unpacked::Found { .. } => None,
        }
    }

    /// A folder and a link have no data that a checksum could be missing for.
    fn checked(&self, id: EntryId) -> bool {
        self.node(id).is_some_and(|(index, entry)| {
            !matches!(entry.kind(), Kind::File(_)) || self.is_checked(index)
        })
    }

    fn window(&self, id: EntryId) -> Option<SourceWindow> {
        let (index, entry) = self.node(id)?;
        match (entry.kind(), self.list.data(index)?) {
            (Kind::File(file), Data::Inside(place)) if file.checksum == Checksum::None => {
                SourceWindow::new(place.start, file.size).ok()
            }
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
        match self
            .node(id)
            .and_then(|(index, _)| self.unpacked.get(&index))
        {
            Some(Unpacked::Found { at, length }) if *length > 0 => set.check_file_at(*at),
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
        let (index, entry) = self.node(id).ok_or(ArchiveError::EntryNotFound(id))?;
        reader.check()?;
        if !matches!(entry.kind(), Kind::File(_)) {
            return Ok(());
        }
        let mut file = match self.unpacked.get(&index) {
            None => self.list.read(index, reader),
            Some(Unpacked::Found { at, length }) => {
                reader.seek(SeekFrom::Start(*at))?;
                self.list.read_unpacked(index, reader, *length)
            }
            Some(Unpacked::Refused(reason)) => {
                return Err(ArchiveError::Unsupported(reason.clone()));
            }
        }
        .map_err(failed)?;
        let mut chunk = vec![0; CHUNK];
        loop {
            match file.read(&mut chunk) {
                Ok(0) => return Ok(()),
                Ok(count) => output.take(&chunk[..count])?,
                Err(error) => return Err(failed(error.into())),
            }
        }
    }

    fn properties(&self, entry: Option<EntryId>) -> ProviderMetadataProperties {
        let mut details = Vec::new();
        let mut detail = |label, value: String| details.push(FormatDetail::new(label, value));
        match entry {
            None => {
                let facts = &self.facts;
                detail("Length of the list", format!("{} bytes", self.list_bytes));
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
                if let Some((_, entry)) = self.node(id) {
                    match entry.kind() {
                        Kind::Link(link) => {
                            detail("Link in the archive", link.target.clone());
                        }
                        Kind::File(file) => {
                            if entry.is_unpacked() {
                                detail("Data", format!("Beside the archive, in “{}”", self.folder));
                            } else {
                                detail("Data", "In the archive".into());
                            }
                            if let Checksum::Sha256(sums) = &file.checksum
                                && sums.blocks.len() > 1
                            {
                                detail(
                                    "Blocks with a SHA-256",
                                    format!("{} of {} bytes", sums.blocks.len(), sums.block_size),
                                );
                            }
                        }
                        _ => {}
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
        self.list.entries().len()
    }

    fn entry(&self, id: EntryId, policy: &FilenamePolicy) -> Option<ArchiveEntry> {
        let (index, listed) = self.node(id)?;
        let folder = *listed.kind() == Kind::Folder;
        let data = self.list.data(index)?;
        let at = match &data {
            Data::Inside(place) => place.start,
            _ => 0,
        };
        let path = self.list.path(index)?;
        let mut shown = path.clone();
        if folder {
            shown.push('/');
        }
        let mut entry = derived::entry(
            id,
            shown,
            hex(listed.raw_name()),
            self.size(index),
            folder,
            at,
        );
        // JSON is UTF-8. A name that is not Unicode has been made readable,
        // and there is nothing that a choice of the user could improve.
        if !self.lineage(index).any(is_not_unicode) {
            entry.name = part::resolve(entry.name.display.as_bytes(), true, policy.choice_for(id));
        }
        if is_not_unicode(listed) {
            entry.warnings.push(
                "The name in the list is not Unicode. “\u{fffd}” stands for what cannot be shown."
                    .into(),
            );
        }
        match listed.overridden() {
            0 => {}
            1 => entry.warnings.push(
                "The list has another entry with this name before this one. No program uses it, so it is not shown."
                    .into(),
            ),
            more => entry.warnings.push(format!(
                "The list has {more} more entries with this name before this one. No program uses them, so they are not shown."
            )),
        }
        match listed.kind() {
            Kind::Link(link) => {
                entry.kind = EntryKind::Symlink;
                entry.container.codec = None;
                entry.link = Some(EntryLink::Symbolic {
                    target: Some(relative_target(&path, &link.target)),
                    directory: None,
                    junction: false,
                });
                if link.hidden > 0 {
                    entry.warnings.push(format!(
                        "The list also has entries below this link ({}). Electron does not use them: it looks where the link leads to.",
                        link.hidden
                    ));
                }
            }
            Kind::File(file) => {
                entry.container.codec = Some(STORED.into());
                if file.executable {
                    entry.unix_mode = Some(0o100_755);
                    entry.posix_permissions = Some(0o755);
                }
                match &file.checksum {
                    Checksum::Sha256(sums) => entry
                        .container
                        .checksums
                        .push(EntryChecksum::sha256(&sums.file)),
                    Checksum::Other(algorithm) => entry.warnings.push(format!(
                        "The list has a checksum of the file by “{algorithm}”, which ArcForge does not compare."
                    )),
                    _ => {}
                }
            }
            _ => entry.container.codec = None,
        }
        if let Some((listed, found)) = self.resized(index) {
            entry.warnings.push(format!(
                "The file beside the archive has {found} bytes and the list says {listed}. Signing an app changes its programs like this. The SHA-256 in the list is of the old file, so it is not compared."
            ));
        }
        if let Some(Unpacked::Refused(reason)) = self.unpacked.get(&index) {
            entry.warnings.push(format!("Not read: {reason}."));
        }
        match data {
            Data::Cut => entry
                .warnings
                .push("Damaged: the data of the file goes on past the end of the archive.".into()),
            Data::Invalid(problem) => entry.warnings.push(format!("Damaged: {problem}.")),
            _ => {}
        }
        Some(entry)
    }

    fn damage(&self) -> Option<String> {
        let Facts { cut, damaged, .. } = self.facts;
        let mut damage = Vec::new();
        match cut {
            0 => {}
            1 => damage.push("it ends before the end of 1 file in its list".into()),
            cut => damage.push(format!("it ends before the end of {cut} files in its list")),
        }
        match damaged {
            0 => {}
            1 => damage.push("1 entry of its list is damaged".into()),
            damaged => damage.push(format!("{damaged} entries of its list are damaged")),
        }
        (!damage.is_empty()).then(|| damage.join(", and "))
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
