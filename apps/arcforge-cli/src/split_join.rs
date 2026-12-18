//! `split` and `join`: numbered byte splits such as `name.zip.001` (#84).

use std::fmt::Write as _;

use arcforge_core::archive::{
    ArchiveError, SidecarPolicy, SidecarReference, SplitReport, join_parts, split_file,
};

use super::cli::commands::{Join, Split};
use super::options::distinct_sidecars;
use super::{Output, archive_error, escape_display, json_output};

pub(super) fn split(split: Split) -> Output {
    // Ctrl+C stops the work at its next check, which removes the stage
    // and publishes no part.
    let cancel = super::interrupt::cancellation();
    let base = split.output.unwrap_or_else(|| split.file.clone());
    let progress = super::work_progress::WorkLine::counting("Splitting the file", "parts");
    let result = split_file(
        &split.file,
        &base,
        split.part_size,
        &cancel,
        progress.sink(),
    );
    drop(progress);
    report("split", result, split.json.json)
}

pub(super) fn join(join: Join) -> Output {
    let sidecars = match distinct_sidecars(join.sidecar) {
        Ok(sidecars) => sidecars,
        Err(error) => return error.output(),
    };
    let cancel = super::interrupt::cancellation();
    let policy = (!sidecars.is_empty()).then(|| {
        let mut policy = SidecarPolicy::siblings_of(&join.part);
        for (name, path) in &sidecars {
            policy.approve(&SidecarReference::Derived(name.clone()), path.clone());
        }
        policy
    });
    let progress = super::work_progress::WorkLine::counting("Joining the parts", "parts");
    let result = join_parts(
        &join.part,
        &join.output,
        policy.as_ref(),
        &cancel,
        progress.sink(),
    );
    drop(progress);
    report("join", result, join.json.json)
}

fn report(command: &str, result: Result<SplitReport, ArchiveError>, json: bool) -> Output {
    match result {
        Ok(report) if json => json_output(serde_json::json!({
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
