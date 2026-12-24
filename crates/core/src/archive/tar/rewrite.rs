//! Save deletions and renames to a TAR, raw or compressed (#79).
//!
//! The source is read once, from its start, through the stream decoder
//! when it is compressed. Each retained member's header records and data
//! are copied byte for byte as they are read, so everything a member
//! carries is kept: owners, times, permissions, extended attributes, ACLs,
//! sparse maps and PAX records this reader does not interpret. A renamed
//! member gets new name records in the place its name was stored (the
//! header fields, a PAX `path` or `GNU.sparse.name` record in its last
//! extended header, the only one GNU tar reads, or a GNU long-name record)
//! and keeps every other byte of its headers; an extended header past
//! 16 MiB is rewritten through a file in a private folder of the session.
//! A deleted member's global headers stay, as the members after it need
//! them. A hard link follows its file when the file is renamed, and
//! deleting a member that a remaining hard link names is refused. The
//! headers of every member read are checked against the listing, and a
//! compressed source must pass its own check, so a changed or damaged
//! source is never written out.
//!
//! The output goes into the same private stage beside the destination as a
//! ZIP or RAR save, compressed again in the source's format with what its
//! header records kept where the writer can write it, and every other
//! change listed in the review (see `recompress`). Before publication the stage is read back member by member: copied
//! members must have the same header bytes, renamed ones the planned names,
//! every member the same fields with the same global records applied, and
//! the CRC-32 of its data from the source. The stage is then published as a ZIP save is: an exclusive
//! hard link for a new file, one atomic rename over a file being replaced.
//!
//! As for creating a TAR, the ZIP write limits do not apply: the work has
//! no time or size limit and stops when canceled.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{self, BufWriter, Read, Seek, Write};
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
use super::super::source::ListedFolder;
use super::super::write_budget::{WriteBudget, bounds_entries, check_entries};
use super::super::{
    ArchiveCapabilities, ArchiveEdits, ArchiveError, ArchiveLimits, CancellationToken, EditReport,
    EntryId, FilenameChoice, FilenamePolicy, Publication, ReviewRewrite, RewriteMetadataPreview,
    StreamLimits, WorkPhase, WorkProgressSink,
};
use super::entries::trim_current;
use super::header::{self, BLOCK_BYTES, Block, HeaderFormat};
use super::index::spill_file;
use super::input::{FileInput, PipeInput, ReadBudget, TarInput};
use super::parse::{self, Member, MemberKind, NameSource, Role, WalkBudget, Walker};
use super::pax::{PaxRecord, RecordReader, RecordSink};
use super::recompress::StreamPlan;
use super::session::TarSession;
use super::write::{
    Output, SpaceChecked, gnu_long, pax_block, pax_header, split_at_folder, truncated,
};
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
        description: "Links, devices and FIFOs are kept. A hard link follows its file when the file is renamed; deleting a member a remaining hard link names is refused.",
    },
];

pub(super) const TAR_REWRITE_POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Rewrite,
    "Save copies each retained member's header records and data as they are, so names, times, owners, permissions, extended attributes, ACLs, sparse maps and unknown PAX records are kept; a renamed member gets new name records only. A compressed TAR is compressed again in its format, keeping what its header records where the writer can: the gzip header with its name, time, comment, extra field, operating system and level flag, the zlib and bzip2 level, the XZ check type and the LZMA2 or lzip dictionary up to 8 MiB. The review lists every other change to the stream, such as several gzip members written as one, and asks before the save.",
    &[MetadataRuleGroup {
        scope: MetadataScope::RetainedEntries,
        rules: REWRITE_RULES,
    }],
);

/// Why a save cannot keep everything this archive holds, or `None`.
pub(super) fn editing_blocker(session: &TarSession) -> Option<String> {
    if let Some(damage) = &session.listing.damage {
        return Some(format!(
            "it is damaged at byte {} ({}), and a save would lose what follows",
            damage.offset, damage.reason
        ));
    }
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
    /// USTAR prefix and name fields: 255 bytes split at a folder, or 231
    /// in star's shorter prefix.
    Ustar,
    /// One 100-byte field.
    Short,
}

fn style(variant: TarVariant, member: &Member) -> Style {
    if member.pax || variant == TarVariant::Pax && member.format == HeaderFormat::Ustar {
        Style::Pax
    } else if member.gnu || member.format == HeaderFormat::Gnu || variant == TarVariant::Gnu {
        Style::Gnu
    } else if prefix_field(member.format).is_some() {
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
        Style::Ustar if !link => prefix_field(member.format)
            .is_some_and(|(_, prefix)| split_at_folder(bytes, prefix).is_some()),
        Style::Ustar | Style::Short => bytes.len() <= 100,
    };
    if fits {
        Ok(())
    } else if link {
        Err("the link target is longer than this archive's headers hold (100 bytes)".into())
    } else if style == Style::Ustar && member.format == HeaderFormat::Star {
        Err("the name is longer than this star header holds (100 bytes, or 231 split at a folder); save the files to a new PAX archive for longer names".into())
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
    /// The listing index in the source; `None` for a global header kept
    /// from a deleted member's records.
    source: Option<usize>,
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
        // A hard link names a member, which may come before or after it.
        let mut links: Vec<(EntryId, usize)> = session
            .targets
            .iter()
            .map(|(&id, &target)| (id, target))
            .collect();
        links.sort_unstable();
        for (id, target) in links {
            cancel.check()?;
            let index = session.members[id as usize];
            if removed.contains(&id) {
                continue;
            }
            if removed_members.contains(&target) {
                let link = session.member(id)?;
                let file = session.listing.members.get(target)?;
                return Err(ArchiveError::Unsupported(format!(
                    "{} cannot be deleted: {} is a hard link to it and needs it; delete both or neither",
                    String::from_utf8_lossy(trim_current(&file.name)),
                    String::from_utf8_lossy(trim_current(&link.name)),
                )));
            }
            if let Some(target) = names.get(&target) {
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
        let source_stamp = SourceStamp::of(source.as_file())?;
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
            stream: session
                .outer
                .as_ref()
                .map(|outer| StreamPlan::new(outer).review),
            encryption: None,
            change_warning: None,
            input_warnings: Vec::new(),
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

/// Save the edited archive. It has no limit unless `limits` sets one: then
/// the retained entries, the time and the archive bytes read, the source
/// and the stage read back, are held to it.
#[allow(clippy::too_many_arguments)] // The session's save call, plus the session.
pub(super) fn save(
    session: &TarSession,
    policy: &FilenamePolicy,
    edits: ArchiveEdits<'_>,
    destination: &Path,
    publication: Publication,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    review: Option<&ReviewRewrite<'_>>,
    progress: &WorkProgressSink,
) -> Result<WrittenArchive, ArchiveError> {
    let budget = WriteBudget::new("TAR save", limits);
    budget.run(cancel, |cancel| {
        let plan = Plan::new(session, edits, destination, publication, cancel)?;
        if bounds_entries(limits) {
            let mut sizes = Vec::with_capacity(session.members.len());
            for &index in session
                .members
                .iter()
                .filter(|index| !plan.removed.contains(index))
            {
                cancel.check()?;
                sizes.push(session.listing.members.get(index)?.size);
            }
            check_entries(limits, "TAR save", sizes)?;
        }
        save_planned(
            session,
            plan,
            policy,
            edits,
            publication,
            &budget,
            cancel,
            review,
            progress,
        )
    })
}

#[expect(
    clippy::too_many_arguments,
    reason = "the session's save call with its plan and budget in place of the destination and limits"
)]
fn save_planned(
    session: &TarSession,
    plan: Plan,
    policy: &FilenamePolicy,
    edits: ArchiveEdits<'_>,
    publication: Publication,
    budget: &WriteBudget,
    cancel: &CancellationToken,
    review: Option<&ReviewRewrite<'_>>,
    progress: &WorkProgressSink,
) -> Result<WrittenArchive, ArchiveError> {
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
    let file = staging.create_file()?;
    if let Some(existing) = &existing {
        existing.check_owner(&file.try_clone()?.into_std().metadata()?, &target)?;
    }
    let staged_path = staging.path();
    // The source is checked against the listing as it is copied, so the
    // save reports writing the entries and then reading them back.
    let retained = Count {
        progress,
        total: (session.members.len() - removed_entries) as u64,
    };
    let expected = write(
        session,
        &removed,
        &changes,
        file.try_clone()?.into_std(),
        budget,
        cancel,
        &retained,
    )?;
    let mut warnings = carry_file_metadata(
        &file,
        &staged_path,
        &target,
        existing.as_ref(),
        (source.as_file(), &session.path),
    )?;
    crate::durable::sync_all(&file)?;
    #[cfg(test)]
    super::write::run_before_verify(&file.try_clone()?.into_std());
    let bytes_written = file.metadata()?.len();
    // Taken after writing, through the handle written: see create_file.
    let written_identity = Handle::from_file(file.try_clone()?.into_std())?;
    let reviewed_stage = reviewed
        .as_ref()
        .map(|_| RewriteFileStamp::read(written_identity.as_file(), &staged_path))
        .transpose()?;
    drop(file);
    // No handle that wrote the stage stays open once the session below is
    // opened and stamped: see reopen_written.
    #[cfg(windows)]
    let identity = if reviewed_stage.is_some() {
        staging.seal_for_review(written_identity)?
    } else {
        staging.reopen_written(written_identity)?
    };
    #[cfg(not(windows))]
    let identity = staging.reopen_written(written_identity)?;

    staging.verify()?;
    let mut staged = staging.open_file()?;
    if Handle::from_file(staged.try_clone()?)? != identity {
        return Err(ArchiveError::DestinationChanged);
    }
    verify(
        session,
        &staged,
        bytes_written,
        &expected,
        budget,
        cancel,
        &retained,
    )?;
    // With the change time on Windows too, as verify_file reads it.
    let stamp = SourceStamp::of(&staged)?;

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
                meter: budget.meter().clone(),
                ..ProviderSource::new(target.path.clone(), staged)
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
    // Checked: a crash from here on, such as while the user reviews the
    // stage, leaves it for recovery.
    staging.mark_verified()?;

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
    budget.check()?;
    if existing.is_some() {
        warnings.extend(staging.replace(&identity)?);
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
            encryption: None,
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

/// The entries a save keeps, for its progress reports.
struct Count<'a> {
    progress: &'a WorkProgressSink,
    total: u64,
}

impl Count<'_> {
    fn report(&self, phase: WorkPhase, done: u64, bytes: u64) {
        self.progress.step(phase, done, self.total, bytes);
    }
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

/// The read budget of a save's source or stage. `recorded_size` is the
/// decoded TAR's, where its stream records it.
fn budget(
    read_limit: &str,
    cancel: &CancellationToken,
    write: &WriteBudget,
    recorded_size: Option<u64>,
) -> ReadBudget {
    ReadBudget {
        max_read: u64::MAX,
        read_limit: read_limit.into(),
        deadline: None,
        time_limit: "TAR save time".into(),
        cancel: cancel.clone(),
        memory: write.memory(),
        recorded_size,
    }
}

/// Read the source once and write the retained members into `file`.
fn write(
    session: &TarSession,
    removed: &BTreeSet<usize>,
    changes: &BTreeMap<usize, Change>,
    file: File,
    write_budget: &WriteBudget,
    cancel: &CancellationToken,
    retained: &Count<'_>,
) -> Result<Vec<Expected>, ArchiveError> {
    let meter = write_budget.meter();
    retained.report(WorkPhase::Writing, 0, 0);
    let source_file = session.reopen()?;
    let mut source = match &session.outer {
        None => Source::Raw(
            FileInput::new(
                source_file,
                session.stamp.length,
                budget("TAR source bytes", cancel, write_budget, None),
            )?
            .metered(meter),
        ),
        Some(outer) => Source::Pipe(PipeInput::spawn_metered(
            source_file,
            outer.format,
            &budget(
                "compressed TAR source bytes",
                cancel,
                write_budget,
                outer.facts.size,
            ),
            session.dictionary_window(),
            Some(meter),
        )?),
    };
    let stream = session.outer.as_ref().map(StreamPlan::new);
    let mut sink = BufWriter::new(SpaceChecked::new(file));
    // A kept gzip header is written first, its name and comment copied
    // from the source as they are, at any length.
    if let Some(stream) = &stream
        && let Some(gzip) = &stream.kept.gzip
    {
        let mut header_source = session.reopen()?;
        super::super::stream::write_gzip_header(
            &mut sink,
            gzip,
            stream.options.level,
            &mut header_source,
            cancel,
        )?;
    }
    let mut output = Output::new(
        sink,
        stream.as_ref().map(|stream| &stream.options),
        stream.as_ref().map(|stream| &stream.kept),
    )?;
    let mut expected = Vec::new();
    let mut entry_ids = BTreeMap::new();
    for (id, &index) in session.members.iter().enumerate() {
        entry_ids.insert(index, id as EntryId);
    }
    let mut buffer = vec![0_u8; 256 * 1024];
    let mut written = 0_u64;
    session.listing.members.for_each(|index, member| {
        cancel.check()?;
        let input = source.input();
        if input.position() != member.header_offset {
            return Err(ArchiveError::Unsupported(format!(
                "the archive has bytes between its members at byte {}, which a save would lose",
                input.position()
            )));
        }
        let removed = removed.contains(&index);
        let change = changes.get(&index).filter(|_| !removed);
        let rename = change
            .map(|change| Rename::new(member, session.variant, change))
            .transpose()
            .map_err(ArchiveError::Unsupported)?;
        let writer = output.writer();
        let kept = copy_group(
            input,
            member,
            (removed, rename.as_ref()),
            writer,
            &mut buffer,
            cancel,
        )?;
        // A deleted member's global headers stay, as members of their own.
        for header_crc in kept {
            expected.push(Expected {
                source: None,
                entry: None,
                header_crc: Some(header_crc),
                name: Vec::new(),
                link: Vec::new(),
                renamed: false,
                content_crc: crc32(&[]),
            });
        }
        let data = member.end_offset() - member.data_offset;
        if removed {
            if input.skip(data)? != data {
                return Err(ArchiveError::SourceChanged);
            }
            return Ok(());
        }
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
        let entry = entry_ids.get(&index).copied();
        if entry.is_some() {
            written += 1;
            retained.report(WorkPhase::Writing, written, output.written());
        }
        expected.push(Expected {
            source: Some(index),
            entry,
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
    let tar_bytes = output.written();
    let writer = output.finish()?;
    writer
        .into_inner()
        .map_err(|error| ArchiveError::from(error.into_error()))?
        .finish()?;
    retained.report(WorkPhase::Writing, written, tar_bytes);
    Ok(expected)
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut hasher = Hasher::new();
    hasher.update(bytes);
    hasher.finalize()
}

/// Move `length` bytes on from `input`, copying them to `out` when there is
/// one and adding them to each hasher.
fn pass(
    input: &mut dyn TarInput,
    length: u64,
    mut out: Option<&mut dyn Write>,
    hashers: &mut [&mut Hasher],
    buffer: &mut [u8],
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    let mut left = length;
    while left > 0 {
        cancel.check()?;
        let step = left.min(buffer.len() as u64) as usize;
        if input.read_full(&mut buffer[..step])? != step {
            return Err(ArchiveError::SourceChanged);
        }
        for hasher in hashers.iter_mut() {
            hasher.update(&buffer[..step]);
        }
        if let Some(out) = out.as_deref_mut() {
            out.write_all(&buffer[..step])?;
        }
        left -= step as u64;
    }
    Ok(())
}

/// The prefix field of a header layout: USTAR's 155 bytes, star's 131.
fn prefix_field(format: HeaderFormat) -> Option<(usize, usize)> {
    match format {
        HeaderFormat::Ustar => Some((345, 155)),
        HeaderFormat::Star => Some((345, 131)),
        HeaderFormat::Gnu | HeaderFormat::V7 => None,
    }
}

/// How a renamed member's header records change.
#[derive(Debug)]
struct Rename {
    /// PAX records dropped from every extended header.
    drop: Vec<&'static str>,
    /// PAX records added to the last extended header, or to a new one.
    add: Vec<PaxRecord>,
    /// The GNU long-name record in place of the old one: `Some(None)`
    /// drops it.
    long_name: Option<Option<Vec<u8>>>,
    long_link: Option<Option<Vec<u8>>>,
    /// New prefix and name fields of the header block.
    name_fields: Option<(Vec<u8>, Vec<u8>)>,
    prefix: Option<(usize, usize)>,
    link_field: Option<Vec<u8>>,
    /// Name and time of a new extended header.
    shown: Vec<u8>,
    mtime: i64,
}

impl Rename {
    fn new(member: &Member, variant: TarVariant, change: &Change) -> Result<Self, String> {
        let style = style(variant, member);
        let prefix = prefix_field(member.format);
        let mut rename = Self {
            drop: Vec::new(),
            add: Vec::new(),
            long_name: None,
            long_link: None,
            name_fields: None,
            prefix,
            link_field: None,
            shown: Vec::new(),
            mtime: member.mtime.map_or(0, |time| time.seconds),
        };
        if let Some(name) = change.name.as_deref() {
            if member.name_source == NameSource::SparseName {
                rename.drop.push("GNU.sparse.name");
                rename.add.push(PaxRecord::new("GNU.sparse.name", name));
            } else {
                let split = prefix.and_then(|(_, length)| split_at_folder(name, length));
                let short = || (Vec::new(), name.to_vec());
                if style == Style::Pax {
                    // The name moves to the header or a `path` record; a GNU
                    // long-name record would still name the old one.
                    rename.long_name = Some(None);
                }
                rename.name_fields = Some(match (style, split) {
                    (Style::Pax, Some((head, tail))) if name.is_ascii() => {
                        rename.drop.push("path");
                        (head.to_vec(), tail.to_vec())
                    }
                    (Style::Pax, _) if name.len() <= 100 && name.is_ascii() => {
                        rename.drop.push("path");
                        short()
                    }
                    (Style::Pax, _) => {
                        rename.drop.push("path");
                        rename.add.push(PaxRecord::new("path", name));
                        (Vec::new(), truncated(name, 100).to_vec())
                    }
                    (Style::Gnu, _) if name.len() <= 100 => {
                        rename.long_name = Some(None);
                        short()
                    }
                    (Style::Gnu, _) => {
                        rename.long_name = Some(Some(name.to_vec()));
                        (Vec::new(), name[..100].to_vec())
                    }
                    (Style::Ustar, Some((head, tail))) => (head.to_vec(), tail.to_vec()),
                    (_, _) if name.len() <= 100 => short(),
                    _ => return Err("the new name does not fit the member's header".into()),
                });
            }
        }
        if let Some(link) = change.link.as_deref() {
            if style == Style::Pax {
                rename.long_link = Some(None);
            }
            rename.link_field = Some(match style {
                Style::Pax if link.len() <= 100 && link.is_ascii() => {
                    rename.drop.push("linkpath");
                    link.to_vec()
                }
                Style::Pax => {
                    rename.drop.push("linkpath");
                    rename.add.push(PaxRecord::new("linkpath", link));
                    truncated(link, 100).to_vec()
                }
                Style::Gnu if link.len() > 100 => {
                    rename.long_link = Some(Some(link.to_vec()));
                    link[..100].to_vec()
                }
                _ if link.len() <= 100 => {
                    rename.long_link = Some(None);
                    link.to_vec()
                }
                _ => return Err("the new link target does not fit the member's header".into()),
            });
        }
        rename.shown = match &rename.long_name {
            Some(Some(name)) => name.clone(),
            _ => change.name.clone().unwrap_or_else(|| member.name.clone()),
        };
        Ok(rename)
    }

    /// The member's header block with its new name and link fields.
    fn header(&self, header: &Block) -> Block {
        let mut block = *header;
        if let Some((head, tail)) = &self.name_fields {
            block[..100].fill(0);
            block[..tail.len()].copy_from_slice(tail);
            if let Some((at, length)) = self.prefix {
                block[at..at + length].fill(0);
                block[at..at + head.len()].copy_from_slice(head);
            }
        }
        if let Some(link) = &self.link_field {
            block[157..257].fill(0);
            block[157..157 + link.len()].copy_from_slice(link);
        }
        block[148..156].fill(b' ');
        header::seal(&mut block);
        block
    }

    /// Copy one extended header without the records the rename replaces,
    /// adding the new ones to the `last`.
    #[allow(clippy::too_many_arguments)]
    fn pax(
        &self,
        input: &mut dyn TarInput,
        size: u64,
        last: bool,
        out: &mut dyn Write,
        crc: &mut Hasher,
        buffer: &mut [u8],
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        let mut records = Records::new()?;
        let mut sink = Filter {
            drop: &self.drop,
            out: &mut records,
            keep: false,
        };
        let mut reader = RecordReader::new(size);
        let mut left = size;
        while left > 0 {
            cancel.check()?;
            let step = left.min(buffer.len() as u64) as usize;
            if input.read_full(&mut buffer[..step])? != step {
                return Err(ArchiveError::SourceChanged);
            }
            crc.update(&buffer[..step]);
            reader
                .feed(&buffer[..step], &mut sink)
                .map_err(|_| ArchiveError::SourceChanged)?;
            left -= step as u64;
        }
        reader.finish().map_err(|_| ArchiveError::SourceChanged)?;
        let pad = header::padded(size).ok_or(ArchiveError::SourceChanged)? - size;
        pass(input, pad, None, &mut [crc], buffer, cancel)?;
        if last {
            for record in &self.add {
                records.write_all(&record.encode())?;
            }
        }
        if records.len() == 0 {
            // Nothing is left of it.
            return Ok(());
        }
        out.write_all(&pax_block(&self.shown, self.mtime, records.len()))?;
        records.copy_to(out, buffer, cancel)
    }
}

/// The records of one rewritten extended header: in memory while they are
/// small, and past [`parse::MAX_EXTENSION_BYTES`] in a file in a private
/// folder of the session, so a header of any size is rewritten.
enum Records {
    Memory(Vec<u8>),
    File {
        file: BufWriter<File>,
        length: u64,
        _folder: ListedFolder,
    },
}

impl Records {
    fn new() -> Result<Self, ArchiveError> {
        Ok(Self::Memory(Vec::new()))
    }

    fn len(&self) -> u64 {
        match self {
            Self::Memory(bytes) => bytes.len() as u64,
            Self::File { length, .. } => *length,
        }
    }

    /// Write the records and the padding after them.
    fn copy_to(
        self,
        out: &mut dyn Write,
        buffer: &mut [u8],
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        let length = self.len();
        match self {
            Self::Memory(bytes) => out.write_all(&bytes)?,
            Self::File { file, .. } => {
                let mut file = file
                    .into_inner()
                    .map_err(|error| ArchiveError::from(error.into_error()))?;
                file.rewind()?;
                loop {
                    cancel.check()?;
                    let read = file.read(buffer)?;
                    if read == 0 {
                        break;
                    }
                    out.write_all(&buffer[..read])?;
                }
            }
        }
        let pad = header::padded(length).ok_or(ArchiveError::SourceChanged)? - length;
        out.write_all(&vec![0; pad as usize])?;
        Ok(())
    }
}

impl Write for Records {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if let Self::Memory(kept) = self
            && kept.len() as u64 + bytes.len() as u64 > parse::MAX_EXTENSION_BYTES
        {
            let (folder, file) = spill_file("tar-rename").map_err(io::Error::other)?;
            let mut file = BufWriter::with_capacity(256 * 1024, file);
            file.write_all(kept)?;
            let length = kept.len() as u64;
            *self = Self::File {
                file,
                length,
                _folder: folder,
            };
        }
        match self {
            Self::Memory(kept) => kept.extend_from_slice(bytes),
            Self::File { file, length, .. } => {
                file.write_all(bytes)?;
                *length += bytes.len() as u64;
            }
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Copies the records of an extended header, without those in `drop`.
struct Filter<'a> {
    drop: &'a [&'static str],
    out: &'a mut Records,
    keep: bool,
}

impl RecordSink for Filter<'_> {
    fn key(&mut self, digits: &[u8], key: &str, _value_len: u64) -> Result<(), ArchiveError> {
        self.keep = !self.drop.contains(&key);
        if self.keep {
            // The length as the archive spelled it: the record is the same.
            self.out.write_all(digits)?;
            self.out.write_all(b" ")?;
            self.out.write_all(key.as_bytes())?;
            self.out.write_all(b"=")?;
        }
        Ok(())
    }

    fn value(&mut self, bytes: &[u8]) -> Result<(), ArchiveError> {
        if self.keep {
            self.out.write_all(bytes)?;
        }
        Ok(())
    }

    fn end(&mut self) -> Result<(), ArchiveError> {
        if self.keep {
            self.out.write_all(b"\n")?;
        }
        Ok(())
    }
}

/// Copy a member's header records from `input`, which is at the first of
/// them, to `out`, checked against the CRC-32 the listing recorded. A
/// deleted member writes only its global headers, which the members after
/// it still need; a renamed member gets new name records. Returns the
/// CRC-32 of each global header a deleted member kept, in order.
fn copy_group(
    input: &mut dyn TarInput,
    member: &Member,
    (removed, rename): (bool, Option<&Rename>),
    out: &mut dyn Write,
    buffer: &mut [u8],
    cancel: &CancellationToken,
) -> Result<Vec<u32>, ArchiveError> {
    let mut crc = Hasher::new();
    if member.role == Role::Global {
        // A global header on its own, which no edit changes.
        let length = member.data_offset - member.header_offset;
        pass(input, length, Some(out), &mut [&mut crc], buffer, cancel)?;
        return if crc.finalize() == member.header_crc {
            Ok(Vec::new())
        } else {
            Err(ArchiveError::SourceChanged)
        };
    }
    let mut kept = Vec::new();
    let mut pax_seen = 0_u32;
    let mut name_written = false;
    let mut link_written = false;
    let header: Block = loop {
        let mut block = [0_u8; BLOCK_BYTES];
        if input.read_full(&mut block)? != BLOCK_BYTES {
            return Err(ArchiveError::SourceChanged);
        }
        crc.update(&block);
        let typeflag = block[156];
        if !matches!(typeflag, b'x' | b'X' | b'g' | b'L' | b'K') {
            break block;
        }
        let size = header::unsigned(&block[124..136])
            .ok()
            .flatten()
            .ok_or(ArchiveError::SourceChanged)?;
        let padded = header::padded(size).ok_or(ArchiveError::SourceChanged)?;
        match (typeflag, rename) {
            (b'g', _) => {
                let mut own = Hasher::new();
                own.update(&block);
                out.write_all(&block)?;
                pass(
                    input,
                    padded,
                    Some(out),
                    &mut [&mut crc, &mut own],
                    buffer,
                    cancel,
                )?;
                if removed {
                    kept.push(own.finalize());
                }
            }
            _ if removed => pass(input, padded, None, &mut [&mut crc], buffer, cancel)?,
            (b'x' | b'X', Some(rename)) => {
                pax_seen += 1;
                let last = pax_seen == member.pax_headers;
                rename.pax(input, size, last, out, &mut crc, buffer, cancel)?;
            }
            (
                b'L',
                Some(Rename {
                    long_name: Some(value),
                    ..
                }),
            )
            | (
                b'K',
                Some(Rename {
                    long_link: Some(value),
                    ..
                }),
            ) => {
                pass(input, padded, None, &mut [&mut crc], buffer, cancel)?;
                if let Some(value) = value {
                    let mut record = Vec::new();
                    gnu_long(&mut record, typeflag, value);
                    out.write_all(&record)?;
                }
                if typeflag == b'L' {
                    name_written = true;
                } else {
                    link_written = true;
                }
            }
            _ => {
                out.write_all(&block)?;
                pass(input, padded, Some(out), &mut [&mut crc], buffer, cancel)?;
            }
        }
    };
    // Old GNU sparse extension blocks follow the header.
    let after = member.data_offset - input.position();
    if removed {
        pass(input, after, None, &mut [&mut crc], buffer, cancel)?;
    } else {
        let block = match rename {
            Some(rename) => {
                let mut records = Vec::new();
                if !link_written && let Some(Some(value)) = &rename.long_link {
                    gnu_long(&mut records, b'K', value);
                }
                if !name_written && let Some(Some(value)) = &rename.long_name {
                    gnu_long(&mut records, b'L', value);
                }
                if member.pax_headers == 0 && !rename.add.is_empty() {
                    pax_header(&mut records, &rename.shown, rename.mtime, &rename.add);
                }
                out.write_all(&records)?;
                rename.header(&header)
            }
            None => header,
        };
        out.write_all(&block)?;
        pass(input, after, Some(out), &mut [&mut crc], buffer, cancel)?;
    }
    if crc.finalize() != member.header_crc {
        return Err(ArchiveError::SourceChanged);
    }
    Ok(kept)
}

/// Read the stage back and compare it with what was written: every member
/// in order, copied headers byte for byte, renamed ones field by field
/// against the listing, and every member's data CRC-32 against the source's.
fn verify(
    session: &TarSession,
    staged: &File,
    bytes_written: u64,
    expected: &[Expected],
    write_budget: &WriteBudget,
    cancel: &CancellationToken,
    retained: &Count<'_>,
) -> Result<(), ArchiveError> {
    let meter = write_budget.meter();
    retained.report(WorkPhase::CheckingWritten, 0, 0);
    let mut checked = 0_u64;
    let mismatch =
        |what: String| ArchiveError::InvalidArchive(format!("the written TAR archive {what}"));
    let mut stage = match &session.outer {
        None => Source::Raw(
            FileInput::new(
                staged.try_clone()?,
                bytes_written,
                budget("TAR verification input bytes", cancel, write_budget, None),
            )?
            .metered(meter),
        ),
        Some(outer) => Source::Pipe(PipeInput::spawn_metered(
            staged.try_clone()?,
            outer.format,
            &budget("TAR verification input bytes", cancel, write_budget, None),
            None,
            Some(meter),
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
        let Some(source) = want.source else {
            // A global header kept from a deleted member's records.
            if written.role != Role::Global || Some(written.header_crc) != want.header_crc {
                return Err(mismatch(
                    "does not keep a deleted member's global records".into(),
                ));
            }
            continue;
        };
        // The source member as the listing read it, with the same global
        // records applied.
        let listed = session.listing.members.get(source)?;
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
            }
        }
        // What applies to the member, global records included, is the same
        // whether its headers were copied or renamed.
        if !same_fields(&written, &listed) {
            return Err(mismatch(format!("does not keep the fields of {label}")));
        }
        if written.stored_size != listed.stored_size || written.role != listed.role {
            return Err(mismatch(format!("changes the data of {label}")));
        }
        if content_crc(stage.input(), &written)? != want.content_crc {
            return Err(mismatch(format!("does not give back the data of {label}")));
        }
        if want.entry.is_some() {
            checked += 1;
            retained.report(
                WorkPhase::CheckingWritten,
                checked,
                stage.input().position(),
            );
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
        && match (&written.sparse, &listed.sparse) {
            (Some(written), Some(listed)) => written.same(listed),
            (None, None) => true,
            _ => false,
        }
        && written.xattrs == listed.xattrs
        && written.acls == listed.acls
        && written.other_keys == listed.other_keys
        && written.records_crc == listed.records_crc
        && written.globals_crc == listed.globals_crc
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
