//! Separate Outputs: one ZIP, or one single-file stream, per selected item,
//! each over the same verified publication as a single output.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::Serialize;

use super::check_encryption;
use super::parts::PartsTarget;
use crate::archive::destination::DestinationParent;
use crate::archive::extraction::portable_collision_key;
use crate::archive::inputs::plan_archive_roots;
use crate::archive::preset::NamePattern;
use crate::archive::provider::{check_zip_destination, create_zip_at, create_zip_parts};
use crate::archive::stream::{
    STREAM_CREATE_POLICY, StreamFormat, create_stream_at, create_stream_parts,
};
use crate::archive::zip_metadata::policy::CREATE_POLICY;
use crate::archive::{
    ArchiveError, CancellationToken, CreateFormat, CreateOptions, CreateProgress, CreateReport,
    InputFilter, InputLimits, LeftOut, MetadataPolicy, NewArchiveEncryption, NewArchiveInputs,
    PlanSummary, StreamLimits, check_creation_options,
};

/// What each output of Separate Outputs is.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "format")]
pub enum BatchOutput {
    /// A ZIP of each selected file or folder.
    #[default]
    Zip,
    /// Each selected file compressed on its own as a single-file stream
    /// (#379). A selected folder cannot be one: it is a skipped problem.
    Stream(StreamFormat),
}

impl BatchOutput {
    /// The output that `format` writes for each selected item. Only ZIPs
    /// and single-file streams are written per item.
    pub fn of(format: &CreateFormat) -> Result<Self, ArchiveError> {
        match format {
            CreateFormat::Zip => Ok(Self::Zip),
            CreateFormat::Stream(stream) => Ok(Self::Stream(stream.format)),
            other => Err(ArchiveError::Unsupported(format!(
                "separate outputs are ZIPs or compressed files, not .{} archives",
                other.extension()
            ))),
        }
    }

    /// The suffix each output gets, without the dot.
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::Stream(format) => format.extension(),
        }
    }

    pub const fn metadata_policy(self) -> MetadataPolicy {
        match self {
            Self::Zip => CREATE_POLICY,
            Self::Stream(_) => STREAM_CREATE_POLICY,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct PlannedOutput {
    /// Generated relative filename. An entirely skipped input has no output.
    pub filename: Option<String>,
    pub inputs: NewArchiveInputs,
    pub summary: PlanSummary,
}

#[derive(Debug, Serialize)]
pub struct CreateBatchPlan {
    pub metadata_policy: MetadataPolicy,
    output: BatchOutput,
    archives: Vec<PlannedOutput>,
}

impl CreateBatchPlan {
    pub fn archives(&self) -> &[PlannedOutput] {
        &self.archives
    }

    /// What the plan was made for: its names, and for a stream, its
    /// skipped folders, depend on it.
    pub fn output(&self) -> BatchOutput {
        self.output
    }

    /// [`NewArchiveInputs::leaving_out`] for each archive. One of which
    /// nothing is left is not written.
    #[must_use]
    pub fn leaving_out(mut self, unreadable: &BTreeMap<PathBuf, String>) -> Self {
        for archive in &mut self.archives {
            archive.inputs = archive.inputs.clone().leaving_out(unreadable);
            archive.summary = archive.inputs.preview().summary();
            if archive.inputs.staged().next().is_none() {
                archive.filename = None;
            }
        }
        self
    }

    /// The same archives, some of them under another name: `names` has their
    /// places in [`Self::archives`]. A name is one plain file name that no
    /// other archive of the plan has.
    pub fn renamed(&self, names: &BTreeMap<usize, String>) -> Result<Self, ArchiveError> {
        let mut archives = self.archives.clone();
        for (at, name) in names {
            let plain = Path::new(name).file_name() == Some(name.as_ref());
            let archive = archives
                .get_mut(*at)
                .filter(|archive| plain && archive.filename.is_some())
                .ok_or_else(|| {
                    ArchiveError::InvalidDestination(format!("{name:?} is no name for an archive"))
                })?;
            archive.filename = Some(name.clone());
        }
        let mut used = BTreeSet::new();
        for name in archives.iter().filter_map(|it| it.filename.as_deref()) {
            if !used.insert(portable_collision_key(name)) {
                return Err(ArchiveError::InvalidDestination(format!(
                    "two archives have the name {name:?}"
                )));
            }
        }
        Ok(Self {
            metadata_policy: self.metadata_policy,
            output: self.output,
            archives,
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CreateBatchProgress {
    /// Output being processed, starting at 1.
    pub archive: usize,
    pub total: usize,
    pub current: CreateProgress,
}

#[derive(Debug, Serialize)]
pub struct CreatedArchiveBatch {
    pub metadata_policy: MetadataPolicy,
    pub output: BatchOutput,
    pub archives: Vec<CreateReport>,
    /// Everything that is in none of the archives, also what a filter leaves
    /// out.
    pub skipped: usize,
    /// The inputs that have no archive, with the reasons. What an archive
    /// leaves out of its input is in its report.
    pub left_out: Vec<LeftOut>,
    /// Whether the selected folder still resolved to the same directory
    /// when the operation ended. Report paths describe publication time.
    pub destination_verified: bool,
}

impl CreatedArchiveBatch {
    /// Whether all requested inputs were included without changes.
    pub fn is_complete(&self) -> bool {
        self.left_out.is_empty() && self.archives.iter().all(CreateReport::is_complete)
    }

    /// What was asked for and is in none of the archives.
    pub fn left_out(&self) -> impl Iterator<Item = &LeftOut> {
        (self.archives.iter())
            .flat_map(|report| &report.left_out)
            .chain(&self.left_out)
    }
}

/// Plan one `output` for each selected root, named after it with the
/// output's suffix. Preserve duplicate basenames with stable numbered
/// outputs, keeping naturally available names first. For a stream, a
/// selected folder is listed as a skipped problem and is not read. An output
/// `filter` leaves nothing for has no name and is not written.
pub fn plan_create_batch(
    sources: &[PathBuf],
    output: BatchOutput,
    filter: Option<&InputFilter>,
    limits: &InputLimits,
    cancel: &CancellationToken,
) -> Result<CreateBatchPlan, ArchiveError> {
    plan_create_batch_with_names(sources, output, None, filter, limits, cancel)
}

/// Plan separate outputs without changing a preset's generated names.
/// A collision or an unusable leaf invalidates the whole plan before any
/// writer starts. Without a rule the usual shortening and numbering apply.
pub fn plan_create_batch_with_names(
    sources: &[PathBuf],
    output: BatchOutput,
    pattern: Option<&NamePattern>,
    filter: Option<&InputFilter>,
    limits: &InputLimits,
    cancel: &CancellationToken,
) -> Result<CreateBatchPlan, ArchiveError> {
    super::super::capabilities::require_creating()?;
    let files_only = matches!(output, BatchOutput::Stream(_));
    let plans = plan_archive_roots(sources, filter, files_only, limits, cancel)?;
    let suffix = format!(".{}", output.extension());
    let mut archives = Vec::with_capacity(plans.len());
    let mut reserved = BTreeSet::new();
    for inputs in plans {
        cancel.check()?;
        let summary = inputs.preview().summary();
        let filename = if let Some((name, _)) = inputs.staged().next() {
            let root = name.trim_end_matches('/');
            let leaf = if let Some(rule) = pattern {
                rule.filename(root, output.extension())
                    .map_err(|why| ArchiveError::InvalidDestination(why.into()))?
            } else {
                format!(
                    "{}{suffix}",
                    &root[..root.floor_char_boundary(255 - suffix.len())]
                )
            };
            if !reserved.insert(portable_collision_key(&leaf)) && pattern.is_some() {
                return Err(ArchiveError::InvalidDestination(
                    "The preset gives two inputs the same output name. Choose different inputs or a different preset.".into()
                ));
            }
            Some(leaf)
        } else {
            None
        };
        archives.push(PlannedOutput {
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
            .expect("a planned output has a root");
        let root = root.trim_end_matches('/');
        let prefix = &root[..root.floor_char_boundary(255 - suffix.len() - suffix_bytes)];
        let next = next_by_prefix
            .entry(portable_collision_key(prefix))
            .or_insert(2);
        loop {
            cancel.check()?;
            let candidate = format!("{prefix} ({next}){suffix}");
            *next += 1;
            if reserved.insert(portable_collision_key(&candidate)) {
                *name = candidate;
                break;
            }
        }
    }
    Ok(CreateBatchPlan {
        metadata_policy: output.metadata_policy(),
        output,
        archives,
    })
}

/// Check each output's own settings, and for ZIPs the aggregate input
/// limits; `encrypted` says whether a password will be given. A stream, like a single one, has no write limits. Without
/// `skip_problems`, a skipped problem, such as a selected folder where
/// each file becomes a stream, refuses the whole batch before anything is
/// written.
pub fn check_create_batch_options(
    plan: &CreateBatchPlan,
    options: &CreateOptions,
    encrypted: bool,
    limits: &StreamLimits,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    super::super::capabilities::require_creating()?;
    let output = BatchOutput::of(&options.format)?;
    if output != plan.output {
        return Err(ArchiveError::Unsupported(format!(
            "the outputs were planned as .{} files; plan them again for .{}",
            plan.output.extension(),
            output.extension()
        )));
    }
    let mut entries = 0_u64;
    let mut bytes = 0_u64;
    for archive in plan.archives() {
        cancel.check()?;
        if archive.filename.is_some() || (!options.skip_problems && archive.summary.problems > 0) {
            check_creation_options(&archive.inputs, options, encrypted, limits, cancel)?;
        }
        entries = entries.saturating_add(archive.summary.added as u64);
        bytes = bytes.saturating_add(archive.summary.bytes);
    }
    cancel.check()?;
    if entries == 0 {
        return Err(ArchiveError::Unsupported(match output {
            BatchOutput::Zip => "choose at least one eligible file or folder".into(),
            BatchOutput::Stream(format) => format!(
                "choose at least one file: a {} holds one file, and a folder cannot be one",
                format.label()
            ),
        }));
    }
    if output == BatchOutput::Zip
        && (entries > limits.max_entries || bytes > limits.max_total_bytes)
    {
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
    encrypted: bool,
    limits: &StreamLimits,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    super::super::capabilities::require_creating()?;
    check_batch_destination(plan, directory, options, encrypted, limits, cancel).map(|_| ())
}

fn check_batch_destination(
    plan: &CreateBatchPlan,
    directory: &Path,
    options: &CreateOptions,
    encrypted: bool,
    limits: &StreamLimits,
    cancel: &CancellationToken,
) -> Result<DestinationParent, ArchiveError> {
    check_create_batch_options(plan, options, encrypted, limits, cancel)?;
    let missing = match plan.output {
        BatchOutput::Zip => "choose an existing folder for the ZIP outputs",
        BatchOutput::Stream(_) => "choose an existing folder for the compressed files",
    };
    if directory.as_os_str().is_empty() {
        return Err(ArchiveError::InvalidDestination(missing.into()));
    }
    let mut names = plan
        .archives()
        .iter()
        .filter_map(|archive| archive.filename.as_deref());
    let first = names.next().expect("checked that there are outputs");
    let target = DestinationParent::open_file(&directory.join(first), missing)?;
    for name in std::iter::once(first).chain(names) {
        cancel.check()?;
        if options.volumes.is_some() {
            PartsTarget::beside(&target, name, options)?;
        } else {
            check_zip_destination(&target.sibling(name)?)?;
        }
    }
    Ok(target)
}

/// Check every output before writing, then verify and publish each ZIP or
/// stream as its own exclusive transaction. An interruption returns the
/// exact paths already saved and leaves them and the inputs as they are.
/// The ZIPs share the batch's read limits and deadline; a stream has none,
/// as a single one has none.
pub fn create_archive_batch(
    plan: &CreateBatchPlan,
    directory: &Path,
    options: &CreateOptions,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateBatchProgress),
) -> Result<CreatedArchiveBatch, ArchiveError> {
    create_archive_batch_encrypted(plan, directory, options, None, limits, cancel, progress)
}

/// [`create_archive_batch`], with every output under one password.
pub fn create_archive_batch_encrypted(
    plan: &CreateBatchPlan,
    directory: &Path,
    options: &CreateOptions,
    encryption: Option<&NewArchiveEncryption>,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateBatchProgress),
) -> Result<CreatedArchiveBatch, ArchiveError> {
    super::super::capabilities::require_creating()?;
    check_encryption(options, encryption)?;
    let started = Instant::now();
    let target = check_batch_destination(
        plan,
        directory,
        options,
        encryption.is_some(),
        limits,
        cancel,
    )?;
    let total = plan
        .archives()
        .iter()
        .filter(|archive| archive.filename.is_some())
        .count();
    let mut skipped = plan
        .archives()
        .iter()
        .filter(|archive| archive.filename.is_none())
        .map(|archive| archive.summary.skipped)
        .sum();
    let mut left_out: Vec<_> = plan
        .archives()
        .iter()
        .filter(|planned| planned.filename.is_none())
        .flat_map(|planned| planned.inputs.preview().left_out())
        .collect();
    let mut reports = Vec::<CreateReport>::with_capacity(total);
    let mut remaining = limits.clone();
    for (archive, (name, inputs)) in plan
        .archives()
        .iter()
        .filter_map(|planned| Some((planned.filename.as_deref()?, &planned.inputs)))
        .enumerate()
    {
        let mut report = |current| {
            progress(CreateBatchProgress {
                archive: archive + 1,
                total,
                current: super::within_plan(current),
            });
        };
        let again = CreateOptions {
            skip_problems: true,
            ..options.clone()
        };
        let stored = options.format.stored_items();
        let skip_problems = options.skip_problems;
        let attempt = inputs.clone().for_write();
        let log = attempt.live().cloned();
        let result = attempt.write_with(stored, skip_problems, cancel, &mut |inputs, is_again| {
            let options = if is_again { &again } else { options };
            if options.volumes.is_some() {
                return create_parts(
                    inputs,
                    &target,
                    name,
                    options,
                    encryption,
                    &remaining,
                    started,
                    cancel,
                    &mut report,
                );
            }
            let output = target.sibling(name)?;
            match &options.format {
                CreateFormat::Stream(stream) => create_stream_at(
                    inputs,
                    &output,
                    stream,
                    options.skip_problems,
                    cancel,
                    &mut report,
                )
                .map(|created| (created.report, 0)),
                _ => create_zip_at(
                    inputs,
                    &output,
                    options,
                    encryption,
                    &remaining,
                    started,
                    cancel,
                    &mut report,
                )
                .map(|(created, bytes_read)| (created.report, bytes_read)),
            }
        });
        match result {
            Ok(((mut report, bytes_read), written, changes)) => {
                report.describe(written.preview(), &options.format, changes);
                skipped += report.skipped;
                remaining.max_read_bytes -= bytes_read;
                reports.push(report);
            }
            // An archive without its only input is not there, and the others
            // are.
            Err(ArchiveError::InputUnavailable { .. })
                if total > 1
                    && let Some(mut gone) = log.and_then(|live| missing(inputs, live.take())) =>
            {
                skipped += inputs.preview().summary().skipped + gone.len();
                left_out.append(&mut gone);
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
        metadata_policy: plan.output.metadata_policy(),
        output: plan.output,
        archives: reports,
        skipped,
        left_out,
        destination_verified: target.verify_parent().is_ok(),
    })
}

/// What an output was to be written from, if it could not be because all of it
/// is gone or does not hold still.
fn missing(
    inputs: &NewArchiveInputs,
    happened: crate::archive::inputs::live::Happened,
) -> Option<Vec<LeftOut>> {
    let reason = happened.left_out.into_values().next()?;
    let files = inputs.preview().items.iter();
    let left_out: Vec<_> = files
        .filter(|item| item.staged().is_some())
        .map(|item| LeftOut {
            path: item.path.clone(),
            reason: reason.clone(),
        })
        .collect();
    (!left_out.is_empty()).then_some(left_out)
}

/// Write one of the outputs in parts. Returns its report and the bytes read
/// to check it, which a stream does not count.
#[allow(clippy::too_many_arguments)] // The batch's folder, plan and shared budget.
fn create_parts(
    inputs: &NewArchiveInputs,
    folder: &DestinationParent,
    name: &str,
    options: &CreateOptions,
    encryption: Option<&NewArchiveEncryption>,
    limits: &StreamLimits,
    started: Instant,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<(CreateReport, u64), ArchiveError> {
    let place = PartsTarget::beside(folder, name, options)?;
    match &options.format {
        CreateFormat::Stream(stream) => create_stream_parts(
            inputs,
            &place,
            stream,
            options.skip_problems,
            cancel,
            progress,
        )
        .map(|report| (report, 0)),
        _ => create_zip_parts(
            inputs, &place, options, encryption, limits, started, cancel, progress,
        )
        .map(|(report, _, bytes_read)| (report, bytes_read)),
    }
}
