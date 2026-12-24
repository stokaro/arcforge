//! `export message`: messages of an Outlook file as EML files (#1043).

use std::fmt::Write as _;

use arcforge_core::archive::{
    ArchiveSnapshot, CancellationToken, ChosenFile, ExtractionLimits, ExtractionSelection,
    ExtractionStatus, MessageExportReport, Placement, REBUILT, RebuiltMessage, WorkPhase,
    WorkProgress, message_files,
};

use crate::envelope::{error_output, json_output};
use crate::options::ArchiveOptions;
use crate::{
    Output, archive_error, escape_display, integrity, interrupt, warning_lines, work_progress,
};

/// How many messages the text names one by one with what they lack.
const NAMED: usize = 20;

pub(crate) fn run(
    snapshot: &ArchiveSnapshot,
    selection: &ExtractionSelection,
    options: &ArchiveOptions,
    cancel: &CancellationToken,
) -> Output {
    let json = options.json;
    let messages = match message_files(snapshot, selection, cancel) {
        Ok(messages) => messages,
        Err(error) => return archive_error(error, json),
    };
    let destination = options.output.as_deref().expect("a required option");
    let line = work_progress::WorkLine::counting("Exporting messages", "messages");
    let show = |done, total, bytes| {
        let sample = WorkProgress::step(WorkPhase::Entries, done, total, bytes);
        line.sink().report(sample);
    };
    let result = if options.extraction.placement == Placement::ExistingDirectory {
        let limits = ExtractionLimits {
            stream: options.stream_limits.clone(),
            ..ExtractionLimits::default()
        };
        messages.write_into(destination, &limits, cancel, &mut |now| {
            show(now.completed_entries, now.total_entries, now.bytes_written);
        })
    } else {
        messages.write_one(
            ChosenFile::new(destination.to_owned()),
            &options.stream_limits,
            cancel,
            &mut |now| show(0, 1, now.total_bytes_written),
        )
    };
    drop(line);
    match result {
        Ok(report) => output(&report, json),
        Err(error) => archive_error(error, json),
    }
}

fn output(report: &MessageExportReport, json: bool) -> Output {
    let failure = match report.status {
        ExtractionStatus::Completed => None,
        ExtractionStatus::Cancelled => Some(("canceled", interrupt::cancelled_exit())),
        ExtractionStatus::Failed => Some(("failed", 4)),
    };
    let code = match failure {
        Some((_, code)) => code,
        None if report.incomplete() => integrity::UNVERIFIED,
        None => 0,
    };
    if json {
        return match failure {
            Some(_) => error_output(
                code,
                serde_json::json!({"error": report.error, "export": report}),
            ),
            None => Output {
                code,
                ..json_output(serde_json::json!({
                    "kind": "export-message",
                    "data": {"note": REBUILT, "report": report},
                }))
            },
        };
    }
    let mut text = String::new();
    if let Some((what, _)) = failure {
        let reason = report.error.as_ref().map(ToString::to_string);
        let _ = writeln!(
            text,
            "error: export {what}: {}",
            escape_display(&reason.unwrap_or_else(|| "operation did not complete".into()))
        );
    }
    let _ = writeln!(
        text,
        "Wrote {} of {} to {} ({} bytes).",
        report.files.len(),
        counted(report.planned, "message"),
        escape_display(&report.destination),
        report.bytes_written,
    );
    if !report.files.is_empty() {
        let _ = writeln!(text, "{REBUILT}");
    }
    let lacking: Vec<_> = report.files.iter().filter_map(lines).collect();
    for lines in lacking.iter().take(NAMED) {
        text.push_str(lines);
    }
    if let Some(more) = lacking.len().checked_sub(NAMED).filter(|&more| more > 0) {
        let _ = writeln!(
            text,
            "And {} with a note. Use --json to see all of them.",
            counted(more as u64, "more file")
        );
    }
    for message in &report.unread {
        let _ = writeln!(
            text,
            "Not read: {}: {}",
            escape_display(&message.path),
            escape_display(&message.reason)
        );
    }
    if report.parts_left_out > 0 {
        let _ = writeln!(
            text,
            "Not exported: {} of a message without the message. Use extract for them.",
            counted(report.parts_left_out, "selected part")
        );
    }
    text.push_str(&warning_lines(&report.warnings));
    if failure.is_none() && report.incomplete() {
        text.push_str("Export finished without what ArcForge cannot read in this file.\n");
    }
    Output { code, text }
}

/// What the file does not have, below its name.
fn lines(file: &RebuiltMessage) -> Option<String> {
    let notes = file.notes();
    if notes.is_empty() && file.damaged.is_empty() {
        return None;
    }
    let mut text = format!("{}\n", escape_display(&file.path));
    for note in notes {
        let _ = writeln!(text, "  {}", escape_display(&note));
    }
    for damaged in &file.damaged {
        let _ = writeln!(text, "  Not read: {}", escape_display(damaged));
    }
    Some(text)
}

fn counted(count: u64, what: &str) -> String {
    let plural = if count == 1 { "" } else { "s" };
    format!("{count} {what}{plural}")
}
