//! Save edits to an ASAR archive: deletions, renames, new folders, and files
//! added or replaced from disk.
//!
//! The crate `arcforge-asar` works out the new list and writes and checks the
//! new archive. Here is what ArcForge does around that: the files from disk,
//! the stage, the review and the publication. A file beside the archive is
//! never changed, so an edit that would need that is refused.

use std::fs::File;
use std::ops::ControlFlow;
use std::path::Path;
use std::sync::Arc;

use arcforge_asar::{Changes, ELECTRON_MAX_SIZE, Error, Kind, Progress, ReadOnly, relative_target};
use same_file::Handle;

use super::read::{self, Archive, Own};
use super::{AsarProvider, failed, name_problem, until_canceled};
use crate::archive::destination::DestinationParent;
use crate::archive::free_space::{SpaceChecked, check_needed, volume_space};
use crate::archive::members::{MemberEdits, MemberSession};
use crate::archive::provider::{
    BudgetReader, ExistingTarget, FileReview, ReviewBinding, RewriteFileStamp, SourceStamp,
    StagingZip, carry_file_metadata, copy_verified, review_id, verify_directory,
    verify_reviewed_stage,
};
use crate::archive::registry::{ArchiveContents, ArchiveProvider, WrittenArchive};
use crate::archive::source::{Beside, HostFile, ReadSource, SidecarAccess, open_for_reading};
use crate::archive::write_budget::{WriteBudget, bounds_entries, check_entries};
use crate::archive::{
    ArchiveCapabilities, ArchiveCapability, ArchiveEdits, ArchiveError, ArchiveLimits,
    CancellationToken, ChangeWarning, EditReport, EntryId, FilenamePolicy, MetadataAction,
    MetadataField, MetadataOperation, MetadataPolicy, MetadataRule, MetadataRuleGroup,
    MetadataScope, OpenProgressSink, Publication, ReviewRewrite, RewriteMetadataPreview,
    StagedInput, StreamLimits, WorkPhase, WorkProgressSink, ZipReplacementMetadata,
    ZipReplacementPermissions,
};

/// The capabilities that a save needs, which a reason to keep the archive as
/// it is turns off.
pub(super) const EDITING: [ArchiveCapability; 6] = [
    ArchiveCapability::Delete,
    ArchiveCapability::Rename,
    ArchiveCapability::NewFolder,
    ArchiveCapability::AddFiles,
    ArchiveCapability::SaveCopy,
    ArchiveCapability::ReplaceArchive,
];

const DISK_INPUTS: &[MetadataRule] = &[
    MetadataRule {
        field: MetadataField::ModificationTime,
        action: MetadataAction::Drop,
        description: "An ASAR archive has no times.",
    },
    MetadataRule {
        field: MetadataField::Permissions,
        action: MetadataAction::Transform,
        description: "The list says only whether the owner may run the file. A file added on Windows is not marked.",
    },
    MetadataRule {
        field: MetadataField::LinksAndSpecialFiles,
        action: MetadataAction::Unsupported,
        description: "Only regular files and folders can be added.",
    },
];

pub(super) const UPDATE_POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Update,
    "Files from disk are stored as they are, with a SHA-256 of all of the file and of each block of 4 MiB.",
    &[MetadataRuleGroup {
        scope: MetadataScope::DiskInputs,
        rules: DISK_INPUTS,
    }],
);

pub(super) const REWRITE_POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Rewrite,
    "Save copies the data of kept files as it is and changes only their places in the list. The order of the list and the fields that ArcForge does not know stay. Data that no file uses any more is left out.",
    &[
        MetadataRuleGroup {
            scope: MetadataScope::RetainedEntries,
            rules: &[
                MetadataRule {
                    field: MetadataField::Permissions,
                    action: MetadataAction::Preserve,
                    description: "The mark of a file that can be run is kept.",
                },
                MetadataRule {
                    field: MetadataField::LinksAndSpecialFiles,
                    action: MetadataAction::Preserve,
                    description: "A link keeps its target, a path from the top of the archive, also when what it leads to gets another name.",
                },
            ],
        },
        MetadataRuleGroup {
            scope: MetadataScope::ReplacedEntries,
            rules: &[MetadataRule {
                field: MetadataField::Permissions,
                action: MetadataAction::Preserve,
                description: "A replaced file keeps the mark of a file that can be run.",
            }],
        },
    ],
);

fn unsupported(reason: impl Into<String>) -> ArchiveError {
    ArchiveError::Unsupported(reason.into())
}

/// A reader of all of `source` that counts for the budget of a save.
fn counted(
    source: &Arc<dyn ReadSource>,
    budget: &WriteBudget,
    cancel: &CancellationToken,
) -> BudgetReader {
    BudgetReader::over_source(
        Arc::clone(source),
        Some(budget.meter().clone()),
        &ArchiveLimits::user_started(),
        cancel,
    )
}

/// The reports of the format's crate, for the progress of a save.
fn reported<'a>(
    phase: WorkPhase,
    progress: &'a WorkProgressSink,
    cancel: &'a CancellationToken,
) -> impl FnMut(Progress) -> ControlFlow<()> + 'a {
    let mut check = until_canceled(cancel);
    move |at| {
        progress.step(phase, at.done, at.total, at.bytes);
        check(at)
    }
}

impl Archive {
    /// Why this archive cannot be edited, or `None`.
    pub(super) fn edit_blocker(&self) -> Option<&'static str> {
        if self.own.is_none() {
            return Some("it is part of another file");
        }
        Some(match self.list.read_only()? {
            ReadOnly::Cut => "part of its data is missing, and a save could not keep that part",
            ReadOnly::Damaged => {
                "an entry of its list is damaged, and a save could not keep what belongs to it"
            }
            ReadOnly::Name => "a name in its list is empty or has a folder separator in it",
            ReadOnly::Repeated => {
                "its list has a name more than once in the same folder, and a save could not keep the entries that are not shown"
            }
            ReadOnly::NotUnicode => {
                "its list has text that is not Unicode, and a save could not write it back"
            }
            _ => "a save could not keep all of its list",
        })
    }

    fn editable(&self) -> Result<&Own, ArchiveError> {
        match (self.edit_blocker(), &self.own) {
            (None, Some(own)) => Ok(own),
            (reason, _) => Err(unsupported(format!(
                "this ASAR archive cannot be edited: {}",
                reason.unwrap_or("it is part of another file")
            ))),
        }
    }

    fn index(&self, id: EntryId) -> Result<usize, ArchiveError> {
        usize::try_from(id)
            .ok()
            .filter(|&index| index < self.list.entries().len())
            .ok_or(ArchiveError::EntryNotFound(id))
    }

    /// Electron reads the size of a file as an `int`, so a file from 2 GiB on
    /// is not there for an app. Other programs can read it, so it is not
    /// refused.
    fn too_large(&self, edits: ArchiveEdits<'_>) -> Vec<String> {
        let is_large = |input: &StagedInput| !input.directory && input.size > ELECTRON_MAX_SIZE;
        let files = edits.files;
        let replaced = files.replaced.iter().filter(|(_, input)| is_large(input));
        let added = files.added.iter().filter(|(_, input)| is_large(input));
        let mut names = replaced
            .filter_map(|(&id, _)| Some(self.list.entries().get(self.index(id).ok()?)?.name()))
            .chain(added.map(|(path, _)| path.rsplit('/').next().unwrap_or(path)));
        let Some(name) = names.next() else {
            return Vec::new();
        };
        vec![match names.count() {
            0 => format!(
                "“{name}” is 2 GiB or larger. An Electron app will probably not find a file of this size in an ASAR archive."
            ),
            more => format!(
                "“{name}” and {more} more {} are 2 GiB or larger. An Electron app will probably not find files of this size in an ASAR archive.",
                if more == 1 { "file" } else { "files" }
            ),
        }]
    }

    /// Fail when a change of the entry would need one beside the archive.
    fn check_inside(&self, id: EntryId) -> Result<usize, ArchiveError> {
        let index = self.index(id)?;
        if !self.list.holds_unpacked(index) {
            return Ok(index);
        }
        let is_folder = *self.list.entries()[index].kind() == Kind::Folder;
        let path = self.list.path(index).unwrap_or_default();
        Err(self.holds_unpacked(&path, is_folder))
    }

    fn holds_unpacked(&self, path: &str, is_folder: bool) -> ArchiveError {
        let folder = &self.folder;
        unsupported(if is_folder {
            format!(
                "the folder “{path}” has files that are not in the archive but in the folder “{folder}” beside it. ArcForge changes only the archive, so their data would no longer be found."
            )
        } else {
            format!(
                "“{path}” is not in the archive but in the folder “{folder}” beside it. ArcForge changes only the archive."
            )
        })
    }

    fn marked(&self, folder: &str) -> ArchiveError {
        unsupported(format!(
            "the files of the folder “{folder}” are not in the archive but in the folder “{}” beside it. ArcForge changes only the archive, so nothing can be added there.",
            self.folder
        ))
    }

    /// An error of the format's crate, with the folder beside the archive by
    /// its name.
    fn refused(&self, error: Error) -> ArchiveError {
        match error {
            Error::Unpacked {
                path, is_folder, ..
            } => self.holds_unpacked(&path, is_folder),
            Error::IntoUnpacked { folder, .. } => self.marked(&folder),
            error => failed(error),
        }
    }
}

impl Own {
    /// A new handle to the file, checked to be the one that was opened.
    fn reopen(&self) -> Result<Handle, ArchiveError> {
        self.file.check_unchanged()?;
        let file = open_for_reading(self.file.path(), true)?;
        let handle = Handle::from_file(file)?;
        if self.file.matches_handle(&handle) {
            Ok(handle)
        } else {
            Err(ArchiveError::SourceChanged)
        }
    }
}

/// Fail when the list cannot have the name.
fn check_name(name: &str) -> Result<(), ArchiveError> {
    name_problem(name).map_or(Ok(()), |reason| {
        Err(unsupported(format!(
            "the name “{name}” cannot be used: {reason}"
        )))
    })
}

/// What the new archive will have in it.
type Contents<'a> = arcforge_asar::Plan<'a, StagedInput, BudgetReader>;

/// A checked save that has written nothing yet.
struct Plan {
    target: DestinationParent,
    existing: Option<ExistingTarget>,
    source: Handle,
    source_stamp: SourceStamp,
    /// The folders from disk.
    folders: Vec<StagedInput>,
    removed_entries: usize,
    renamed_entries: usize,
    files_added: usize,
    files_replaced: usize,
    folders_created: usize,
}

impl Plan {
    fn new<'a>(
        archive: &'a Archive,
        edits: ArchiveEdits<'_>,
        destination: &Path,
        publication: Publication,
        budget: &WriteBudget,
        cancel: &CancellationToken,
    ) -> Result<(Self, Contents<'a>), ArchiveError> {
        cancel.check()?;
        let own = archive.editable()?;
        let ArchiveEdits {
            removed,
            renamed,
            utf8,
            archive_comment,
            new_folders,
            files,
        } = edits;
        if archive_comment.is_some() || files.password.is_some() {
            return Err(unsupported(
                "an ASAR archive has no comment and no password",
            ));
        }
        if !utf8.is_empty() || !files.copied.is_empty() || !files.cleanup_proofs.is_empty() {
            return Err(unsupported(
                "ArcForge can delete, rename, add and replace files of an ASAR archive and make folders; filename conversions and copies are not available",
            ));
        }
        if edits.is_empty() {
            return Err(unsupported(
                "make at least one change to the ASAR archive before saving",
            ));
        }
        let mut changes = Changes::new();
        for &id in removed {
            changes.remove(archive.index(id)?);
        }
        // The new name of an entry that is deleted later is still staged.
        for (&id, name) in renamed.iter().filter(|(id, _)| !removed.contains(id)) {
            changes.rename(archive.index(id)?, &**name);
        }
        for (&id, input) in &files.replaced {
            let index = archive.index(id)?;
            if input.directory {
                return Err(unsupported(format!(
                    "“{}” cannot be replaced by a file",
                    archive.list.entries()[index].name()
                )));
            }
            changes.replace(index, input.size, input.clone());
        }
        for folder in new_folders {
            changes.add_folder(&**folder);
        }
        let mut folders = Vec::new();
        for (path, input) in &files.added {
            if input.directory {
                changes.add_folder(&**path);
                folders.push(input.clone());
            } else {
                let executable = input.mode & 0o100 != 0;
                changes.add_file(&**path, input.size, executable, input.clone());
            }
        }
        let source: Arc<dyn ReadSource> = Arc::clone(&own.file) as _;
        let contents = archive
            .list
            .plan_with_progress(
                changes,
                counted(&source, budget, cancel),
                until_canceled(cancel),
            )
            .map_err(|error| archive.refused(error))?;

        let target = DestinationParent::open_file(
            destination,
            "choose an ASAR filename under an existing parent",
        )?;
        let source = own.reopen()?;
        let source_stamp = SourceStamp::of(source.as_file())?;
        let existing = if publication == Publication::NewFile {
            match target.parent.symlink_metadata(&target.leaf) {
                Ok(_) => return Err(target.exists_error()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                Err(error) => return Err(error.into()),
            }
        } else {
            Some(ExistingTarget::inspect(&target, &source, publication)?)
        };
        let plan = Self {
            target,
            existing,
            source,
            source_stamp,
            files_added: files.added.len() - folders.len(),
            files_replaced: files.replaced.len(),
            folders,
            removed_entries: removed.len(),
            renamed_entries: contents.renamed(),
            folders_created: new_folders.len(),
        };
        Ok((plan, contents))
    }

    fn publication(&self, requested: Publication) -> Publication {
        match &self.existing {
            Some(existing) if existing.is_source() => Publication::ReplaceSource,
            _ => requested,
        }
    }

    fn review(
        &self,
        archive: &Archive,
        own: &Own,
        policy: &FilenamePolicy,
        edits: ArchiveEdits<'_>,
        publication: Publication,
        cancel: &CancellationToken,
    ) -> Result<Review, ArchiveError> {
        let source = (self.source.as_file(), own.file.path());
        let file = FileReview::capture(source, &self.target, self.existing.as_ref())?;
        let mut report = RewriteMetadataPreview {
            metadata_revision: own.revision.clone(),
            review_id: None,
            destination: self.target.path.to_string_lossy().into_owned(),
            native_destination: self.target.path.clone(),
            publication: self.publication(publication),
            archive_comment: None,
            encryption: None,
            entries: Vec::new(),
            stream: None,
            change_warning: own
                .file
                .path()
                .file_name()
                .map(|name| change_warning(&name.to_string_lossy())),
            input_warnings: archive.too_large(edits),
            file_metadata: file.metadata(),
        };
        report.review_id = review_id(
            ReviewBinding {
                format: "asar",
                source: (own.file.path(), self.source.as_file(), &self.source_stamp),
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

/// Open the stage as the archive that it will be at the place of `target`,
/// with the files that lie beside that.
fn open_stage(
    path: &Path,
    file: File,
    target: &DestinationParent,
    policy: &FilenamePolicy,
    budget: &WriteBudget,
    cancel: &CancellationToken,
) -> Result<(ArchiveContents, String, MemberSession<Archive>), ArchiveError> {
    let access = SidecarAccess::written(&target.path, &file, cancel)?;
    let host = Arc::new(HostFile::from_open(path.to_owned(), file, None, false)?);
    read::read(read::Opening {
        source: Arc::clone(&host) as _,
        own: Some(host),
        name: &target.leaf.to_string_lossy(),
        beside: Beside::around(&access),
        meter: budget.meter(),
        policy,
        limits: &ArchiveLimits::user_started(),
        cancel,
        progress: &OpenProgressSink::default(),
    })
}

#[cfg(test)]
thread_local! {
    static BEFORE_PUBLISH: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}

/// Run `hook` on this thread just before the next ASAR save checks the source
/// for the last time and publishes its stage.
#[cfg(test)]
pub(in crate::archive) fn before_next_publish(hook: impl FnOnce() + 'static) {
    BEFORE_PUBLISH.with(|slot| *slot.borrow_mut() = Some(Box::new(hook)));
}

/// Write, check and publish what `plan` says.
#[expect(
    clippy::too_many_arguments,
    reason = "the session's save call with its plan and budget in place of the destination and limits"
)]
fn save_planned(
    archive: &Archive,
    own: &Own,
    (plan, contents): (Plan, Contents<'_>),
    policy: &FilenamePolicy,
    edits: ArchiveEdits<'_>,
    publication: Publication,
    budget: &WriteBudget,
    cancel: &CancellationToken,
    review: Option<&ReviewRewrite<'_>>,
    progress: &WorkProgressSink,
) -> Result<WrittenArchive, ArchiveError> {
    let mut reviewed = review
        .map(|_| plan.review(archive, own, policy, edits, publication, cancel))
        .transpose()?;
    let mut staging = StagingZip::new(&plan.target)?;
    let file = staging.create_file()?;
    if let Some(existing) = &plan.existing {
        existing.check_owner(&file.try_clone()?.into_std().metadata()?, &plan.target)?;
    }
    let staged_path = staging.path();
    for folder in &plan.folders {
        verify_directory(folder)?;
    }
    let mut stage = file.try_clone()?.into_std();
    check_needed(volume_space(&stage), contents.len())?;
    let written = contents
        .write_with_progress(
            SpaceChecked::new(&mut stage),
            |input, output| {
                copy_verified(&input, cancel, |bytes| output.write_all(bytes))
                    .map(drop)
                    .map_err(std::io::Error::other)
            },
            reported(WorkPhase::Writing, progress, cancel),
        )
        .map_err(failed)?;
    drop(stage);
    let length = written.len();
    let mut warnings = carry_file_metadata(
        &file,
        &staged_path,
        &plan.target,
        plan.existing.as_ref(),
        (plan.source.as_file(), own.file.path()),
    )?;
    crate::durable::sync_all(&file)?;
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
    let staged = staging.open_file()?;
    if Handle::from_file(staged.try_clone()?)? != identity {
        return Err(ArchiveError::DestinationChanged);
    }
    let stamp = SourceStamp::of(&staged)?;
    let mut new_policy = policy.clone();
    // Entry IDs follow the new list, and its names are Unicode.
    new_policy.entries.clear();
    let (contents, metadata_revision, mut opened) = open_stage(
        &staged_path,
        staged,
        &plan.target,
        &new_policy,
        budget,
        cancel,
    )
    .map_err(|error| match error {
        ArchiveError::SourceChanged => ArchiveError::DestinationChanged,
        error => error,
    })?;
    let checked = written
        .verify_with_progress(
            &opened.format.list,
            counted(&opened.source, budget, cancel),
            reported(WorkPhase::Checking, progress, cancel),
        )
        .map_err(failed)?;
    let descriptor = AsarProvider.descriptor();
    let capabilities = ArchiveCapabilities::new(&descriptor, descriptor.variants[0].clone());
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
    own.reopen()?;
    staging.verify_file(&identity, &stamp)?;
    if let Some(reviewed) = &reviewed {
        reviewed.file.verify(
            (plan.source.as_file(), own.file.path()),
            &plan.target,
            plan.existing.as_ref(),
        )?;
        verify_reviewed_stage(&identity, &staged_path, reviewed_stage.as_ref())?;
    } else if let Some(existing) = &plan.existing {
        existing.verify_unchanged(&plan.target)?;
    }
    cancel.check()?;
    budget.check()?;
    if plan.existing.is_some() {
        staging.replace(&identity)?;
    } else {
        staging.publish(&identity)?;
    }
    warnings.extend(plan.target.sync_parent().err().map(|error| {
        format!("the new archive is published, but flushing its folder entry failed: {error}")
    }));
    if let Some(&first) = checked.damaged.first() {
        let name = opened.format.list.entries()[first].name();
        warnings.push(match checked.damaged.len() - 1 {
            0 => format!(
                "“{name}” did not match its SHA-256 before the change. It was copied as it is."
            ),
            others => format!(
                "“{name}” and {others} more did not match their SHA-256 before the change. They were copied as they are."
            ),
        });
    }
    let missing = opened
        .format
        .facts
        .refused
        .saturating_sub(archive.facts.refused);
    if missing > 0 {
        warnings.push(format!(
            "{} of the archive {} in the folder “{}” beside the original, which a save does not copy. Put a copy of that folder beside the new archive with the name “{}”.",
            if missing == 1 { "1 file".into() } else { format!("{missing} files") },
            if missing == 1 { "is" } else { "are" },
            archive.folder,
            opened.format.folder
        ));
    }
    let rebound = open_for_reading(&plan.target.path, false)
        .map_err(ArchiveError::from)
        .and_then(|file| {
            if Handle::from_file(file.try_clone()?)? != identity || file.metadata()?.len() != length
            {
                return Err(ArchiveError::DestinationChanged);
            }
            let host = Arc::new(HostFile::from_open(
                plan.target.path.clone(),
                file,
                None,
                false,
            )?);
            read::rebind(&mut opened, Arc::clone(&host))?;
            Ok(host)
        });
    // Stamp the file only once no handle opened through the stage's name is
    // open and that name is gone, as a WIM save does.
    drop(identity);
    drop(staging);
    if let Err(error) = rebound.and_then(|host| host.refresh_published_stamp()) {
        warnings.push(format!(
            "the new archive is published, but could not be reopened: {error}"
        ));
    }
    #[cfg(test)]
    crate::archive::provider::pause_after_publication_stamp();
    Ok(WrittenArchive {
        report: EditReport {
            destination: plan.target.path.to_string_lossy().into_owned(),
            metadata_policy: Some(REWRITE_POLICY),
            publication: plan.publication(publication),
            entries_removed: plan.removed_entries,
            entries_renamed: plan.renamed_entries,
            entries_converted: 0,
            folders_created: plan.folders_created,
            archive_comment_changed: false,
            encryption: None,
            files_added: plan.files_added,
            files_replaced: plan.files_replaced,
            folders_added: plan.folders.len(),
            entries_copied: 0,
            entries_retained: archive.list.entries().len() - plan.removed_entries,
            bytes_written: length,
            retained_crc32_verified: checked.unchecked == 0 && checked.damaged.is_empty(),
            retained_copied: checked.unchecked,
            retained_unverified: checked.unchecked,
            source_revalidated: false,
            post_commit_warnings: warnings,
        },
        metadata_revision,
        contents,
        policy: new_policy,
        capabilities,
        session: Arc::new(opened),
    })
}

/// Electron can compare the list with a SHA-256 in the app, and macOS the file
/// with the signature of the app.
fn change_warning(name: &str) -> ChangeWarning {
    let belongs = format!(
        "“{name}” belongs to an app. The app or the system can compare it with a stored checksum or signature"
    );
    ChangeWarning {
        question: "The app might not open after this change".into(),
        detail: format!(
            "{belongs}, and ArcForge cannot update those. Keep a copy of the original file, so that you can put it back."
        ),
        replaced: format!(
            "{belongs}, and ArcForge cannot update those. The app might not open after this change."
        ),
        copied: format!("{belongs}, so the changed copy may not work in place of the original."),
    }
}

impl MemberEdits for Archive {
    fn matches_host_file(&self, file: &HostFile) -> bool {
        self.own.as_ref().is_some_and(
            |own| matches!((own.file.key(), file.key()), (Ok(own), Ok(file)) if own == file),
        )
    }

    fn change_warning(&self, name: &str) -> Option<ChangeWarning> {
        Some(change_warning(name))
    }

    fn input_warnings(&self, edits: ArchiveEdits<'_>) -> Vec<String> {
        self.too_large(edits)
    }

    fn disabled_reason(&self, capability: ArchiveCapability) -> Option<String> {
        self.edit_blocker()
            .filter(|_| EDITING.contains(&capability))
            .map(|reason| format!("this ASAR archive cannot be edited: {reason}"))
    }

    fn check_rename(&self, entry: EntryId, name: &str) -> Result<(), ArchiveError> {
        self.editable()?;
        self.check_inside(entry)?;
        let (folder, leaf) = name
            .trim_end_matches('/')
            .rsplit_once('/')
            .unwrap_or(("", name.trim_end_matches('/')));
        check_name(leaf)?;
        self.check_new_entries(folder)
    }

    fn check_new_entries(&self, folder: &str) -> Result<(), ArchiveError> {
        self.list
            .unpacked_folder(folder)
            .map_or(Ok(()), |folder| Err(self.marked(folder)))
    }

    fn check_deletion(&self, entry: EntryId) -> Result<(), ArchiveError> {
        self.check_inside(entry).map(drop)
    }

    fn renamed_link(&self, entry: EntryId, name: &str) -> Option<String> {
        match self
            .list
            .entries()
            .get(usize::try_from(entry).ok()?)?
            .kind()
        {
            Kind::Link(link) => Some(relative_target(name, &link.target)),
            _ => None,
        }
    }

    /// A replaced file keeps whether it can be run.
    fn replacement_metadata(&self, entry: EntryId) -> Result<ZipReplacementMetadata, ArchiveError> {
        let index = self.check_inside(entry)?;
        let executable = matches!(
            self.list.entries()[index].kind(),
            Kind::File(file) if file.executable
        );
        Ok(ZipReplacementMetadata {
            permissions: ZipReplacementPermissions::UnixMode {
                mode: if executable { 0o755 } else { 0o644 },
            },
            discarded_local_extra_fields: Vec::new(),
            discarded_central_extra_fields: Vec::new(),
        })
    }

    fn preview_rewrite(
        &self,
        policy: &FilenamePolicy,
        edits: ArchiveEdits<'_>,
        destination: &Path,
        publication: Publication,
        cancel: &CancellationToken,
    ) -> Result<RewriteMetadataPreview, ArchiveError> {
        let own = self.editable()?;
        let budget = WriteBudget::new("ASAR save", &StreamLimits::user_started());
        let (plan, _) = Plan::new(self, edits, destination, publication, &budget, cancel)?;
        let review = plan.review(self, own, policy, edits, publication, cancel)?;
        own.reopen()?;
        Ok(review.report)
    }

    fn save(
        &self,
        policy: &FilenamePolicy,
        edits: ArchiveEdits<'_>,
        destination: &Path,
        publication: Publication,
        limits: &StreamLimits,
        cancel: &CancellationToken,
        review: Option<&ReviewRewrite<'_>>,
        progress: &WorkProgressSink,
    ) -> Result<WrittenArchive, ArchiveError> {
        let budget = WriteBudget::new("ASAR save", limits);
        budget.run(cancel, |cancel| {
            let own = self.editable()?;
            let (plan, contents) =
                Plan::new(self, edits, destination, publication, &budget, cancel)?;
            if bounds_entries(limits) {
                let sizes = contents.entries().iter().map(|entry| match entry.kind() {
                    Kind::File(file) => file.size,
                    _ => 0,
                });
                check_entries(limits, "ASAR save", sizes)?;
            }
            save_planned(
                self,
                own,
                (plan, contents),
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
}
