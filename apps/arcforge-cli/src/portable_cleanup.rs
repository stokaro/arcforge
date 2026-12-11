use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use arcforge_core::archive::post_action::PreparedPostActions;
use arcforge_core::archive::{
    ArchiveEdits, ArchiveError, ArchiveLimits, FilenamePolicy, NO_STAGED_FILES, NewFolders,
    Renames, SaveTarget, StagedFiles, StreamLimits, Utf8Conversions, escape_display, open_archive,
    plan_portable_cleanup_with_progress, preview_archive_rewrite,
};

use arcforge_core::settings::ZipWriteProfile;

use super::post_actions;
use super::{
    Output, ScriptBudget, ZIP_WRITE_LIMITS, archive_error, json_output, open_failure,
    rewrite_review, save_error, usage_error, zip_write_profile,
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

pub(super) fn run(args: &[OsString]) -> Output {
    let request = match parse(args) {
        Ok(request) => request,
        Err(error) => return usage_error(&error),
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
                return rewrite_review::plan_json("portable-cleanup-plan", &plan, rewrite);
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
                "the reviewed cleanup plan changed; run portable-cleanup --dry-run again".into(),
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
            json_output(
                &serde_json::json!({"kind":"portable-cleanup", "data":{"plan":plan, "report":null}}),
            )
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
            &serde_json::json!({"kind":"portable-cleanup", "data":{"plan":plan, "report":saved.report}}),
        )
    } else {
        let mut text = format!(
            "Saved {} with {} metadata entries removed.\n",
            escape_display(&saved.report.destination),
            plan.removals.len()
        );
        for warning in &saved.report.post_commit_warnings {
            let _ = writeln!(text, "{}", escape_display(warning));
        }
        Output { code: 0, text }
    }
}

fn parse(args: &[OsString]) -> Result<Request, String> {
    let started = Instant::now();
    let mut args = args.iter();
    let mut path = None;
    let mut output = None;
    let mut approved_plan = None;
    let mut expected_rewrite = None;
    let mut in_place = false;
    let mut preview = false;
    let mut json = false;
    // The user ran the command, so opening has no limit unless a script
    // sets one.
    let mut open_limits = ArchiveLimits::user_started();
    let mut zip_profile = ZipWriteProfile::default();
    let mut after = post_actions::Options::default();
    let mut seen = BTreeSet::new();
    while let Some(argument) = args.next() {
        if argument == "--" {
            if path.is_some() || args.len() != 1 {
                return Err("portable-cleanup takes exactly one ZIP".into());
            }
            path = args.next().map(PathBuf::from);
            break;
        }
        if !argument.as_encoded_bytes().starts_with(b"-") {
            if path.replace(PathBuf::from(argument)).is_some() {
                return Err("portable-cleanup takes exactly one ZIP".into());
            }
            continue;
        }
        let flag = argument
            .to_str()
            .ok_or("use -- before an option-like ZIP path")?;
        if after.take(flag, &mut args)? {
            continue;
        }
        if !seen.insert(flag) {
            return Err(format!("{flag} may be used once"));
        }
        let mut value = || {
            args.next()
                .filter(|arg| !arg.is_empty() && !arg.as_encoded_bytes().starts_with(b"-"))
                .ok_or_else(|| format!("{flag} requires a value"))
        };
        match flag {
            "--json" => json = true,
            "--dry-run" => preview = true,
            "--in-place" => in_place = true,
            "--output" => output = Some(PathBuf::from(value()?)),
            "--expect-plan" => {
                approved_plan = Some(
                    value()?
                        .to_str()
                        .filter(|id| {
                            id.len() == 64 && id.bytes().all(|digit| digit.is_ascii_hexdigit())
                        })
                        .ok_or("--expect-plan requires the plan ID returned by --dry-run")?
                        .to_owned(),
                );
            }
            "--expect-rewrite" => {
                expected_rewrite = Some(rewrite_review::parse_id(
                    value()?
                        .to_str()
                        .ok_or("--expect-rewrite requires a review ID")?,
                )?);
            }
            ZIP_WRITE_LIMITS => zip_profile = zip_write_profile(value()?)?,
            "--max-entries" | "--max-read-bytes" | "--time-limit-seconds" => {
                let number = value()?
                    .to_str()
                    .and_then(|text| text.parse::<u64>().ok())
                    .filter(|&number| number > 0)
                    .ok_or_else(|| format!("{flag} must be a positive integer"))?;
                match flag {
                    "--max-entries" => open_limits.max_entries = number,
                    "--max-read-bytes" => open_limits.max_read_bytes = number,
                    _ => open_limits.operation_timeout = std::time::Duration::from_secs(number),
                }
            }
            _ => return Err(format!("unknown portable-cleanup option {flag:?}")),
        }
    }
    let destination = match (in_place, output) {
        (false, output) => output.map(Destination::NewFile),
        (true, None) => Some(Destination::InPlace),
        (true, Some(_)) => return Err("--in-place cannot be combined with --output".into()),
    };
    if preview && expected_rewrite.is_some() {
        return Err("--expect-rewrite cannot be combined with --dry-run".into());
    }
    let action = match (preview, destination, approved_plan) {
        (true, destination, None) => Action::Preview(destination),
        (false, Some(destination), Some(approved_plan)) => Action::Save {
            destination,
            approved_plan,
        },
        _ => {
            return Err(
                "use --dry-run or choose --output ZIP or --in-place with --expect-plan ID".into(),
            );
        }
    };
    let budget = ScriptBudget {
        started,
        time: seen
            .contains("--time-limit-seconds")
            .then_some(open_limits.operation_timeout),
        read_bytes: seen
            .contains("--max-read-bytes")
            .then_some(open_limits.max_read_bytes),
        // A ZIP's methods have no window this option bounds.
        memory: None,
    };
    Ok(Request {
        path: path.ok_or("portable-cleanup requires one ZIP")?,
        action,
        expected_rewrite,
        json,
        open_limits,
        zip_profile,
        budget,
        after: after.into_actions(json, preview)?,
    })
}
