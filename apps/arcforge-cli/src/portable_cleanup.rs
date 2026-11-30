use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::PathBuf;

use arcforge_core::archive::{
    ArchiveEdits, ArchiveError, ArchiveLimits, CancellationToken, FilenamePolicy, NO_STAGED_FILES,
    NewFolders, Renames, SaveTarget, StagedFiles, StreamLimits, Utf8Conversions, escape_display,
    open_archive, plan_portable_cleanup, save_archive,
};

use super::{Output, archive_error, json_output, open_failure, usage_error};

enum Action {
    Preview,
    Save {
        output: Option<PathBuf>,
        approved_plan: String,
    },
}

struct Request {
    path: PathBuf,
    action: Action,
    json: bool,
}

pub(super) fn run(args: &[OsString]) -> Output {
    let request = match parse(args) {
        Ok(request) => request,
        Err(error) => return usage_error(&error),
    };
    let cancel = CancellationToken::new();
    let limits = StreamLimits::default();
    let snapshot = match open_archive(
        &request.path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &cancel,
    ) {
        Ok(snapshot) => snapshot,
        Err(error) => return open_failure(&request.path, error, request.json),
    };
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
    let plan = match plan_portable_cleanup(&snapshot, edits, &limits, &cancel) {
        Ok(plan) => plan,
        Err(error) => return archive_error(error, request.json),
    };
    let Action::Save {
        output,
        approved_plan,
    } = request.action
    else {
        if request.json {
            return json_output(&serde_json::json!({"kind":"portable-cleanup-plan", "data":plan}));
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
        return Output { code: 0, text };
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
    let mut removed = BTreeSet::new();
    let mut files = StagedFiles::new();
    plan.stage(&mut removed, &mut files);
    let target = output
        .as_deref()
        .map_or(SaveTarget::ReplaceSource, SaveTarget::NewFile);
    let saved = match save_archive(
        &snapshot,
        ArchiveEdits {
            removed: &removed,
            files: &files,
            ..edits
        },
        target,
        &limits,
        &cancel,
    ) {
        Ok(saved) => saved,
        Err(error) => return archive_error(error, request.json),
    };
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
    let mut args = args.iter();
    let mut path = None;
    let mut output = None;
    let mut approved_plan = None;
    let mut in_place = false;
    let mut preview = false;
    let mut json = false;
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
            _ => return Err(format!("unknown portable-cleanup option {flag:?}")),
        }
    }
    let action = match (preview, in_place, output, approved_plan) {
        (true, false, None, None) => Action::Preview,
        (false, true, None, Some(approved_plan)) => Action::Save {
            output: None,
            approved_plan,
        },
        (false, false, Some(output), Some(approved_plan)) => Action::Save {
            output: Some(output),
            approved_plan,
        },
        _ => {
            return Err(
                "use --dry-run or choose --output ZIP or --in-place with --expect-plan ID".into(),
            );
        }
    };
    Ok(Request {
        path: path.ok_or("portable-cleanup requires one ZIP")?,
        action,
        json,
    })
}
