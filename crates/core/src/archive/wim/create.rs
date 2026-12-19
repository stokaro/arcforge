//! Create a WIM with one image from files and folders on disk.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;

use same_file::Handle;

use super::super::destination::DestinationParent;
use super::super::extraction::portable_collision_key;
use super::super::provider::{
    SourceStamp, StagingZip, check_zip_destination, copy_verified, verify_directory,
};
use super::super::registry::{ArchiveProvider, snapshot_id};
use super::super::source::{FileKey, open_for_reading};
use super::super::write_budget::{WriteBudget, check_entries};
use super::super::{
    ArchiveCapabilities, ArchiveError, ArchiveSnapshot, CancellationToken, CreatePhase,
    CreateProgress, CreateReport, CreatedArchive, FilenamePolicy, InputAction, NewArchiveInputs,
    StagedInput, StreamLimits,
};
use super::blobs::{NO_HASH, Record, Sha1Hash};
use super::codec::Codec;
use super::header::{self, Header, Resource};
use super::options::{WimCompression, WimWriteOptions};
use super::tree::{Tree, Written, filetime, stored_name};
use super::write::{Content, Output, mismatch, new_guid};
use super::write_policy::WIM_CREATE_POLICY;
use super::{WimProvider, xml};

/// The chunk size of new files, the one every reader of WIM knows.
const CHUNK: u32 = 32 * 1024;

/// The new image before anything is written.
struct Plan<'a> {
    tree: Tree,
    /// The files with their item in the tree.
    files: Vec<(usize, &'a StagedInput)>,
    folders: Vec<&'a StagedInput>,
    bytes: u64,
}

impl<'a> Plan<'a> {
    fn new(
        inputs: &'a NewArchiveInputs,
        skip_problems: bool,
        limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Result<Self, ArchiveError> {
        cancel.check()?;
        if !skip_problems
            && let Some(problem) = inputs.preview().problems().next()
            && let InputAction::Skip { reason } = &problem.action
        {
            return Err(ArchiveError::InputUnavailable {
                path: problem.path.clone(),
                reason: reason.to_string(),
            });
        }
        check_entries(
            limits,
            "WIM creation",
            inputs.staged().map(|(_, input)| input.size),
        )?;
        let now = filetime(SystemTime::now());
        let mut plan = Self {
            tree: Tree::empty(now),
            files: Vec::new(),
            folders: Vec::new(),
            bytes: 0,
        };
        // Folders by their path without a slash, and every name in them as
        // Windows compares names.
        let mut folders: HashMap<String, usize> = HashMap::from([(String::new(), 0)]);
        let mut taken: HashSet<String> = HashSet::new();
        for (path, input) in inputs.staged() {
            cancel.check()?;
            let path = path.strip_suffix('/').unwrap_or(path);
            let written = Written {
                hash: NO_HASH,
                time: input.modified.map_or(now, filetime),
            };
            if input.directory {
                plan.folders.push(input);
                if let Some(&folder) = folders.get(path) {
                    // An earlier file made it without its own time.
                    plan.tree.items[folder].written = Some(written);
                    continue;
                }
            }
            let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
            let mut folder = 0;
            let mut at = 0;
            for part in parent.split('/').filter(|part| !part.is_empty()) {
                at += part.len() + usize::from(at > 0);
                folder = match folders.get(&parent[..at]) {
                    Some(&folder) => folder,
                    None => {
                        let made = plan.tree.add(
                            folder,
                            stored_name(part)?,
                            true,
                            Written {
                                hash: NO_HASH,
                                time: now,
                            },
                        );
                        take(&mut taken, &parent[..at])?;
                        folders.insert(parent[..at].to_owned(), made);
                        made
                    }
                };
            }
            take(&mut taken, path)?;
            let item = plan
                .tree
                .add(folder, stored_name(name)?, input.directory, written);
            if input.directory {
                folders.insert(path.to_owned(), item);
            } else {
                plan.bytes = plan.bytes.saturating_add(input.size);
                plan.files.push((item, input));
            }
        }
        plan.tree.sort(0..plan.tree.items.len());
        Ok(plan)
    }
}

fn take(taken: &mut HashSet<String>, path: &str) -> Result<(), ArchiveError> {
    if taken.insert(portable_collision_key(path)) {
        Ok(())
    } else {
        Err(ArchiveError::Unsupported(format!(
            "“{path}” and another name differ only in case, which one folder of Windows cannot have"
        )))
    }
}

pub(in crate::archive) fn check_creation(
    inputs: &NewArchiveInputs,
    skip_problems: bool,
    limits: &StreamLimits,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    Plan::new(inputs, skip_problems, limits, cancel).map(drop)
}

pub(in crate::archive) fn new_destination(
    destination: &Path,
) -> Result<DestinationParent, ArchiveError> {
    let target = DestinationParent::open_file(
        destination,
        "choose a WIM filename under an existing parent",
    )?;
    check_zip_destination(&target)?;
    Ok(target)
}

pub(in crate::archive) fn create_image(
    inputs: &NewArchiveInputs,
    destination: &Path,
    options: &WimWriteOptions,
    skip_problems: bool,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreatedArchive, ArchiveError> {
    let budget = WriteBudget::new("WIM creation", limits);
    budget.run(cancel, |cancel| {
        let plan = Plan::new(inputs, skip_problems, limits, cancel)?;
        write_image(
            inputs,
            plan,
            destination,
            options,
            &budget,
            cancel,
            progress,
        )
    })
}

/// The header of a new file with one image.
fn new_header(compression: WimCompression) -> Result<Header, ArchiveError> {
    let (codec, flags) = match compression {
        WimCompression::Stored => (Codec::Stored, 0),
        WimCompression::Xpress => (Codec::Xpress, header::FLAG_XPRESS),
        WimCompression::Lzx => (Codec::Lzx, header::FLAG_LZX),
    };
    Ok(Header {
        version: header::VERSION,
        flags: if flags == 0 {
            0
        } else {
            flags | header::FLAG_COMPRESSED
        },
        codec,
        chunk: CHUNK,
        guid: new_guid()?,
        part: 1,
        parts: 1,
        images: 1,
        blobs: Resource::default(),
        xml: Resource::default(),
        boot: Resource::default(),
        boot_index: 0,
        integrity: Resource::default(),
        raw: [0; header::HEADER_BYTES as usize],
    })
}

/// The data written so far, by its SHA-1.
#[derive(Default)]
struct Stored {
    records: Vec<Record>,
    by_hash: HashMap<Sha1Hash, (usize, [u8; 32])>,
}

impl Stored {
    /// Keep the resource just written, or drop it from the end of `output`
    /// when the same data is there already.
    fn keep(
        &mut self,
        output: &mut Output,
        (resource, content): (Resource, Content),
    ) -> Result<(), ArchiveError> {
        match self.by_hash.get(&content.sha1) {
            Some(&(record, sha256)) => {
                if sha256 != content.sha256 {
                    return Err(ArchiveError::Unsupported(
                        "two of the files have different data with the same SHA-1, and a WIM can hold only one of them".into(),
                    ));
                }
                self.records[record].references += 1;
                output.rewind(resource.offset)?;
            }
            None => {
                self.by_hash
                    .insert(content.sha1, (self.records.len(), content.sha256));
                self.records.push(Record {
                    resource,
                    part: 1,
                    references: 1,
                    hash: content.sha1,
                });
            }
        }
        Ok(())
    }

    fn size(&self, hash: &Sha1Hash) -> u64 {
        self.by_hash
            .get(hash)
            .map_or(0, |(record, _)| self.records[*record].resource.original)
    }
}

fn write_image(
    inputs: &NewArchiveInputs,
    plan: Plan<'_>,
    destination: &Path,
    options: &WimWriteOptions,
    budget: &WriteBudget,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreatedArchive, ArchiveError> {
    let Plan {
        mut tree,
        files,
        folders,
        bytes,
    } = plan;
    let target = new_destination(destination)?;
    for folder in &folders {
        cancel.check()?;
        verify_directory(folder)?;
    }
    let stage = StagingZip::new(&target)?;
    let header = new_header(options.compression)?;
    let mut output = Output::new(stage.create_file()?.into_std(), header.codec, header.chunk)?;
    let mut sample = CreateProgress {
        phase: CreatePhase::Writing,
        entries_done: 0,
        entries_total: files.len() as u64,
        bytes_done: 0,
        bytes_total: bytes,
    };
    progress(sample);
    let mut stored = Stored::default();
    let mut contents: HashMap<usize, (u64, [u8; 32])> = HashMap::with_capacity(files.len());
    for &(item, input) in &files {
        let before = sample.bytes_done;
        let mut sha256 = None;
        if input.size == 0 {
            // Still empty, and still the file staged.
            copy_verified(input, cancel, |_| Ok(()))?;
        } else {
            let written = output.resource(input.size, 0, &mut |feed| {
                let mut at = 0;
                copy_verified(input, cancel, |data| {
                    feed(data)?;
                    at += data.len() as u64;
                    // Data that does not compress is read a second time.
                    sample.bytes_done = sample.bytes_done.max(before + at);
                    progress(sample);
                    Ok(())
                })
                .map(drop)
            })?;
            stored.keep(&mut output, written)?;
            sha256 = Some(written.1.sha256);
            if let Some(entry) = &mut tree.items[item].written {
                entry.hash = written.1.sha1;
            }
        }
        if let Some(sha256) = sha256 {
            contents.insert(item, (input.size, sha256));
        }
        sample.entries_done += 1;
        progress(sample);
    }
    let metadata = tree.metadata(None)?;
    let (resource, content) =
        output.resource(metadata.len() as u64, Resource::METADATA, &mut |feed| {
            Ok(feed(&metadata)?)
        })?;
    let mut records = vec![Record {
        resource,
        part: 1,
        references: 1,
        hash: content.sha1,
    }];
    records.extend_from_slice(&stored.records);
    let totals = tree.totals(None, &|hash| stored.size(hash));
    let name = Path::new(&target.leaf)
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (file, header) = output.finish(
        header,
        &records,
        |total| {
            Ok(xml::new_document(
                &name,
                &totals,
                filetime(SystemTime::now()),
                total,
            ))
        },
        true,
        &mut || stage.open_file(),
        &mut |_| cancel.check(),
    )?;
    crate::durable::sync_all(&file)?;
    let length = file.metadata()?.len();
    let identity = Handle::from_file(file)?;
    #[cfg(windows)]
    let identity = stage.seal_for_review(identity)?;
    let staged = stage.open_file()?;
    if Handle::from_file(staged.try_clone()?)? != identity {
        return Err(ArchiveError::DestinationChanged);
    }
    let stamp = SourceStamp::of(&staged)?;
    let policy = FilenamePolicy::default();
    let (contents_read, revision, mut session) =
        super::open_written(&stage.path(), staged, budget, cancel)?;

    sample.phase = CreatePhase::Verifying;
    sample.entries_done = 0;
    sample.bytes_done = 0;
    progress(sample);
    let found = &session.set.first().header;
    let expected = Header {
        raw: found.raw,
        ..header
    };
    if *found != expected {
        return Err(mismatch("header"));
    }
    if session.damage.is_some() || !contents_read.warnings.is_empty() {
        return Err(mismatch("tables"));
    }
    let images = &session.listing.images;
    let [image] = &images[..] else {
        return Err(mismatch("images"));
    };
    let Ok(read) = &image.metadata else {
        return Err(mismatch("metadata"));
    };
    let items = tree.check(None, read)?;
    let mut checked = HashSet::with_capacity(stored.records.len());
    for (item, entry) in items {
        let Some(&(size, sha256)) = contents.get(&item) else {
            continue;
        };
        let hash = read.entries[entry].hash;
        if checked.insert(hash) {
            session.verify_data(&hash, size, &sha256, budget, cancel)?;
        }
        sample.entries_done += 1;
        sample.bytes_done += size;
        progress(sample);
    }
    let id = snapshot_id()?;
    sample.phase = CreatePhase::Publishing;
    progress(sample);
    cancel.check()?;
    budget.check()?;
    stage.verify_file(&identity, &stamp)?;
    let published = stage.publish(&identity)?;
    let mut warnings = Vec::new();
    let rebound = (|| -> Result<_, ArchiveError> {
        target.verify_parent()?;
        let file = open_for_reading(&target.path, false)?;
        if FileKey::of(&file)? != published.key
            || file.metadata()?.len() != length
            || SourceStamp::of(&file)?.modified() != stamp.modified()
        {
            return Err(ArchiveError::DestinationChanged);
        }
        session.rebind(&target.path, file, budget)
    })();
    drop(published);
    drop(identity);
    drop(stage);
    if let Err(error) = rebound.and_then(|host| host.refresh_published_stamp()) {
        warnings.push(format!(
            "The new image was published, but could not be reopened: {error}"
        ));
    }
    #[cfg(test)]
    super::super::provider::pause_after_publication_stamp();
    warnings.extend(target.sync_parent().err().map(|error| {
        format!("The new image was published, but flushing its folder entry failed: {error}")
    }));
    let descriptor = WimProvider.descriptor();
    let capabilities = ArchiveCapabilities::new(&descriptor, descriptor.variants[0].clone());
    let snapshot = ArchiveSnapshot::from_parts(
        id,
        target.path.clone(),
        revision,
        contents_read,
        policy,
        capabilities,
        Arc::new(session),
    );
    Ok(CreatedArchive {
        report: CreateReport {
            destination: target.path.to_string_lossy().into_owned(),
            format: "wim".into(),
            files: files.len(),
            links: 0,
            folders: folders.len(),
            skipped: inputs.preview().summary().skipped,
            bytes_written: length,
            post_commit_warnings: warnings,
            volumes: Vec::new(),
            recovery_volumes: Vec::new(),
            self_extracting: None,
        },
        snapshot,
        metadata_policy: WIM_CREATE_POLICY,
    })
}
