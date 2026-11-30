use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::Duration;

use arcforge_core::archive::{
    CancellationToken, CreateCompression, CreateOptions, InputLimits, StreamLimits,
    ZIP_DEFLATE_LEVELS, ZipSizeMode, check_creation, create_archive, escape_display,
    plan_new_archive_inputs,
};

use super::{Output, archive_error, json_output, plan_text, usage_error};

struct Request {
    sources: Vec<PathBuf>,
    output: PathBuf,
    options: CreateOptions,
    limits: StreamLimits,
    json: bool,
    dry_run: bool,
}

pub(super) fn run(args: &[OsString]) -> Output {
    let request = match parse(args) {
        Ok(request) => request,
        Err(error) => return usage_error(&error),
    };
    let input_limits = InputLimits {
        max_items: usize::try_from(request.limits.max_entries).unwrap_or(usize::MAX),
        max_file_bytes: request.limits.max_entry_bytes,
        max_total_bytes: request.limits.max_total_bytes,
    };
    let cancel = CancellationToken::new();
    let sources = match plan_new_archive_inputs(&request.sources, &input_limits, &cancel) {
        Ok(plan) => plan,
        Err(error) => return archive_error(error, request.json),
    };
    let plan = sources.preview();
    let summary = plan.summary();
    if request.dry_run {
        let blocked = check_creation(
            &sources,
            &request.output,
            &request.options,
            &request.limits,
            &cancel,
        )
        .err();
        return if request.json {
            json_output(&serde_json::json!({
                "kind": "create-plan",
                "data": {
                    "destination": request.output.to_string_lossy(),
                    "options": request.options,
                    "blocked": blocked,
                    "plan": plan,
                    "summary": summary,
                }
            }))
        } else {
            let mut text = plan_text(plan, &summary, false);
            if let Some(error) = blocked {
                let _ = writeln!(text, "{}", escape_display(&error.to_string()));
            }
            Output { code: 0, text }
        };
    }
    match create_archive(
        &sources,
        &request.output,
        &request.options,
        &request.limits,
        &cancel,
        &mut |_| {},
    ) {
        Ok(created) if request.json => json_output(&serde_json::json!({
            "kind": "create",
            "data": {
                "snapshot_id": created.snapshot.id,
                "metadata_revision": created.snapshot.metadata_revision,
                "report": created.report,
            },
        })),
        Ok(created) => {
            let report = created.report;
            let mut text = format!(
                "Created {} with {} files and {} folders ({} bytes).\n",
                escape_display(&report.destination),
                report.files,
                report.folders,
                report.bytes_written
            );
            if report.skipped != 0 {
                let _ = writeln!(text, "Skipped {} inputs.", report.skipped);
            }
            for warning in &report.post_commit_warnings {
                let _ = writeln!(text, "{}", escape_display(warning));
            }
            Output { code: 0, text }
        }
        Err(error) => archive_error(error, request.json),
    }
}

fn parse(args: &[OsString]) -> Result<Request, String> {
    let mut args = args.iter();
    let mut sources = Vec::new();
    let mut output = None;
    let mut options = CreateOptions::default();
    let mut limits = StreamLimits::default();
    let mut stored = false;
    let mut level = None;
    let mut json = false;
    let mut dry_run = false;
    let mut seen = BTreeSet::new();
    while let Some(argument) = args.next() {
        if argument == "--" {
            sources.extend(args.map(PathBuf::from));
            break;
        }
        if !argument.as_encoded_bytes().starts_with(b"-") {
            sources.push(PathBuf::from(argument));
            continue;
        }
        let flag = argument
            .to_str()
            .ok_or_else(|| "use -- before an option-like input path".to_owned())?;
        if !seen.insert(flag) {
            return Err(format!("{flag} may be used once"));
        }
        let mut value = || {
            args.next()
                .filter(|value| !value.as_encoded_bytes().starts_with(b"-"))
                .map(OsString::as_os_str)
                .ok_or_else(|| format!("{flag} requires a value"))
        };
        match flag {
            "--json" => json = true,
            "--dry-run" => dry_run = true,
            "--skip-problems" => options.skip_problems = true,
            "--output" => output = Some(PathBuf::from(value()?)),
            "--compression" => {
                stored = match value()?.to_str() {
                    Some("stored") => true,
                    Some("deflate") => false,
                    _ => return Err("--compression must be stored or deflate".into()),
                };
            }
            "--level" => {
                level = Some(
                    value()?
                        .to_str()
                        .and_then(|text| text.parse::<u8>().ok())
                        .filter(|value| ZIP_DEFLATE_LEVELS.contains(value))
                        .ok_or_else(|| "--level must be an integer from 1 to 9".to_owned())?,
                );
            }
            "--size" => {
                options.size_mode = match value()?.to_str() {
                    Some("classic") => ZipSizeMode::Classic,
                    Some("auto") => ZipSizeMode::AllowZip64,
                    _ => return Err("--size must be classic or auto".into()),
                };
            }
            "--max-entries" => limits.max_entries = positive_integer(flag, value()?)?,
            "--max-entry-bytes" => limits.max_entry_bytes = positive_integer(flag, value()?)?,
            "--max-total-bytes" => limits.max_total_bytes = positive_integer(flag, value()?)?,
            "--max-read-bytes" => limits.max_read_bytes = positive_integer(flag, value()?)?,
            "--time-limit-seconds" => {
                limits.operation_timeout = Duration::from_secs(positive_integer(flag, value()?)?);
            }
            _ => return Err(format!("unknown create option {flag:?}")),
        }
    }

    options.compression = if stored {
        if level.is_some() {
            return Err("--level applies only to Deflate".into());
        }
        CreateCompression::Stored
    } else {
        CreateCompression::Deflate {
            level: level.unwrap_or(6),
        }
    };
    Ok(Request {
        sources,
        output: output
            .filter(|path| !path.as_os_str().is_empty())
            .ok_or_else(|| "create requires --output ZIP".to_owned())?,
        options,
        limits,
        json,
        dry_run,
    })
}

fn positive_integer(flag: &str, value: &OsStr) -> Result<u64, String> {
    value
        .to_str()
        .and_then(|text| text.parse().ok())
        .filter(|&number| number > 0)
        .ok_or_else(|| format!("{flag} must be a positive integer"))
}
