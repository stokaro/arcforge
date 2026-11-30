use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use arcforge_core::archive::{
    CancellationToken, CreateCompression, CreateOptions, InputLimits, StreamLimits,
    ZIP_DEFLATE_LEVELS, ZipSizeMode, check_create_batch, check_creation, create_archive,
    create_archive_batch, escape_display, plan_create_batch, plan_new_archive_inputs,
};

use super::{
    Output, STREAM_LIMIT_OPTIONS, archive_error, json_output, plan_text, set_stream_limit,
    usage_error, write_metadata_policy,
};

struct Request {
    sources: Vec<PathBuf>,
    output: Destination,
    options: CreateOptions,
    limits: StreamLimits,
    json: bool,
    dry_run: bool,
}

enum Destination {
    Combined(PathBuf),
    Separate(PathBuf),
}

pub(super) fn run(args: &[OsString]) -> Output {
    let request = match parse(args) {
        Ok(request) => request,
        Err(error) => return usage_error(&error),
    };
    match &request.output {
        Destination::Combined(path) => combined(&request, path),
        Destination::Separate(directory) => separate(&request, directory),
    }
}

fn combined(request: &Request, output: &Path) -> Output {
    let input_limits = InputLimits::from(&request.limits);
    let cancel = CancellationToken::new();
    let sources = match plan_new_archive_inputs(&request.sources, &input_limits, &cancel) {
        Ok(plan) => plan,
        Err(error) => return archive_error(error, request.json),
    };
    let plan = sources.preview();
    let summary = plan.summary();
    if request.dry_run {
        let blocked =
            check_creation(&sources, output, &request.options, &request.limits, &cancel).err();
        return if request.json {
            json_output(&serde_json::json!({
                "kind": "create-plan",
                "data": {
                    "destination": output.to_string_lossy(),
                    "options": request.options,
                    "blocked": blocked,
                    "plan": plan,
                    "summary": summary,
                }
            }))
        } else {
            let mut text = plan_text(plan, &summary, false);
            write_metadata_policy(&mut text, plan.metadata_policy);
            if let Some(error) = blocked {
                let _ = writeln!(text, "{}", escape_display(&error.to_string()));
            }
            Output { code: 0, text }
        };
    }
    match create_archive(
        &sources,
        output,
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
                "metadata_policy": created.metadata_policy,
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
            let _ = writeln!(text, "{}", created.metadata_policy.summary);
            for warning in &report.post_commit_warnings {
                let _ = writeln!(text, "{}", escape_display(warning));
            }
            Output { code: 0, text }
        }
        Err(error) => archive_error(error, request.json),
    }
}

fn separate(request: &Request, directory: &Path) -> Output {
    let input_limits = InputLimits::from(&request.limits);
    let cancel = CancellationToken::new();
    let plan = match plan_create_batch(&request.sources, &input_limits, &cancel) {
        Ok(plan) => plan,
        Err(error) => return archive_error(error, request.json),
    };
    if request.dry_run {
        let blocked =
            check_create_batch(&plan, directory, &request.options, &request.limits, &cancel).err();
        if request.json {
            return json_output(&serde_json::json!({
                "kind": "create-batch-plan",
                "data": {
                    "directory": directory.to_string_lossy(),
                    "options": request.options,
                    "blocked": blocked,
                    "plan": plan,
                },
            }));
        }
        let mut text = String::new();
        for planned in plan.archives() {
            match &planned.filename {
                Some(name) => {
                    let path = directory.join(name);
                    let _ = writeln!(text, "{}", escape_display(&path.to_string_lossy()));
                }
                None => text.push_str("No archive for this input.\n"),
            }
            text.push_str(&plan_text(
                planned.inputs.preview(),
                &planned.summary,
                false,
            ));
        }
        write_metadata_policy(&mut text, Some(plan.metadata_policy));
        if let Some(error) = blocked {
            let _ = writeln!(text, "{}", escape_display(&error.to_string()));
        }
        return Output { code: 0, text };
    }
    match create_archive_batch(
        &plan,
        directory,
        &request.options,
        &request.limits,
        &cancel,
        &mut |_| {},
    ) {
        Ok(batch) if request.json => {
            json_output(&serde_json::json!({"kind": "create-batch", "data": batch}))
        }
        Ok(batch) => {
            let mut text = String::new();
            if !batch.destination_verified {
                text.push_str("The destination folder could no longer be verified. These are the paths used when saving.\n");
            }
            for report in batch.archives {
                let _ = writeln!(
                    text,
                    "Created {} ({} bytes).",
                    escape_display(&report.destination),
                    report.bytes_written
                );
                for warning in &report.post_commit_warnings {
                    let _ = writeln!(text, "{}", escape_display(warning));
                }
            }
            if batch.skipped != 0 {
                let _ = writeln!(text, "Skipped {} inputs.", batch.skipped);
            }
            let _ = writeln!(text, "{}", batch.metadata_policy.summary);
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
            "--output" | "--separate-into" => {
                if output.is_some() {
                    return Err("choose either --output ZIP or --separate-into DIR".into());
                }
                let path = PathBuf::from(value()?);
                if path.as_os_str().is_empty() {
                    return Err(format!("{flag} requires a path"));
                }
                output = Some(if flag == "--output" {
                    Destination::Combined(path)
                } else {
                    Destination::Separate(path)
                });
            }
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
            _ if STREAM_LIMIT_OPTIONS.contains(&flag) => {
                set_stream_limit(&mut limits, flag, value()?)?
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
            .ok_or_else(|| "create requires --output ZIP or --separate-into DIR".to_owned())?,
        options,
        limits,
        json,
        dry_run,
    })
}
