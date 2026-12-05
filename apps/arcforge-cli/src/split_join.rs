//! `split` and `join`: numbered byte splits such as `name.zip.001` (#84).

use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::PathBuf;

use arcforge_core::archive::{
    SidecarPolicy, SidecarReference, SplitReport, join_parts, split_file,
};

use super::{Output, archive_error, escape_display, json_output, usage_error};

/// `split FILE --part-size SIZE [--output BASE] [--json]` and
/// `join PART --output FILE [--sidecar NAME=PATH]... [--json]`.
pub(super) fn run(command: &str, args: &[OsString]) -> Output {
    let mut input = None;
    let mut output = None;
    let mut part_size = None;
    let mut sidecars: Vec<(OsString, PathBuf)> = Vec::new();
    let mut json = false;
    let mut args = args.iter();
    while let Some(argument) = args.next() {
        if argument == "--" {
            match (args.next(), args.next()) {
                (Some(path), None) if input.is_none() => input = Some(PathBuf::from(path)),
                _ => return usage_error(&format!("{command} takes one input file")),
            }
            break;
        }
        if !argument.as_encoded_bytes().starts_with(b"-") {
            if input.is_some() {
                return usage_error(&format!("{command} takes one input file"));
            }
            input = Some(PathBuf::from(argument));
            continue;
        }
        let mut value = || {
            args.next()
                .filter(|value| !value.as_encoded_bytes().starts_with(b"-"))
                .ok_or_else(|| format!("{} requires a value", argument.to_string_lossy()))
        };
        match argument.to_str() {
            Some("--json") => json = true,
            Some("--output") if output.is_none() => match value() {
                Ok(path) => output = Some(PathBuf::from(path)),
                Err(error) => return usage_error(&error),
            },
            Some("--part-size") if command == "split" && part_size.is_none() => {
                match value()
                    .and_then(|text| super::create::parse_size(text.to_str(), "--part-size"))
                {
                    Ok(size) => part_size = Some(size),
                    Err(error) => return usage_error(&error),
                }
            }
            Some("--sidecar") if command == "join" => {
                let parsed = value().and_then(|text| {
                    super::split_sidecar(text).ok_or_else(|| "--sidecar needs NAME=PATH".to_owned())
                });
                match parsed {
                    Ok(pair) => sidecars.push(pair),
                    Err(error) => return usage_error(&error),
                }
            }
            _ => {
                return usage_error(&format!(
                    "unknown or repeated {command} option {:?}",
                    argument.to_string_lossy()
                ));
            }
        }
    }
    let Some(input) = input else {
        return usage_error(&format!("{command} needs an input file"));
    };
    // Ctrl+C stops the work at its next check, which removes the stage
    // and publishes no part.
    let cancel = super::interrupt::cancellation();
    let result = if command == "split" {
        let Some(part_size) = part_size else {
            return usage_error("split needs --part-size SIZE");
        };
        let base = output.unwrap_or_else(|| input.clone());
        let progress = super::work_progress::WorkLine::counting("Splitting the file", "parts");
        split_file(&input, &base, part_size, &cancel, progress.sink())
    } else {
        let Some(output) = output else {
            return usage_error("join needs --output FILE, a new file");
        };
        let policy = (!sidecars.is_empty()).then(|| {
            let mut policy = SidecarPolicy::siblings_of(&input);
            for (name, path) in &sidecars {
                policy.approve(&SidecarReference::Derived(name.clone()), path.clone());
            }
            policy
        });
        let progress = super::work_progress::WorkLine::counting("Joining the parts", "parts");
        join_parts(&input, &output, policy.as_ref(), &cancel, progress.sink())
    };
    match result {
        Ok(report) if json => json_output(&serde_json::json!({
            "kind": command,
            "data": { "report": report },
        })),
        Ok(report) => text(command, &report),
        Err(error) => archive_error(error, json),
    }
}

fn text(command: &str, report: &SplitReport) -> Output {
    let mut text = if command == "split" {
        format!(
            "Split {} bytes into {} parts:\n",
            report.bytes,
            report.written.len()
        )
    } else {
        format!(
            "Joined {} parts into {} ({} bytes).\n",
            report.read.len(),
            escape_display(&report.written[0].to_string_lossy()),
            report.bytes
        )
    };
    if command == "split" {
        for part in &report.written {
            let _ = writeln!(text, "  {}", escape_display(&part.to_string_lossy()));
        }
    }
    let _ = writeln!(text, "SHA-256 {}, checked after writing.", report.sha256);
    Output { code: 0, text }
}
