//! Extract Archive: everything into a new folder in the chosen folder.
//!
//! The core keeps what a failed or canceled extraction wrote. The action
//! promises more: a canceled or failed run leaves nothing, unless the user
//! chose to keep a partial result. So the archive is extracted into a
//! private stage, a hidden folder that this run makes in the chosen folder,
//! and the finished folder is renamed into place without replacing
//! anything. Only the stage is ever removed.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use arcforge_core::archive::preset::{
    ExtractPreset, ExtractRequest as Plan, PasswordPolicy, Preset, UsedPreset,
    proposed_extraction_folder, resolve_extract,
};
use arcforge_core::archive::{
    ArchiveCapability, ArchiveSnapshot, ExtractionLimits, ExtractionPhase, ExtractionReport,
    ExtractionSelection, ExtractionStatus, Placement, SkipReason, StreamLimits, escape_display,
    extract_archive_with,
};

use crate::create::{count, destination, folder};

/// Move `from` to `to`, failing with `AlreadyExists` when `to` is taken.
#[cfg(unix)]
fn rename_without_replacing(from: &Path, to: &Path) -> std::io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE).map_err(Into::into)
}

/// Shortcuts is a Mac feature; the workspace builds this crate on Windows
/// too, where nothing calls it.
#[cfg(not(unix))]
fn rename_without_replacing(_: &Path, _: &Path) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}
use crate::{ExtractRequest, Failure, IfExists, Job, LISTED, Outcome, Status};

/// The name of a stage starts with this, then the process ID and a number.
pub const STAGE_PREFIX: &str = ".arcforge-shortcuts-";

pub(crate) fn run(request: &ExtractRequest, job: &Job) -> Result<Outcome, Failure> {
    folder(&request.folder)?;
    let settings = crate::settings(request.settings.as_deref(), request.preset.as_deref())?;
    let presets = settings.presets();
    let used = match request.preset.as_deref() {
        None => None,
        Some(name) => {
            let saved = presets.named(name).ok_or_else(|| {
                Failure::new(
                    "preset",
                    format!(
                        "There is no preset named “{}”. Check its name in ArcForge's settings.",
                        escape_display(name)
                    ),
                )
            })?;
            match &saved.value {
                Ok(Preset::Extract(values)) => Some(UsedPreset {
                    name,
                    values,
                    programs_approved: settings.preset_programs_approved(saved),
                }),
                Ok(Preset::Create(_)) => {
                    return Err(Failure::new(
                        "preset",
                        format!(
                            "“{}” is a preset for new archives. Choose a preset for extracting.",
                            escape_display(name)
                        ),
                    ));
                }
                Err(reason) => {
                    return Err(Failure::new(
                        "preset",
                        format!(
                            "The preset “{}” cannot be used: {reason}.",
                            escape_display(name)
                        ),
                    ));
                }
            }
        }
    };
    let resolved = resolve_extract(
        &Plan {
            explicit: ExtractPreset::default(),
            path: Some(request.folder.join("Extracted")),
            password_given: false,
            preset: used,
            archive: &request.archive,
        },
        &settings,
    );
    let preset_name = request.preset.as_deref().unwrap_or_default();
    if !resolved.after.is_empty() || !resolved.unapproved_programs.is_empty() {
        return Err(Failure::new(
            "preset",
            format!(
                "The preset “{}” has steps after the extraction, such as running a program or moving the archive. The Shortcuts action does not run them: use a preset without them, and add the steps to the shortcut.",
                escape_display(preset_name)
            ),
        ));
    }
    if resolved.password != PasswordPolicy::None {
        return Err(Failure::new(
            "password_unavailable",
            format!(
                "The preset “{}” uses a password. The Shortcuts actions cannot read saved passwords yet, so they do not extract encrypted archives.",
                escape_display(preset_name)
            ),
        ));
    }
    if resolved.filter.is_some() {
        return Err(Failure::new(
            "preset",
            format!(
                "The preset “{}” extracts only some items. The Shortcuts action extracts the whole archive: use a preset without a filter.",
                escape_display(preset_name)
            ),
        ));
    }
    let problems = resolved.problems(None);
    if !problems.is_empty() {
        let problems: Vec<_> = problems.iter().map(ToString::to_string).collect();
        return Err(Failure::invalid(crate::sentence(&problems.join(". "))));
    }
    let name = match &request.name {
        Some(name) => {
            crate::plain_name(name, "folder")?;
            name.into()
        }
        None => proposed_extraction_folder(&request.archive),
    };
    destination(&request.folder, &name, 0, request.if_exists, &|_| false)?;

    let snapshot = crate::check::open(&request.archive, job)?;
    snapshot.require(ArchiveCapability::Extract)?;
    let mut options = resolved.options;
    options.placement = Placement::NewDirectory;

    let stage = Stage::new(&request.folder)?;
    let staged = stage.path.join(&name);
    let extracted = extract_archive_with(
        &snapshot,
        &ExtractionSelection::All,
        &staged,
        &options,
        &ExtractionLimits {
            stream: StreamLimits::user_started(),
            ..ExtractionLimits::default()
        },
        job.token(),
        &mut |progress| {
            let phase = u32::from(progress.phase == ExtractionPhase::Finalizing);
            let (done, total) = if progress.total_bytes > 0 {
                (progress.bytes_written, progress.total_bytes)
            } else {
                (progress.completed_entries, progress.total_entries)
            };
            job.report(phase, 2, done, total);
        },
    );
    let report = match extracted {
        Ok(mut report) => {
            if resolved.ask_apple_double {
                report.could_not_ask_apple_double(options.apple_double);
            }
            report
        }
        Err(error) => return Err(stage.discard(Failure::from(error))),
    };
    match report.status {
        // A cancel that comes after the work finished leaves the result.
        ExtractionStatus::Completed if report.is_whole() => {
            let published = stage.publish(&staged, &request.folder, &name, request.if_exists)?;
            let mut message = format!(
                "Extracted {} and {} into “{}” ({} bytes).",
                count(
                    usize::try_from(report.files_written).unwrap_or(usize::MAX),
                    "file",
                    "files"
                ),
                count(
                    usize::try_from(report.directories_created).unwrap_or(usize::MAX),
                    "folder",
                    "folders"
                ),
                escape_display(&published.file_name().unwrap_or_default().to_string_lossy()),
                report.bytes_written,
            );
            if !report.crc32_verified {
                message.push_str(" Some data had no checksum to compare.");
            }
            // Those that could not be read are not whole and end up below.
            let not_created = report.left_out();
            if not_created > 0 {
                message.push_str(&format!(
                    " {} not created.",
                    count(
                        usize::try_from(not_created).unwrap_or(usize::MAX),
                        "item was",
                        "items were"
                    )
                ));
            }
            for warning in &report.warnings {
                message.push(' ');
                message.push_str(&crate::sentence(warning));
            }
            Ok(Outcome::completed(message, vec![published]))
        }
        ExtractionStatus::Cancelled => Err(stage.discard(Failure::new("canceled", "Canceled."))),
        ExtractionStatus::Completed | ExtractionStatus::Failed => {
            let cause = (report.error.clone())
                .or_else(|| report.unread_file())
                .map(Failure::from)
                .or_else(|| {
                    let damage = report.archive_damage.as_ref()?;
                    Some(Failure::new("invalid_archive", damage.clone()))
                })
                .unwrap_or_else(|| Failure::new("other", "The extraction failed."));
            let (missing, missing_count) = missing(&snapshot, &report);
            let wrote = report.files_written + report.links_created + report.directories_created;
            if !request.keep_partial || wrote == 0 {
                let mut failure = stage.discard(cause);
                failure.message = if missing_count == 0 {
                    format!("{} Nothing was kept.", failure.message)
                } else {
                    format!(
                        "{} Nothing was kept; {} of the archive were not extracted.",
                        failure.message,
                        count(
                            usize::try_from(missing_count).unwrap_or(usize::MAX),
                            "item",
                            "items"
                        )
                    )
                };
                return Err(failure);
            }
            // Only complete files are kept.
            let half_written = remove_incomplete(&staged, &report);
            let published = stage.publish(&staged, &request.folder, &name, request.if_exists)?;
            let lacks = if missing_count == 0 {
                String::new()
            } else {
                format!(
                    "; {} missing: {}{}",
                    count(
                        usize::try_from(missing_count).unwrap_or(usize::MAX),
                        "item is",
                        "items are"
                    ),
                    missing.join(", "),
                    if missing_count > missing.len() as u64 {
                        ", …"
                    } else {
                        ""
                    },
                )
            };
            Ok(Outcome {
                status: Status::Partial,
                message: format!(
                    "{} The rest is in “{}”{lacks}.{}",
                    cause.message,
                    escape_display(&published.file_name().unwrap_or_default().to_string_lossy()),
                    half_written.map_or_else(String::new, |path| format!(
                        " “{}” is incomplete and could not be removed.",
                        escape_display(&path)
                    )),
                ),
                error: Some(cause),
                outputs: vec![published],
                missing,
                missing_count,
                test: None,
            })
        }
    }
}

/// Remove the file a failed extraction left half written below `root`.
/// Returns its path if it is still there.
fn remove_incomplete(root: &Path, report: &ExtractionReport) -> Option<String> {
    let entry = report.incomplete.as_ref()?;
    let relative = Path::new(&entry.path);
    let below = relative
        .components()
        .all(|component| matches!(component, std::path::Component::Normal(_)));
    let path = root.join(relative);
    let removed = below
        && match std::fs::symlink_metadata(&path) {
            Ok(metadata) => metadata.is_file() && std::fs::remove_file(&path).is_ok(),
            Err(error) => error.kind() == std::io::ErrorKind::NotFound,
        };
    (!removed).then(|| entry.path.clone())
}

fn is_unread(reason: SkipReason) -> bool {
    matches!(
        reason,
        SkipReason::Damaged | SkipReason::NotRead | SkipReason::UnsafePath
    )
}

/// The entries that could not be read or that a failed extraction did not
/// finish, in the archive's order: at most [`LISTED`] names, and how many
/// there are.
fn missing(snapshot: &ArchiveSnapshot, report: &ExtractionReport) -> (Vec<String>, u64) {
    let of = |unread: bool| -> BTreeSet<_> {
        report
            .skipped
            .iter()
            .filter(|skipped| is_unread(skipped.reason) == unread)
            .filter_map(|skipped| skipped.entry_id)
            .collect()
    };
    let (unread, left_out) = (of(true), of(false));
    let done: BTreeSet<_> = report.completed_entries.iter().copied().collect();
    let mut names = Vec::new();
    let mut total = 0u64;
    for entry in &snapshot.entries {
        let finished = done.contains(&entry.id) || left_out.contains(&entry.id);
        if finished && !unread.contains(&entry.id) {
            continue;
        }
        total += 1;
        if names.len() < LISTED {
            names.push(escape_display(&entry.name.display));
        }
    }
    (names, total)
}

/// This run's hidden folder in the chosen folder.
struct Stage {
    path: PathBuf,
}

impl Stage {
    fn new(folder: &Path) -> Result<Self, Failure> {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.as_nanos());
        let path = folder.join(format!("{STAGE_PREFIX}{}-{unique}", std::process::id()));
        std::fs::create_dir(&path).map_err(|error| {
            Failure::new(
                "io",
                format!(
                    "ArcForge cannot write in “{}”: {error}.",
                    escape_display(&folder.to_string_lossy())
                ),
            )
        })?;
        Ok(Self { path })
    }

    /// Remove the stage and what is in it, and return `failure`.
    fn discard(self, failure: Failure) -> Failure {
        let _ = std::fs::remove_dir_all(&self.path);
        failure
    }

    /// Rename the finished folder to `name` in `folder`, or with Keep Both
    /// to the first free numbered name. Nothing is replaced: a name taken
    /// in the meantime stops the action, or for Keep Both takes the next.
    fn publish(
        self,
        staged: &Path,
        folder: &Path,
        name: &OsStr,
        if_exists: IfExists,
    ) -> Result<PathBuf, Failure> {
        for _ in 0..8 {
            let target = match destination(folder, name, 0, if_exists, &|_| false) {
                Ok(target) => target,
                Err(failure) => return Err(self.discard(failure)),
            };
            match rename_without_replacing(staged, &target) {
                Ok(()) => {
                    let _ = std::fs::remove_dir(&self.path);
                    return Ok(target);
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    return Err(self.discard(Failure::new(
                        "io",
                        format!("ArcForge could not put the extracted folder in place: {error}."),
                    )));
                }
            }
        }
        Err(self.discard(Failure::new(
            "destination_exists",
            format!(
                "“{}” keeps appearing in “{}” while ArcForge puts the extracted folder there.",
                escape_display(&name.to_string_lossy()),
                escape_display(&folder.to_string_lossy())
            ),
        )))
    }
}
