//! Shared CLI output for the provider's destination-aware rewrite review.

use std::fmt::Write as _;

use arcforge_core::archive::{
    ArchiveEdits, ArchiveError, ArchiveSnapshot, CancellationToken, Publication,
    RewriteAttributeAction, RewriteDownloadMark, RewriteMetadataPreview, SaveTarget, SavedArchive,
    StreamLimits, escape_display, save_archive_with_progress, save_archive_with_review_id,
};
use serde::Serialize;

use super::{Output, json_output};

pub(super) fn save(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    target: SaveTarget<'_>,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    expected: Option<&str>,
) -> Result<SavedArchive, ArchiveError> {
    // The entries checked, written and read back, on a terminal.
    let progress = super::work_progress::WorkLine::new("Saving the archive");
    let saved = match expected {
        Some(id) => save_archive_with_review_id(
            snapshot,
            edits,
            target,
            limits,
            cancel,
            id,
            progress.sink(),
        ),
        None => {
            save_archive_with_progress(snapshot, edits, target, limits, cancel, progress.sink())
        }
    };
    progress.clear();
    // `afc` does not ask before a change, so what the alerts of the app say
    // are warnings of the report.
    saved.map(|mut saved| {
        let mut warnings = change_notes(snapshot, edits);
        warnings.append(&mut saved.report.post_commit_warnings);
        saved.report.post_commit_warnings = warnings;
        saved
    })
}

fn change_notes(snapshot: &ArchiveSnapshot, edits: ArchiveEdits<'_>) -> Vec<String> {
    let notice = snapshot.change_warning().map(|warning| warning.notice);
    notice
        .into_iter()
        .chain(snapshot.input_warnings(edits))
        .collect()
}

/// The review of a save of `snapshot`'s archive.
pub(super) fn output(
    snapshot: &ArchiveSnapshot,
    preview: &RewriteMetadataPreview,
    json: bool,
) -> Output {
    if json {
        json_output(serde_json::json!({"kind": "rewrite_metadata_preview", "data": preview}))
    } else {
        Output {
            code: 0,
            text: text(snapshot, preview),
        }
    }
}

pub(super) fn plan_json(
    kind: &str,
    plan: impl Serialize,
    rewrite: Option<RewriteMetadataPreview>,
) -> Output {
    #[derive(Serialize)]
    struct Preview<T> {
        #[serde(flatten)]
        plan: T,
        #[serde(skip_serializing_if = "Option::is_none")]
        rewrite: Option<RewriteMetadataPreview>,
    }
    super::tagged_json(kind, Preview { plan, rewrite })
}

pub(super) fn text(snapshot: &ArchiveSnapshot, preview: &RewriteMetadataPreview) -> String {
    let mut text = format!(
        "{} metadata review\n{}\n",
        snapshot.capabilities().format.label,
        escape_display(&preview.destination)
    );
    let publication = match preview.publication {
        Publication::NewFile => "create a new file",
        Publication::ReplaceSource => "replace the source archive",
        Publication::ReplaceExisting => "replace the existing destination",
    };
    let _ = writeln!(text, "Publication · {publication}");
    if let Some(id) = &preview.review_id {
        let _ = writeln!(text, "Rewrite review ID · {id}");
    }
    if let Some(comment) = &preview.archive_comment {
        let _ = writeln!(
            text,
            "Archive comment · {} to {} bytes",
            comment.original_bytes, comment.output_bytes
        );
    }
    if let Some(encryption) = &preview.encryption {
        let _ = writeln!(text, "Encryption · {}", encryption.summary());
    }
    for entry in &preview.entries {
        let action = if entry.copy { "Copy" } else { "Edit" };
        let _ = writeln!(
            text,
            "{action} · entry {} · {}",
            entry.entry_id,
            escape_display(&entry.output_path)
        );
        if let Some(replacement) = &entry.replacement {
            let _ = writeln!(text, "  {} · {}", replacement.input, replacement.output);
        }
        if let Some(comment) = &entry.comment {
            let _ = writeln!(
                text,
                "  Entry comment · {} to {} bytes",
                comment.original_bytes, comment.output_bytes
            );
        }
        for (header, fields) in [("Local", &entry.local), ("Central", &entry.central)] {
            if let Some(utf8) = fields.utf8 {
                let _ = writeln!(text, "  {header} UTF-8 flag · {utf8}");
            }
            for id in &fields.removed_extra_fields {
                let _ = writeln!(text, "  {header} extra field 0x{id:04x} will be removed");
            }
        }
    }
    if let Some(stream) = &preview.stream {
        let _ = writeln!(
            text,
            "Compressed stream · {}, level {}",
            stream.format.name(),
            stream.level
        );
        if !stream.kept.is_empty() {
            let _ = writeln!(text, "  Keeps · {}", stream.kept.join(", "));
        }
        for change in &stream.changes {
            let _ = writeln!(text, "  Changes · {}", change.detail);
        }
    }
    let file = &preview.file_metadata;
    if let Some(mode) = &file.mode
        && mode.original != mode.output
    {
        let _ = writeln!(
            text,
            "Archive file mode {:04o} becomes {:04o}",
            mode.original, mode.output
        );
    }
    match &file.attributes {
        Some(attributes) => {
            for attr in attributes {
                let action = match attr.action {
                    RewriteAttributeAction::LeaveOnSource => "stays on the source",
                    RewriteAttributeAction::PreserveIfSupported => "carried if supported",
                    RewriteAttributeAction::SystemManaged => "system managed",
                };
                let name = match &attr.raw_name_hex {
                    Some(bytes) => format!("0x{bytes}"),
                    None => escape_display(&attr.name),
                };
                let _ = writeln!(text, "Archive file attribute {name} · {action}");
            }
        }
        None => text.push_str("Archive file attributes could not be verified.\n"),
    }
    let mark = match file.download_mark {
        RewriteDownloadMark::NotPresent => "absent",
        RewriteDownloadMark::CarryFromSource => "carry from the source if supported",
        RewriteDownloadMark::CarryFromReplacedFile => "carry from the replaced file if supported",
        RewriteDownloadMark::Unverified => "unverified",
    };
    let _ = writeln!(text, "Download mark · {mark}");
    if let Some(warning) = &preview.change_warning {
        let _ = writeln!(text, "Warning: {}", escape_display(&warning.notice));
    }
    for warning in &preview.input_warnings {
        let _ = writeln!(text, "Warning: {}", escape_display(warning));
    }
    text.push_str("Preview only.\n");
    text
}
