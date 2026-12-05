//! Headless filename decisions use the same bounded core preflight as the GUI.
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use arcforge_core::archive::{
    ArchiveEdits, ArchiveError, ArchiveSnapshot, CancellationToken, FilenameDecisionLimits,
    FilenameDecisionScope, FilenameEncoding, FilenameProfile, FilenameProfileError, NameState,
    escape_display, plan_utf8_conversion_with, preview_filename_policy_with_progress,
    write_filename_profile,
};

use super::{
    ArchiveOptions, Output, archive_error, json_output, rewrite_review, save_error, saved_text,
    write_metadata_policy,
};

pub(super) fn preview(
    snapshot: ArchiveSnapshot,
    options: &ArchiveOptions,
    cancel: &CancellationToken,
) -> Output {
    let source = Arc::new(snapshot);
    let scope = if options.entries.is_empty() {
        FilenameDecisionScope::Archive
    } else {
        FilenameDecisionScope::Entries(options.entries.iter().copied().collect())
    };
    // A selected group receives its own choice while every unselected entry
    // retains the baseline policy. Heterogeneous per-ID choices stay exact.
    let policy = if options.entries.is_empty() {
        options.policy.clone()
    } else {
        let mut policy = source.policy.clone();
        for &id in &options.entries {
            policy.entries.insert(id, options.policy.choice_for(id));
        }
        policy
    };
    // The user ran the command: the review has no entry, size, read or time
    // limit unless a script sets one.
    let limits = FilenameDecisionLimits {
        max_entries: usize::try_from(options.limits.max_entries).unwrap_or(usize::MAX),
        max_read_bytes: options.limits.max_read_bytes,
        operation_timeout: options.limits.operation_timeout,
        ..FilenameDecisionLimits::user_started()
    };
    let progress = super::work_progress::WorkLine::new("Checking filenames");
    let result = preview_filename_policy_with_progress(
        &source,
        ArchiveEdits {
            removed: &BTreeSet::new(),
            renamed: &BTreeMap::new(),
            utf8: &BTreeMap::new(),
            archive_comment: None,
            new_folders: &arcforge_core::archive::NewFolders::new(),
            files: &arcforge_core::archive::NO_STAGED_FILES,
        },
        &scope,
        &policy,
        &limits,
        cancel,
        progress.sink(),
    );
    progress.clear();
    let preview = match result {
        Ok(preview) => preview,
        Err(error) => return operation_error(&source, error, options.json),
    };
    if options.json {
        return super::tagged_json("filename_preview", &preview);
    }
    let mut text = format!(
        "Snapshot: {}\nMetadata revision: {}\nFilename policy can apply: {}\nPaths ready for placement: {}\n",
        preview.snapshot_id, preview.metadata_revision, preview.can_apply, preview.can_place
    );
    for row in &preview.rows {
        let _ = writeln!(
            text,
            "{}\t{} -> {}\t{:?}",
            row.entry_id,
            escape_display(&row.previous_path),
            escape_display(&row.proposed_path),
            row.state
        );
        if row.declarations_overridden {
            let _ = writeln!(
                text,
                "  Explicit choice overrides automatic filename declarations."
            );
        }
        for candidate in &row.evidence {
            let _ = writeln!(
                text,
                "  Evidence {}: {}",
                candidate.id,
                escape_display(&candidate.display)
            );
        }
        for diagnostic in row.diagnostics.iter().chain(&row.problems) {
            let _ = writeln!(text, "  {}", escape_display(diagnostic));
        }
    }
    for collision in &preview.collisions {
        let _ = writeln!(
            text,
            "Collision: {} (entries {:?})",
            escape_display(&collision.path),
            collision.entries
        );
    }
    text.push_str("No filename policy or archive bytes were changed.\n");
    Output { code: 0, text }
}

pub(super) fn export_profile(
    snapshot: &ArchiveSnapshot,
    options: &ArchiveOptions,
    cancel: &CancellationToken,
) -> Output {
    let result = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| FilenameProfileError::Io(error.to_string()))
        .and_then(|now| FilenameProfile::from_snapshot(snapshot, now.as_secs()))
        .and_then(|profile| {
            write_filename_profile(
                options.output.as_deref().expect("validated profile output"),
                &profile,
                cancel,
            )?;
            Ok(profile)
        });
    match result {
        Ok(profile) if options.json => json_output(&serde_json::json!({
            "kind":"filename_profile",
            "data":{
                "profile":profile,
                "destination":options.output.as_deref().expect("validated profile output").to_string_lossy(),
            },
        })),
        Ok(_) => Output {
            code: 0,
            text: format!(
                "Exported filename decisions to {}.\nMetadata revision: {}\nGUI history was not changed; load this profile explicitly with --filename-profile.\n",
                escape_display(
                    &options
                        .output
                        .as_deref()
                        .expect("validated profile output")
                        .to_string_lossy()
                ),
                snapshot.metadata_revision,
            ),
        },
        Err(error) => profile_error(error, options.json),
    }
}

pub(super) fn convert(
    snapshot: &ArchiveSnapshot,
    options: &ArchiveOptions,
    cancel: &CancellationToken,
) -> Output {
    let removed = BTreeSet::new();
    let renamed = BTreeMap::new();
    let existing = BTreeMap::new();
    let no_edits = ArchiveEdits {
        removed: &removed,
        renamed: &renamed,
        utf8: &existing,
        archive_comment: None,
        new_folders: &arcforge_core::archive::NewFolders::new(),
        files: &arcforge_core::archive::NO_STAGED_FILES,
    };
    // The user ran the command: the check has no entry, size, read or time
    // limit unless a script sets one.
    let progress = super::work_progress::WorkLine::new("Checking names for UTF-8");
    let planned = plan_utf8_conversion_with(
        snapshot,
        no_edits,
        &options.entries.iter().copied().collect(),
        options.comment_choice,
        &options.limits,
        cancel,
        progress.sink(),
    );
    progress.clear();
    let plan = match planned {
        Ok(plan) => plan,
        Err(error) => return operation_error(snapshot, error, options.json),
    };
    let edits = ArchiveEdits {
        utf8: &plan.conversions,
        ..no_edits
    };
    if options.dry_run {
        let rewrite = if options.has_save_target() && !plan.conversions.is_empty() {
            match options.rewrite_preview(snapshot, edits, cancel) {
                Ok(rewrite) => Some(rewrite),
                Err(error) => return save_operation_error(snapshot, error, options.json),
            }
        } else {
            None
        };
        if options.json {
            return rewrite_review::plan_json("convert_filenames_preview", &plan, rewrite);
        }
        let mut text = format!(
            "Snapshot: {}\nMetadata revision: {}\n",
            plan.snapshot_id, plan.metadata_revision
        );
        for row in &plan.rows {
            let _ = writeln!(
                text,
                "{}\t{} -> {}",
                row.entry_id,
                escape_display(&row.name_before),
                escape_display(&row.name_after)
            );
            let _ = writeln!(
                text,
                "  Entry comment: raw {} -> {} ({})",
                row.comment_before_hex,
                escape_display(&row.comment_after),
                row.comment_provenance
            );
            let _ = writeln!(
                text,
                "  Flags: local 0x{:04x}, central 0x{:04x} -> 0x{:04x}; removed Unicode fields: local {:?}, central {:?}; representation changed: {}",
                row.local_flags_before,
                row.central_flags_before,
                row.flags_after,
                row.removed_local_unicode_fields,
                row.removed_central_unicode_fields,
                row.representation_changed
            );
        }
        write_metadata_policy(&mut text, plan.metadata_policy);
        if let Some(rewrite) = rewrite {
            text.push_str(&rewrite_review::text(snapshot, &rewrite));
        }
        text.push_str("No output was created. Reuse the same policy and metadata revision to save the conversion.\n");
        return Output { code: 0, text };
    }
    let result = options.save_edits(snapshot, edits, cancel);
    match result {
        Ok(saved) if options.json => json_output(&serde_json::json!({
            "kind":"convert_filenames", "data":{"plan":plan,"report":saved.report},
        })),
        Ok(saved) => Output {
            code: 0,
            text: saved_text(
                format!(
                    "Saved {} ({} filename representations converted, {} records retained). CRC32 verified for retained payloads.",
                    escape_display(&saved.report.destination),
                    saved.report.entries_converted,
                    saved.report.entries_retained
                ),
                &saved.report,
            ),
        },
        Err(error) => save_operation_error(snapshot, error, options.json),
    }
}

/// A save command's error. Filename decisions keep their structured options;
/// every JSON error states whether anything was published.
pub(super) fn save_operation_error(
    snapshot: &ArchiveSnapshot,
    error: ArchiveError,
    json: bool,
) -> Output {
    if !matches!(error, ArchiveError::FilenameEncodingRequired(_)) {
        return save_error(error, json);
    }
    let mut output = operation_error(snapshot, error, json);
    if !json {
        output
            .text
            .push_str("arcforge-cli: no archive was replaced or created.\n");
    } else if let Ok(mut value) = serde_json::from_str::<serde_json::Value>(&output.text) {
        value["data"]["outcome"] = serde_json::json!("unchanged");
        output.text = format!("{value}\n");
    }
    output
}

pub(super) fn profile_error(error: FilenameProfileError, json: bool) -> Output {
    let text = if json {
        format!(
            "{}\n",
            serde_json::json!({
                "kind":"error", "data":{"exit_code":4,"error":{"kind":"filename_profile","detail":error}},
            })
        )
    } else {
        format!("arcforge-cli: {}\n", escape_display(&error.to_string()))
    };
    Output { code: 4, text }
}

/// Placement failures are actionable without stdin, hidden preferences, or a
/// generic continue switch. The original typed archive error stays unchanged.
pub(super) fn operation_error(
    snapshot: &ArchiveSnapshot,
    error: ArchiveError,
    json: bool,
) -> Output {
    let ArchiveError::FilenameEncodingRequired(ids) = &error else {
        return archive_error(error, json);
    };
    if !json {
        let mut output = archive_error(error, false);
        let _ = writeln!(
            output.text,
            "Review filename-preview --json. Choose --entry-encoding ID=ENCODING, --recover-entry ID=ENCODING, or --entry-name ID=CANDIDATE with --metadata-revision {}. Accept a provisional CP437 name with --entry-encoding ID=cp437.",
            snapshot.metadata_revision
        );
        return output;
    }
    let entries: Vec<_> = ids.iter().filter_map(|&id| snapshot.entry(id)).map(|entry| {
        serde_json::json!({
            "entry_id":entry.id,
            "state":entry.name.state,
            "display":entry.name.display,
            "accept_current_cp437":(entry.name.state == NameState::Provisional).then(|| format!("{}=cp437", entry.id)),
            "candidates":entry.name.candidates,
            "diagnostics":entry.name.diagnostics,
        })
    }).collect();
    Output {
        code: 4,
        text: format!(
            "{}\n",
            serde_json::json!({
                "kind":"error",
                "data":{
                    "exit_code":4,
                    "error":error,
                    "snapshot_id":snapshot.id,
                    "metadata_revision":snapshot.metadata_revision,
                    "filename_resolution":{
                        "schema_version":1,
                        "affected_entry_ids":ids,
                        "metadata_revision":snapshot.metadata_revision,
                        "preview_command":"filename-preview",
                        "revision_option":"--metadata-revision",
                        "fallback_option":"--entry-encoding ID=ENCODING",
                        "recovery_option":"--recover-entry ID=ENCODING",
                        "representation_option":"--entry-name ID=CANDIDATE",
                        "encodings":FilenameEncoding::ALL,
                        "entries":entries,
                    },
                },
            })
        ),
    }
}
