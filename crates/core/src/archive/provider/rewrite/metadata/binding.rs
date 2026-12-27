//! An opaque, local binding for approving a non-writing rewrite preview.

use std::fs::File;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;

use super::super::super::super::{ArchiveEdits, FilenamePolicy, RewriteMetadataPreview};
use super::super::super::SourceStamp;
use super::super::ExistingTarget;
use super::{ArchiveError, DestinationParent, FileReview, StagedInput};
use sha2::{Digest, Sha256};

/// Everything a preview's approval is bound to.
pub(in crate::archive) struct ReviewBinding<'a> {
    /// The format's short name, part of the binding's version tag.
    pub(in crate::archive) format: &'static str,
    /// The source's path, open handle and stamp.
    pub(in crate::archive) source: (&'a Path, &'a File, &'a SourceStamp),
    pub(in crate::archive) target: &'a DestinationParent,
    pub(in crate::archive) existing: Option<&'a ExistingTarget>,
    pub(in crate::archive) file: &'a FileReview,
    pub(in crate::archive) report: &'a RewriteMetadataPreview,
    pub(in crate::archive) policy: &'a FilenamePolicy,
    pub(in crate::archive) edits: ArchiveEdits<'a>,
}

/// The review ID of a preview, or `None` when a part of it has no stable
/// identity on this platform. `check` is called between items so a long edit
/// list honors cancellation and the time limit.
pub(in crate::archive) fn review_id(
    binding: ReviewBinding<'_>,
    check: &dyn Fn() -> Result<(), ArchiveError>,
) -> Result<Option<String>, ArchiveError> {
    let ReviewBinding {
        format,
        source: (source_path, source_file, source_stamp),
        target,
        existing,
        file,
        report,
        policy,
        edits,
    } = binding;
    let parent = target.parent.try_clone()?.into_std_file();
    let (Some(parent_id), Some(source_id)) = (file_identity(&parent), file_identity(source_file))
    else {
        return Ok(None);
    };
    let mut binding = Sha256::new();
    binding.update(format!("arcforge-{format}-rewrite-v1\n").as_bytes());
    add(
        &mut binding,
        &(
            source_path.as_os_str().as_encoded_bytes(),
            source_id,
            source_stamp.len,
            timestamp(source_stamp.modified),
            &file.source,
            target.path.as_os_str().as_encoded_bytes(),
            parent_id,
        ),
    )?;
    if let Some((existing, stamp)) = existing.zip(file.existing.as_ref()) {
        let Some(identity) = file_identity(existing.identity.as_file()) else {
            return Ok(None);
        };
        add(
            &mut binding,
            &Some((
                identity,
                existing.stamp.len,
                timestamp(existing.stamp.modified),
                stamp,
            )),
        )?;
    } else {
        add(&mut binding, &Option::<()>::None)?;
    }
    add(&mut binding, report)?;
    add(&mut binding, policy)?;

    add(
        &mut binding,
        &(
            edits.removed,
            edits.archive_comment,
            &edits.files.cleanup_proofs,
        ),
    )?;
    add(&mut binding, &edits.renamed.len())?;
    for (entry, name) in edits.renamed {
        check()?;
        add(&mut binding, &(entry, &**name))?;
    }
    add(&mut binding, &edits.utf8.len())?;
    for (entry, conversion) in edits.utf8 {
        check()?;
        let choice = conversion.choice();
        add(
            &mut binding,
            &(
                entry,
                conversion.name(),
                conversion.comment(),
                choice.encoding,
                choice.recovery,
            ),
        )?;
    }
    add(&mut binding, &edits.new_folders.len())?;
    for name in edits.new_folders {
        check()?;
        add(&mut binding, &**name)?;
    }
    let files = edits.files;
    if files
        .added
        .values()
        .chain(files.replaced.values())
        .any(|input| !input.directory && input.stamp.change_time.is_none())
    {
        return Ok(None);
    }
    add(&mut binding, &files.copied.len())?;
    for (name, entry) in &files.copied {
        check()?;
        add(&mut binding, &(&**name, entry))?;
    }
    add(&mut binding, &files.added.len())?;
    for (name, input) in &files.added {
        check()?;
        add(&mut binding, &(&**name, disk_input(input)))?;
    }
    add(&mut binding, &files.replaced.len())?;
    for (entry, input) in &files.replaced {
        check()?;
        add(&mut binding, &(entry, disk_input(input)))?;
    }
    Ok(Some(format!("{:x}", binding.finalize())))
}

fn disk_input(input: &StagedInput) -> impl Serialize + '_ {
    let time = input.zip_time();
    (
        input.source.as_os_str().as_encoded_bytes(),
        input.stamp.review_identity(),
        input.stamp.review_change_time(),
        timestamp(input.modified),
        input.size,
        input.directory,
        input.zip_metadata(),
        time.dos_date,
        time.dos_time,
    )
}

fn timestamp(time: Option<SystemTime>) -> Option<(bool, u64, u32)> {
    time.map(|time| match time.duration_since(UNIX_EPOCH) {
        Ok(value) => (true, value.as_secs(), value.subsec_nanos()),
        Err(error) => (
            false,
            error.duration().as_secs(),
            error.duration().subsec_nanos(),
        ),
    })
}

fn file_identity(file: &File) -> Option<(u64, [u8; 16])> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let metadata = file.metadata().ok()?;
        // Another process may get another number for the same file.
        let number = if crate::archive::stamp::makes_up_identities(metadata.dev()) {
            0
        } else {
            metadata.ino()
        };
        Some((metadata.dev(), u128::from(number).to_le_bytes()))
    }
    #[cfg(windows)]
    {
        arcforge_platform_fs::input_file_identity(file)
            .ok()
            .map(|identity| identity.parts())
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = file;
        None
    }
}

fn add(binding: &mut Sha256, value: &(impl Serialize + ?Sized)) -> Result<(), ArchiveError> {
    serde_json::to_writer(&mut *binding, value)
        .map_err(|error| ArchiveError::Io(error.to_string()))?;
    // JSON escapes embedded newlines, so this boundary cannot occur inside an item.
    binding.update(b"\n");
    Ok(())
}
