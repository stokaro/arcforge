//! Save deletions and renames to a TAR, raw or compressed (#79).
//!
//! The source is read once, from its start, through the stream decoder
//! when it is compressed. Each retained member's header records and data
//! are copied byte for byte, so everything a member carries is kept:
//! owners, times, permissions, extended attributes, ACLs, sparse maps and
//! PAX records this reader does not interpret. A renamed member gets new
//! name records in the place its name was stored (the header fields, a PAX
//! `path` or `GNU.sparse.name` record, or a GNU long-name record) and keeps
//! every other byte of its headers. A hard link follows its file when the
//! file is renamed, and deleting a file that a remaining hard link takes its
//! data from is refused. The headers of every member read are checked
//! against the listing, and a compressed source must pass its own check, so
//! a changed or damaged source is never written out.
//!
//! The output goes into the same private stage beside the destination as a
//! ZIP or RAR save, compressed again with the source's format at its
//! default level; a gzip stream keeps its stored name, time and comment.
//! Before publication the stage is read back member by member: copied
//! members must have the same header bytes, renamed ones the planned names
//! and the same other fields, and every member the CRC-32 of its data from
//! the source. The stage is then published as a ZIP save is: an exclusive
//! hard link for a new file, one atomic rename over a file being replaced.
//!
//! As for creating a TAR, the ZIP write limits do not apply: the work has
//! no time or size limit and stops when canceled.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{self, BufWriter, Seek};
use std::path::Path;
use std::sync::PoisonError;

use crc32fast::Hasher;
use same_file::Handle;

use super::super::destination::DestinationParent;
use super::super::metadata_policy::{
    MetadataAction, MetadataField, MetadataOperation, MetadataPolicy, MetadataRule,
    MetadataRuleGroup, MetadataScope,
};
use super::super::provider::{
    ExistingTarget, FileReview, ReviewBinding, RewriteFileStamp, SourceStamp, StagingZip,
    carry_file_metadata, review_id, verify_reviewed_stage,
};
use super::super::registry::{ArchiveProvider, ProviderSource, WrittenArchive};
use super::super::stream::{GzipHeader, StreamFormat, StreamWriteOptions};
use super::super::{
    ArchiveCapabilities, ArchiveEdits, ArchiveError, ArchiveLimits, CancellationToken, EditReport,
    EntryId, FilenameChoice, FilenamePolicy, Publication, ReviewRewrite, RewriteMetadataPreview,
};
use super::entries::trim_current;
use super::header::{self, BLOCK_BYTES, Block, HeaderFormat};
use super::input::{FileInput, PipeInput, ReadBudget, TarInput};
use super::parse::{self, Member, MemberKind, NameSource, WalkBudget, Walker};
use super::pax::{self, PaxRecord};
use super::session::TarSession;
use super::write::{Output, SpaceChecked, gnu_long, pax_header, truncated, ustar_split};
use super::{TarProvider, TarVariant};

const REWRITE_RULES: &[MetadataRule] = &[
    MetadataRule {
        field: MetadataField::ModificationTime,
        action: MetadataAction::Preserve,
        description: "Each retained member's header records are copied as they are; a renamed member keeps every field but its name.",
    },
    MetadataRule {
        field: MetadataField::Permissions,
        action: MetadataAction::Preserve,
        description: "Each retained member keeps its mode.",
    },
    MetadataRule {
        field: MetadataField::OtherTimes,
        action: MetadataAction::Preserve,
        description: "PAX and GNU access and change times are kept.",
    },
    MetadataRule {
        field: MetadataField::OwnershipAndAcls,
        action: MetadataAction::Preserve,
        description: "Owner and group names and IDs, and ACL records, are kept.",
    },
    MetadataRule {
        field: MetadataField::ExtendedAttributesAndResourceForks,
        action: MetadataAction::Preserve,
        description: "Extended attribute records and PAX records this reader does not interpret are kept.",
    },
    MetadataRule {
        field: MetadataField::LinksAndSpecialFiles,
        action: MetadataAction::Preserve,
        description: "Links, devices and FIFOs are kept. A hard link follows its file when the file is renamed; deleting a file a remaining hard link takes its data from is refused.",
    },
];

pub(super) const TAR_REWRITE_POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Rewrite,
    "Save copies each retained member's header records and data as they are, so names, times, owners, permissions, extended attributes, ACLs, sparse maps and unknown PAX records are kept; a renamed member gets new name records only. A compressed TAR is compressed again in its format at the default level; gzip keeps its stored name, time and comment.",
    &[MetadataRuleGroup {
        scope: MetadataScope::RetainedEntries,
        rules: REWRITE_RULES,
    }],
);

/// Why a save cannot keep everything this archive holds, or `None`.
pub(super) fn editing_blocker(session: &TarSession) -> Option<String> {
    if let Some(outer) = &session.outer {
        if !outer.format.writes() {
            return Some(format!(
                "ArcForge does not write {}s, so a save cannot compress the archive again in its own format",
                outer.format.label()
            ));
        }
        if outer.trailing.is_some() {
            return Some(format!(
                "data that is not part of the {} follows it, and a save would lose it",
                outer.format.label()
            ));
        }
        if !outer.checked() {
            return Some(format!(
                "the {} records no check of its data, so a save could not tell a damaged source from a good one",
                outer.format.label()
            ));
        }
    }
    if session.listing.trailing_data {
        return Some(
            "data that is not part of the archive follows its end marker, and a save would lose it"
                .into(),
        );
    }
    None
}

/// The archive's way of storing names, which a rename keeps.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Style {
    /// PAX records: any name.
    Pax,
    /// GNU long-name records: any name.
    Gnu,
    /// USTAR prefix and name fields: 255 bytes split at a folder.
    Ustar,
    /// One 100-byte field.
    Short,
}

fn style(variant: TarVariant, member: &Member) -> Style {
    if member.pax || variant == TarVariant::Pax && member.format == HeaderFormat::Ustar {
        Style::Pax
    } else if member.gnu || member.format == HeaderFormat::Gnu || variant == TarVariant::Gnu {
        Style::Gnu
    } else if member.format == HeaderFormat::Ustar {
        Style::Ustar
    } else {
        Style::Short
    }
}

impl TarSession {
    fn check_editable(&self) -> Result<(), ArchiveError> {
        match &self.edit_blocker {
            Some(reason) => Err(ArchiveError::Unsupported(format!(
                "this TAR archive cannot be edited: {reason}"
            ))),
            None => Ok(()),
        }
    }

    /// The bytes a renamed member stores: `name`, a path as ArcForge shows
    /// it, with the member's own leading `./` and trailing `/` conventions.
    fn stored_name(&self, member: &Member, name: &str) -> Result<Vec<u8>, ArchiveError> {
        let path = name.strip_suffix('/').unwrap_or(name);
        let refuse = |reason: String| ArchiveError::Unsupported(format!("{path}: {reason}"));
        if path.is_empty() {
            return Err(refuse("an entry needs a name".into()));
        }
        if path.contains('\0') {
            return Err(refuse("a TAR name cannot contain a NUL character".into()));
        }
        let current = trim_current(&member.name);
        let mut bytes = member.name[..member.name.len() - current.len()].to_vec();
        bytes.extend_from_slice(path.as_bytes());
        if member.name.ends_with(b"/") || member.kind == MemberKind::Directory && current.is_empty()
        {
            bytes.push(b'/');
        }
        check_fits(self, member, &bytes, false).map_err(refuse)?;
        Ok(bytes)
    }
}

/// Whether `bytes` fit where `member` stores its name (or, with `link`,
/// its link target).
fn check_fits(
    session: &TarSession,
    member: &Member,
    bytes: &[u8],
    link: bool,
) -> Result<(), String> {
    let style = style(session.variant, member);
    let sparse_name = !link && member.name_source == NameSource::SparseName;
    if !bytes.is_ascii() && session.legacy_names && style != Style::Pax && !sparse_name {
        return Err("this archive stores names in a legacy encoding, so a new name must be ASCII; PAX archives store any name".into());
    }
    let fits = match style {
        Style::Pax | Style::Gnu => true,
        _ if sparse_name => true,
        Style::Ustar if !link => ustar_split(bytes).is_some(),
        Style::Ustar | Style::Short => bytes.len() <= 100,
    };
    if fits {
        Ok(())
    } else if link {
        Err("the link target is longer than this archive's headers hold (100 bytes)".into())
    } else if style == Style::Ustar {
        Err("the name is longer than USTAR holds (100 bytes, or 255 split at a folder); save the files to a new PAX archive for longer names".into())
    } else {
        Err("the name is longer than this archive's headers hold (100 bytes)".into())
    }
}

pub(super) fn check_rename(
    session: &TarSession,
    entry: EntryId,
    name: &str,
) -> Result<(), ArchiveError> {
    session.check_editable()?;
    let member = session.member(entry)?;
    session.stored_name(&member, name).map(|_| ())
}

/// What a retained member must read back as.
#[derive(Debug)]
struct Expected {
    /// The listing index in the source.
    source: usize,
    /// Its entry ID in the source, for an entry.
    entry: Option<EntryId>,
    /// The header CRC when the headers are copied as they are.
    header_crc: Option<u32>,
    name: Vec<u8>,
    link: Vec<u8>,
    renamed: bool,
    /// CRC-32 of the stored content read from the source.
    content_crc: u32,
}

/// What to write in place of a member's header records.
#[derive(Clone, Debug, Default)]
struct Change {
    name: Option<Vec<u8>>,
    link: Option<Vec<u8>>,
}

/// A checked save that has written nothing yet.
struct Plan {
    target: DestinationParent,
    existing: Option<ExistingTarget>,
    source: Handle,
    source_stamp: SourceStamp,
    /// Listing indexes left out.
    removed: BTreeSet<usize>,
    /// New name records by listing index.
    changes: BTreeMap<usize, Change>,
    removed_entries: usize,
}

impl Plan {
    fn new(
        session: &TarSession,
        edits: ArchiveEdits<'_>,
        destination: &Path,
        publication: Publication,
        cancel: &CancellationToken,
    ) -> Result<Self, ArchiveError> {
        cancel.check()?;
        session.check_editable()?;
        let ArchiveEdits {
            removed,
            renamed,
            utf8,
            archive_comment,
            new_folders,
            files,
        } = edits;
        if !utf8.is_empty()
            || archive_comment.is_some()
            || !new_folders.is_empty()
            || !files.is_empty()
        {
            return Err(ArchiveError::Unsupported(
                "ArcForge can delete and rename TAR entries; other edits are not available for TAR yet".into(),
            ));
        }
        if edits.is_empty() {
            return Err(ArchiveError::Unsupported(
                "make at least one change to the TAR archive before saving".into(),
            ));
        }
        let entries = session.members.len() as EntryId;
        if let Some(&id) = removed.last().filter(|&&id| id >= entries) {
            return Err(ArchiveError::EntryNotFound(id));
        }
        let removed_members: BTreeSet<usize> = removed
            .iter()
            .map(|&id| session.members[id as usize])
            .collect();
        // New raw names by listing index, for renames and the links that
        // follow them.
        let mut names = BTreeMap::new();
        for (&id, name) in renamed {
            if removed.contains(&id) {
                continue;
            }
            let member = session.member(id)?;
            let index = *session
                .members
                .get(id as usize)
                .ok_or(ArchiveError::EntryNotFound(id))?;
            let bytes = session.stored_name(&member, name)?;
            if bytes != member.name {
                names.insert(index, bytes);
            }
        }
        let mut changes: BTreeMap<usize, Change> = names
            .iter()
            .map(|(&index, name)| {
                (
                    index,
                    Change {
                        name: Some(name.clone()),
                        link: None,
                    },
                )
            })
            .collect();
        // A hard link takes its data from the file it names.
        for (id, (&index, &data)) in session.members.iter().zip(&session.data).enumerate() {
            if data == index {
                continue;
            }
            cancel.check()?;
            let id = id as EntryId;
            if removed.contains(&id) {
                continue;
            }
            if removed_members.contains(&data) {
                let link = session.member(id)?;
                let file = session.listing.members.get(data)?;
                return Err(ArchiveError::Unsupported(format!(
                    "{} cannot be deleted: {} is a hard link to it and takes its data from it; delete both or neither",
                    String::from_utf8_lossy(trim_current(&file.name)),
                    String::from_utf8_lossy(trim_current(&link.name)),
                )));
            }
            if let Some(target) = names.get(&data) {
                let link = session.member(id)?;
                let current = trim_current(&link.link);
                let mut bytes = link.link[..link.link.len() - current.len()].to_vec();
                bytes.extend_from_slice(trim_current(target));
                check_fits(session, &link, &bytes, true).map_err(|reason| {
                    ArchiveError::Unsupported(format!(
                        "{}: {reason}",
                        String::from_utf8_lossy(trim_current(&link.name))
                    ))
                })?;
                changes.entry(index).or_default().link = Some(bytes);
            }
        }

        let target = DestinationParent::open_file(
            destination,
            "choose a TAR filename under an existing parent",
        )?;
        let source = {
            let file = session.file.lock().unwrap_or_else(PoisonError::into_inner);
            session.check_unchanged(&file)?;
            Handle::from_file(file.try_clone()?)?
        };
        let source_stamp = SourceStamp::from_metadata(source.as_file().metadata()?)?;
        let existing = if publication == Publication::NewFile {
            match target.parent.symlink_metadata(&target.leaf) {
                Ok(_) => return Err(target.exists_error()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => return Err(error.into()),
            }
        } else {
            Some(ExistingTarget::inspect(&target, &source, publication)?)
        };
        Ok(Self {
            target,
            existing,
            source,
            source_stamp,
            removed: removed_members,
            changes,
            removed_entries: removed.len(),
        })
    }

    fn publication(&self, requested: Publication) -> Publication {
        match &self.existing {
            Some(existing) if existing.is_source() => Publication::ReplaceSource,
            _ => requested,
        }
    }

    fn review(
        &self,
        session: &TarSession,
        policy: &FilenamePolicy,
        edits: ArchiveEdits<'_>,
        publication: Publication,
        cancel: &CancellationToken,
    ) -> Result<Review, ArchiveError> {
        let source = (self.source.as_file(), session.path.as_path());
        let file = FileReview::capture(source, &self.target, self.existing.as_ref())?;
        let mut report = RewriteMetadataPreview {
            metadata_revision: session.revision.clone(),
            review_id: None,
            destination: self.target.path.to_string_lossy().into_owned(),
            native_destination: self.target.path.clone(),
            publication: self.publication(publication),
            archive_comment: None,
            entries: Vec::new(),
            file_metadata: file.metadata(),
        };
        report.review_id = review_id(
            ReviewBinding {
                format: "tar",
                source: (&session.path, self.source.as_file(), &self.source_stamp),
                target: &self.target,
                existing: self.existing.as_ref(),
                file: &file,
                report: &report,
                policy,
                edits,
            },
            &|| cancel.check(),
        )?;
        file.verify(source, &self.target, self.existing.as_ref())?;
        Ok(Review { report, file })
    }
}

struct Review {
    report: RewriteMetadataPreview,
    file: FileReview,
}

pub(super) fn preview(
    session: &TarSession,
    policy: &FilenamePolicy,
    edits: ArchiveEdits<'_>,
    destination: &Path,
    publication: Publication,
    cancel: &CancellationToken,
) -> Result<RewriteMetadataPreview, ArchiveError> {
    let plan = Plan::new(session, edits, destination, publication, cancel)?;
    let review = plan.review(session, policy, edits, publication, cancel)?;
    let file = session.file.lock().unwrap_or_else(PoisonError::into_inner);
    session.check_unchanged(&file)?;
    Ok(review.report)
}

#[cfg(test)]
thread_local! {
    static BEFORE_PUBLISH: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}

/// Run `hook` on this thread just before the next save checks the source
/// for the last time and publishes its stage.
#[cfg(test)]
pub(super) fn before_next_publish(hook: impl FnOnce() + 'static) {
    BEFORE_PUBLISH.with(|slot| *slot.borrow_mut() = Some(Box::new(hook)));
}

pub(super) fn save(
    session: &TarSession,
    policy: &FilenamePolicy,
    edits: ArchiveEdits<'_>,
    destination: &Path,
    publication: Publication,
    cancel: &CancellationToken,
    review: Option<&ReviewRewrite<'_>>,
) -> Result<WrittenArchive, ArchiveError> {
    let plan = Plan::new(session, edits, destination, publication, cancel)?;
    let mut reviewed = review
        .map(|_| plan.review(session, policy, edits, publication, cancel))
        .transpose()?;
    let reported_publication = plan.publication(publication);
    let Plan {
        target,
        existing,
        source,
        removed,
        changes,
        removed_entries,
        ..
    } = plan;

    let mut staging = StagingZip::new(&target)?;
    let (file, written_identity) = staging.create_file()?;
    if let Some(existing) = &existing {
        existing.check_owner(&file.try_clone()?.into_std().metadata()?, &target)?;
    }
    let staged_path = staging.path();
    let expected = write(
        session,
        &removed,
        &changes,
        file.try_clone()?.into_std(),
        cancel,
    )?;
    let mut warnings = carry_file_metadata(
        &file,
        &staged_path,
        &target,
        existing.as_ref(),
        (source.as_file(), &session.path),
    )?;
    crate::durable::sync_all(&file)?;
    let bytes_written = file.metadata()?.len();
    let reviewed_stage = reviewed
        .as_ref()
        .map(|_| RewriteFileStamp::read(written_identity.as_file(), &staged_path))
        .transpose()?;
    drop(file);
    #[cfg(windows)]
    let written_identity = if reviewed_stage.is_some() {
        staging.seal_for_review(written_identity)?
    } else {
        written_identity
    };
    let identity = written_identity;

    staging.verify()?;
    let mut staged = staging.open_file()?;
    if Handle::from_file(staged.try_clone()?)? != identity {
        return Err(ArchiveError::DestinationChanged);
    }
    verify(session, &staged, bytes_written, &expected, cancel)?;
    let stamp = SourceStamp::from_metadata(staged.metadata()?)?;

    // Open the verified stage under its new name before publishing, so
    // nothing after publication can fail or be canceled. Entry IDs follow
    // the retained entries, so each keeps its name choice.
    let mut new_policy = policy.clone();
    new_policy.entries.clear();
    let retained: Vec<&Expected> = expected
        .iter()
        .filter(|item| item.entry.is_some())
        .collect();
    for (id, item) in retained.iter().enumerate() {
        if item.renamed {
            if policy.archive.recovery {
                new_policy
                    .entries
                    .insert(id as EntryId, FilenameChoice::default());
            }
        } else if let Some(choice) = item.entry.and_then(|entry| policy.entries.get(&entry)) {
            new_policy.entries.insert(id as EntryId, *choice);
        }
    }
    staged.rewind()?;
    let opened = TarProvider
        .open(
            ProviderSource {
                path: target.path.clone(),
                file: staged,
            },
            &new_policy,
            &ArchiveLimits::user_started(),
            cancel,
            None,
        )
        .map_err(|error| match error {
            ArchiveError::SourceChanged => ArchiveError::DestinationChanged,
            error => error,
        })?;
    if opened.contents.entries.len() != retained.len() {
        return Err(ArchiveError::DestinationChanged);
    }
    let descriptor = TarProvider.descriptor();
    let format = descriptor
        .variants
        .iter()
        .find(|variant| variant.id == opened.format)
        .cloned()
        .ok_or_else(|| ArchiveError::Unsupported("no descriptor for the written TAR".into()))?;
    let capabilities =
        ArchiveCapabilities::new(&descriptor, format).with_disabled(&opened.disabled);

    if let Some((accept, reviewed)) = review.zip(reviewed.as_mut()) {
        cancel.check()?;
        staging.verify_file(&identity, &stamp)?;
        verify_reviewed_stage(&identity, &staged_path, reviewed_stage.as_ref())?;
        reviewed.report.file_metadata.stage_verified = true;
        reviewed
            .report
            .file_metadata
            .stage_warnings
            .clone_from(&warnings);
        accept(&reviewed.report)?;
    }
    #[cfg(test)]
    if let Some(hook) = BEFORE_PUBLISH.with(|slot| slot.borrow_mut().take()) {
        hook();
    }
    {
        let file = session.file.lock().unwrap_or_else(PoisonError::into_inner);
        session.check_unchanged(&file)?;
    }
    staging.verify_file(&identity, &stamp)?;
    if let Some(reviewed) = &reviewed {
        reviewed.file.verify(
            (source.as_file(), &session.path),
            &target,
            existing.as_ref(),
        )?;
        verify_reviewed_stage(&identity, &staged_path, reviewed_stage.as_ref())?;
    } else if let Some(existing) = &existing {
        existing.verify_unchanged(&target)?;
    }
    cancel.check()?;
    if existing.is_some() {
        staging.replace(&identity)?;
    } else {
        staging.publish(&identity)?;
    }
    warnings.extend(target.sync_parent().err().map(|error| {
        format!("the new archive is published, but flushing its folder entry failed: {error}")
    }));
    drop(staging);
    let renamed = retained.iter().filter(|item| item.renamed).count();
    Ok(WrittenArchive {
        report: EditReport {
            destination: target.path.to_string_lossy().into_owned(),
            metadata_policy: Some(TAR_REWRITE_POLICY),
            publication: reported_publication,
            entries_removed: removed_entries,
            entries_renamed: renamed,
            entries_converted: 0,
            folders_created: 0,
            archive_comment_changed: false,
            files_added: 0,
            files_replaced: 0,
            folders_added: 0,
            entries_copied: 0,
            entries_retained: retained.len(),
            bytes_written,
            // Each retained member was read back with the CRC-32 of its
            // data in the source.
            retained_crc32_verified: true,
            // These count RAR files copied without decoding and the ones no
            // recovery record checked. A TAR member is not coded, and a
            // compressed TAR is decoded and checked whole, as for ZIP.
            retained_copied: 0,
            retained_unverified: 0,
            source_revalidated: false,
            post_commit_warnings: warnings,
        },
        metadata_revision: opened.metadata_revision,
        contents: opened.contents,
        policy: new_policy,
        capabilities,
        session: opened.session,
    })
}

/// The source, read once from its start.
enum Source {
    Raw(FileInput),
    Pipe(PipeInput),
}

impl Source {
    fn input(&mut self) -> &mut dyn TarInput {
        match self {
            Self::Raw(raw) => raw,
            Self::Pipe(pipe) => pipe,
        }
    }
}

fn budget(read_limit: &str, cancel: &CancellationToken) -> ReadBudget {
    ReadBudget {
        max_read: u64::MAX,
        read_limit: read_limit.into(),
        deadline: None,
        time_limit: "TAR save time".into(),
        cancel: cancel.clone(),
    }
}

/// The gzip header a save keeps.
fn gzip_header(session: &TarSession) -> Option<GzipHeader> {
    let outer = session.outer.as_ref()?;
    if outer.format != StreamFormat::Gzip {
        return None;
    }
    let latin1 = |text: &String| -> Option<Vec<u8>> {
        text.chars()
            .map(|char| u8::try_from(u32::from(char)).ok())
            .collect()
    };
    Some(GzipHeader {
        name: outer.facts.stored_name.as_ref().and_then(latin1),
        modified: outer
            .facts
            .stored_modified
            .and_then(|seconds| u32::try_from(seconds).ok())
            .unwrap_or(0),
        comment: outer.facts.stored_comment.as_ref().and_then(latin1),
    })
}

/// Read the source once and write the retained members into `file`.
fn write(
    session: &TarSession,
    removed: &BTreeSet<usize>,
    changes: &BTreeMap<usize, Change>,
    file: File,
    cancel: &CancellationToken,
) -> Result<Vec<Expected>, ArchiveError> {
    let source_file = session.reopen()?;
    let mut source = match &session.outer {
        None => Source::Raw(FileInput::new(
            source_file,
            session.stamp.length,
            budget("TAR source bytes", cancel),
        )?),
        Some(outer) => Source::Pipe(PipeInput::spawn(
            source_file,
            outer.format,
            &budget("compressed TAR source bytes", cancel),
        )?),
    };
    let compression = session.outer.as_ref().map(|outer| StreamWriteOptions {
        format: outer.format,
        level: outer.format.default_level().unwrap_or(0),
    });
    let mut output = Output::new(
        BufWriter::new(SpaceChecked::new(file)),
        compression.as_ref(),
        gzip_header(session).as_ref(),
    )?;
    let mut expected = Vec::new();
    let mut entry_ids = BTreeMap::new();
    for (id, &index) in session.members.iter().enumerate() {
        entry_ids.insert(index, id as EntryId);
    }
    let mut buffer = vec![0_u8; 256 * 1024];
    session.listing.members.for_each(|index, member| {
        cancel.check()?;
        let input = source.input();
        if input.position() != member.header_offset {
            return Err(ArchiveError::Unsupported(format!(
                "the archive has bytes between its members at byte {}, which a save would lose",
                input.position()
            )));
        }
        let length = usize::try_from(member.data_offset - member.header_offset)
            .map_err(|_| ArchiveError::LimitExceeded("TAR header records".into()))?;
        let mut group = vec![0_u8; length];
        if input.read_full(&mut group)? != length {
            return Err(ArchiveError::SourceChanged);
        }
        if crc32(&group) != member.header_crc {
            return Err(ArchiveError::SourceChanged);
        }
        let data = member.end_offset() - member.data_offset;
        if removed.contains(&index) {
            if input.skip(data)? != data {
                return Err(ArchiveError::SourceChanged);
            }
            return Ok(());
        }
        let change = changes.get(&index);
        let headers = match change {
            None => group,
            Some(change) => renamed_group(
                &group,
                member,
                session.variant,
                change.name.as_deref(),
                change.link.as_deref(),
            )
            .map_err(ArchiveError::Unsupported)?,
        };
        let writer = output.writer();
        writer.write_all(&headers)?;
        // The content is the data after a PAX 1.0 sparse map, without the
        // padding.
        let content = member.content_offset()..member.data_offset + member.stored_size;
        let mut hasher = Hasher::new();
        let mut at = member.data_offset;
        let end = member.end_offset();
        while at < end {
            cancel.check()?;
            let step = buffer
                .len()
                .min(usize::try_from(end - at).unwrap_or(usize::MAX));
            let read = input.read(&mut buffer[..step])?;
            if read == 0 {
                return Err(ArchiveError::SourceChanged);
            }
            writer.write_all(&buffer[..read])?;
            let from = content.start.clamp(at, at + read as u64);
            let to = content.end.clamp(at, at + read as u64);
            hasher.update(&buffer[(from - at) as usize..(to - at) as usize]);
            at += read as u64;
        }
        expected.push(Expected {
            source: index,
            entry: entry_ids.get(&index).copied(),
            header_crc: change.is_none().then_some(member.header_crc),
            name: change
                .and_then(|change| change.name.clone())
                .unwrap_or_else(|| member.name.clone()),
            link: change
                .and_then(|change| change.link.clone())
                .unwrap_or_else(|| member.link.clone()),
            renamed: change.is_some_and(|change| change.name.is_some()),
            content_crc: hasher.finalize(),
        });
        Ok(())
    })?;
    let input = source.input();
    if input.position() != session.listing.end_offset {
        return Err(ArchiveError::Unsupported(
            "the archive has bytes after its last member that are not an end marker".into(),
        ));
    }
    // A compressed source must pass its own check before anything read
    // from it is published.
    if let Source::Pipe(pipe) = &mut source {
        pipe.finish()?.map_err(ArchiveError::from)?;
    }
    let file = session.reopen()?;
    drop(file);
    let writer = output.finish()?;
    writer
        .into_inner()
        .map_err(|error| ArchiveError::from(error.into_error()))?
        .finish()?;
    Ok(expected)
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut hasher = Hasher::new();
    hasher.update(bytes);
    hasher.finalize()
}

/// One header record before a member's header.
enum Extension {
    Pax(Vec<PaxRecord>),
    LongName,
    LongLink,
    /// Copied as it is: a global header inside the group.
    Raw(Vec<u8>),
}

/// A member's header records with new name records: the same records in
/// the same order, each name written where the member stored it.
fn renamed_group(
    raw: &[u8],
    member: &Member,
    variant: TarVariant,
    name: Option<&[u8]>,
    link: Option<&[u8]>,
) -> Result<Vec<u8>, String> {
    let damaged = || "the member's header records changed".to_owned();
    let mut extensions = Vec::new();
    let mut at = 0;
    let header: Block = loop {
        let block: Block = raw
            .get(at..at + BLOCK_BYTES)
            .and_then(|block| block.try_into().ok())
            .ok_or_else(damaged)?;
        let typeflag = block[156];
        if !matches!(typeflag, b'x' | b'X' | b'g' | b'L' | b'K') {
            at += BLOCK_BYTES;
            break block;
        }
        let size = header::unsigned(&block[124..136])
            .ok()
            .flatten()
            .ok_or_else(damaged)?;
        let size = usize::try_from(size).map_err(|_| damaged())?;
        let end = at + BLOCK_BYTES + size.div_ceil(BLOCK_BYTES) * BLOCK_BYTES;
        let data = raw
            .get(at + BLOCK_BYTES..at + BLOCK_BYTES + size)
            .ok_or_else(damaged)?;
        extensions.push(match typeflag {
            b'x' | b'X' => Extension::Pax(pax::parse(data).map_err(|error| error.to_string())?),
            b'L' => Extension::LongName,
            b'K' => Extension::LongLink,
            _ => Extension::Raw(raw[at..end].to_vec()),
        });
        at = end;
    };
    let after = &raw[at..];
    let style = style(variant, member);
    let mut records: Vec<PaxRecord> = extensions
        .iter()
        .filter_map(|extension| match extension {
            Extension::Pax(records) => Some(records.clone()),
            _ => None,
        })
        .flatten()
        .collect();
    let mut block = header;
    let mut long_name = extensions
        .iter()
        .any(|extension| matches!(extension, Extension::LongName))
        .then(|| member.name.clone());
    let mut long_link = extensions
        .iter()
        .any(|extension| matches!(extension, Extension::LongLink))
        .then(|| member.link.clone());
    let prefix = member.format == HeaderFormat::Ustar;
    if let Some(name) = name {
        if member.name_source == NameSource::SparseName {
            let record = records
                .iter_mut()
                .rfind(|record| record.key == "GNU.sparse.name")
                .ok_or_else(damaged)?;
            record.value = name.to_vec();
        } else {
            block[0..100].fill(0);
            if prefix {
                block[345..500].fill(0);
            }
            let split = prefix.then(|| ustar_split(name)).flatten();
            match (style, split) {
                (Style::Pax, Some((head, tail))) if name.is_ascii() => {
                    records.retain(|record| record.key != "path");
                    block[..tail.len()].copy_from_slice(tail);
                    block[345..345 + head.len()].copy_from_slice(head);
                }
                (Style::Pax, _) if name.len() <= 100 && name.is_ascii() => {
                    records.retain(|record| record.key != "path");
                    block[..name.len()].copy_from_slice(name);
                }
                (Style::Pax, _) => {
                    records.retain(|record| record.key != "path");
                    records.push(PaxRecord::new("path", name));
                    let short = truncated(name, 100);
                    block[..short.len()].copy_from_slice(short);
                }
                (Style::Gnu, _) if name.len() <= 100 => {
                    long_name = None;
                    block[..name.len()].copy_from_slice(name);
                }
                (Style::Gnu, _) => {
                    long_name = Some(name.to_vec());
                    block[..100].copy_from_slice(&name[..100]);
                }
                (Style::Ustar, Some((head, tail))) => {
                    block[..tail.len()].copy_from_slice(tail);
                    block[345..345 + head.len()].copy_from_slice(head);
                }
                (_, _) if name.len() <= 100 => block[..name.len()].copy_from_slice(name),
                _ => return Err("the new name does not fit the member's header".into()),
            }
        }
    }
    if let Some(link) = link {
        block[157..257].fill(0);
        match style {
            Style::Pax if link.len() <= 100 && link.is_ascii() => {
                records.retain(|record| record.key != "linkpath");
                block[157..157 + link.len()].copy_from_slice(link);
            }
            Style::Pax => {
                records.retain(|record| record.key != "linkpath");
                records.push(PaxRecord::new("linkpath", link));
                let short = truncated(link, 100);
                block[157..157 + short.len()].copy_from_slice(short);
            }
            Style::Gnu if link.len() > 100 => {
                long_link = Some(link.to_vec());
                block[157..257].copy_from_slice(&link[..100]);
            }
            _ if link.len() <= 100 => {
                long_link = None;
                block[157..157 + link.len()].copy_from_slice(link);
            }
            _ => return Err("the new link target does not fit the member's header".into()),
        }
    }
    block[148..156].fill(b' ');
    header::seal(&mut block);

    let mtime = member.mtime.map_or(0, |time| time.seconds);
    let shown = long_name.as_deref().or(name).unwrap_or(&member.name);
    let mut out = Vec::with_capacity(raw.len() + 2 * BLOCK_BYTES);
    let mut pax_written = false;
    let mut name_written = false;
    let mut link_written = false;
    for extension in &extensions {
        match extension {
            Extension::Pax(_) if !pax_written => {
                pax_written = true;
                if !records.is_empty() {
                    pax_header(&mut out, shown, mtime, &records);
                }
            }
            Extension::Pax(_) => {}
            Extension::LongName => {
                name_written = true;
                if let Some(value) = &long_name {
                    gnu_long(&mut out, b'L', value);
                }
            }
            Extension::LongLink => {
                link_written = true;
                if let Some(value) = &long_link {
                    gnu_long(&mut out, b'K', value);
                }
            }
            Extension::Raw(bytes) => out.extend_from_slice(bytes),
        }
    }
    if !link_written && let Some(value) = &long_link {
        gnu_long(&mut out, b'K', value);
    }
    if !name_written && let Some(value) = &long_name {
        gnu_long(&mut out, b'L', value);
    }
    if !pax_written && !records.is_empty() {
        pax_header(&mut out, shown, mtime, &records);
    }
    out.extend_from_slice(&block);
    out.extend_from_slice(after);
    Ok(out)
}

/// Read the stage back and compare it with what was written: every member
/// in order, copied headers byte for byte, renamed ones field by field
/// against the listing, and every member's data CRC-32 against the source's.
fn verify(
    session: &TarSession,
    staged: &File,
    bytes_written: u64,
    expected: &[Expected],
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    let mismatch =
        |what: String| ArchiveError::InvalidArchive(format!("the written TAR archive {what}"));
    let mut stage = match &session.outer {
        None => Source::Raw(FileInput::new(
            staged.try_clone()?,
            bytes_written,
            budget("TAR verification input bytes", cancel),
        )?),
        Some(outer) => Source::Pipe(PipeInput::spawn(
            staged.try_clone()?,
            outer.format,
            &budget("TAR verification input bytes", cancel),
        )?),
    };
    let unlimited = WalkBudget {
        max_metadata: u64::MAX,
        max_members: u64::MAX,
    };
    let mut walker = Walker::new(unlimited);
    for want in expected {
        cancel.check()?;
        let written = walker
            .next(stage.input())?
            .ok_or_else(|| mismatch("ends early".into()))?;
        // The source member as the listing read it, with the same global
        // records applied.
        let listed = session.listing.members.get(want.source)?;
        let label = String::from_utf8_lossy(trim_current(&want.name)).into_owned();
        match want.header_crc {
            Some(crc) if written.header_crc != crc || listed.header_crc != crc => {
                return Err(mismatch(format!("does not keep the headers of {label}")));
            }
            Some(_) => {}
            None => {
                if written.name != want.name || written.link != want.link {
                    return Err(mismatch(format!("does not give {label} its new name")));
                }
                if !same_fields(&written, &listed) {
                    return Err(mismatch(format!("does not keep the fields of {label}")));
                }
            }
        }
        if written.stored_size != listed.stored_size || written.role != listed.role {
            return Err(mismatch(format!("changes the data of {label}")));
        }
        if content_crc(stage.input(), &written)? != want.content_crc {
            return Err(mismatch(format!("does not give back the data of {label}")));
        }
    }
    if walker.next(stage.input())?.is_some() {
        return Err(mismatch("has more members than were written".into()));
    }
    if walker.end != Some(parse::End::Marker) {
        return Err(mismatch("has no end marker".into()));
    }
    walker.scan_trailing(stage.input())?;
    if walker.trailing_data {
        return Err(mismatch("has data after its end marker".into()));
    }
    match &mut stage {
        Source::Pipe(pipe) => {
            let decoded = pipe.finish()?.map_err(ArchiveError::from)?;
            if decoded.input_bytes != bytes_written {
                return Err(mismatch("has bytes its decoder did not read".into()));
            }
        }
        Source::Raw(raw) => {
            if raw.position_in_file() != bytes_written {
                return Err(mismatch("is longer than its records".into()));
            }
        }
    }
    Ok(())
}

/// Every field a rename keeps.
fn same_fields(written: &Member, listed: &Member) -> bool {
    written.typeflag == listed.typeflag
        && written.kind == listed.kind
        && written.size == listed.size
        && written.mode == listed.mode
        && written.uid == listed.uid
        && written.gid == listed.gid
        && written.uname == listed.uname
        && written.gname == listed.gname
        && written.mtime == listed.mtime
        && written.atime == listed.atime
        && written.ctime == listed.ctime
        && written.device == listed.device
        && written.sparse == listed.sparse
        && written.xattrs == listed.xattrs
        && written.acls == listed.acls
        && written.other_keys == listed.other_keys
}

/// The CRC-32 of a member's stored content, read from where the walker
/// left the input to the end of its padding.
fn content_crc(input: &mut dyn TarInput, member: &Member) -> Result<u32, ArchiveError> {
    let mut hasher = Hasher::new();
    let mut buffer = vec![0_u8; 64 * 1024];
    let content_end = member.data_offset + member.stored_size;
    while input.position() < content_end {
        let step = buffer
            .len()
            .min(usize::try_from(content_end - input.position()).unwrap_or(usize::MAX));
        let read = input.read(&mut buffer[..step])?;
        if read == 0 {
            return Err(ArchiveError::InvalidArchive(
                "a TAR member ends before its data".into(),
            ));
        }
        hasher.update(&buffer[..read]);
    }
    let left = member.end_offset() - input.position();
    if input.skip(left)? != left {
        return Err(ArchiveError::InvalidArchive(
            "a TAR member ends inside its padding".into(),
        ));
    }
    Ok(hasher.finalize())
}
