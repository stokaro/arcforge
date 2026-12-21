//! Save edits to a 7z (#78): deletions, renames, new folders, and files
//! added or replaced from disk.
//!
//! The new archive is written from the source's blocks in their order. A
//! block that keeps all its files, none of them replaced, is copied as it
//! is coded: its packed bytes byte for byte, with its coders, sizes and
//! CRCs, and its files under their new names. That needs no password for
//! an encrypted block and keeps a block in a method ArcForge does not
//! decode, such as PPMd or BCJ2. A block that loses a file, or holds a
//! replaced one, is decoded, every file in it checked against its CRC, and
//! coded again with the files it keeps, as one block: Copy stays Copy and
//! every other method becomes LZMA2, its filter is kept, and it is
//! encrypted again with the session's password when it was encrypted. A
//! block ArcForge does not decode cannot be split, and the save is refused
//! before anything is written. Entries without data keep their records.
//! Files and folders from disk follow the source's entries, written as
//! Create writes them, and encrypted when anything in the archive is. The
//! header is encrypted when the source's was.
//!
//! The header written holds names, times, attributes and the empty-file
//! and anti-item flags. The reader skips archive properties and file
//! properties it does not know, so an archive with any of them is not
//! edited: a save would lose them.
//!
//! Before publication the stage is opened again. Every entry must have its
//! planned name and the fields of its source, a copied block its coders and
//! the same packed bytes, and every file of a block the save coded must
//! decode to its CRC. The stage is then published as a TAR or RAR save
//! publishes: an exclusive hard link for a new file, one atomic rename over
//! a file being replaced. Like creating a 7z, the save has no time or size
//! limit and stops when canceled.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::rc::Rc;
use std::time::SystemTime;

use crc32fast::Hasher;
use same_file::Handle;
use sevenz_rust2::encoder_options::DeltaOptions;
use sevenz_rust2::{
    ArchiveEntry as SevenZipEntry, ArchiveWriter, EncoderConfiguration, EncoderMethod, NtTime,
    SourceReader,
};

use super::super::destination::DestinationParent;
use super::super::free_space::SpaceChecked;
use super::super::provider::{
    ExistingTarget, FileReview, ReviewBinding, RewriteFileStamp, SourceStamp as FileStamp,
    StagingZip, VerifiedFile, carry_file_metadata, review_id, verify_directory,
    verify_reviewed_stage,
};
use super::super::registry::WrittenArchive;
use super::super::write_budget::{WriteBudget, bounds_entries, check_entries};
use super::super::{
    ArchiveCapabilities, ArchiveCapability, ArchiveEdits, ArchivePassword, ArchiveSession,
    CancellationToken, EditReport, EntryId, EntryKind, FilenameChoice, OpenProgressSink,
    PasswordChange, PasswordStatus, Publication, ReviewRewrite, RewriteEncryption,
    RewriteMetadataPreview, RewritePassword, StagedInput, StreamLimits, WorkPhase,
    WorkProgressSink,
};
use super::create::BlockEncryption;
use super::options::SevenZipWriteOptions;
use super::stream::{BlockFiles, SharedInput};
use super::{
    ArchiveError, ArchiveLimits, ArchiveProvider, Binding, FilenamePolicy, Filter, MetadataAction,
    MetadataField, MetadataOperation, MetadataPolicy, MetadataRule, MetadataRuleGroup,
    MetadataScope, Method, ProviderSource, Session, SevenZipProvider, header_error,
    header_password, kind, open_source,
};

const REWRITE_RULES: &[MetadataRule] = &[
    MetadataRule {
        field: MetadataField::ModificationTime,
        action: MetadataAction::Preserve,
        description: "Each kept entry keeps its modification, creation and access times.",
    },
    MetadataRule {
        field: MetadataField::Permissions,
        action: MetadataAction::Preserve,
        description: "Each kept entry keeps its attributes, with the Unix mode 7-Zip stores in them.",
    },
    MetadataRule {
        field: MetadataField::LinksAndSpecialFiles,
        action: MetadataAction::Preserve,
        description: "Links, special files and anti-items are kept as they are recorded.",
    },
];

const REPLACED_RULES: &[MetadataRule] = &[
    MetadataRule {
        field: MetadataField::ModificationTime,
        action: MetadataAction::Transform,
        description: "A replaced file takes the modification time of the file from disk.",
    },
    MetadataRule {
        field: MetadataField::OtherTimes,
        action: MetadataAction::Drop,
        description: "Its creation and access times are dropped.",
    },
    MetadataRule {
        field: MetadataField::Permissions,
        action: MetadataAction::Drop,
        description: "It keeps no attributes, as a file Create writes has none.",
    },
];

pub const SEVENZ_REWRITE_POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Rewrite,
    "Save copies each block whose files all stay as it is coded. A block that loses a file or holds a replaced one is decoded, checked and coded again: Copy stays Copy and other methods become LZMA2, keeping the block's filter and encryption. Names, times, attributes and anti-items are kept. Archive properties and file properties ArcForge does not read cannot be kept, so an archive with them is not edited.",
    &[
        MetadataRuleGroup {
            scope: MetadataScope::RetainedEntries,
            rules: REWRITE_RULES,
        },
        MetadataRuleGroup {
            scope: MetadataScope::ReplacedEntries,
            rules: REPLACED_RULES,
        },
    ],
);

pub const SEVENZ_UPDATE_POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Update,
    "Files and folders from disk are written as Create writes them: LZMA2 at level 5, one block for each file, with the modification time, and encrypted when anything in the archive is.",
    &[MetadataRuleGroup {
        scope: MetadataScope::DiskInputs,
        rules: &[
            MetadataRule {
                field: MetadataField::ModificationTime,
                action: MetadataAction::Preserve,
                description: "Store the modification time where 7z can represent it.",
            },
            MetadataRule {
                field: MetadataField::Permissions,
                action: MetadataAction::Drop,
                description: "Use destination defaults when extracting.",
            },
            MetadataRule {
                field: MetadataField::LinksAndSpecialFiles,
                action: MetadataAction::Unsupported,
                description: "Only regular files and folders can be added.",
            },
        ],
    }],
);

/// The capabilities a save of this archive needs, which a reason to keep
/// it from saving turns off.
pub(super) const EDITING: [ArchiveCapability; 7] = [
    ArchiveCapability::Delete,
    ArchiveCapability::Rename,
    ArchiveCapability::ChangePassword,
    ArchiveCapability::NewFolder,
    ArchiveCapability::AddFiles,
    ArchiveCapability::SaveCopy,
    ArchiveCapability::ReplaceArchive,
];

impl Session {
    /// Why a save cannot keep everything this archive's header holds, or
    /// `None`.
    pub(super) fn edit_blocker(&self) -> Option<String> {
        if self.start != 0 {
            return Some("it follows a program, and ArcForge does not rewrite programs".into());
        }
        let mut kinds = BTreeSet::new();
        for &id in &self.archive.skipped_properties {
            kinds.insert(match id {
                0x02 => "archive properties".to_owned(),
                0x16 => "entry comments".to_owned(),
                id => format!("file property {id:#04x}"),
            });
        }
        (!kinds.is_empty()).then(|| {
            format!(
                "its header holds {} that ArcForge does not read, and a save would lose them",
                kinds.into_iter().collect::<Vec<_>>().join(", ")
            )
        })
    }

    fn check_editable(&self) -> Result<(), ArchiveError> {
        match self.edit_blocker() {
            Some(reason) => Err(ArchiveError::Unsupported(format!(
                "this 7z archive cannot be edited: {reason}"
            ))),
            None => Ok(()),
        }
    }

    /// The source file, checked to be the one the session read.
    fn source_file(&self) -> Result<File, ArchiveError> {
        let file = Binding::Archive(&self.path).open()?;
        if super::SourceStamp::read(&file)? != self.stamp
            || Handle::from_file(file.try_clone()?)? != self.identity
        {
            return Err(ArchiveError::SourceChanged);
        }
        Ok(file)
    }

    /// The archive indexes of the files with data in `block`, in order.
    fn block_members(&self, block: usize) -> Vec<usize> {
        let layout = &self.blocks[block];
        (layout.first_entry..layout.end_entry)
            .filter(|&index| {
                self.archive.files[index].has_stream
                    && self.archive.stream_map.file_block_index[index] == Some(block)
            })
            .collect()
    }
}

pub(super) fn check_rename(session: &Session, id: EntryId, name: &str) -> Result<(), ArchiveError> {
    session.check_editable()?;
    let (_, record) = session.entry(id)?;
    stored_name(record, name).map(drop)
}

/// The name 7z stores for `record` under the display name `name`: a
/// folder's without its slash.
fn stored_name(record: &SevenZipEntry, name: &str) -> Result<String, ArchiveError> {
    let stored = if record.is_directory {
        name.strip_suffix('/').unwrap_or(name)
    } else {
        name
    };
    if stored.is_empty() || stored.ends_with('/') || stored.contains('\0') {
        return Err(ArchiveError::Unsupported(format!(
            "{name} is not a name for this 7z entry"
        )));
    }
    Ok(stored.to_owned())
}

/// One step of the new archive, in its order.
#[derive(Debug)]
enum Unit {
    /// A kept entry without data.
    Empty(usize),
    /// A block copied as it is coded.
    Raw(usize),
    /// A block decoded and coded again with the files it keeps.
    Repack { block: usize, members: Vec<usize> },
    /// An empty file of the source that a file from disk replaces.
    Replaced(usize),
    /// A folder the user made, by its stored name.
    NewFolder(String),
    /// A file or folder from disk, by its stored name.
    Added(String, StagedInput),
}

/// A checked save that has written nothing yet.
struct Plan {
    target: DestinationParent,
    existing: Option<ExistingTarget>,
    source: Handle,
    source_stamp: FileStamp,
    units: Vec<Unit>,
    /// New stored names by archive index.
    names: BTreeMap<usize, String>,
    replaced: BTreeMap<usize, StagedInput>,
    password_change: Option<PasswordChange>,
    encrypt_new: bool,
    encrypt_header: bool,
    /// New data uses the old password, which must decode the source first.
    verify_session_password: bool,
    removed_entries: usize,
}

impl Plan {
    fn new(
        session: &Session,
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
        if archive_comment.is_some() {
            return Err(ArchiveError::Unsupported(
                "a 7z archive has no comment".into(),
            ));
        }
        if !utf8.is_empty() || !files.copied.is_empty() || !files.cleanup_proofs.is_empty() {
            return Err(ArchiveError::Unsupported(
                "ArcForge can delete, rename, add and replace 7z entries and make folders; filename conversions and copies are not available for 7z".into(),
            ));
        }
        if edits.is_empty() {
            return Err(ArchiveError::Unsupported(
                "make at least one change to the 7z archive before saving".into(),
            ));
        }
        let records = &session.archive.files;
        let index_of = |id: EntryId| {
            usize::try_from(id)
                .ok()
                .filter(|&index| index < records.len())
                .ok_or(ArchiveError::EntryNotFound(id))
        };
        let removed_indexes = removed
            .iter()
            .map(|&id| index_of(id))
            .collect::<Result<BTreeSet<_>, _>>()?;
        let mut names = BTreeMap::new();
        for (&id, name) in renamed {
            let index = index_of(id)?;
            if removed_indexes.contains(&index) {
                continue;
            }
            let stored = stored_name(&records[index], name)?;
            if stored != records[index].name {
                names.insert(index, stored);
            }
        }
        let source_protected = session.encrypted_blocks || session.metadata.encrypted;
        let password_change = files.password.as_ref();
        if matches!(password_change, Some(PasswordChange::Remove)) && !source_protected {
            return Err(ArchiveError::Unsupported(
                "the 7z archive has no password to remove".into(),
            ));
        }
        let encrypt_new =
            password_change.map_or(source_protected, |change| change.new_password().is_some());
        let encrypt_header = password_change
            .and_then(PasswordChange::name_encryption)
            .unwrap_or(session.metadata.encrypted);
        let mut replaced = BTreeMap::new();
        for (&id, input) in &files.replaced {
            let index = index_of(id)?;
            let record = &records[index];
            if removed_indexes.contains(&index)
                || input.directory
                || kind(record) != EntryKind::File
                || session.archive.is_file_encrypted(index)
            {
                return Err(ArchiveError::Unsupported(format!(
                    "{} cannot be replaced by a file",
                    record.name
                )));
            }
            // Repacking a plaintext stream preserves its encryption mode.
            // New content in an encrypted archive must use a separate
            // encrypted stream before this replacement can be offered.
            if password_change.is_none() && encrypt_new && record.has_stream && input.size > 0 {
                return Err(ArchiveError::Unsupported(format!(
                    "replacing the unencrypted member {} in an encrypted 7z is unsupported",
                    record.name
                )));
            }
            replaced.insert(index, input.clone());
        }

        let mut units = Vec::new();
        let mut seen = BTreeSet::new();
        let mut decodes_encrypted = false;
        let mut codes_new = false;
        for (index, record) in records.iter().enumerate() {
            cancel.check()?;
            if !record.has_stream {
                if !removed_indexes.contains(&index) {
                    units.push(match replaced.get(&index) {
                        Some(input) => {
                            codes_new |= input.size > 0;
                            Unit::Replaced(index)
                        }
                        None => Unit::Empty(index),
                    });
                }
                continue;
            }
            let Some(block) = session.archive.stream_map.file_block_index[index] else {
                return Err(super::invalid("entry has no compression block"));
            };
            if !seen.insert(block) {
                continue;
            }
            let layout = &session.blocks[block];
            let members = session.block_members(block);
            let kept: Vec<usize> = members
                .iter()
                .copied()
                .filter(|member| !removed_indexes.contains(member))
                .collect();
            if kept.is_empty() {
                continue;
            }
            let changed = kept.len() != members.len()
                || kept.iter().any(|member| replaced.contains_key(member));
            let checked = members.iter().all(|&member| records[member].has_crc);
            let rekey = password_change.is_some() && (encrypt_new || layout.encrypted);
            if !rekey && !changed && checked {
                units.push(Unit::Raw(block));
                continue;
            }
            if let Err(error) = &layout.decoder {
                let reason = match error {
                    ArchiveError::Unsupported(reason) | ArchiveError::InvalidArchive(reason) => {
                        reason.strip_prefix("7z: ").unwrap_or(reason).to_owned()
                    }
                    error => error.to_string(),
                };
                return Err(ArchiveError::Unsupported(format!(
                    "{} is coded together with {} other file{} in a block ArcForge does not decode ({reason}), so it cannot {}",
                    records[members[0]].name,
                    members.len() - 1,
                    if members.len() == 2 { "" } else { "s" },
                    if rekey {
                        "change the password of those files"
                    } else if checked {
                        "lose or replace one of them alone"
                    } else {
                        "be copied without the CRCs of its files"
                    },
                )));
            }
            if rekey && layout.crc.is_none() {
                // A CRC recorded for the new copy cannot verify what the
                // source decoder returned.
                for &member in &kept {
                    let record = &records[member];
                    if record.size > 0 && !record.has_crc && !replaced.contains_key(&member) {
                        return Err(ArchiveError::Unsupported(format!(
                            "the password cannot be changed because {} has no recorded file or block CRC-32",
                            record.name
                        )));
                    }
                }
            }
            decodes_encrypted |= layout.encrypted;
            codes_new |= kept
                .iter()
                .any(|member| replaced.get(member).is_some_and(|input| input.size > 0));
            units.push(Unit::Repack {
                block,
                members: kept,
            });
        }
        let mut new_names = BTreeSet::new();
        for folder in new_folders.iter() {
            let name = folder
                .strip_suffix('/')
                .filter(|name| !name.is_empty() && !name.contains('\0'))
                .ok_or_else(|| {
                    ArchiveError::Unsupported(format!("{folder} is not a folder path"))
                })?;
            new_names.insert(name.to_owned());
            units.push(Unit::NewFolder(name.to_owned()));
        }
        for (path, input) in &files.added {
            let name = if input.directory {
                path.strip_suffix('/')
            } else {
                Some(&**path).filter(|path| !path.ends_with('/'))
            }
            .filter(|name| !name.is_empty() && !name.contains('\0'))
            .ok_or_else(|| ArchiveError::Unsupported(format!("{path} is not a path to add")))?;
            if input.directory && new_names.contains(name) {
                continue;
            }
            codes_new |= !input.directory && input.size > 0;
            units.push(Unit::Added(name.to_owned(), input.clone()));
        }
        let verify_session_password = password_change.is_none() && encrypt_new && codes_new;
        if (decodes_encrypted || verify_session_password || session.metadata.encrypted)
            && session.password().is_none()
        {
            return Err(ArchiveError::PasswordRequired { entry_id: None });
        }

        let target = DestinationParent::open_file(
            destination,
            "choose a 7z filename under an existing parent",
        )?;
        let source = Handle::from_file(session.source_file()?)?;
        let source_stamp = FileStamp::of(source.as_file())?;
        let existing = if publication == Publication::NewFile {
            match target.parent.symlink_metadata(&target.leaf) {
                Ok(_) => return Err(target.exists_error()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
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
            units,
            names,
            replaced,
            password_change: password_change.cloned(),
            encrypt_new,
            encrypt_header,
            verify_session_password,
            removed_entries: removed.len(),
        };
        if password_change.is_some()
            && encrypt_new
            && !encrypt_header
            && plan.sizes(session).iter().all(|&size| size == 0)
        {
            return Err(ArchiveError::Unsupported(
                "this 7z has no file data to encrypt. Choose to encrypt file names to protect its header".into(),
            ));
        }
        Ok(plan)
    }

    fn output_password<'a>(
        &'a self,
        old: Option<&'a ArchivePassword>,
    ) -> Option<&'a ArchivePassword> {
        match &self.password_change {
            Some(change) => change.new_password(),
            None => old,
        }
    }

    fn encryption_report(&self, session: &Session) -> Option<RewriteEncryption> {
        let change = self.password_change.as_ref()?;
        let source_protected = session.encrypted_blocks || session.metadata.encrypted;
        let password = match change {
            PasswordChange::Remove => RewritePassword::Removed,
            _ if source_protected => RewritePassword::Changed,
            _ => RewritePassword::Set,
        };
        let files_encrypted = if self.encrypt_new {
            self.sizes(session)
                .into_iter()
                .filter(|&size| size != 0)
                .count() as u64
        } else {
            0
        };
        let files_decrypted = if self.encrypt_new {
            0
        } else {
            self.units
                .iter()
                .filter_map(|unit| match unit {
                    Unit::Repack { block, members } if session.blocks[*block].encrypted => {
                        Some(members.len() as u64)
                    }
                    _ => None,
                })
                .sum()
        };
        Some(RewriteEncryption {
            password,
            files_encrypted,
            files_decrypted,
            names_encrypted: Some(self.encrypt_header),
        })
    }

    fn publication(&self, requested: Publication) -> Publication {
        match &self.existing {
            Some(existing) if existing.is_source() => Publication::ReplaceSource,
            _ => requested,
        }
    }

    /// The sizes of the files the new archive holds, for a script's limits.
    fn sizes(&self, session: &Session) -> Vec<u64> {
        let mut sizes = Vec::new();
        for unit in &self.units {
            match unit {
                Unit::Empty(_) | Unit::NewFolder(_) => sizes.push(0),
                Unit::Raw(block) => sizes.extend(
                    session
                        .block_members(*block)
                        .into_iter()
                        .map(|index| session.archive.files[index].size),
                ),
                Unit::Repack { members, .. } => {
                    sizes.extend(members.iter().map(|index| {
                        self.replaced
                            .get(index)
                            .map_or(session.archive.files[*index].size, |input| input.size)
                    }));
                }
                Unit::Replaced(index) => sizes.push(self.replaced[index].size),
                Unit::Added(_, input) => sizes.push(input.size),
            }
        }
        sizes
    }

    /// The record of source entry `index` as the new archive keeps it.
    fn kept_record(&self, session: &Session, index: usize) -> (SevenZipEntry, bool) {
        let mut record = session.archive.files[index].clone();
        let renamed = match self.names.get(&index) {
            Some(name) => {
                record.name.clone_from(name);
                true
            }
            None => false,
        };
        (record, renamed)
    }

    fn review(
        &self,
        session: &Session,
        policy: &FilenamePolicy,
        edits: ArchiveEdits<'_>,
        publication: Publication,
        cancel: &CancellationToken,
    ) -> Result<Review, ArchiveError> {
        let source = (self.source.as_file(), session.path.as_path());
        let file = FileReview::capture(source, &self.target, self.existing.as_ref())?;
        let mut report = RewriteMetadataPreview {
            metadata_revision: format!("{:x}", session.metadata.revision),
            review_id: None,
            destination: self.target.path.to_string_lossy().into_owned(),
            native_destination: self.target.path.clone(),
            publication: self.publication(publication),
            archive_comment: None,
            encryption: self.encryption_report(session),
            entries: Vec::new(),
            stream: None,
            file_metadata: file.metadata(),
        };
        report.review_id = review_id(
            ReviewBinding {
                format: "7z",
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
    session: &Session,
    policy: &FilenamePolicy,
    edits: ArchiveEdits<'_>,
    destination: &Path,
    publication: Publication,
    cancel: &CancellationToken,
) -> Result<RewriteMetadataPreview, ArchiveError> {
    let plan = Plan::new(session, edits, destination, publication, cancel)?;
    let review = plan.review(session, policy, edits, publication, cancel)?;
    session.source_file()?;
    Ok(review.report)
}

#[cfg(test)]
thread_local! {
    static BEFORE_PUBLISH: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}

/// Run `hook` on this thread just before the next 7z save checks the
/// source for the last time and publishes its stage.
#[cfg(test)]
pub(in crate::archive) fn before_next_publish(hook: impl FnOnce() + 'static) {
    BEFORE_PUBLISH.with(|slot| *slot.borrow_mut() = Some(Box::new(hook)));
}

/// Save the edited archive. It has no limit unless `limits` sets one: then
/// the entries, the time and the archive bytes read, the source and the
/// stage read back, are held to it.
#[allow(clippy::too_many_arguments)] // The session's save call, plus the session.
pub(super) fn save(
    session: &Session,
    policy: &FilenamePolicy,
    edits: ArchiveEdits<'_>,
    destination: &Path,
    publication: Publication,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    review: Option<&ReviewRewrite<'_>>,
    progress: &WorkProgressSink,
) -> Result<WrittenArchive, ArchiveError> {
    let budget = WriteBudget::new("7z save", limits);
    budget.run(cancel, |cancel| {
        let plan = Plan::new(session, edits, destination, publication, cancel)?;
        if bounds_entries(limits) {
            check_entries(limits, "7z save", plan.sizes(session))?;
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
    session: &Session,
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
    // New data is encrypted with the session's password only once an
    // encrypted file has decoded with it, so a save never mixes passwords.
    if plan.verify_session_password && session.password_status() != PasswordStatus::Checked {
        progress.step(WorkPhase::Checking, 0, 1, 0);
        prove_password(session, budget, cancel)?;
    }

    let mut staging = StagingZip::new(&plan.target)?;
    let file = staging.create_file()?;
    if let Some(existing) = &plan.existing {
        existing.check_owner(&file.try_clone()?.into_std().metadata()?, &plan.target)?;
    }
    let staged_path = staging.path();
    let count = Count::new(progress, plan.sizes(session).len() as u64);
    let written = write(
        session,
        &plan,
        file.try_clone()?.into_std(),
        budget,
        cancel,
        &count,
    )?;
    let mut warnings = carry_file_metadata(
        &file,
        &staged_path,
        &plan.target,
        plan.existing.as_ref(),
        (plan.source.as_file(), &session.path),
    )?;
    crate::durable::sync_all(&file)?;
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
    // With the change time on Windows too, as verify_file reads it.
    let stamp = FileStamp::of(&staged)?;
    staged.rewind()?;
    // Open the stage under its new name, so nothing after publication can
    // fail or be canceled, and read it back through that session.
    let old_password = session.password();
    let password = plan.output_password(old_password.as_ref());
    let (contents, mut opened, _) = open_source(
        ProviderSource {
            meter: budget.meter().clone(),
            ..ProviderSource::new(plan.target.path.clone(), staged)
        },
        Some(&staging),
        0,
        &ArchiveLimits {
            decoder_memory: budget.memory(),
            ..ArchiveLimits::user_started()
        },
        cancel,
        password,
        &OpenProgressSink::default(),
    )
    .map_err(|error| match error {
        ArchiveError::SourceChanged => ArchiveError::DestinationChanged,
        error => error,
    })?;
    verify(
        &plan, session, &opened, &written, &staging, budget, cancel, &count,
    )?;

    // Entry IDs follow the new archive's order, so each keeps its name
    // choice.
    let mut new_policy = policy.clone();
    new_policy.entries.clear();
    for (id, expected) in written.expected.iter().enumerate() {
        if expected.renamed {
            if policy.archive.recovery {
                new_policy
                    .entries
                    .insert(id as EntryId, FilenameChoice::default());
            }
        } else if let Some(choice) = expected
            .source
            .and_then(|index| policy.entries.get(&(index as EntryId)))
        {
            new_policy.entries.insert(id as EntryId, *choice);
        }
    }
    let descriptor = SevenZipProvider.descriptor();
    let capabilities = ArchiveCapabilities::new(&descriptor, descriptor.variants[0].clone())
        .with_disabled(&opened.disabled());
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
    session.source_file()?;
    staging.verify_file(&identity, &stamp)?;
    if let Some(reviewed) = &reviewed {
        reviewed.file.verify(
            (plan.source.as_file(), &session.path),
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
    drop(staging);
    opened.limits = ArchiveLimits::user_started();
    let metadata_revision = format!("{:x}", opened.metadata.revision);
    let copied = written
        .raw
        .values()
        .map(|raw| session.block_members(raw.source).len())
        .sum();
    Ok(WrittenArchive {
        report: EditReport {
            destination: plan.target.path.to_string_lossy().into_owned(),
            metadata_policy: Some(SEVENZ_REWRITE_POLICY),
            publication: reported_publication,
            entries_removed: plan.removed_entries,
            entries_renamed: written.expected.iter().filter(|item| item.renamed).count(),
            entries_converted: 0,
            folders_created: written.folders_created,
            archive_comment_changed: false,
            encryption: plan.encryption_report(session),
            files_added: written.files_added,
            files_replaced: plan.replaced.len(),
            folders_added: written.folders_added,
            entries_copied: 0,
            entries_retained: written
                .expected
                .iter()
                .filter(|item| item.source.is_some())
                .count(),
            bytes_written,
            // A file in a block the save coded was checked against its CRC
            // as it was decoded, and again in the stage; a copied block was
            // not decoded.
            retained_crc32_verified: copied == 0,
            // 7z has no recovery record: nothing checked the copied files,
            // and Test decodes them.
            retained_copied: copied,
            retained_unverified: copied,
            source_revalidated: false,
            post_commit_warnings: warnings,
        },
        metadata_revision,
        contents,
        policy: new_policy,
        capabilities,
        session: std::sync::Arc::new(opened),
    })
}

impl Session {
    /// The capabilities this session turns off.
    pub(super) fn disabled(&self) -> Vec<ArchiveCapability> {
        if self.edit_blocker().is_some() {
            EDITING.to_vec()
        } else {
            Vec::new()
        }
    }
}

/// Show that the session's password opens the archive's encrypted data:
/// decode the smallest encrypted block ArcForge decodes and check its CRCs.
fn prove_password(
    session: &Session,
    budget: &WriteBudget,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    let Some(block) = session
        .blocks
        .iter()
        .enumerate()
        .filter(|(_, layout)| layout.encrypted && layout.decoder.is_ok())
        .min_by_key(|(_, layout)| layout.size)
        .map(|(block, _)| block)
    else {
        if session.encrypted_blocks {
            return Err(ArchiveError::Unsupported(
                "the password cannot be checked: no encrypted block of this archive is in a method ArcForge decodes, so new files are not encrypted with it".into(),
            ));
        }
        return Ok(());
    };
    let mut stream = session.stream_for(
        Binding::Archive(&session.path),
        &StreamLimits {
            decoder_memory: budget.memory(),
            ..StreamLimits::user_started()
        },
        Some(budget.meter().clone()),
        cancel,
    )?;
    for index in session.block_members(block) {
        stream.copy_entry(index as EntryId, &mut io::sink(), &mut |_| {})?;
    }
    stream.finish()?;
    Ok(())
}

/// The entries a save writes and checks, for its progress reports.
struct Count<'a> {
    progress: &'a WorkProgressSink,
    total: u64,
    done: Cell<u64>,
    bytes: Cell<u64>,
    phase: Cell<WorkPhase>,
}

impl<'a> Count<'a> {
    fn new(progress: &'a WorkProgressSink, total: u64) -> Self {
        Self {
            progress,
            total,
            done: Cell::new(0),
            bytes: Cell::new(0),
            phase: Cell::new(WorkPhase::Writing),
        }
    }

    fn start(&self, phase: WorkPhase) {
        self.phase.set(phase);
        self.done.set(0);
        self.bytes.set(0);
        self.report();
    }

    fn report(&self) {
        self.progress.step(
            self.phase.get(),
            self.done.get(),
            self.total,
            self.bytes.get(),
        );
    }

    fn entries(&self, count: usize) {
        self.done.set(self.done.get() + count as u64);
        self.report();
    }

    fn bytes(&self, count: usize) {
        let before = self.bytes.get();
        let after = before + count as u64;
        self.bytes.set(after);
        // About every MiB.
        if before >> 20 != after >> 20 {
            self.report();
        }
    }
}

/// What the stage must read back as.
struct Written {
    expected: Vec<Expected>,
    /// The blocks copied as they were coded, by their index in the new
    /// archive.
    raw: BTreeMap<usize, RawCopy>,
    /// The blocks the save coded, by their index in the new archive.
    coded: BTreeSet<usize>,
    files_added: usize,
    folders_added: usize,
    folders_created: usize,
}

struct RawCopy {
    source: usize,
    crc: u32,
    size: u64,
}

/// An entry of the new archive.
struct Expected {
    /// Its record, as it must read back.
    record: SevenZipEntry,
    /// The CRC-32 its data must have: `None` for a decoded file whose
    /// source recorded none, which the stage's own CRC then checks.
    crc: Option<u32>,
    /// Shared with the reader of a file from disk, which sets it at the
    /// file's checked end.
    disk_crc: Option<Rc<Cell<Option<u32>>>>,
    /// Its archive index in the source.
    source: Option<usize>,
    renamed: bool,
}

impl Expected {
    fn kept(record: SevenZipEntry, source: usize, renamed: bool) -> Self {
        Self {
            crc: record.has_crc.then_some(record.crc as u32),
            record,
            disk_crc: None,
            source: Some(source),
            renamed,
        }
    }
}

/// A new record for a folder or a file from disk, with the modification
/// time where 7z can represent it.
fn disk_record(
    name: &str,
    directory: bool,
    modified: Option<SystemTime>,
    size: u64,
) -> SevenZipEntry {
    let mut record = if directory {
        SevenZipEntry::new_directory(name)
    } else {
        SevenZipEntry::new_file(name)
    };
    if let Some(time) = modified.and_then(|time| NtTime::try_from(time).ok()) {
        record.has_last_modified_date = true;
        record.last_modified_date = time;
    }
    record.has_stream = !directory && size > 0;
    record.size = if record.has_stream { size } else { 0 };
    record
}

/// The coder of a block's filter, as ArcForge writes it again.
fn filter_coder(filter: Filter) -> EncoderConfiguration {
    match filter {
        Filter::X86 => EncoderConfiguration::new(EncoderMethod::BCJ_X86_FILTER),
        Filter::Arm => EncoderConfiguration::new(EncoderMethod::BCJ_ARM_FILTER),
        Filter::ArmThumb => EncoderConfiguration::new(EncoderMethod::BCJ_ARM_THUMB_FILTER),
        Filter::Arm64 => EncoderConfiguration::new(EncoderMethod::BCJ_ARM64_FILTER),
        Filter::PowerPc => EncoderConfiguration::new(EncoderMethod::BCJ_PPC_FILTER),
        Filter::Sparc => EncoderConfiguration::new(EncoderMethod::BCJ_SPARC_FILTER),
        Filter::Ia64 => EncoderConfiguration::new(EncoderMethod::BCJ_IA64_FILTER),
        Filter::RiscV => EncoderConfiguration::new(EncoderMethod::BCJ_RISCV_FILTER),
        Filter::Delta { distance } => DeltaOptions::from_distance(u32::from(distance)).into(),
    }
}

/// Read the source and write the new archive into `file`.
fn write(
    session: &Session,
    plan: &Plan,
    file: File,
    budget: &WriteBudget,
    cancel: &CancellationToken,
    count: &Count<'_>,
) -> Result<Written, ArchiveError> {
    let old_password = session.password();
    let key = old_password.as_ref().map(header_password).transpose()?;
    let encryption = plan
        .output_password(old_password.as_ref())
        .map(BlockEncryption::new)
        .transpose()?;
    let new_data = encryption.as_ref().filter(|_| plan.encrypt_new);
    let input = SharedInput::open(
        session,
        Binding::Archive(&session.path),
        &ArchiveLimits::user_started(),
        Some(budget.meter().clone()),
        cancel,
    )?;
    let mut writer = ArchiveWriter::new(SpaceChecked::new(file)).map_err(header_error)?;
    let mut written = Written {
        expected: Vec::new(),
        raw: BTreeMap::new(),
        coded: BTreeSet::new(),
        files_added: 0,
        folders_added: 0,
        folders_created: 0,
    };
    let mut blocks = 0_usize;
    count.start(WorkPhase::Writing);
    for unit in &plan.units {
        cancel.check()?;
        match unit {
            Unit::Empty(index) => {
                let (record, renamed) = plan.kept_record(session, *index);
                writer
                    .push_archive_entry::<io::Empty>(record.clone(), None)
                    .map_err(header_error)?;
                written
                    .expected
                    .push(Expected::kept(record, *index, renamed));
                count.entries(1);
            }
            Unit::Raw(block) => {
                let members = session.block_members(*block);
                let records: Vec<(SevenZipEntry, bool)> = members
                    .iter()
                    .map(|&index| plan.kept_record(session, index))
                    .collect();
                let mut names = records.iter().map(|(record, _)| record.name.clone());
                let mut raw = RawSource {
                    input: &input,
                    crc: Hasher::new(),
                    read: 0,
                    cancel,
                    count,
                };
                writer
                    .push_raw_block(&session.archive, *block, &mut raw, |_| {
                        names.next().unwrap_or_default()
                    })
                    .map_err(header_error)?;
                written.raw.insert(
                    blocks,
                    RawCopy {
                        source: *block,
                        crc: raw.crc.finalize(),
                        size: raw.read,
                    },
                );
                blocks += 1;
                count.entries(members.len());
                for ((record, renamed), index) in records.into_iter().zip(members) {
                    written
                        .expected
                        .push(Expected::kept(record, index, renamed));
                }
            }
            Unit::Repack { block, members } => {
                let layout = &session.blocks[*block];
                let spec = layout.decoder.clone()?;
                let files = Rc::new(RefCell::new(BlockFiles::open(
                    session,
                    *block,
                    &input,
                    key.as_ref(),
                    budget.memory(),
                )?));
                let mut entries = Vec::new();
                let mut readers = Vec::new();
                let mut expected = Vec::new();
                // A file replaced by an empty one has no data: it follows
                // the block.
                let mut empty = Vec::new();
                let mut size = 0_u64;
                for &index in members {
                    let (record, renamed) = plan.kept_record(session, index);
                    match plan.replaced.get(&index) {
                        Some(staged) => {
                            let mut record =
                                disk_record(&record.name, false, staged.modified, staged.size);
                            if staged.size == 0 {
                                record.has_stream = false;
                                empty.push((record, index, renamed, staged));
                                continue;
                            }
                            let checksum = Rc::new(Cell::new(None));
                            size = size.saturating_add(staged.size);
                            entries.push(record.clone());
                            readers.push(SourceReader::new(Member::Disk(DiskFile::new(
                                staged, &checksum, cancel, count,
                            ))));
                            expected.push(Expected {
                                record,
                                crc: None,
                                disk_crc: Some(checksum),
                                source: Some(index),
                                renamed,
                            });
                        }
                        None => {
                            size = size.saturating_add(record.size);
                            let mut kept = Expected::kept(record.clone(), index, renamed);
                            let mut entry = record;
                            entry.has_stream = true;
                            kept.record.has_crc = true;
                            entries.push(entry);
                            readers.push(SourceReader::new(Member::Decoded {
                                files: Rc::clone(&files),
                                index,
                                cancel,
                                count,
                            }));
                            expected.push(kept);
                        }
                    }
                }
                if !entries.is_empty() {
                    let method = match spec.method {
                        Method::Stored => EncoderConfiguration::new(EncoderMethod::COPY),
                        _ => SevenZipWriteOptions::default().encoder(size, cancel),
                    };
                    writer.set_content_methods(BlockEncryption::methods(
                        if plan.password_change.is_some() {
                            new_data
                        } else {
                            encryption.as_ref().filter(|_| layout.encrypted)
                        },
                        method,
                        spec.filter.map(filter_coder),
                    )?);
                    writer
                        .push_archive_entries(entries, readers)
                        .map_err(header_error)?;
                    written.coded.insert(blocks);
                    blocks += 1;
                }
                Rc::try_unwrap(files)
                    .map_err(|_| super::invalid("a reader of the block is still open"))?
                    .into_inner()
                    .finish()?;
                written.expected.extend(expected);
                for (record, index, renamed, staged) in empty {
                    VerifiedFile::open(staged)?.read(staged, &mut [0])?;
                    writer
                        .push_archive_entry::<io::Empty>(record.clone(), None)
                        .map_err(header_error)?;
                    written.expected.push(Expected {
                        crc: None,
                        record,
                        disk_crc: None,
                        source: Some(index),
                        renamed,
                    });
                }
                count.entries(members.len());
            }
            Unit::Replaced(index) => {
                let (record, renamed) = plan.kept_record(session, *index);
                let staged = &plan.replaced[index];
                let record = disk_record(&record.name, false, staged.modified, staged.size);
                let mut expected = push_disk(
                    &mut writer,
                    record,
                    staged,
                    new_data,
                    cancel,
                    count,
                    &mut written.coded,
                    &mut blocks,
                )?;
                expected.source = Some(*index);
                expected.renamed = renamed;
                written.expected.push(expected);
                count.entries(1);
            }
            Unit::NewFolder(name) => {
                let record = disk_record(name, true, Some(SystemTime::now()), 0);
                writer
                    .push_archive_entry::<io::Empty>(record.clone(), None)
                    .map_err(header_error)?;
                written.expected.push(Expected {
                    record,
                    crc: None,
                    disk_crc: None,
                    source: None,
                    renamed: false,
                });
                written.folders_created += 1;
                count.entries(1);
            }
            Unit::Added(name, staged) => {
                let record = disk_record(name, staged.directory, staged.modified, staged.size);
                if staged.directory {
                    verify_directory(staged)?;
                    written.folders_added += 1;
                } else {
                    written.files_added += 1;
                }
                let expected = push_disk(
                    &mut writer,
                    record,
                    staged,
                    new_data,
                    cancel,
                    count,
                    &mut written.coded,
                    &mut blocks,
                )?;
                written.expected.push(expected);
                count.entries(1);
            }
        }
    }
    cancel.check()?;
    BlockEncryption::header(encryption.as_ref(), plan.encrypt_header, &mut writer)?;
    writer.finish()?.finish()?;
    // The source was the same file, with the same header, throughout.
    input.finish(session, Binding::Archive(&session.path))?;
    for expected in &mut written.expected {
        if let Some(checksum) = &expected.disk_crc {
            expected.crc = Some(
                checksum
                    .get()
                    .ok_or_else(|| mismatch("a file from disk did not reach its checked end"))?,
            );
        }
    }
    Ok(written)
}

/// Write `record` for a folder or a file from disk: a file with data in a
/// block of its own, coded as Create codes it.
#[allow(clippy::too_many_arguments)] // The writer and the block count it updates.
fn push_disk<W: io::Write + io::Seek>(
    writer: &mut ArchiveWriter<W>,
    record: SevenZipEntry,
    staged: &StagedInput,
    encryption: Option<&BlockEncryption>,
    cancel: &CancellationToken,
    count: &Count<'_>,
    coded: &mut BTreeSet<usize>,
    blocks: &mut usize,
) -> Result<Expected, ArchiveError> {
    if !record.has_stream {
        if !staged.directory {
            // Still empty, and still the file staged.
            VerifiedFile::open(staged)?.read(staged, &mut [0])?;
        }
        writer
            .push_archive_entry::<io::Empty>(record.clone(), None)
            .map_err(header_error)?;
        return Ok(Expected {
            record,
            crc: None,
            disk_crc: None,
            source: None,
            renamed: false,
        });
    }
    writer.set_content_methods(BlockEncryption::methods(
        encryption,
        SevenZipWriteOptions::default().encoder(staged.size, cancel),
        None,
    )?);
    let checksum = Rc::new(Cell::new(None));
    writer
        .push_archive_entries(
            vec![record.clone()],
            vec![SourceReader::new(Member::Disk(DiskFile::new(
                staged, &checksum, cancel, count,
            )))],
        )
        .map_err(header_error)?;
    coded.insert(*blocks);
    *blocks += 1;
    Ok(Expected {
        record,
        crc: None,
        disk_crc: Some(checksum),
        source: None,
        renamed: false,
    })
}

/// The data of one file of a block the save codes.
enum Member<'a, 'b> {
    /// A file of the source's block, decoded.
    Decoded {
        files: Rc<RefCell<BlockFiles<'a>>>,
        index: usize,
        cancel: &'b CancellationToken,
        count: &'b Count<'b>,
    },
    /// A file from disk.
    Disk(DiskFile<'b>),
}

impl Read for Member<'_, '_> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Decoded {
                files,
                index,
                cancel,
                count,
            } => {
                cancel.check().map_err(io::Error::other)?;
                let read = files
                    .borrow_mut()
                    .read(*index, output)
                    .map_err(io::Error::other)?;
                count.bytes(read);
                Ok(read)
            }
            Self::Disk(file) => file.read(output),
        }
    }
}

/// A file from disk, opened when the writer reaches it, read to its checked
/// end. Its CRC-32 then goes to `checksum`.
struct DiskFile<'a> {
    staged: &'a StagedInput,
    file: Option<VerifiedFile>,
    ended: bool,
    checksum: Rc<Cell<Option<u32>>>,
    cancel: &'a CancellationToken,
    count: &'a Count<'a>,
}

impl<'a> DiskFile<'a> {
    fn new(
        staged: &'a StagedInput,
        checksum: &Rc<Cell<Option<u32>>>,
        cancel: &'a CancellationToken,
        count: &'a Count<'a>,
    ) -> Self {
        Self {
            staged,
            file: None,
            ended: false,
            checksum: Rc::clone(checksum),
            cancel,
            count,
        }
    }
}

impl Read for DiskFile<'_> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if self.ended || output.is_empty() {
            return Ok(0);
        }
        self.cancel.check().map_err(io::Error::other)?;
        let file = match &mut self.file {
            Some(file) => file,
            None => self
                .file
                .insert(VerifiedFile::open(self.staged).map_err(io::Error::other)?),
        };
        let read = file.read(self.staged, output).map_err(io::Error::other)?;
        if read == 0 {
            self.checksum.set(file.crc32());
            self.file = None;
            self.ended = true;
        }
        self.count.bytes(read);
        Ok(read)
    }
}

/// The source as a copied block reads it, with the CRC-32 of the bytes
/// read: the block's packed bytes.
struct RawSource<'a> {
    input: &'a SharedInput,
    crc: Hasher,
    read: u64,
    cancel: &'a CancellationToken,
    count: &'a Count<'a>,
}

impl Read for RawSource<'_> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        self.cancel.check().map_err(io::Error::other)?;
        let read = self.input.read_raw(output)?;
        self.crc.update(&output[..read]);
        self.read += read as u64;
        self.count.bytes(read);
        Ok(read)
    }
}

impl Seek for RawSource<'_> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.input.seek_raw(position)
    }
}

/// Read the stage back through `staged`, its session: every entry's
/// record, each copied block's coders and packed bytes, and the data of
/// every file in a block the save coded.
#[expect(
    clippy::too_many_arguments,
    reason = "verify the save plan with its source, stage and budget"
)]
fn verify(
    plan: &Plan,
    source: &Session,
    staged: &Session,
    written: &Written,
    staging: &StagingZip<'_>,
    budget: &WriteBudget,
    cancel: &CancellationToken,
    count: &Count<'_>,
) -> Result<(), ArchiveError> {
    count.start(WorkPhase::CheckingWritten);
    if staged.archive.files.len() != written.expected.len()
        || staged.metadata.encrypted != plan.encrypt_header
        || staged.edit_blocker().is_some()
    {
        return Err(mismatch("entry count or header"));
    }
    for (index, (record, expected)) in staged
        .archive
        .files
        .iter()
        .zip(&written.expected)
        .enumerate()
    {
        cancel.check()?;
        if plan.password_change.is_some()
            && staged.archive.is_file_encrypted(index) != (plan.encrypt_new && record.has_stream)
        {
            return Err(mismatch(&format!(
                "the encryption of {}",
                expected.record.name
            )));
        }
        if !same_record(record, &expected.record)
            || (record.has_stream
                && (!record.has_crc || expected.crc.is_some_and(|crc| crc != record.crc as u32)))
        {
            return Err(mismatch(&format!("the record of {}", expected.record.name)));
        }
    }
    let mut file = staging.open_file()?;
    let mut buffer = vec![0; 64 * 1024];
    for (&block, raw) in &written.raw {
        cancel.check()?;
        let (Some(layout), Some(coded), Some(original)) = (
            staged.blocks.get(block),
            staged.archive.blocks.get(block),
            source.archive.blocks.get(raw.source),
        ) else {
            return Err(mismatch("a copied block"));
        };
        if coded.coders != original.coders || layout.packed_size != raw.size {
            return Err(mismatch("the coders or size of a copied block"));
        }
        file.seek(SeekFrom::Start(layout.start))?;
        let mut left = layout.packed_size;
        let mut crc = Hasher::new();
        while left > 0 {
            cancel.check()?;
            let wanted = buffer
                .len()
                .min(usize::try_from(left).unwrap_or(usize::MAX));
            let read = file.read(&mut buffer[..wanted])?;
            if read == 0 {
                return Err(mismatch("a copied block is cut short"));
            }
            crc.update(&buffer[..read]);
            budget.meter().add(read as u64);
            left -= read as u64;
            count.bytes(read);
        }
        if crc.finalize() != raw.crc {
            return Err(mismatch("the packed bytes of a copied block"));
        }
    }
    let mut stream = staged.stream_for(
        Binding::Stage(staging),
        &StreamLimits {
            decoder_memory: budget.memory(),
            ..StreamLimits::user_started()
        },
        Some(budget.meter().clone()),
        cancel,
    )?;
    for (index, record) in staged.archive.files.iter().enumerate() {
        cancel.check()?;
        let coded = staged.archive.stream_map.file_block_index[index]
            .is_some_and(|block| written.coded.contains(&block));
        if record.has_stream && coded {
            let mut before = 0;
            let output = stream.copy_entry(index as EntryId, &mut io::sink(), &mut |at| {
                count.bytes(usize::try_from(at.total_bytes_written - before).unwrap_or(0));
                before = at.total_bytes_written;
            })?;
            if !output.crc32_verified || output.bytes_written != record.size {
                return Err(mismatch(&format!("the data of {}", record.name)));
            }
        }
        count.entries(1);
    }
    stream.finish()?;
    Ok(())
}

/// Whether `written` has the fields of `expected` that the header records.
/// The CRC is checked apart.
fn same_record(written: &SevenZipEntry, expected: &SevenZipEntry) -> bool {
    written.name == expected.name
        && written.has_stream == expected.has_stream
        && written.is_directory == expected.is_directory
        && written.is_anti_item == expected.is_anti_item
        && written.size == expected.size
        && written.has_creation_date == expected.has_creation_date
        && (!expected.has_creation_date || written.creation_date == expected.creation_date)
        && written.has_access_date == expected.has_access_date
        && (!expected.has_access_date || written.access_date == expected.access_date)
        && written.has_last_modified_date == expected.has_last_modified_date
        && (!expected.has_last_modified_date
            || written.last_modified_date == expected.last_modified_date)
        && written.has_windows_attributes == expected.has_windows_attributes
        && (!expected.has_windows_attributes
            || written.windows_attributes == expected.windows_attributes)
}

fn mismatch(what: &str) -> ArchiveError {
    ArchiveError::InvalidArchive(format!("the staged 7z failed verification ({what})"))
}
