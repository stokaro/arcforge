//! Save edits to a WIM: deletions, renames, new folders, and files added or
//! replaced from disk, in one image or several.
//!
//! The new file is written from the source's resources in their order. Data a
//! kept file uses is copied as it is stored, and so is the metadata of every
//! image the edit does not touch, so those images stay equal byte for byte.
//! An edited image gets a new metadata resource, made from the bytes of the
//! old one: attributes, security descriptors, alternate data streams and what
//! else ArcForge does not change stays. Data that loses its last user in the
//! edit is left out; data any image still uses stays, shared as before. New
//! data is compressed with the file's own method.
//!
//! Before publication the new file is opened and compared with the plan, and
//! every copied resource must read as its source did. The stage is then
//! published as a 7z save publishes. A split, solid or LZMS file is not
//! edited.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::File;
use std::path::Path;
use std::sync::{Arc, PoisonError};
use std::time::SystemTime;

use same_file::Handle;
use sha2::{Digest, Sha256};

use super::super::destination::DestinationParent;
use super::super::provider::{
    ExistingTarget, FileReview, ReviewBinding, RewriteFileStamp, SourceStamp, StagingZip,
    carry_file_metadata, copy_verified, review_id, verify_directory, verify_reviewed_stage,
};
use super::super::registry::{ArchiveProvider, WrittenArchive};
use super::super::source::{FileKey, open_for_reading};
use super::super::write_budget::{WriteBudget, bounds_entries, check_entries};
use super::super::{
    ArchiveCapabilities, ArchiveCapability, ArchiveEdits, ArchiveError, CancellationToken,
    EditReport, EntryId, EntryKind, FilenamePolicy, Publication, ReviewRewrite,
    RewriteMetadataPreview, StagedInput, StreamLimits, WorkPhase, WorkProgressSink,
};
use super::WimProvider;
use super::blobs::{self, NO_HASH, Record, Sha1Hash};
use super::codec::Codec;
use super::header::{FLAG_READ_ONLY, FLAG_WRITE_IN_PROGRESS, Header, Resource};
use super::listing::{Image, component};
use super::metadata::{Dentry, Metadata};
use super::resource::Decoding;
use super::session::WimSession;
use super::tree::{Base, Origin, Tree, Written, filetime, stored_name};
use super::write::{Content, Output, mismatch};
use super::write_policy::WIM_REWRITE_POLICY;

/// The capabilities a save needs, which a reason to keep the file from
/// saving turns off.
pub(super) const EDITING: [ArchiveCapability; 6] = [
    ArchiveCapability::Delete,
    ArchiveCapability::Rename,
    ArchiveCapability::NewFolder,
    ArchiveCapability::AddFiles,
    ArchiveCapability::SaveCopy,
    ArchiveCapability::ReplaceArchive,
];

impl WimSession {
    /// Why this file cannot be edited, or `None`.
    pub(super) fn edit_blocker(&self) -> Option<String> {
        let header = &self.set.first().header;
        if self.set.total > 1 {
            return Some("it is split into several files, and ArcForge writes a WIM as one".into());
        }
        if !self.set.solids.is_empty() {
            return Some(
                "its data is solid, as in an ESD file: the files share chunks that would have to be compressed again".into(),
            );
        }
        if header.codec == Codec::Lzms {
            return Some("ArcForge reads LZMS and does not write it".into());
        }
        if header.has(FLAG_READ_ONLY) {
            return Some("the file is marked read-only".into());
        }
        if header.has(FLAG_WRITE_IN_PROGRESS) {
            return Some("the program that wrote it did not finish".into());
        }
        if self.damage.is_some() {
            return Some("part of it cannot be read, and a save could not keep that part".into());
        }
        if !self.whole_file {
            return Some("it is part of another file".into());
        }
        if self.listing.images.is_empty() {
            return Some(
                "it holds no image, and ArcForge edits the files of an image without adding images"
                    .into(),
            );
        }
        let described = |number| self.xml.can_update(number);
        (!self
            .listing
            .images
            .iter()
            .all(|image| described(image.number)))
        .then(|| "its XML does not describe every image, and a save has to update that".into())
    }

    fn check_editable(&self) -> Result<(), ArchiveError> {
        match self.edit_blocker() {
            Some(reason) => Err(ArchiveError::Unsupported(format!(
                "this WIM cannot be edited: {reason}"
            ))),
            None => Ok(()),
        }
    }

    /// The source file, checked to be the one the session read.
    fn source_file(&self) -> Result<File, ArchiveError> {
        self.check_unchanged()?;
        let file = open_for_reading(&self.path, true)?;
        let known = FileKey::of(&self.file.lock().unwrap_or_else(PoisonError::into_inner))?;
        if FileKey::of(&file)? != known || file.metadata()?.len() != self.set.first().file.len() {
            return Err(ArchiveError::SourceChanged);
        }
        Ok(file)
    }

    fn image_tree(&self, image: usize) -> Result<&Metadata, ArchiveError> {
        self.listing.images[image]
            .metadata
            .as_ref()
            .map_err(|problem| ArchiveError::InvalidArchive(problem.clone()))
    }
}

/// An entry's image and its place there, unless it stands for an image.
fn editable_node(session: &WimSession, id: EntryId) -> Result<(usize, usize), ArchiveError> {
    let node = session.listing.node(id)?;
    if node.dentry == 0 {
        return Err(ArchiveError::Unsupported(format!(
            "“{}” stands for an image of the WIM. ArcForge edits the files in an image, and does not rename or delete images.",
            session.listing.images[node.image as usize]
                .folder
                .as_deref()
                .unwrap_or_default()
                .trim_end_matches('/')
        )));
    }
    Ok((node.image as usize, node.dentry as usize))
}

/// The image a path in the list is in, and the path inside it.
fn image_of<'p>(session: &WimSession, path: &'p str) -> Result<(usize, &'p str), ArchiveError> {
    let images = &session.listing.images;
    if images.len() == 1 {
        return Ok((0, path));
    }
    images
        .iter()
        .enumerate()
        .find_map(|(index, image)| {
            let folder = image.folder.as_deref()?.trim_end_matches('/');
            let rest = path.strip_prefix(folder)?.strip_prefix('/')?;
            (!rest.is_empty()).then_some((index, rest))
        })
        .ok_or_else(|| {
            ArchiveError::Unsupported(format!(
                "“{path}” is in none of the images: each top-level folder of this WIM is an image, so choose a place inside one"
            ))
        })
}

/// Whether new entries can go into `folder`: in a file of several images, only
/// into an image.
pub(super) fn check_new_entries(session: &WimSession, folder: &str) -> Result<(), ArchiveError> {
    let images = &session.listing.images;
    let in_image = |image: &Image| {
        image
            .folder
            .as_deref()
            .and_then(|image| folder.strip_prefix(image.trim_end_matches('/')))
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    if images.len() == 1 || images.iter().any(in_image) {
        return Ok(());
    }
    Err(ArchiveError::Unsupported(
        "each top-level folder of this WIM is an image: choose a folder in one of them for the new items".into(),
    ))
}

pub(super) fn check_deletion(session: &WimSession, id: EntryId) -> Result<(), ArchiveError> {
    editable_node(session, id).map(drop)
}

pub(super) fn check_rename(
    session: &WimSession,
    id: EntryId,
    name: &str,
) -> Result<(), ArchiveError> {
    session.check_editable()?;
    let (image, _) = editable_node(session, id)?;
    let (target, path) = image_of(session, name.trim_end_matches('/'))?;
    if target != image {
        return Err(between_images(name));
    }
    let leaf = path.rsplit_once('/').map_or(path, |(_, leaf)| leaf);
    stored_name(leaf).map(drop)
}

fn between_images(name: &str) -> ArchiveError {
    ArchiveError::Unsupported(format!(
        "“{name}” is in another image: ArcForge does not move files between the images of a WIM. Extract the file and add it there."
    ))
}

/// The changes to one image.
struct Edit {
    tree: Tree,
    /// The files from disk with their item in the tree.
    files: Vec<(usize, StagedInput)>,
}

/// A checked save that has written nothing yet.
struct Plan {
    target: DestinationParent,
    existing: Option<ExistingTarget>,
    source: Handle,
    source_stamp: SourceStamp,
    edits: BTreeMap<usize, Edit>,
    folders: Vec<StagedInput>,
    removed_entries: usize,
    renamed_entries: usize,
    files_added: usize,
    files_replaced: usize,
    folders_created: usize,
}

/// The trees being edited, with the folders of each by path.
struct Editing<'s> {
    session: &'s WimSession,
    edits: BTreeMap<usize, Edit>,
    folders: BTreeMap<usize, HashMap<String, usize>>,
    /// The folders whose lists need sorting again.
    touched: BTreeSet<(usize, usize)>,
    now: u64,
}

impl Editing<'_> {
    fn edit(&mut self, image: usize) -> Result<&mut Edit, ArchiveError> {
        if !self.edits.contains_key(&image) {
            let tree = Tree::of(self.session.image_tree(image)?);
            self.edits.insert(
                image,
                Edit {
                    tree,
                    files: Vec::new(),
                },
            );
        }
        Ok(self.edits.get_mut(&image).expect("just added"))
    }

    /// Delete the entries in `gone` from an image and give those in `names`
    /// their new paths. Returns how many got another name or folder.
    fn place(
        &mut self,
        image: usize,
        names: &HashMap<usize, &str>,
        gone: &HashSet<usize>,
    ) -> Result<usize, ArchiveError> {
        let metadata = self.session.image_tree(image)?;
        let tree = &mut self.edits.get_mut(&image).expect("an edited image").tree;
        // The path every kept entry will have. What a folder holds goes with
        // it unless it has a path of its own.
        let mut paths: Vec<String> = vec![String::new(); tree.items.len()];
        let mut folders: HashMap<String, usize> = HashMap::new();
        for item in tree.walk() {
            let path = match names.get(&item) {
                Some(&path) => path.to_owned(),
                None if item == 0 => String::new(),
                None => join(
                    &paths[tree.items[item].parent],
                    &component(&tree.items[item].name).0,
                ),
            };
            if !gone.contains(&item) && tree.is_directory(item, Some(metadata)) {
                folders.entry(path.clone()).or_insert(item);
            }
            paths[item] = path;
        }
        let mut changed = 0;
        let mut moves: Vec<(usize, &str)> = Vec::new();
        for (&item, &path) in names {
            let (parent, leaf) = path.rsplit_once('/').unwrap_or(("", path));
            let old = tree.items[item].parent;
            let moved = gone.contains(&old) || paths[old] != parent;
            if moved {
                moves.push((item, parent));
            }
            let renamed = component(&tree.items[item].name).0 != leaf;
            if renamed {
                tree.items[item].name = stored_name(leaf)?;
                tree.items[item].renamed = true;
                self.touched.insert((image, old));
            }
            changed += usize::from(renamed || moved);
        }
        moves.sort_unstable();
        let out: HashSet<usize> = moves
            .iter()
            .map(|&(item, _)| item)
            .chain(gone.iter().copied())
            .collect();
        tree.detach(&out);
        for &item in gone {
            if let Some(&left) = tree.items[item].children.first() {
                return Err(ArchiveError::Unsupported(format!(
                    "“{}” cannot be deleted without “{}”, which is in it",
                    paths[item], paths[left]
                )));
            }
        }
        let mut orphans = Vec::new();
        for (item, parent) in moves {
            match folders.get(parent) {
                Some(&folder) => {
                    tree.attach(item, folder);
                    self.touched.insert((image, folder));
                }
                None => orphans.push((item, parent)),
            }
        }
        for (item, parent) in orphans {
            let folder = self.folder(image, parent)?;
            let tree = &mut self.edits.get_mut(&image).expect("an edited image").tree;
            tree.attach(item, folder);
            self.touched.insert((image, folder));
            self.folders.remove(&image);
        }
        let tree = &self.edits[&image].tree;
        let kept = tree.items.len() - gone.len();
        if tree.walk().len() != kept {
            return Err(ArchiveError::Unsupported(
                "a folder cannot be moved into itself".into(),
            ));
        }
        Ok(changed)
    }

    /// The folder at `path` of an image, made when nothing is there.
    fn folder(&mut self, image: usize, path: &str) -> Result<usize, ArchiveError> {
        let session = self.session;
        let metadata = session.image_tree(image)?;
        self.edit(image)?;
        let tree = &mut self.edits.get_mut(&image).expect("just added").tree;
        let folders = self.folders.entry(image).or_insert_with(|| {
            tree.walk()
                .into_iter()
                .filter(|&item| tree.is_directory(item, Some(metadata)))
                .map(|item| (tree.path(item), item))
                .collect()
        });
        let mut folder = 0;
        let mut at = 0;
        for part in path.split('/').filter(|part| !part.is_empty()) {
            at += part.len() + usize::from(at > 0);
            folder = match folders.get(&path[..at]) {
                Some(&folder) => folder,
                None => {
                    let made = tree.add(
                        folder,
                        stored_name(part)?,
                        true,
                        Written {
                            hash: NO_HASH,
                            time: self.now,
                        },
                    );
                    self.touched.insert((image, folder));
                    folders.insert(path[..at].to_owned(), made);
                    made
                }
            };
        }
        Ok(folder)
    }
}

fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    }
}

impl Plan {
    fn new(
        session: &WimSession,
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
            return Err(ArchiveError::Unsupported("a WIM has no comment".into()));
        }
        if files.password.is_some() {
            return Err(ArchiveError::Unsupported("a WIM has no password".into()));
        }
        if !utf8.is_empty() || !files.copied.is_empty() || !files.cleanup_proofs.is_empty() {
            return Err(ArchiveError::Unsupported(
                "ArcForge can delete, rename, add and replace files of a WIM and make folders; filename conversions and copies are not available".into(),
            ));
        }
        if edits.is_empty() {
            return Err(ArchiveError::Unsupported(
                "make at least one change to the WIM before saving".into(),
            ));
        }
        let mut editing = Editing {
            session,
            edits: BTreeMap::new(),
            folders: BTreeMap::new(),
            touched: BTreeSet::new(),
            now: filetime(SystemTime::now()),
        };
        let mut gone: BTreeMap<usize, HashSet<usize>> = BTreeMap::new();
        for &id in removed {
            let (image, entry) = editable_node(session, id)?;
            editing.edit(image)?;
            gone.entry(image).or_default().insert(entry);
        }
        let mut names: BTreeMap<usize, HashMap<usize, &str>> = BTreeMap::new();
        for (&id, name) in renamed {
            let (image, entry) = editable_node(session, id)?;
            if gone.get(&image).is_some_and(|gone| gone.contains(&entry)) {
                continue;
            }
            let (target, path) = image_of(session, name.trim_end_matches('/'))?;
            if target != image {
                return Err(between_images(name));
            }
            editing.edit(image)?;
            names.entry(image).or_default().insert(entry, path);
        }
        let mut renamed_entries = 0;
        let edited: Vec<usize> = editing.edits.keys().copied().collect();
        for image in edited {
            cancel.check()?;
            renamed_entries += editing.place(
                image,
                names.get(&image).unwrap_or(&HashMap::new()),
                gone.get(&image).unwrap_or(&HashSet::new()),
            )?;
        }

        let mut files_replaced = 0;
        for (&id, input) in &files.replaced {
            let (image, entry) = editable_node(session, id)?;
            let known = &session.image_tree(image)?.entries[entry];
            if gone.get(&image).is_some_and(|gone| gone.contains(&entry))
                || input.directory
                || known.is_directory()
                || known.reparse.is_some()
                || session.kinds.get(id as usize) != Some(&EntryKind::File)
            {
                return Err(ArchiveError::Unsupported(format!(
                    "“{}” cannot be replaced by a file",
                    String::from_utf16_lossy(&known.name)
                )));
            }
            let edit = editing.edit(image)?;
            edit.files.push((entry, input.clone()));
            files_replaced += 1;
        }
        let mut folders_created = 0;
        let mut folders = Vec::new();
        for folder in new_folders.iter() {
            let path = folder.trim_end_matches('/');
            let (image, path) = image_of(session, path)?;
            editing.folder(image, path)?;
            folders_created += 1;
        }
        let mut files_added = 0;
        for (path, input) in &files.added {
            cancel.check()?;
            let (image, path) = image_of(session, path.trim_end_matches('/'))?;
            let time = input.modified.map_or(editing.now, filetime);
            let written = Written {
                hash: NO_HASH,
                time,
            };
            if input.directory {
                let item = editing.folder(image, path)?;
                let item = &mut editing.edit(image)?.tree.items[item];
                if matches!(item.origin, Origin::New { .. }) {
                    item.written = Some(written);
                }
                folders.push(input.clone());
                continue;
            }
            let (parent, leaf) = path.rsplit_once('/').unwrap_or(("", path));
            let folder = editing.folder(image, parent)?;
            let name = stored_name(leaf)?;
            let edit = editing.edit(image)?;
            let item = edit.tree.add(folder, name, false, written);
            edit.files.push((item, input.clone()));
            editing.touched.insert((image, folder));
            files_added += 1;
        }
        let Editing {
            mut edits, touched, ..
        } = editing;
        for (image, folder) in touched {
            if let Some(edit) = edits.get_mut(&image) {
                edit.tree.sort([folder]);
                let names: HashSet<_> = edit.tree.items[folder]
                    .children
                    .iter()
                    .map(|&child| &edit.tree.items[child].name)
                    .collect();
                if names.len() != edit.tree.items[folder].children.len() {
                    return Err(ArchiveError::Unsupported(format!(
                        "two items of the folder “{}” would have the same name",
                        edit.tree.path(folder)
                    )));
                }
            }
        }

        let target = DestinationParent::open_file(
            destination,
            "choose a WIM filename under an existing parent",
        )?;
        let source = Handle::from_file(session.source_file()?)?;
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
        Ok(Self {
            target,
            existing,
            source,
            source_stamp,
            edits,
            folders,
            removed_entries: removed.len(),
            renamed_entries,
            files_added,
            files_replaced,
            folders_created,
        })
    }

    fn publication(&self, requested: Publication) -> Publication {
        match &self.existing {
            Some(existing) if existing.is_source() => Publication::ReplaceSource,
            _ => requested,
        }
    }

    /// The files whose data the save copies as it is stored.
    fn copied_files(&self, session: &WimSession) -> Result<usize, ArchiveError> {
        let copied = |entry: &Dentry| !entry.is_directory() && entry.data().is_some();
        let mut files = 0;
        for image in 0..session.listing.images.len() {
            let entries = &session.image_tree(image)?.entries;
            files += match self.edits.get(&image) {
                None => entries.iter().filter(|entry| copied(entry)).count(),
                Some(edit) => {
                    let new: HashSet<usize> = edit.files.iter().map(|(item, _)| *item).collect();
                    edit.tree
                        .walk()
                        .into_iter()
                        .filter(|item| {
                            !new.contains(item)
                                && matches!(edit.tree.items[*item].origin, Origin::Kept(entry)
                                    if copied(&entries[entry]))
                        })
                        .count()
                }
            };
        }
        Ok(files)
    }

    /// The sizes of the files the new file holds, for a script's limits.
    fn sizes(&self, session: &WimSession) -> Result<Vec<u64>, ArchiveError> {
        let size = |hash: Option<Sha1Hash>| {
            hash.and_then(|hash| session.set.find(&hash))
                .map_or(0, |index| session.set.blobs[index].size)
        };
        let mut sizes = Vec::new();
        for image in 0..session.listing.images.len() {
            let metadata = session.image_tree(image)?;
            let Some(edit) = self.edits.get(&image) else {
                sizes.extend(metadata.entries[1..].iter().map(|entry| size(entry.data())));
                continue;
            };
            let new: HashMap<usize, u64> = edit
                .files
                .iter()
                .map(|(item, input)| (*item, input.size))
                .collect();
            for item in edit.tree.walk().into_iter().skip(1) {
                sizes.push(match (new.get(&item), &edit.tree.items[item].origin) {
                    (Some(&size), _) => size,
                    (None, Origin::Kept(entry)) => size(metadata.entries[*entry].data()),
                    (None, Origin::New { .. }) => 0,
                });
            }
        }
        Ok(sizes)
    }

    fn review(
        &self,
        session: &WimSession,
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
            encryption: None,
            entries: Vec::new(),
            stream: None,
            change_warning: None,
            input_warnings: Vec::new(),
            file_metadata: file.metadata(),
        };
        report.review_id = review_id(
            ReviewBinding {
                format: "wim",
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
    session: &WimSession,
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

/// Run `hook` on this thread just before the next WIM save checks the source
/// for the last time and publishes its stage.
#[cfg(test)]
pub(in crate::archive) fn before_next_publish(hook: impl FnOnce() + 'static) {
    BEFORE_PUBLISH.with(|slot| *slot.borrow_mut() = Some(Box::new(hook)));
}

/// Save the edited file. It has no limit unless `limits` sets one.
#[expect(
    clippy::too_many_arguments,
    reason = "the session's save call, plus the session"
)]
pub(super) fn save(
    session: &WimSession,
    policy: &FilenamePolicy,
    edits: ArchiveEdits<'_>,
    destination: &Path,
    publication: Publication,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    review: Option<&ReviewRewrite<'_>>,
    progress: &WorkProgressSink,
) -> Result<WrittenArchive, ArchiveError> {
    let budget = WriteBudget::new("WIM save", limits);
    budget.run(cancel, |cancel| {
        let plan = Plan::new(session, edits, destination, publication, cancel)?;
        if bounds_entries(limits) {
            check_entries(limits, "WIM save", plan.sizes(session)?)?;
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
    session: &WimSession,
    mut plan: Plan,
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
    let total = plan.sizes(session)?.len() as u64;
    let copied_files = plan.copied_files(session)?;
    let mut images = std::mem::take(&mut plan.edits);

    let mut staging = StagingZip::new(&plan.target)?;
    let file = staging.create_file()?;
    if let Some(existing) = &plan.existing {
        existing.check_owner(&file.try_clone()?.into_std().metadata()?, &plan.target)?;
    }
    let staged_path = staging.path();
    let mut count = Count {
        progress,
        total,
        done: 0,
        bytes: 0,
    };
    count.report(WorkPhase::Writing);
    let written = write(
        session,
        &mut images,
        &plan.folders,
        file.try_clone()?.into_std(),
        &staging,
        budget,
        cancel,
        &mut count,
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
    let (contents, metadata_revision, mut opened) =
        super::open_written(&staged_path, staged, budget, cancel).map_err(|error| match error {
            ArchiveError::SourceChanged => ArchiveError::DestinationChanged,
            error => error,
        })?;
    count.report(WorkPhase::Checking);
    verify(session, &images, &written, &opened, budget, cancel)?;
    let mut new_policy = policy.clone();
    // Entry IDs follow the new file's order, and its names are Unicode.
    new_policy.entries.clear();
    let descriptor = WimProvider.descriptor();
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
        format!("the new WIM is published, but flushing its folder entry failed: {error}")
    }));
    let rebound = open_for_reading(&plan.target.path, false)
        .map_err(ArchiveError::from)
        .and_then(|file| {
            if Handle::from_file(file.try_clone()?)? != identity
                || file.metadata()?.len() != bytes_written
            {
                return Err(ArchiveError::DestinationChanged);
            }
            opened.rebind(&plan.target.path, file, budget)
        });
    // Stamp the file only once no handle opened through the stage's name is
    // open and that name is gone. Windows removes a name, which moves the
    // file's change time, only when the last handle opened through it
    // closes, so a stamp taken while `identity` was open found the file
    // changed once the save returned.
    drop(identity);
    drop(staging);
    if let Err(error) = rebound.and_then(|host| host.refresh_published_stamp()) {
        warnings.push(format!(
            "the new WIM is published, but could not be reopened: {error}"
        ));
    }
    #[cfg(test)]
    super::super::provider::pause_after_publication_stamp();
    Ok(WrittenArchive {
        report: EditReport {
            destination: plan.target.path.to_string_lossy().into_owned(),
            metadata_policy: Some(WIM_REWRITE_POLICY),
            publication: reported_publication,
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
            entries_retained: session.kinds.len() - plan.removed_entries,
            bytes_written,
            // The copied data was not decoded: Test does that.
            retained_crc32_verified: copied_files == 0,
            retained_copied: copied_files,
            retained_unverified: copied_files,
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

/// The entries and bytes written, for progress reports.
struct Count<'a> {
    progress: &'a WorkProgressSink,
    total: u64,
    done: u64,
    bytes: u64,
}

impl Count<'_> {
    fn report(&self, phase: WorkPhase) {
        self.progress.step(phase, self.done, self.total, self.bytes);
    }

    fn bytes(&mut self, count: u64) {
        let before = self.bytes;
        self.bytes += count;
        // About every MiB.
        if before >> 20 != self.bytes >> 20 {
            self.report(WorkPhase::Writing);
        }
    }
}

/// What the stage must read back as.
struct WrittenFile {
    header: Header,
    /// Every resource that was compressed or stored anew, with its content.
    new: Vec<(Sha1Hash, u64, [u8; 32])>,
}

/// The data the new file holds, by its SHA-1.
struct Store {
    records: Vec<Record>,
    by_hash: HashMap<Sha1Hash, usize>,
    /// The content of what was written anew.
    new: HashMap<Sha1Hash, [u8; 32]>,
}

/// Read the source and write the new file into `file`.
#[expect(
    clippy::too_many_arguments,
    reason = "the save plan with its stage, budget and progress"
)]
fn write(
    session: &WimSession,
    edits: &mut BTreeMap<usize, Edit>,
    folders: &[StagedInput],
    file: File,
    staging: &StagingZip<'_>,
    budget: &WriteBudget,
    cancel: &CancellationToken,
    count: &mut Count<'_>,
) -> Result<WrittenFile, ArchiveError> {
    let source = session.set.first();
    let reads = budget.meter().counter();
    let mut decoding = Decoding::new(Box::new(|_| cancel.check()));
    let table = session
        .set
        .table(&mut decoding, 0, source.header.blobs, u64::MAX)?;
    let old = blobs::parse(&table, source.file.name(), &|| cancel.check())?;
    if <[u8; 32]>::from(Sha256::digest(&table)) != source.table {
        return Err(ArchiveError::SourceChanged);
    }
    for folder in folders {
        verify_directory(folder)?;
    }

    // How often each piece of data is used, before the edit and after it,
    // without the files from disk.
    let mut before = HashMap::new();
    let mut after = HashMap::new();
    for image in 0..session.listing.images.len() {
        let metadata = session.image_tree(image)?;
        Tree::of(metadata).count(Some(metadata), &mut before);
        match edits.get(&image) {
            Some(edit) => {
                // A replaced file does not use its old data any more.
                let mut tree = edit.tree.clone();
                for (item, _) in &edit.files {
                    tree.items[*item].written = Some(Written {
                        hash: NO_HASH,
                        time: 0,
                    });
                }
                tree.count(Some(metadata), &mut after);
            }
            None => Tree::of(metadata).count(Some(metadata), &mut after),
        }
    }

    let edited: HashMap<usize, usize> = {
        // The records of the images' metadata, in order.
        let mut images = old
            .iter()
            .enumerate()
            .filter(|(_, record)| record.resource.is_metadata() && record.references > 0)
            .map(|(index, _)| index);
        (0..session.listing.images.len())
            .filter_map(|image| images.next().map(|record| (image, record)))
            .filter(|(image, _)| edits.contains_key(image))
            .map(|(image, record)| (record, image))
            .collect()
    };
    let mut output = Output::new(file, source.header.codec, source.header.chunk)?;
    let mut order: Vec<usize> = (0..old.len()).collect();
    order.sort_by_key(|&index| old[index].resource.offset);
    let mut moved: HashMap<(u64, u64), Resource> = HashMap::new();
    let mut resources: Vec<Option<Resource>> = vec![None; old.len()];
    for index in order {
        cancel.check()?;
        let record = &old[index];
        if edited.contains_key(&index) {
            continue;
        }
        if !record.resource.is_metadata()
            && before.contains_key(&record.hash)
            && !after.contains_key(&record.hash)
        {
            // The edit took its last user.
            continue;
        }
        let key = (record.resource.offset, record.resource.stored);
        let resource = match moved.get(&key) {
            Some(resource) => Resource {
                offset: resource.offset,
                ..record.resource
            },
            None => output.copy_stored(&source.file, record.resource, cancel, &mut |bytes| {
                reads.fetch_add(bytes, std::sync::atomic::Ordering::Relaxed);
                count.bytes(bytes);
            })?,
        };
        moved.insert(key, resource);
        resources[index] = Some(resource);
    }

    let mut store = Store {
        records: Vec::new(),
        by_hash: HashMap::new(),
        new: HashMap::new(),
    };
    // The place of each kept record in the new table, in the old order. An
    // edited image's metadata keeps its place: its resource comes later.
    let mut places: HashMap<usize, usize> = HashMap::new();
    for (index, record) in old.iter().enumerate() {
        let image = edited.get(&index);
        let Some(resource) = resources[index].or(image.map(|_| Resource::default())) else {
            continue;
        };
        if let Some(&image) = image {
            places.insert(image, store.records.len());
        } else if !record.resource.is_metadata() {
            store
                .by_hash
                .entry(record.hash)
                .or_insert(store.records.len());
        }
        store.records.push(Record {
            resource,
            ..*record
        });
    }
    let kept = store.records.len();

    let mut new = Vec::new();
    for edit in edits.values_mut() {
        for (item, input) in &edit.files {
            let time = input
                .modified
                .map_or_else(|| filetime(SystemTime::now()), filetime);
            let mut hash = NO_HASH;
            if input.size == 0 {
                // Still empty, and still the file staged.
                copy_verified(input, cancel, |_| Ok(()))?;
            } else {
                let start = count.bytes;
                let written = output.resource(input.size, 0, &mut |feed| {
                    let mut at = 0;
                    copy_verified(input, cancel, |data| {
                        feed(data)?;
                        at += data.len() as u64;
                        // Data that does not compress is read twice.
                        count.bytes((start + at).saturating_sub(count.bytes));
                        Ok(())
                    })
                    .map(drop)
                })?;
                hash = written.1.sha1;
                store.keep(session, &mut output, &mut decoding, written)?;
                new.push((hash, input.size, written.1.sha256));
            }
            edit.tree.items[*item].written = Some(Written { hash, time });
            count.done += 1;
            count.report(WorkPhase::Writing);
        }
    }

    let size_of = |store: &Store, hash: &Sha1Hash| {
        store
            .by_hash
            .get(hash)
            .map_or(0, |&record| store.records[record].size())
    };
    let mut header = source.header.clone();
    let mut totals = Vec::new();
    let mut uses = HashMap::new();
    for image in 0..session.listing.images.len() {
        cancel.check()?;
        let metadata = session.image_tree(image)?;
        let number = session.listing.images[image].number;
        let Some(edit) = edits.get(&image) else {
            Tree::of(metadata).count(Some(metadata), &mut uses);
            if header.boot_index == number
                && let Some(resource) = moved.get(&(header.boot.offset, header.boot.stored))
            {
                header.boot = Resource {
                    offset: resource.offset,
                    ..header.boot
                };
            }
            continue;
        };
        let bytes = session.set.image_metadata(&mut decoding, image, u64::MAX)?;
        let base = Base {
            metadata,
            bytes: &bytes,
        };
        let new_metadata = edit.tree.metadata(Some(&base))?;
        let (resource, content) =
            output.resource(new_metadata.len() as u64, Resource::METADATA, &mut |feed| {
                Ok(feed(&new_metadata)?)
            })?;
        let place = *places
            .get(&image)
            .ok_or_else(|| mismatch("an image without metadata"))?;
        store.records[place].resource = resource;
        store.records[place].hash = content.sha1;
        if header.boot_index == number {
            header.boot = resource;
        }
        edit.tree.count(Some(metadata), &mut uses);
        totals.push((
            number,
            edit.tree
                .totals(Some(metadata), &|hash| size_of(&store, hash)),
        ));
    }
    // A count the source got wrong keeps its error rather than the data of a
    // file being dropped by a program that trusts it.
    for (index, record) in store.records.iter_mut().enumerate() {
        if record.resource.is_metadata() {
            continue;
        }
        let used = uses.get(&record.hash).copied().unwrap_or(0);
        let earlier = before.get(&record.hash).copied().unwrap_or(0);
        let references = if index >= kept || earlier == u64::from(record.references) {
            used
        } else {
            (u64::from(record.references) + used)
                .saturating_sub(earlier)
                .max(used)
        };
        record.references = u32::try_from(references).unwrap_or(u32::MAX);
    }
    let now = filetime(SystemTime::now());
    let (file, header) = output.finish(
        header,
        &store.records,
        |total| session.xml.updated(&totals, now, total),
        !source.header.integrity.is_empty(),
        &mut || staging.open_file(),
        &mut |bytes| {
            reads.fetch_add(bytes, std::sync::atomic::Ordering::Relaxed);
            cancel.check()
        },
    )?;
    drop(file);
    Ok(WrittenFile { header, new })
}

impl Store {
    /// Keep the resource just written, or drop it from the end of `output`
    /// when the file has the same data already.
    fn keep(
        &mut self,
        session: &WimSession,
        output: &mut Output,
        decoding: &mut Decoding<'_>,
        (resource, content): (Resource, Content),
    ) -> Result<(), ArchiveError> {
        if !self.by_hash.contains_key(&content.sha1) {
            self.by_hash.insert(content.sha1, self.records.len());
            self.records.push(Record {
                resource,
                part: 1,
                references: 0,
                hash: content.sha1,
            });
            self.new.insert(content.sha1, content.sha256);
            return Ok(());
        }
        output.rewind(resource.offset)?;
        let known = match self.new.get(&content.sha1) {
            Some(known) => *known,
            None => {
                let blob = session
                    .set
                    .find(&content.sha1)
                    .map(|index| &session.set.blobs[index])
                    .ok_or(ArchiveError::SourceChanged)?;
                let mut sha256 = Sha256::new();
                session.set.copy(decoding, blob, &mut |_| {}, &mut |data| {
                    sha256.update(data);
                    Ok(())
                })?;
                sha256.finalize().into()
            }
        };
        if known == content.sha256 {
            Ok(())
        } else {
            Err(ArchiveError::Unsupported(
                "a file to add has the SHA-1 of other data in the WIM, which can hold only one of them".into(),
            ))
        }
    }
}

/// Compare the stage with the plan: its header, the images the edit left
/// alone, the tree of each edited one, and the content of all new data. The
/// bytes of every copied resource were compared as the file was finished.
fn verify(
    session: &WimSession,
    edits: &BTreeMap<usize, Edit>,
    written: &WrittenFile,
    opened: &WimSession,
    budget: &WriteBudget,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    let raw = opened.set.first().header.raw;
    let header = Header {
        raw,
        ..written.header.clone()
    };
    if opened.set.first().header != header {
        return Err(mismatch("header"));
    }
    if opened.damage.is_some() || opened.listing.images.len() != session.listing.images.len() {
        return Err(mismatch("tables"));
    }
    for (image, (old, new)) in session
        .listing
        .images
        .iter()
        .zip(&opened.listing.images)
        .enumerate()
    {
        cancel.check()?;
        let read = opened.image_tree(image)?;
        if (&old.name, old.number, &old.folder) != (&new.name, new.number, &new.folder) {
            return Err(mismatch("names of the images"));
        }
        match edits.get(&image) {
            Some(edit) => {
                edit.tree.check(Some(session.image_tree(image)?), read)?;
            }
            None => {
                let (old, new) = (&session.set.images[image].1, &opened.set.images[image].1);
                if old.hash != new.hash || old.resource.stored != new.resource.stored {
                    return Err(mismatch("an image that was not edited"));
                }
            }
        }
        for entry in &read.entries {
            for hash in entry.references() {
                // Data the source did not have either stays missing.
                if opened.set.find(&hash).is_none() && session.set.find(&hash).is_some() {
                    return Err(mismatch("data a file needs"));
                }
            }
        }
    }
    let mut checked = HashSet::new();
    for (hash, size, sha256) in &written.new {
        if checked.insert(*hash) {
            opened.verify_data(hash, *size, sha256, budget, cancel)?;
        }
    }
    Ok(())
}
