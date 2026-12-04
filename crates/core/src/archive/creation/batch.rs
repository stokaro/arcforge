//! Per-input ZIP creation over the same verified publication as a single ZIP.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::Serialize;

use crate::archive::destination::DestinationParent;
use crate::archive::extraction::portable_collision_key;
use crate::archive::inputs::plan_archive_roots;
use crate::archive::provider::{check_zip_destination, create_zip_at};
use crate::archive::zip_metadata::policy::CREATE_POLICY;
use crate::archive::{
    ArchiveError, CancellationToken, CreateOptions, CreateProgress, CreateReport, InputLimits,
    MetadataPolicy, NewArchiveInputs, PlanSummary, StreamLimits, check_creation_options,
};

#[derive(Debug, Serialize)]
pub struct PlannedZip {
    /// Generated relative filename. An entirely skipped input has no output.
    pub filename: Option<String>,
    pub inputs: NewArchiveInputs,
    pub summary: PlanSummary,
}

#[derive(Debug, Serialize)]
pub struct CreateBatchPlan {
    pub metadata_policy: MetadataPolicy,
    archives: Vec<PlannedZip>,
}

impl CreateBatchPlan {
    pub fn archives(&self) -> &[PlannedZip] {
        &self.archives
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CreateBatchProgress {
    /// ZIP being processed, starting at 1.
    pub archive: usize,
    pub total: usize,
    pub current: CreateProgress,
}

#[derive(Debug, Serialize)]
pub struct CreatedArchiveBatch {
    pub metadata_policy: MetadataPolicy,
    pub archives: Vec<CreateReport>,
    pub skipped: usize,
    /// Whether the selected folder still resolved to the same directory
    /// when the operation ended. Report paths describe publication time.
    pub destination_verified: bool,
}

/// Plan one archive for each selected root. Preserve duplicate basenames
/// with stable numbered outputs, keeping naturally available names first.
pub fn plan_create_batch(
    sources: &[PathBuf],
    limits: &InputLimits,
    cancel: &CancellationToken,
) -> Result<CreateBatchPlan, ArchiveError> {
    let plans = plan_archive_roots(sources, limits, cancel)?;
    let mut archives = Vec::with_capacity(plans.len());
    let mut reserved = BTreeSet::new();
    for inputs in plans {
        cancel.check()?;
        let summary = inputs.preview().summary();
        let filename = inputs.staged().next().map(|(name, _)| {
            let root = name.trim_end_matches('/');
            let name = format!(
                "{}.zip",
                &root[..root.floor_char_boundary(255 - ".zip".len())]
            );
            reserved.insert(portable_collision_key(&name));
            name
        });
        archives.push(PlannedZip {
            filename,
            inputs,
            summary,
        });
    }

    let mut used = BTreeSet::new();
    let mut next_by_prefix = BTreeMap::<String, usize>::new();
    // A fixed prefix width lets distinct long names that converge after
    // truncation share a numbering cursor, even across suffix digit widths.
    let suffix_bytes = " ()".len() + (archives.len() + 1).to_string().len();
    for archive in &mut archives {
        cancel.check()?;
        let Some(name) = &mut archive.filename else {
            continue;
        };
        if used.insert(portable_collision_key(name)) {
            continue;
        }
        let (root, _) = archive
            .inputs
            .staged()
            .next()
            .expect("planned ZIP has a root");
        let root = root.trim_end_matches('/');
        let prefix = &root[..root.floor_char_boundary(255 - ".zip".len() - suffix_bytes)];
        let next = next_by_prefix
            .entry(portable_collision_key(prefix))
            .or_insert(2);
        loop {
            cancel.check()?;
            let candidate = format!("{prefix} ({next}).zip");
            *next += 1;
            if reserved.insert(portable_collision_key(&candidate)) {
                *name = candidate;
                break;
            }
        }
    }
    Ok(CreateBatchPlan {
        metadata_policy: CREATE_POLICY,
        archives,
    })
}

/// Check the aggregate input limits and each ZIP's independent settings.
pub fn check_create_batch_options(
    plan: &CreateBatchPlan,
    options: &CreateOptions,
    limits: &StreamLimits,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    if options.format != crate::archive::CreateFormat::Zip {
        return Err(ArchiveError::Unsupported(
            "separate outputs are ZIPs; compress one file at a time into a stream".into(),
        ));
    }
    let mut entries = 0_u64;
    let mut bytes = 0_u64;
    for archive in plan.archives() {
        cancel.check()?;
        if archive.filename.is_some() || (!options.skip_problems && archive.summary.problems > 0) {
            check_creation_options(&archive.inputs, options, false, limits, cancel)?;
        }
        entries = entries.saturating_add(archive.summary.added as u64);
        bytes = bytes.saturating_add(archive.summary.bytes);
    }
    cancel.check()?;
    if entries == 0 {
        return Err(ArchiveError::Unsupported(
            "choose at least one eligible file or folder".into(),
        ));
    }
    if entries > limits.max_entries || bytes > limits.max_total_bytes {
        return Err(ArchiveError::LimitExceeded(
            "batch ZIP entries or total input size".into(),
        ));
    }
    Ok(())
}

pub fn check_create_batch(
    plan: &CreateBatchPlan,
    directory: &Path,
    options: &CreateOptions,
    limits: &StreamLimits,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    check_batch_destination(plan, directory, options, limits, cancel).map(|_| ())
}

fn check_batch_destination(
    plan: &CreateBatchPlan,
    directory: &Path,
    options: &CreateOptions,
    limits: &StreamLimits,
    cancel: &CancellationToken,
) -> Result<DestinationParent, ArchiveError> {
    check_create_batch_options(plan, options, limits, cancel)?;
    if directory.as_os_str().is_empty() {
        return Err(ArchiveError::InvalidDestination(
            "choose an existing folder for the ZIP outputs".into(),
        ));
    }
    let mut names = plan
        .archives()
        .iter()
        .filter_map(|archive| archive.filename.as_deref());
    let first = names.next().expect("checked that there are outputs");
    let target = DestinationParent::open_file(
        &directory.join(first),
        "choose an existing folder for the ZIP outputs",
    )?;
    check_zip_destination(&target)?;
    for name in names {
        cancel.check()?;
        check_zip_destination(&target.sibling(name)?)?;
    }
    Ok(target)
}

/// Check every output before writing, then verify and publish each ZIP as
/// its own exclusive transaction. An interruption returns the exact paths
/// already saved. Read limits and the deadline are shared by the batch.
pub fn create_archive_batch(
    plan: &CreateBatchPlan,
    directory: &Path,
    options: &CreateOptions,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateBatchProgress),
) -> Result<CreatedArchiveBatch, ArchiveError> {
    let started = Instant::now();
    let target = check_batch_destination(plan, directory, options, limits, cancel)?;
    let total = plan
        .archives()
        .iter()
        .filter(|archive| archive.filename.is_some())
        .count();
    let skipped = plan
        .archives()
        .iter()
        .map(|archive| archive.summary.skipped)
        .sum();
    let mut reports = Vec::<CreateReport>::with_capacity(total);
    let mut remaining = limits.clone();
    for (archive, (name, inputs)) in plan
        .archives()
        .iter()
        .filter_map(|planned| Some((planned.filename.as_deref()?, &planned.inputs)))
        .enumerate()
    {
        let result = target.sibling(name).and_then(|output| {
            create_zip_at(
                inputs,
                &output,
                options,
                &remaining,
                started,
                cancel,
                &mut |current| {
                    progress(CreateBatchProgress {
                        archive: archive + 1,
                        total,
                        current,
                    });
                },
            )
        });
        match result {
            Ok((created, bytes_read)) => {
                remaining.max_read_bytes -= bytes_read;
                reports.push(created.report);
            }
            Err(cause) if reports.is_empty() => return Err(cause),
            Err(cause) => {
                return Err(ArchiveError::CreateBatchIncomplete {
                    published: reports,
                    destination_verified: target.verify_parent().is_ok(),
                    cause: Box::new(cause),
                });
            }
        }
    }
    Ok(CreatedArchiveBatch {
        metadata_policy: CREATE_POLICY,
        archives: reports,
        skipped,
        destination_verified: target.verify_parent().is_ok(),
    })
}
