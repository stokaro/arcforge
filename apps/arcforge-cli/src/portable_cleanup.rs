use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use arcforge_core::archive::post_action::PreparedPostActions;
use arcforge_core::archive::{
    ArchiveEdits, ArchiveError, ArchiveLimits, FilenamePolicy, NO_STAGED_FILES, NewFolders,
    Renames, SaveTarget, StagedFiles, StreamLimits, Utf8Conversions, escape_display, open_archive,
    plan_portable_cleanup_with_progress, preview_archive_rewrite,
};

use arcforge_core::settings::ZipWriteProfile;

use super::cli::commands::Cleanup;
use super::cli::usage::Usage;
use super::options::ScriptBudget;
use super::{
    Output, archive_error, json_output, open_failure, post_actions, rewrite_review, save_error,
    warning_lines,
};

enum Destination {
    InPlace,
    NewFile(PathBuf),
}

impl Destination {
    fn save_target(&self) -> SaveTarget<'_> {
        match self {
            Self::InPlace => SaveTarget::ReplaceSource,
            Self::NewFile(path) => SaveTarget::NewFile(path),
        }
    }
}

enum Action {
    Preview(Option<Destination>),
    Save {
        destination: Destination,
        approved_plan: String,
    },
}

struct Request {
    path: PathBuf,
    action: Action,
    expected_rewrite: Option<String>,
    json: bool,
    /// No limit unless a script sets one with the open limit options.
    open_limits: ArchiveLimits,
    /// The ZIP write profile of the save: No Limits unless
    /// --zip-write-limits chooses another.
    zip_profile: ZipWriteProfile,
    /// The read and time limits a script set, as one budget for the open,
    /// the review and the save.
    budget: ScriptBudget,
    /// What follows a successful save (`--after-*`).
    after: Option<Rc<post_actions::Actions>>,
}

pub(super) fn run(cleanup: Cleanup) -> Output {
    let request = match request(cleanup) {
        Ok(request) => request,
        Err(error) => return error.output(),
    };
    let Some(after) = request.after.clone() else {
        return clean(request);
    };
    let target = match &request.action {
        Action::Preview(Some(Destination::NewFile(path)))
        | Action::Save {
            destination: Destination::NewFile(path),
            ..
        } => path,
        _ => &request.path,
    };
    if let Err(refused) =
        after.prepare(|plan, host| PreparedPostActions::for_edit(plan, target, host))
    {
        return refused;
    }
    after.finish(clean(request))
}

fn clean(request: Request) -> Output {
    let cancel = super::interrupt::cancellation();
    let snapshot = match open_archive(
        &request.path,
        &FilenamePolicy::default(),
        &request.open_limits,
        &cancel,
    ) {
        Ok(snapshot) => snapshot,
        Err(error) => return open_failure(&request.path, error, request.json),
    };
    // The review is the user's and has no limit; the save has the ZIP write
    // profile of the other edit commands, No Limits unless
    // --zip-write-limits chooses another. Both get only what the open left
    // of a script's read and time limits.
    let remaining = request.budget.after_open(&snapshot);
    let limits = remaining.bound(request.zip_profile.limits());
    let review_limits = remaining.bound(StreamLimits {
        max_entries: request.open_limits.max_entries,
        ..StreamLimits::user_started()
    });
    let renamed = Renames::new();
    let utf8 = Utf8Conversions::new();
    let folders = NewFolders::new();
    let removed = BTreeSet::new();
    let edits = ArchiveEdits {
        removed: &removed,
        renamed: &renamed,
        utf8: &utf8,
        archive_comment: None,
        new_folders: &folders,
        files: &NO_STAGED_FILES,
    };
    let progress = super::work_progress::WorkLine::new("Looking for macOS metadata");
    let planned = plan_portable_cleanup_with_progress(
        &snapshot,
        edits,
        &review_limits,
        &cancel,
        progress.sink(),
    );
    progress.clear();
    let plan = match planned {
        Ok(plan) => plan,
        Err(error) => return archive_error(error, request.json),
    };
    let mut removed = BTreeSet::new();
    let mut files = StagedFiles::new();
    plan.stage(&mut removed, &mut files);
    let edits = ArchiveEdits {
        removed: &removed,
        files: &files,
        ..edits
    };
    let (destination, approved_plan) = match request.action {
        Action::Preview(destination) => {
            let rewrite = if let Some(destination) = destination
                && !plan.removals.is_empty()
            {
                match preview_archive_rewrite(
                    &snapshot,
                    edits,
                    destination.save_target(),
                    &limits,
                    &cancel,
                ) {
                    Ok(rewrite) => Some(rewrite),
                    Err(error) => return archive_error(error, request.json),
                }
            } else {
                None
            };
            if request.json {
                return rewrite_review::plan_json("cleanup-plan", &plan, rewrite);
            }
            let mut text = format!("Plan {}\n", plan.id);
            for item in &plan.removals {
                let _ = writeln!(
                    text,
                    "Remove {} · {}",
                    escape_display(&item.path),
                    item.metadata_loss.label()
                );
            }
            for item in &plan.retained_candidates {
                let _ = writeln!(
                    text,
                    "Keep {} · {}",
                    escape_display(&item.path),
                    item.reason.label()
                );
            }
            if let Some(rewrite) = rewrite {
                text.push_str(&rewrite_review::text(&snapshot, &rewrite));
            }
            return Output { code: 0, text };
        }
        Action::Save {
            destination,
            approved_plan,
        } => (destination, approved_plan),
    };
    if !plan.id.eq_ignore_ascii_case(&approved_plan) {
        return archive_error(
            ArchiveError::Unsupported(
                "the reviewed cleanup plan changed; run the command with --dry-run again".into(),
            ),
            request.json,
        );
    }
    if plan.removals.is_empty() {
        if request.expected_rewrite.is_some() {
            return archive_error(
                ArchiveError::RewriteReviewChanged {
                    stage_warnings: Vec::new(),
                },
                request.json,
            );
        }
        return if request.json {
            json_output(serde_json::json!({"kind":"cleanup", "data":{"plan":plan, "report":null}}))
        } else {
            Output {
                code: 0,
                text: "No verified metadata artifacts to remove.\n".into(),
            }
        };
    }
    let saved = match rewrite_review::save(
        &snapshot,
        edits,
        destination.save_target(),
        &limits,
        &cancel,
        request.expected_rewrite.as_deref(),
    ) {
        Ok(saved) => saved,
        Err(error) => return save_error(error, request.json),
    };
    if let Some(after) = &request.after {
        after.wrote(&saved.snapshot);
    }
    if request.json {
        json_output(
            serde_json::json!({"kind":"cleanup", "data":{"plan":plan, "report":saved.report}}),
        )
    } else {
        let mut text = format!(
            "Saved {} with {} metadata entries removed.\n",
            escape_display(&saved.report.destination),
            plan.removals.len()
        );
        text.push_str(&warning_lines(&saved.report.post_commit_warnings));
        Output { code: 0, text }
    }
}

fn request(cleanup: Cleanup) -> Result<Request, Usage> {
    let destination = if cleanup.save.in_place {
        Some(Destination::InPlace)
    } else {
        cleanup.save.output.map(Destination::NewFile)
    };
    let action = if cleanup.dry_run {
        Action::Preview(destination)
    } else {
        let (Some(destination), Some(approved_plan)) = (destination, cleanup.expect_plan) else {
            return Err(Usage::missing(
                "'cleanup' needs '--dry-run', or '--expect-plan' with '--output' or '--in-place'",
            )
            .about("--dry-run")
            .next("Look at the plan and its ID with '--dry-run' first."));
        };
        Action::Save {
            destination,
            approved_plan,
        }
    };
    // The user ran the command, so opening has no limit unless a script sets
    // one.
    let mut open_limits = ArchiveLimits::user_started();
    let time = cleanup.work.time_limit_seconds.map(Duration::from_secs);
    if let Some(entries) = cleanup.work.max_entries {
        open_limits.max_entries = entries;
    }
    if let Some(bytes) = cleanup.work.max_read_bytes {
        open_limits.max_read_bytes = bytes;
    }
    if let Some(time) = time {
        open_limits.operation_timeout = time;
    }
    Ok(Request {
        path: cleanup.archive,
        action,
        expected_rewrite: cleanup.save.expect_rewrite,
        json: cleanup.json.json,
        open_limits,
        zip_profile: cleanup.zip.zip_write_limits.unwrap_or_default(),
        budget: ScriptBudget {
            started: Instant::now(),
            time,
            read_bytes: cleanup.work.max_read_bytes,
            // A ZIP's methods have no window this option bounds.
            memory: None,
        },
        after: post_actions::Options::from(cleanup.after)
            .into_actions(cleanup.json.json, cleanup.dry_run)?,
    })
}
