//! CI-only observation of real Windows/Linux Save dialogs and document alerts.
//!
//! Application readiness only proves that rfd has a pending request. A separate
//! OS observer must identify the dialog and its owner, capture actual pixels,
//! and cancel that same window before the parent acknowledges the scene.

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{
    Result, file_sha256, logged_command, native_png_dimensions, read_json, valid_source,
    validate_filename_workflow, validate_listing_state,
};

/// The headings of an extraction report.
const EXTRACTION_COMPLETE: &str = "Extraction complete";
const EXTRACTION_UNREAD: &str = "Some files were not extracted";

/// What scripts/capture_windows_dialog.ps1 reports for the review that it changed.
const KEEP_BOTH: &str = "Keep both (verified native selection)";
/// And for the review that opens with a new name chosen in each row.
const USE_NEW_NAME: &str = "Use new name (verified native selection)";

pub(super) fn capture(
    root: &Path,
    directory: &Path,
    scene: &str,
    app_pid: u32,
    observed: &Value,
) -> Value {
    capture_checked(root, directory, scene, app_pid, observed)
        .unwrap_or_else(|error| json!({"status": "unavailable", "reason": error.to_string()}))
}

/// Scene 35 exercises the real Win32 form, confirmation, and conflict
/// controls. Scene 36 then validates the resulting workspace state and binds
/// it to the same owned conflict window.
pub(super) fn capture_windows_extraction_options(
    root: &Path,
    directory: &Path,
    app_pid: u32,
    observed: &Value,
) -> Result<Value> {
    let form = &observed["native_extraction_form"];
    let window = form["window_id"]
        .as_u64()
        .filter(|id| *id != 0)
        .ok_or("the native Windows extraction options window is unavailable")?;
    let owner = form["parent_window_id"]
        .as_u64()
        .filter(|id| *id != 0 && *id != window)
        .ok_or("the native Windows extraction options owner is unavailable")?;
    let helper = root.join("scripts/capture_windows_dialog.ps1");
    // Both dialogs are observed while the same scene awaits acknowledgment.
    let deadline = Instant::now() + Duration::from_secs(40);
    let capture = |stem: &str, title: &str, kind: &str, labels: &[&str]| -> Result<Value> {
        let png = directory.join(format!("{stem}.png"));
        let mut command = Command::new("pwsh");
        command
            .args(["-NoProfile", "-NonInteractive", "-File"])
            .arg(&helper)
            .arg("-AppProcessId")
            .arg(app_pid.to_string())
            .args([
                "-Title",
                title,
                "-Kind",
                kind,
                "-Buttons",
                &labels.join("|"),
            ])
            .arg("-ExpectedOwner")
            .arg(owner.to_string())
            .arg("-Output")
            .arg(&png);
        match kind {
            "extraction-options" => {
                command.arg("-ExpectedWindow").arg(window.to_string());
            }
            "message-box" => {
                command.arg("-ConfirmExtraction");
            }
            _ => {}
        }
        command.current_dir(root);
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .filter(|remaining| !remaining.is_zero())
            .ok_or("the native Windows extraction transition exceeded its capture budget")?;
        logged_command(&mut command, directory, stem, remaining)?;
        let mut report = read_json(&directory.join(format!("{stem}.stdout.log")))?;
        let buttons = labels
            .iter()
            .map(|label| (*label).to_owned())
            .collect::<Vec<_>>();
        let role = if kind == "message-box" { "alert" } else { kind };
        validate_report(
            &report,
            app_pid,
            title,
            native_png_dimensions(&png, role == "alert")?,
            "windows",
            role,
            &buttons,
        )?;
        report["png"] = json!(format!("{stem}.png"));
        report["sha256"] = json!(file_sha256(&png)?);
        Ok(report)
    };
    let mut report = capture(
        "35-extract-options-native-window",
        "Extract archive",
        "extraction-options",
        &["Continue…", "Cancel"],
    )?;
    if report["window_id"] != window
        || report["parent_window_id"] != owner
        || report["cancellation"]["method"] != "WM_COMMAND/IDOK (verified native Continue button)"
    {
        return Err(
            "the observer did not continue from the expected Windows extraction form".into(),
        );
    }
    let confirmation = capture(
        "35-extract-confirmation-native-window",
        "ArcForge",
        "message-box",
        &["Extract", "Review Metadata…", "Cancel"],
    )?;
    if confirmation["parent_window_id"] != owner
        || confirmation["window_id"] == window
        || !closed_with(&confirmation, "Extract")
    {
        return Err(
            "the observer did not accept the matching Windows extraction confirmation".into(),
        );
    }
    let conflicts = capture(
        "36-extract-conflicts-native-window",
        "Items that need a choice",
        "extraction-conflicts",
        &["Extract", "Cancel"],
    )?;
    if conflicts["parent_window_id"] != owner
        || conflicts["window_id"] == window
        || conflicts["window_id"] == confirmation["window_id"]
    {
        return Err(
            "the native Windows conflict review did not have the same archive owner".into(),
        );
    }
    report["extraction_confirmation"] = confirmation;
    report["extraction_conflicts"] = conflicts;
    Ok(report)
}

pub(super) fn windows_extraction_conflict_capture<'a>(
    options_capture: &'a Value,
    observed: &Value,
) -> Result<&'a Value> {
    let capture = &options_capture["extraction_conflicts"];
    let reported = &observed["native_extraction_conflicts"];
    if capture["status"] != "captured"
        || capture["conflict_choice"] != KEEP_BOTH
        || capture["window_id"].as_u64().is_none_or(|id| id == 0)
        || capture["parent_window_id"]
            .as_u64()
            .is_none_or(|id| id == 0)
        || capture["window_id"] != reported["window_id"]
        || capture["parent_window_id"] != reported["parent_window_id"]
    {
        return Err(
            "the conflict choices did not come from the captured native Windows review".into(),
        );
    }
    Ok(capture)
}

/// Scene 162: the same review with a new name chosen in each row.
pub(super) fn capture_windows_new_names(
    root: &Path,
    directory: &Path,
    scene: &str,
    app_pid: u32,
    observed: &Value,
) -> Result<Value> {
    const TITLE: &str = "Items that need a choice";
    let identity = &observed["native_extraction_conflicts"];
    let owner = identity["parent_window_id"]
        .as_u64()
        .filter(|id| *id != 0 && Some(*id) != identity["window_id"].as_u64())
        .ok_or("the native Windows review of new names has no owner")?;
    let buttons = ["Extract".to_owned(), "Cancel".to_owned()];
    let stem = format!("{scene}-native-window");
    let png = directory.join(format!("{stem}.png"));
    let mut command = Command::new("pwsh");
    command
        .args(["-NoProfile", "-NonInteractive", "-File"])
        .arg(root.join("scripts/capture_windows_dialog.ps1"))
        .args(["-AppProcessId", &app_pid.to_string()])
        .args(["-Title", TITLE, "-Kind", "extraction-conflicts"])
        .args(["-Buttons", &buttons.join("|"), "-NewNames"])
        .args(["-ExpectedOwner", &owner.to_string()])
        .arg("-Output")
        .arg(&png)
        .current_dir(root);
    logged_command(&mut command, directory, &stem, Duration::from_secs(31))?;
    let mut report = read_json(&directory.join(format!("{stem}.stdout.log")))?;
    validate_report(
        &report,
        app_pid,
        TITLE,
        native_png_dimensions(&png, false)?,
        "windows",
        "extraction-conflicts",
        &buttons,
    )?;
    if report["conflict_choice"] != USE_NEW_NAME {
        return Err("the captured review does not start with new names".into());
    }
    if report["window_id"] != identity["window_id"]
        || report["parent_window_id"] != identity["parent_window_id"]
    {
        return Err("the captured review of new names is another window".into());
    }
    report["png"] = json!(format!("{stem}.png"));
    report["sha256"] = json!(file_sha256(&png)?);
    Ok(report)
}

pub(super) fn capture_windows_extraction_progress(
    root: &Path,
    directory: &Path,
    scene: &str,
    app_pid: u32,
    observed: &Value,
) -> Result<Value> {
    let identity = &observed["native_extraction_progress"];
    let window = identity["window_id"]
        .as_u64()
        .filter(|id| *id != 0)
        .ok_or("the native Windows extraction progress window is unavailable")?;
    let owner = identity["parent_window_id"]
        .as_u64()
        .filter(|id| *id != 0 && *id != window)
        .ok_or("the native Windows extraction progress owner is unavailable")?;
    let background = scene == "127-extract-writing-progress";
    let buttons: Vec<String> = if background {
        vec!["Continue in background".into(), "Cancel extraction".into()]
    } else {
        vec!["Cancel extraction".into()]
    };
    let stem = format!("{scene}-native-window");
    let png = directory.join(format!("{stem}.png"));
    let mut command = Command::new("pwsh");
    command
        .args(["-NoProfile", "-NonInteractive", "-File"])
        .arg(root.join("scripts/capture_windows_dialog.ps1"))
        .args(["-AppProcessId", &app_pid.to_string()])
        .args(["-Title", "Extract archive", "-Kind", "extraction-progress"])
        .args(["-Buttons", &buttons.join("|")])
        .args(["-ExpectedWindow", &window.to_string()])
        .args(["-ExpectedOwner", &owner.to_string()])
        .arg("-Output")
        .arg(&png)
        .current_dir(root);
    if background {
        command.arg("-ContinueInBackground");
    }
    logged_command(&mut command, directory, &stem, Duration::from_secs(31))?;
    let mut report = read_json(&directory.join(format!("{stem}.stdout.log")))?;
    validate_report(
        &report,
        app_pid,
        "Extract archive",
        native_png_dimensions(&png, false)?,
        "windows",
        "extraction-progress",
        &buttons,
    )?;
    if report["window_id"] != window || report["parent_window_id"] != owner {
        return Err(
            "the observer did not act on the identified Windows extraction progress window".into(),
        );
    }
    report["png"] = json!(format!("{stem}.png"));
    report["sha256"] = json!(file_sha256(&png)?);
    Ok(report)
}

pub(super) fn capture_linux_extraction_progress(
    root: &Path,
    directory: &Path,
    scene: &str,
    app_pid: u32,
    observed: &Value,
) -> Result<Value> {
    let helper_pid = observed["linux_extraction_progress_pid"]
        .as_u64()
        .filter(|&pid| pid != 0 && pid != u64::from(app_pid))
        .ok_or("the GTK extraction progress helper is unavailable")?;
    let background = scene == "127-extract-writing-progress";
    let action = if background { "background" } else { "cancel" };
    let method = if background {
        "GTK Continue in Background"
    } else {
        "WM_DELETE_WINDOW"
    };
    let stem = format!("{scene}-native-window");
    let png = directory.join(format!("{stem}.png"));
    let mut command = Command::new("python3");
    command
        .arg(root.join("scripts/capture_linux_dialog.py"))
        .args([
            "--app-pid",
            &app_pid.to_string(),
            "--title",
            "Extract Archive",
            "--kind",
            "message-box",
            "--extraction-progress",
            action,
            "--expected-helper-pid",
            &helper_pid.to_string(),
        ])
        .arg("--output")
        .arg(&png)
        .current_dir(root);
    logged_command(&mut command, directory, &stem, Duration::from_secs(30))?;
    let mut report = read_json(&directory.join(format!("{stem}.stdout.log")))?;
    let [width, height] = native_png_dimensions(&png, false)?;
    if report["status"] != "captured"
        || report["window_role"] != "extraction-progress"
        || report["process_id"] != helper_pid
        || report["parent_process_id"] != app_pid
        || report["ownership_verified"] != true
        || report["cancellation"]["method"] != method
        || report["cancellation"]["window_closed"] != true
        || report["pixel_dimensions"] != json!([width, height])
    {
        return Err(
            "the Linux observer did not complete the matching owned progress action".into(),
        );
    }
    report["png"] = json!(format!("{stem}.png"));
    report["sha256"] = json!(file_sha256(&png)?);
    Ok(report)
}

fn capture_checked(
    root: &Path,
    directory: &Path,
    scene: &str,
    app_pid: u32,
    observed: &Value,
) -> Result<Value> {
    let title = validate_request(observed, scene, app_pid)?;
    let alert = super::alert_scene(scene);
    // The password prompt is a dialog with a secure field, not a task
    // dialog or a question: the observer checks the field as well.
    let password = super::password_scene(scene);
    let wait_for_expiry = scene == "50-save-review";
    let open_agenda = scene == "52-add-picker";
    let stage_changes = matches!(scene, "53-add-picked-review" | "122-editor-add-review");
    let update_archive = scene == "110-editor-update";
    // Scene 152 renames in the Direct Mode this answer turns on.
    let turn_on_direct_mode = scene == super::workflows::DIRECT_ALERT_SCENE;
    // Scene 56's save panel is captured and canceled; the review it returns
    // to opens Options…, Compression… in the application before scene 57.
    // Scenes 73, 93, 94 and 155 have no action here: the observer cancels
    // them, so nothing is written.
    let creation_action = match scene {
        "55-new-archive-review" | "58-new-archive-destination" | "59-new-archive-error" => {
            Some(("ChooseDestination", "Choose Destination…"))
        }
        "57-new-archive-method" => Some(("Store", "Store")),
        "66-new-stream-default-level" => Some(("StreamOtherLevels", "Other Levels…")),
        "67-new-stream-level" => Some(("StreamLevel0", "Level 0")),
        "68-new-stream-review" => Some(("ChooseStreamDestination", "Choose Destination…")),
        "72-new-rar-solid" => Some(("RarSolid", "Solid")),
        _ => None,
    }
    .map(|(action, label)| (action, super::os_case(std::env::consts::OS, label)));
    let memory_action = match scene {
        "107-memory-open-alert" => Some((
            "OpenAnyway",
            super::os_case(std::env::consts::OS, "Open Anyway"),
        )),
        "108-memory-alert" | "157-memory-extract-alert" => {
            Some(("Continue", "Continue".to_owned()))
        }
        _ => None,
    };
    let extract_metadata = matches!(scene, "98-appledouble-review" | "125-editor-extract-review");
    // What the report's heading must say, by the name the observers use.
    let extraction_report = match scene {
        "99-appledouble-report" | "126-editor-extract-report" | "158-memory-extracted" => {
            Some(("complete", EXTRACTION_COMPLETE))
        }
        "163-extract-unread-report" => Some(("unread", EXTRACTION_UNREAD)),
        _ => None,
    };
    let buttons = alert_buttons(observed);
    let role = if password {
        "password-prompt"
    } else if alert {
        "alert"
    } else if open_agenda {
        "open-panel"
    } else {
        "save-panel"
    };
    let kind = if alert { "message-box" } else { role };
    let stem = format!("{scene}-native-window");
    let png = directory.join(format!("{stem}.png"));
    let helper = if cfg!(windows) {
        "scripts/capture_windows_dialog.ps1"
    } else if cfg!(target_os = "linux") {
        "scripts/capture_linux_dialog.py"
    } else {
        return Err("external native-dialog capture requires Windows or Linux".into());
    };
    let mut command = if cfg!(windows) {
        let mut command = Command::new("pwsh");
        command
            .args(["-NoProfile", "-NonInteractive", "-File"])
            .arg(root.join(helper))
            .arg("-AppProcessId")
            .arg(app_pid.to_string())
            .arg("-Title")
            .arg(title)
            .arg("-Kind")
            .arg(kind)
            .arg("-Buttons")
            .arg(buttons.join("|"))
            .arg("-Output")
            .arg(&png);
        command
    } else {
        // apt installs the X11/Pillow bindings for the system interpreter.
        let mut command = Command::new("/usr/bin/python3");
        command
            .arg(root.join(helper))
            .arg("--app-pid")
            .arg(app_pid.to_string())
            .arg("--title")
            .arg(title)
            .arg("--kind")
            .arg(kind)
            .arg("--output")
            .arg(&png);
        command
    };
    if wait_for_expiry {
        command.arg(if cfg!(windows) {
            "-WaitForExpiry"
        } else {
            "--wait-for-expiry"
        });
    }
    if password {
        command.arg(if cfg!(windows) {
            "-PasswordPrompt"
        } else {
            "--password-prompt"
        });
    }
    if open_agenda {
        command.arg(if cfg!(windows) {
            "-OpenAgenda"
        } else {
            "--open-agenda"
        });
    } else if stage_changes {
        command.arg(if cfg!(windows) {
            "-StageChanges"
        } else {
            "--stage-changes"
        });
    } else if update_archive {
        command.arg(if cfg!(windows) {
            "-UpdateArchive"
        } else {
            "--update-archive"
        });
    } else if turn_on_direct_mode {
        command.arg(if cfg!(windows) {
            "-TurnOnDirectMode"
        } else {
            "--turn-on-direct-mode"
        });
    } else if let Some((action, _)) = &creation_action {
        command
            .arg(if cfg!(windows) {
                "-CreationAction"
            } else {
                "--creation-action"
            })
            .arg(action);
    } else if let Some((action, _)) = &memory_action {
        command
            .arg(if cfg!(windows) {
                "-MemoryAction"
            } else {
                "--memory-action"
            })
            .arg(action);
    } else if extract_metadata {
        command.arg(if cfg!(windows) {
            "-ExtractWithMetadata"
        } else {
            "--extract-with-metadata"
        });
    } else if let Some((report, _)) = extraction_report {
        command
            .arg(if cfg!(windows) {
                "-ExtractionReport"
            } else {
                "--extraction-report"
            })
            .arg(report);
    } else if cfg!(windows) && scene == "64-write-limits" {
        // The Windows helper checks the sentence-case buttons (#502).
        command.arg("-WriteLimits");
    } else if cfg!(windows) && scene == "100-macos-metadata-choice" {
        // And the two choices Windows offers, in sentence case (#494).
        command.arg("-MacMetadata");
    }
    command.current_dir(root);
    logged_command(&mut command, directory, &stem, Duration::from_secs(35))?;
    let mut report = read_json(&directory.join(format!("{stem}.stdout.log")))?;
    let dimensions = native_png_dimensions(&png, alert)?;
    validate_report(
        &report,
        app_pid,
        title,
        dimensions,
        std::env::consts::OS,
        role,
        &buttons,
    )?;
    if wait_for_expiry {
        if report["cancellation"]["method"] != "observed application dismissal" {
            return Err("the Save review observer did not let the dialog expire".into());
        }
        if cfg!(windows) && !windows_expiry_owner_ready(&report) {
            return Err("Windows did not observe the native archive owner recover".into());
        }
    }
    let open_method = if cfg!(windows) {
        "IFileOpenDialog Open"
    } else {
        "GTK FileChooser Open"
    };
    let staged = if cfg!(windows) {
        closed_with(&report, "Stage Changes")
    } else {
        report["cancellation"]["method"] == "GTK Stage Changes mnemonic"
    };
    if (open_agenda
        && (report["selected_fixture"] != "Agenda.txt"
            || report["cancellation"]["method"] != open_method))
        || (stage_changes && !staged)
    {
        return Err("the observer did not invoke the expected native Add control".into());
    }
    if update_archive && !closed_with(&report, "Update") {
        return Err("the observer did not approve the native editor update".into());
    }
    // windows_alert_buttons validates the exact activation method and button IDs.
    if turn_on_direct_mode && !cfg!(windows) && report["cancellation"]["method"] != "GTK Turn On" {
        return Err("the observer did not turn Direct Mode on in its native alert".into());
    }
    if let Some((_, label)) = &creation_action
        && !closed_with(&report, label)
    {
        return Err("the observer did not invoke the expected native New Archive control".into());
    }
    // Scene 155's review is canceled: its Cancel button on Windows, the
    // window's close request on Linux, never one of its actions.
    if scene == "155-created-links-review" && !canceled_without_action(&report) {
        return Err("the observer did not cancel the native review of the links".into());
    }
    if scene == "156-memory-extract-cancel" && !canceled_without_action(&report) {
        return Err("the observer did not cancel the first extraction memory question".into());
    }
    if let Some((_, label)) = &memory_action
        && !closed_with(&report, label)
    {
        return Err("the observer did not approve the native memory request".into());
    }
    if extract_metadata && !closed_with(&report, "Extract with Metadata") {
        return Err("the observer did not confirm the extraction metadata review".into());
    }
    // The Windows report's Done action is checked together with its button
    // evidence in validate_report.
    if extraction_report.is_some()
        && cfg!(target_os = "linux")
        && report["cancellation"]["method"] != "GTK Done"
    {
        return Err("the observer did not dismiss the extraction report with Done".into());
    }
    if let Some((_, heading)) = extraction_report
        && cfg!(windows)
        && report["extraction_report_heading"] != heading
    {
        return Err(format!("the observer did not find the report “{heading}”").into());
    }
    report["png"] = json!(format!("{stem}.png"));
    report["sha256"] = json!(file_sha256(&png)?);
    report["helper"] = json!(helper);
    report["helper_sha256"] = json!(file_sha256(&root.join(helper))?);
    Ok(report)
}

/// How the Windows observer presses a button whose ID UI Automation did not
/// report (#981).
fn invoked(label: &str) -> String {
    format!("UI Automation Invoke (verified {label} button)")
}

/// Whether the observer closed the alert with its action `label`.
fn closed_with(report: &Value, label: &str) -> bool {
    let method = &report["cancellation"]["method"];
    if cfg!(windows) {
        *method == format!("TaskDialog {label}") || *method == invoked(label)
    } else {
        *method == format!("GTK {label}")
    }
}

/// Whether the observer closed the alert with Cancel rather than an
/// action: the TaskDialog's Cancel button on Windows, `WM_DELETE_WINDOW`
/// on Linux.
fn canceled_without_action(report: &Value) -> bool {
    let method = report["cancellation"]["method"]
        .as_str()
        .unwrap_or_default();
    if cfg!(windows) {
        method.starts_with("TDM_CLICK_BUTTON (verified Cancel ")
            || method == "WM_COMMAND/IDCANCEL (verified native Cancel button)"
            || method == invoked("Cancel")
    } else {
        method == "WM_DELETE_WINDOW"
    }
}

fn windows_expiry_owner_ready(report: &Value) -> bool {
    report["owner_disabled_during_review"] == true
        && report["owner_enabled_after_close"] == true
        && (report["owner_foreground_after_close"] == true
            || (report["dialog_was_foreground"] == false
                && report["foreign_foreground_unchanged"] == true))
}

fn validate_request<'a>(value: &'a Value, scene: &str, app_pid: u32) -> Result<&'a str> {
    let alert = super::alert_scene(scene);
    let request = &value[if alert {
        "native_alert"
    } else {
        "native_panel"
    }];
    let title = if alert {
        &request["expected_title"]
    } else {
        &value["native_picker_title"]
    };
    let title = title.as_str().filter(|title| {
        !title.is_empty() && title.len() <= 512 && !title.chars().any(char::is_control)
    });
    if !(alert
        || matches!(
            scene,
            "14-listing-save-panel"
                | "26-filename-conversion-save-panel"
                | "52-add-picker"
                | "56-new-archive-format"
        ))
        || value["theme"] != super::expected_theme(scene)
        || !matches!(std::env::consts::OS, "windows" | "linux")
        || !valid_source(value, scene)
        || value["process_id"].as_u64() != Some(u64::from(app_pid))
        || value["capture_kind"]
            != if alert {
                "native-alert-request"
            } else {
                "native-panel-request"
            }
        || value["rendered_frames_after_ready"] != 0
        || !value["pixel_dimensions"].is_null()
        || request["observation"] != "external"
        || request["expected_title"].as_str() != title
        || (alert && title.is_none_or(|title| !alert_title(value, title)))
        || title.is_none()
    {
        return Err("native dialog capture lacks a matching application request".into());
    }
    if alert {
        super::validate_alert_state(value, scene)?;
    } else if scene == "52-add-picker" {
        if title != Some("Add Files") {
            return Err("the archive did not request the native Add Files picker".into());
        }
        super::validate_add_state(value, scene)?;
    } else if scene == "26-filename-conversion-save-panel" {
        validate_filename_workflow(value, scene)?;
    } else if scene == "56-new-archive-format" {
        super::validate_new_archive_panel(value)?;
    } else {
        validate_listing_state(value, false)?;
    }
    Ok(title.expect("bounded title validated"))
}

/// The buttons the scene's alert shows, left to right: the password
/// prompt's OK and Cancel, the open-failure alert's actions then Cancel,
/// the test alert's actions then OK, the memory alert's Continue then
/// Cancel, an alert about temporary copies'
/// actions then Cancel, a RAR check's actions then Cancel or a RAR
/// repair's then OK, or the unsaved-changes alert's choices.
fn alert_buttons(observed: &Value) -> Vec<String> {
    let listed = |actions: &Vec<Value>, last: &'static str| {
        actions
            .iter()
            .filter_map(Value::as_str)
            .chain([last])
            .map(str::to_owned)
            .collect()
    };
    if let Some(buttons) = observed["password_prompt"]["buttons"].as_array() {
        return buttons
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
    }
    if let Some(actions) = observed["zip_write_limits"]["actions"].as_array() {
        return listed(actions, "Cancel");
    }
    if let Some(actions) = observed["conversion_review"]["actions"].as_array() {
        return listed(actions, "Cancel");
    }
    if let Some(actions) = observed["open_choice"]["actions"].as_array() {
        return listed(actions, "Cancel");
    }
    if let Some(actions) = observed["direct_mode_alert"]["actions"].as_array() {
        return listed(actions, "Cancel");
    }
    if let Some(actions) = observed["mac_metadata"]["actions"].as_array() {
        return listed(actions, "Cancel");
    }
    if let Some(actions) = observed["change_alert"]["actions"].as_array() {
        return listed(actions, "Cancel");
    }
    if let Some(actions) = observed["save_review"]["actions"].as_array() {
        return listed(actions, "Cancel");
    }
    if let Some(actions) = observed["new_archive_review"]["actions"].as_array() {
        return listed(actions, "Cancel");
    }
    if let Some(actions) = observed["appledouble_review"]["actions"].as_array() {
        return listed(actions, "Cancel");
    }
    for report in ["appledouble_report", "memory_extraction", "unread_report"] {
        if let Some(actions) = observed[report]["actions"].as_array() {
            return listed(actions, "Done");
        }
    }
    if let Some(actions) = observed["editor_extraction"]["actions"].as_array() {
        let dismiss = if observed["editor_extraction"]["question"] == "Extraction complete" {
            "Done"
        } else {
            "Cancel"
        };
        return listed(actions, dismiss);
    }
    if let Some(actions) = observed["add_review"]["actions"].as_array() {
        return listed(actions, "Cancel");
    }
    for alert in ["test_failure", "message_export"] {
        if let Some(actions) = observed[alert]["actions"].as_array() {
            return listed(actions, "OK");
        }
    }
    if let Some(actions) = observed["memory_alert"]["actions"].as_array() {
        return listed(actions, "Cancel");
    }
    if let Some(actions) = observed["editor_update"]["actions"].as_array() {
        return listed(actions, "Cancel");
    }
    if let Some(actions) = observed["temporary_alert"]["actions"].as_array() {
        return listed(actions, "Cancel");
    }
    let recovery = &observed["recovery_alert"];
    if let Some(actions) = recovery["actions"].as_array() {
        return listed(
            actions,
            if recovery["dismiss"] == "OK" {
                "OK"
            } else {
                "Cancel"
            },
        );
    }
    match observed["open_failure"]["actions"].as_array() {
        Some(actions) => listed(actions, "Cancel"),
        None => ["Save", "Don't Save", "Cancel"].map(str::to_owned).to_vec(),
    }
}

/// Windows and the GTK alert helper caption the alert "ArcForge". zenity 4
/// makes the question its heading and window title; older zenity versions
/// use "ArcForge".
fn alert_title(value: &Value, title: &str) -> bool {
    title == "ArcForge"
        || (cfg!(target_os = "linux")
            && (value["archive_name"].as_str().is_some_and(|name| {
                title == format!("Do you want to save the changes you made to “{name}”?")
            }) || value["open_failure"]["question"] == title
                || value["test_failure"]["question"] == title
                || value["memory_alert"]["question"] == title
                || value["add_review"]["question"] == title
                || value["save_review"]["question"] == title
                || value["zip_write_limits"]["question"] == title
                || value["mac_metadata"]["question"] == title
                || value["conversion_review"]["question"] == title
                || value["open_choice"]["question"] == title
                || value["direct_mode_alert"]["question"] == title
                || value["new_archive_review"]["question"] == title
                || value["appledouble_review"]["question"] == title
                || value["appledouble_report"]["question"] == title
                || value["memory_extraction"]["question"] == title
                || value["unread_report"]["question"] == title
                || value["change_alert"]["question"] == title
                || value["message_export"]["question"] == title
                || value["editor_update"]["question"] == title
                || value["editor_extraction"]["question"] == title
                || value["temporary_alert"]["question"] == title
                || value["recovery_alert"]["question"] == title))
}

/// UI Automation can leave out the IDs of a task dialog's buttons. Their
/// labels and order are still those of the alert, and the observer presses
/// the button it checked. Never substitute an expected numeric ID for a
/// missing one.
fn windows_alert_buttons(value: &Value, buttons: &[String], ids: &[u64]) -> bool {
    if value["button_labels"] != json!(buttons) {
        return false;
    }
    let report = buttons == ["Copy destination", "Done"];
    let direct = buttons == ["Turn On", "Cancel"];
    let Some(observed) = value["button_ids"].as_array() else {
        return false;
    };
    let missing = observed.iter().any(|id| id == 0);
    if !report && !direct && !missing {
        return value["button_ids"] == json!(ids);
    }
    let Some(automation) = value["button_automation_ids"].as_array() else {
        return false;
    };
    let method = value["cancellation"]["method"].as_str().unwrap_or_default();
    let method_verified = match (direct, report, missing) {
        (true, _, true) => method == invoked("Turn On"),
        (true, _, false) => method == "TaskDialog Turn On",
        (_, true, true) => method == invoked("Done"),
        (_, true, false) => method == "TDM_CLICK_BUTTON (verified Done button 2)",
        // The scene checks which button it was, or that the alert expired.
        _ => {
            method == "observed application dismissal"
                || buttons.iter().any(|label| method == invoked(label))
        }
    };
    let heading_verified = if report {
        // The caller knows which of the two its scene shows.
        [EXTRACTION_COMPLETE, EXTRACTION_UNREAD]
            .iter()
            .any(|heading| value["extraction_report_heading"] == *heading)
    } else {
        !direct
            || !missing
            || value["direct_mode_heading"]
                == format!(
                    "Turn on Direct Mode for “{}”?",
                    super::workflows::DIRECT_FIXTURE
                )
    };
    heading_verified
        && method_verified
        && observed.len() == ids.len()
        && automation.len() == ids.len()
        && observed
            .iter()
            .zip(automation)
            .zip(ids)
            .all(|((id, automation), expected)| {
                if id == 0 {
                    automation == ""
                } else {
                    id == *expected && *automation == format!("CommandButton_{expected}")
                }
            })
}

fn validate_report(
    value: &Value,
    app_pid: u32,
    title: &str,
    dimensions: [u32; 2],
    os: &str,
    role: &str,
    buttons: &[String],
) -> Result<()> {
    // TaskDialog numbers custom buttons from 100; Cancel is IDCANCEL.
    let ids: Vec<u64> = (100..)
        .take(buttons.len().saturating_sub(1))
        .chain([2])
        .collect();
    let window = value["window_id"].as_u64().filter(|id| *id != 0);
    let parent = value["parent_window_id"].as_u64().filter(|id| *id != 0);
    let process = value["process_id"]
        .as_u64()
        .filter(|pid| *pid != 0 && *pid <= u64::from(u32::MAX));
    let background = role == "extraction-progress"
        && buttons
            .first()
            .is_some_and(|label| label == "Continue in background");
    let action_verified = if role == "extraction-conflicts" {
        value["cancellation"].is_null()
            && (value["conflict_choice"] == KEEP_BOTH || value["conflict_choice"] == USE_NEW_NAME)
            && value["owner_disabled_during_review"] == true
    } else if background {
        value["cancellation"].is_null()
            && value["background"]["window_closed"] == true
            && value["background"]["method"]
                == "WM_COMMAND/107 (verified native Continue in background button)"
            && value["owner_enabled_after_close"] == true
    } else {
        value["cancellation"]["window_closed"] == true
            && value["cancellation"]["method"]
                .as_str()
                .is_some_and(|method| !method.is_empty())
    };
    if value["status"] != "captured"
        || value["os"] != os
        || value["capture_kind"] != "native-window"
        || value["native_window_chrome"] != true
        || !matches!(
            role,
            "save-panel"
                | "open-panel"
                | "alert"
                | "password-prompt"
                | "extraction-options"
                | "extraction-conflicts"
                | "extraction-progress"
        )
        || value["window_role"] != role
        || value["ownership_verified"] != true
        || value["app_process_id"].as_u64() != Some(u64::from(app_pid))
        || value["parent_process_id"].as_u64() != Some(u64::from(app_pid))
        || value["title"] != title
        || window.is_none()
        || parent.is_none()
        || window == parent
        || process.is_none()
        || value["capture_api"].as_str().is_none_or(str::is_empty)
        || value["window_class"].as_str().is_none_or(str::is_empty)
        || value["pixel_dimensions"] != json!(dimensions)
        || value["bounds"]["width"].as_u64() != Some(u64::from(dimensions[0]))
        || value["bounds"]["height"].as_u64() != Some(u64::from(dimensions[1]))
        || value["bounds"]["x"].as_i64().is_none()
        || value["bounds"]["y"].as_i64().is_none()
        || !action_verified
    {
        return Err("native dialog capture lacks verified window, pixels or cancellation".into());
    }
    match os {
        "windows"
            if process == Some(u64::from(app_pid))
                && value["window_class"] == "#32770"
                && value["native_controls_verified"] == true
                && (role != "open-panel" || value["dialog_backend"] == "IFileOpenDialog")
                && (role != "alert"
                    || (value["dialog_backend"] == "TaskDialogIndirect"
                        && windows_alert_buttons(value, buttons, &ids)))
                && (role != "extraction-options"
                    || (value["dialog_backend"] == "DialogBoxIndirectParamW"
                        && value["extraction_draft_validation"] == true
                        && value["button_labels"] == json!(buttons)
                        && value["button_ids"] == json!([1, 2])))
                && (role != "extraction-conflicts"
                    || (value["dialog_backend"] == "DialogBoxIndirectParamW"
                        && value["button_labels"] == json!(buttons)
                        && value["button_ids"] == json!([1, 2])
                        && ["SysListView32", "ComboBox"].iter().all(|class| {
                            value["native_control_classes"].as_array().is_some_and(|classes| {
                                classes.iter().any(|entry| entry.as_str() == Some(class))
                            })
                        })))
                && (role != "extraction-progress"
                    || (value["dialog_backend"] == "DialogBoxIndirectParamW"
                        && value["owner_disabled_during_review"] == true
                        && value["button_labels"] == json!(buttons)
                        && (if background {
                            value["button_ids"] == json!([107, 2])
                        } else {
                            value["button_ids"] == json!([2])
                                && value["cancellation"]["method"] == "WM_COMMAND/IDCANCEL (verified native Cancel extraction button)"
                        })
                        && value["native_control_classes"].as_array().is_some_and(|classes| {
                            classes.iter().any(|entry| entry == "msctls_progress32")
                        })))
                // The password dialog is a dialog template with OK and
                // Cancel under the IDs Enter and Escape send.
                && (role != "password-prompt"
                    || (value["dialog_backend"] == "DialogBoxIndirectParamW"
                        && value["password_field_verified"] == true
                        && value["button_labels"] == json!(buttons)
                        && value["button_ids"] == json!([1, 2]))) =>
        {
            Ok(())
        }
        "linux"
            if process != Some(u64::from(app_pid))
                && ((matches!(role, "save-panel" | "open-panel")
                    && value["dialog_backend"] == "xdg-desktop-portal-gtk"
                    && value["transient_for_verified"] == true)
                    || (matches!(role, "alert" | "password-prompt")
                        && value["dialog_backend"] == "arcforge-alert-gtk"
                        && value["parent_process_verified"] == true
                        && value["transient_for_verified"] == true
                        && (role != "password-prompt"
                            || value["password_field_verified"] == true))) =>
        {
            Ok(())
        }
        _ => Err("native dialog capture did not prove the platform dialog's ownership".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Scene 155's review is closed with Cancel, never with one of its
    /// actions, so nothing is written.
    #[test]
    fn the_links_review_counts_as_canceled_only_through_cancel() {
        let closed =
            |method: &str| json!({"cancellation": {"method": method, "window_closed": true}});
        let cancel = if cfg!(windows) {
            "TDM_CLICK_BUTTON (verified Cancel button 2)"
        } else {
            "WM_DELETE_WINDOW"
        };
        assert!(canceled_without_action(&closed(cancel)));
        let action = if cfg!(windows) {
            "TaskDialog Choose destination…"
        } else {
            "GTK Choose Destination…"
        };
        assert!(!canceled_without_action(&closed(action)));
        assert!(!canceled_without_action(&json!({})));
    }

    #[test]
    fn windows_extraction_form_requires_verified_native_draft_edits() {
        let mut form = report("windows");
        form["title"] = json!("Extract archive");
        form["window_role"] = json!("extraction-options");
        form["dialog_backend"] = json!("DialogBoxIndirectParamW");
        form["button_labels"] = json!(["Continue…", "Cancel"]);
        form["button_ids"] = json!([1, 2]);
        let buttons = ["Continue…".to_owned(), "Cancel".to_owned()];
        let verify = |value: &Value| {
            validate_report(
                value,
                41,
                "Extract archive",
                [800, 600],
                "windows",
                "extraction-options",
                &buttons,
            )
        };
        assert!(verify(&form).is_err());
        form["extraction_draft_validation"] = json!(true);
        assert!(verify(&form).is_ok());
        form["button_ids"] = json!([100, 2]);
        assert!(verify(&form).is_err());
    }

    #[test]
    fn windows_extraction_conflicts_require_native_choice_and_matching_window() {
        let mut review = report("windows");
        review["title"] = json!("Items that need a choice");
        review["window_role"] = json!("extraction-conflicts");
        review["dialog_backend"] = json!("DialogBoxIndirectParamW");
        review["button_labels"] = json!(["Extract", "Cancel"]);
        review["button_ids"] = json!([1, 2]);
        review["native_control_classes"] = json!(["SysListView32", "ComboBox"]);
        let buttons = ["Extract".to_owned(), "Cancel".to_owned()];
        let verify = |value: &Value| {
            validate_report(
                value,
                41,
                "Items that need a choice",
                [800, 600],
                "windows",
                "extraction-conflicts",
                &buttons,
            )
        };
        assert!(verify(&review).is_err());
        review["cancellation"] = Value::Null;
        review["owner_disabled_during_review"] = json!(true);
        assert!(verify(&review).is_err());
        for choice in [USE_NEW_NAME, KEEP_BOTH] {
            review["conflict_choice"] = json!(choice);
            assert!(verify(&review).is_ok());
        }
        review["owner_disabled_during_review"] = json!(false);
        assert!(verify(&review).is_err());
        review["owner_disabled_during_review"] = json!(true);

        let mut observed = json!({"native_extraction_conflicts": {
            "window_id": review["window_id"], "parent_window_id": review["parent_window_id"],
        }});
        let mut options = json!({"extraction_conflicts": review});
        assert!(windows_extraction_conflict_capture(&options, &observed).is_ok());
        options["extraction_conflicts"]["conflict_choice"] = json!(USE_NEW_NAME);
        assert!(windows_extraction_conflict_capture(&options, &observed).is_err());
        options["extraction_conflicts"]["conflict_choice"] = json!(KEEP_BOTH);
        observed["native_extraction_conflicts"]["window_id"] = json!(999);
        assert!(windows_extraction_conflict_capture(&options, &observed).is_err());

        let mut missing_list = review;
        missing_list["native_control_classes"] = json!(["ComboBox"]);
        assert!(verify(&missing_list).is_err());
    }

    #[test]
    fn windows_background_capture_requires_the_background_button_and_a_reenabled_owner() {
        let mut progress = report("windows");
        progress["title"] = json!("Extract archive");
        progress["window_role"] = json!("extraction-progress");
        progress["dialog_backend"] = json!("DialogBoxIndirectParamW");
        progress["button_labels"] = json!(["Continue in background", "Cancel extraction"]);
        progress["button_ids"] = json!([107, 2]);
        progress["native_control_classes"] = json!(["msctls_progress32"]);
        progress["owner_disabled_during_review"] = json!(true);
        progress["owner_enabled_after_close"] = json!(true);
        progress["cancellation"] = Value::Null;
        progress["background"] = json!({
            "method": "WM_COMMAND/107 (verified native Continue in background button)",
            "window_closed": true,
        });
        let buttons = [
            "Continue in background".to_owned(),
            "Cancel extraction".to_owned(),
        ];
        let verify = |value: &Value| {
            validate_report(
                value,
                41,
                "Extract archive",
                [800, 600],
                "windows",
                "extraction-progress",
                &buttons,
            )
        };
        assert!(verify(&progress).is_ok());
        for (field, invalid) in [
            ("background", Value::Null),
            ("button_ids", json!([100, 2])),
            ("owner_enabled_after_close", json!(false)),
        ] {
            let mut changed = progress.clone();
            changed[field] = invalid;
            assert!(verify(&changed).is_err());
        }
    }

    #[test]
    fn alert_titles_are_arcforge_or_on_linux_the_question() {
        let value = json!({"archive_name": "workspace-demo.zip"});
        assert!(alert_title(&value, "ArcForge"));
        assert_eq!(
            alert_title(
                &value,
                "Do you want to save the changes you made to “workspace-demo.zip”?"
            ),
            cfg!(target_os = "linux")
        );
        assert!(!alert_title(
            &value,
            "Do you want to save the changes you made to “other.zip”?"
        ));
        assert!(!alert_title(
            &json!({}),
            "Do you want to save the changes you made to “”?"
        ));
    }

    fn report(os: &str) -> Value {
        json!({
            "status": "captured", "os": os, "capture_kind": "native-window",
            "capture_api": "actual OS pixels", "native_window_chrome": true,
            "window_role": "save-panel", "ownership_verified": true,
            "app_process_id": 41, "parent_process_id": 41,
            "process_id": if os == "windows" { 41 } else { 42 },
            "window_id": 100, "parent_window_id": 99,
            "title": "Export fixture — full archive (CSV)",
            "window_class": if os == "windows" { "#32770" } else { "GtkFileChooserDialog" },
            "native_controls_verified": true,
            "dialog_backend": "xdg-desktop-portal-gtk", "transient_for_verified": true,
            "pixel_dimensions": [800, 600],
            "bounds": {"x": 10, "y": 20, "width": 800, "height": 600},
            "cancellation": {"method": "targeted native cancel", "window_closed": true},
        })
    }

    #[test]
    fn rejects_client_frames_wrong_owners_uncancelled_dialogs_and_mismatched_pixels() {
        for os in ["windows", "linux"] {
            let original = report(os);
            let validate = |value: &Value| {
                validate_report(
                    value,
                    41,
                    "Export fixture — full archive (CSV)",
                    [800, 600],
                    os,
                    "save-panel",
                    &[],
                )
            };
            assert!(validate(&original).is_ok());
            for (key, value) in [
                ("capture_kind", json!("native-client-area")),
                ("native_window_chrome", json!(false)),
                ("ownership_verified", json!(false)),
                ("app_process_id", json!(42)),
                ("parent_process_id", json!(42)),
                ("parent_window_id", json!(100)),
                ("title", json!("Unrelated Save dialog")),
                ("window_id", json!(0)),
                ("pixel_dimensions", json!([799, 600])),
                (
                    "bounds",
                    json!({"x": 10, "y": 20, "width": 799, "height": 600}),
                ),
                (
                    "cancellation",
                    json!({"method": "cancel", "window_closed": false}),
                ),
            ] {
                let mut invalid = original.clone();
                invalid[key] = value;
                assert!(validate(&invalid).is_err(), "{os}: {key}");
            }
            let mut wrong_backend = original;
            if os == "windows" {
                wrong_backend["native_controls_verified"] = json!(false);
            } else {
                wrong_backend["transient_for_verified"] = json!(false);
            }
            assert!(validate(&wrong_backend).is_err());
        }
    }

    #[test]
    fn windows_can_invoke_only_the_expected_direct_mode_choice_when_ids_are_missing() {
        let buttons = ["Turn On".to_owned(), "Cancel".to_owned()];
        let validate = |value: &Value| {
            validate_report(
                value,
                41,
                "ArcForge",
                [800, 600],
                "windows",
                "alert",
                &buttons,
            )
        };
        let mut alert = report("windows");
        alert["title"] = json!("ArcForge");
        alert["window_role"] = json!("alert");
        alert["dialog_backend"] = json!("TaskDialogIndirect");
        alert["direct_mode_heading"] = json!("Turn on Direct Mode for “workspace-direct.zip”?");
        alert["button_labels"] = json!(buttons);
        alert["button_ids"] = json!([0, 0]);
        alert["button_automation_ids"] = json!(["", ""]);
        alert["cancellation"]["method"] = json!("UI Automation Invoke (verified Turn On button)");
        assert!(validate(&alert).is_ok());

        for (ids, automation) in [
            (json!([0, 2]), json!(["", "CommandButton_2"])),
            (json!([100, 0]), json!(["CommandButton_100", ""])),
        ] {
            let mut partial = alert.clone();
            partial["button_ids"] = ids;
            partial["button_automation_ids"] = automation;
            assert!(validate(&partial).is_ok());
        }
        let mut numeric = alert.clone();
        numeric["button_ids"] = json!([100, 2]);
        numeric["button_automation_ids"] = json!(["CommandButton_100", "CommandButton_2"]);
        assert!(validate(&numeric).is_err());
        numeric["cancellation"]["method"] = json!("TaskDialog Turn On");
        assert!(validate(&numeric).is_ok());
        numeric["button_automation_ids"] = json!(["CommandButton_101", "CommandButton_2"]);
        assert!(validate(&numeric).is_err());

        for (key, value) in [
            (
                "direct_mode_heading",
                json!("Turn on Direct Mode for “another.zip”?"),
            ),
            ("direct_mode_heading", Value::Null),
            ("button_labels", json!(["Cancel", "Turn On"])),
            ("button_labels", json!(["Turn On", "Help", "Cancel"])),
            ("button_ids", json!([101, 0])),
            ("button_automation_ids", json!(["CommandButton_100", ""])),
            ("button_automation_ids", json!(["", "CommandButton_1"])),
            ("parent_process_id", json!(42)),
            (
                "cancellation",
                json!({"method": "TaskDialog Turn On", "window_closed": true}),
            ),
            (
                "cancellation",
                json!({"method": "UI Automation Invoke (verified Turn On button)", "window_closed": false}),
            ),
        ] {
            let mut bad = alert.clone();
            bad[key] = value;
            assert!(validate(&bad).is_err(), "{bad}");
        }
        let other = ["Delete".to_owned(), "Cancel".to_owned()];
        alert["button_labels"] = json!(other);
        assert!(
            validate_report(
                &alert,
                41,
                "ArcForge",
                [800, 600],
                "windows",
                "alert",
                &other
            )
            .is_err()
        );
    }

    #[test]
    fn windows_alerts_without_button_ids_are_closed_by_a_checked_button() {
        let buttons = ["Add files…", "Create an archive", "Cancel"].map(str::to_owned);
        let validate = |value: &Value| {
            validate_report(
                value,
                41,
                "ArcForge",
                [800, 600],
                "windows",
                "alert",
                &buttons,
            )
        };
        let mut alert = report("windows");
        alert["title"] = json!("ArcForge");
        alert["window_role"] = json!("alert");
        alert["dialog_backend"] = json!("TaskDialogIndirect");
        alert["button_labels"] = json!(buttons);
        alert["button_ids"] = json!([0, 0, 0]);
        alert["button_automation_ids"] = json!(["", "", ""]);
        for method in [
            "UI Automation Invoke (verified Add files… button)",
            "UI Automation Invoke (verified Cancel button)",
            "observed application dismissal",
        ] {
            alert["cancellation"]["method"] = json!(method);
            assert!(validate(&alert).is_ok(), "{method}");
        }
        let mut partial = alert.clone();
        partial["button_ids"] = json!([0, 101, 2]);
        partial["button_automation_ids"] = json!(["", "CommandButton_101", "CommandButton_2"]);
        assert!(validate(&partial).is_ok());
        for (key, value) in [
            ("button_ids", json!([0, 100, 2])),
            ("button_ids", json!([0, 0])),
            (
                "button_automation_ids",
                json!(["CommandButton_100", "CommandButton_101", "CommandButton_2"]),
            ),
            (
                "button_labels",
                json!(["Create an archive", "Add files…", "Cancel"]),
            ),
            (
                "cancellation",
                json!({"method": "TaskDialog Add files…", "window_closed": true}),
            ),
            (
                "cancellation",
                json!({"method": "UI Automation Invoke (verified OK button)", "window_closed": true}),
            ),
        ] {
            let mut bad = partial.clone();
            bad[key] = value;
            assert!(validate(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn windows_extraction_report_can_invoke_done_without_uia_button_ids() {
        let buttons = ["Copy destination".to_owned(), "Done".to_owned()];
        let validate = |value: &Value| {
            validate_report(
                value,
                41,
                "ArcForge",
                [800, 600],
                "windows",
                "alert",
                &buttons,
            )
        };
        let mut alert = report("windows");
        alert["title"] = json!("ArcForge");
        alert["window_role"] = json!("alert");
        alert["dialog_backend"] = json!("TaskDialogIndirect");
        alert["extraction_report_heading"] = json!("Extraction complete");
        alert["button_labels"] = json!(buttons);
        alert["button_ids"] = json!([0, 0]);
        alert["button_automation_ids"] = json!(["", ""]);
        alert["cancellation"]["method"] = json!("UI Automation Invoke (verified Done button)");
        assert!(validate(&alert).is_ok());

        let mut unread = alert.clone();
        unread["extraction_report_heading"] = json!("Some files were not extracted");
        assert!(validate(&unread).is_ok());
        for heading in [EXTRACTION_COMPLETE, EXTRACTION_UNREAD] {
            for observer in [
                include_str!("../../../scripts/capture_windows_dialog.ps1"),
                include_str!("../../../scripts/capture_linux_dialog.py"),
            ] {
                assert!(observer.contains(heading), "{heading}");
            }
        }

        let mut partial = alert.clone();
        partial["button_ids"] = json!([0, 2]);
        partial["button_automation_ids"] = json!(["", "CommandButton_2"]);
        assert!(validate(&partial).is_ok());

        let mut numeric = alert.clone();
        numeric["button_ids"] = json!([100, 2]);
        numeric["button_automation_ids"] = json!(["CommandButton_100", "CommandButton_2"]);
        assert!(validate(&numeric).is_err());
        numeric["cancellation"]["method"] = json!("TDM_CLICK_BUTTON (verified Done button 2)");
        assert!(validate(&numeric).is_ok());
        numeric["button_automation_ids"] = json!(["", "CommandButton_2"]);
        assert!(validate(&numeric).is_err());

        for (key, value) in [
            ("extraction_report_heading", json!("Extraction stopped")),
            ("button_labels", json!(["Done", "Copy destination"])),
            ("button_ids", json!([0, 100])),
            ("button_automation_ids", json!(["", "CommandButton_2"])),
            ("parent_process_id", json!(42)),
            (
                "cancellation",
                json!({"method": "TDM_CLICK_BUTTON", "window_closed": true}),
            ),
            (
                "cancellation",
                json!({"method": "UI Automation Invoke (verified Done button)", "window_closed": false}),
            ),
        ] {
            let mut invalid = alert.clone();
            invalid[key] = value;
            assert!(validate(&invalid).is_err(), "{key}");
        }
    }

    #[test]
    fn document_alert_requires_its_actual_backend_and_save_labels() {
        for os in ["windows", "linux"] {
            let mut alert = report(os);
            alert["title"] = json!("ArcForge");
            alert["window_role"] = json!("alert");
            alert["dialog_backend"] = json!(if os == "windows" {
                "TaskDialogIndirect"
            } else {
                "arcforge-alert-gtk"
            });
            alert["button_labels"] = json!(["Save", "Don't Save", "Cancel"]);
            alert["button_ids"] = json!([100, 101, 2]);
            alert["parent_process_verified"] = json!(true);
            alert["transient_for_verified"] = json!(os == "linux");
            let save = alert_buttons(&json!({}));
            let validate = |value: &Value| {
                validate_report(value, 41, "ArcForge", [800, 600], os, "alert", &save)
            };
            assert!(validate(&alert).is_ok());
            assert!(
                validate_report(&alert, 41, "ArcForge", [800, 600], os, "save-panel", &save)
                    .is_err()
            );
            for (key, value) in [
                ("dialog_backend", json!("unrelated-dialog")),
                // A capture of the zenity fallback means the helper did
                // not start: the evidence has to show the GTK alert.
                (
                    "dialog_backend",
                    json!(if os == "linux" {
                        "zenity"
                    } else {
                        "unrelated-dialog"
                    }),
                ),
                ("parent_process_id", json!(43)),
                ("title", json!("Other")),
                ("window_role", json!("save-panel")),
            ] {
                let mut invalid = alert.clone();
                invalid[key] = value;
                assert!(validate(&invalid).is_err(), "{os}: {key}");
            }
            if os == "windows" {
                alert["button_labels"] = json!(["Yes", "No", "Cancel"]);
            } else {
                let mut detached = alert.clone();
                detached["transient_for_verified"] = json!(false);
                assert!(validate(&detached).is_err());
                alert["parent_process_verified"] = json!(false);
            }
            assert!(validate(&alert).is_err());
        }
    }

    #[test]
    fn write_limits_alert_requires_its_native_action_and_question() {
        let observed = json!({
            "zip_write_limits": {
                "question": "ZIP Write Limits",
                "actions": ["Use Standard", "Use Large Archives"],
            }
        });
        let buttons = alert_buttons(&observed);
        assert_eq!(buttons, ["Use Standard", "Use Large Archives", "Cancel"]);
        assert_eq!(
            alert_title(&observed, "ZIP Write Limits"),
            cfg!(target_os = "linux")
        );

        // Windows reports its sentence-case buttons, which the helper
        // checks with -WriteLimits (#502).
        let observed = json!({
            "zip_write_limits": {
                "question": "ZIP write limits",
                "actions": ["Use standard", "Use large archives"],
            }
        });
        let buttons = alert_buttons(&observed);
        assert_eq!(buttons, ["Use standard", "Use large archives", "Cancel"]);
        assert!(
            include_str!("../../../scripts/capture_windows_dialog.ps1")
                .contains("$Buttons -cne 'Use standard|Use large archives|Cancel'")
        );
        let mut alert = report("windows");
        alert["title"] = json!("ArcForge");
        alert["window_role"] = json!("alert");
        alert["dialog_backend"] = json!("TaskDialogIndirect");
        alert["button_labels"] = json!(buttons);
        alert["button_ids"] = json!([100, 101, 2]);
        assert!(
            validate_report(
                &alert,
                41,
                "ArcForge",
                [800, 600],
                "windows",
                "alert",
                &buttons,
            )
            .is_ok()
        );
        alert["button_labels"] = json!(["Save", "Don't Save", "Cancel"]);
        assert!(
            validate_report(
                &alert,
                41,
                "ArcForge",
                [800, 600],
                "windows",
                "alert",
                &buttons,
            )
            .is_err()
        );
    }

    #[test]
    fn mac_metadata_alert_lists_its_choices_then_cancel() {
        let observed = json!({
            "mac_metadata": {
                "question": "macOS Metadata in Archives",
                "actions": ["Leave Out", "Keep as ._ Files"],
            }
        });
        assert_eq!(
            alert_buttons(&observed),
            ["Leave Out", "Keep as ._ Files", "Cancel"]
        );
        assert_eq!(
            alert_title(&observed, "macOS Metadata in Archives"),
            cfg!(target_os = "linux")
        );
        // Windows reports two sentence-case choices, which the helper
        // checks with -MacMetadata (#494).
        let observed = json!({
            "mac_metadata": {
                "question": "macOS metadata in archives",
                "actions": ["Leave out", "Keep as ._ files"],
            }
        });
        assert_eq!(
            alert_buttons(&observed).join("|"),
            "Leave out|Keep as ._ files|Cancel"
        );
        assert!(
            include_str!("../../../scripts/capture_windows_dialog.ps1")
                .contains("$Buttons -cne 'Leave out|Keep as ._ files|Cancel'")
        );
    }

    #[test]
    fn expiry_requires_windows_foreground_recovery_when_the_dialog_was_foreground() {
        let mut report = json!({
            "owner_disabled_during_review": true,
            "owner_enabled_after_close": true,
            "owner_foreground_after_close": false,
            "dialog_was_foreground": true,
            "foreign_foreground_unchanged": true,
            "capture_mode": "window-render",
        });
        assert!(!windows_expiry_owner_ready(&report));
        report["dialog_was_foreground"] = json!(false);
        assert!(windows_expiry_owner_ready(&report));
        report["foreign_foreground_unchanged"] = json!(false);
        assert!(!windows_expiry_owner_ready(&report));
        report["foreign_foreground_unchanged"] = json!(true);
        report["owner_enabled_after_close"] = json!(false);
        assert!(!windows_expiry_owner_ready(&report));
        report["owner_enabled_after_close"] = json!(true);
        report["owner_foreground_after_close"] = json!(true);
        report["foreign_foreground_unchanged"] = json!(false);
        report["dialog_was_foreground"] = json!(true);
        report["capture_mode"] = json!("desktop-copy");
        assert!(windows_expiry_owner_ready(&report));
        report["owner_disabled_during_review"] = json!(false);
        assert!(!windows_expiry_owner_ready(&report));
    }

    /// The memory alert of scene 108: Continue, then Cancel as IDCANCEL;
    /// on Linux zenity may title it with its question.
    #[test]
    fn the_memory_alert_shows_continue_then_cancel() {
        let observed = json!({"memory_alert": {
            "question": "Allow ArcForge to use 514 MiB of memory?",
            "actions": ["Continue"],
        }});
        let buttons = alert_buttons(&observed);
        assert_eq!(buttons, ["Continue", "Cancel"]);
        let mut alert = report("windows");
        alert["title"] = json!("ArcForge");
        alert["window_role"] = json!("alert");
        alert["dialog_backend"] = json!("TaskDialogIndirect");
        alert["button_labels"] = json!(buttons);
        alert["button_ids"] = json!([100, 2]);
        assert!(
            validate_report(
                &alert,
                41,
                "ArcForge",
                [800, 600],
                "windows",
                "alert",
                &buttons
            )
            .is_ok()
        );
        assert_eq!(
            alert_title(&observed, "Allow ArcForge to use 514 MiB of memory?"),
            cfg!(target_os = "linux")
        );
    }

    #[test]
    fn the_open_failure_alert_must_show_its_own_actions_then_cancel() {
        let observed =
            json!({"open_failure": {"actions": ["Scan for entries", "Open file location"]}});
        let buttons = alert_buttons(&observed);
        assert_eq!(
            buttons,
            ["Scan for entries", "Open file location", "Cancel"]
        );
        let mut alert = report("windows");
        alert["title"] = json!("ArcForge");
        alert["window_role"] = json!("alert");
        alert["dialog_backend"] = json!("TaskDialogIndirect");
        alert["button_labels"] = json!(buttons);
        alert["button_ids"] = json!([100, 101, 2]);
        let validate = |value: &Value, buttons: &[String]| {
            validate_report(
                value,
                41,
                "ArcForge",
                [800, 600],
                "windows",
                "alert",
                buttons,
            )
        };
        assert!(validate(&alert, &buttons).is_ok());
        // The unsaved-changes buttons are not accepted for this alert.
        assert!(validate(&alert, &alert_buttons(&json!({}))).is_err());
        alert["button_ids"] = json!([100, 2, 101]);
        assert!(validate(&alert, &buttons).is_err());
    }

    #[test]
    fn the_solid_question_lists_its_choices_then_cancel_for_the_observer() {
        // The observers check these buttons before they choose Solid:
        // capture_windows_dialog.ps1 and capture_linux_dialog.py's RarSolid.
        let observed = json!({
            "new_archive_review": {
                "question": "Solid Compression",
                "actions": ["Not Solid", "Solid"],
            }
        });
        assert_eq!(alert_buttons(&observed), ["Not Solid", "Solid", "Cancel"]);
        assert_eq!(
            alert_title(&observed, "Solid Compression"),
            cfg!(target_os = "linux")
        );
        for script in [
            include_str!("../../../scripts/capture_windows_dialog.ps1"),
            include_str!("../../../scripts/capture_linux_dialog.py"),
        ] {
            assert!(script.contains("RarSolid"));
        }
        assert!(
            include_str!("../../../scripts/capture_windows_dialog.ps1")
                .contains("'RarSolid' { 'Not solid|Solid|Cancel', 'Solid' }")
        );
        assert!(
            include_str!("../../../scripts/capture_linux_dialog.py").contains(
                r#""RarSolid": ("Solid Compression", "action-1:default:_Solid", "s", "Solid"),"#
            )
        );
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn document_alert_request_requires_the_retained_staged_document() {
        let request = json!({
            "schema_version": 2, "scene": "06-discard-prompt",
            "os": std::env::consts::OS, "architecture": std::env::consts::ARCH,
            "process_id": 41, "capture_kind": "native-alert-request",
            "archive_open": true, "snapshot_id": "actual-snapshot",
            "archive_name": "workspace-demo.zip", "pending_deletions": 1,
            "pending_renames": 1, "visible_entry_count": 13, "discard_prompt": true,
            "native_picker_pending": false, "rendered_frames_after_ready": 0,
            "theme": "light",
            "native_alert": {"observation": "external", "expected_title": "ArcForge"},
        });
        assert_eq!(
            validate_request(&request, "06-discard-prompt", 41).unwrap(),
            "ArcForge"
        );
        for (key, value) in [
            ("process_id", json!(42)),
            ("discard_prompt", json!(false)),
            ("pending_deletions", json!(0)),
            ("archive_open", json!(false)),
            ("workspace_error", json!("Could not ask")),
        ] {
            let mut invalid = request.clone();
            invalid[key] = value;
            assert!(
                validate_request(&invalid, "06-discard-prompt", 41).is_err(),
                "{key}"
            );
        }
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn application_request_is_not_itself_evidence_of_a_native_window() {
        let title = "Export fixture — full archive (CSV)";
        let request = json!({
            "schema_version": 2, "scene": "14-listing-save-panel",
            "os": std::env::consts::OS, "architecture": std::env::consts::ARCH,
            "process_id": 41, "capture_kind": "native-panel-request",
            "archive_open": true, "snapshot_id": "actual-snapshot",
            "native_picker_pending": true, "rendered_frames_after_ready": 0,
            "theme": "light",
            "native_picker_title": title,
            "native_panel": {"observation": "external", "expected_title": title},
            "listing_scope": "archive", "listing_format": "csv",
            "listing_record_count": 13, "listing_destination_source": "native-save-panel",
        });
        assert_eq!(
            validate_request(&request, "14-listing-save-panel", 41).unwrap(),
            title
        );
        assert!(
            validate_report(
                &request,
                41,
                title,
                [800, 600],
                std::env::consts::OS,
                "save-panel",
                &[],
            )
            .is_err()
        );
        for (key, value) in [
            ("process_id", json!(42)),
            ("capture_kind", json!("native-client-area")),
            ("native_picker_pending", json!(false)),
            ("pixel_dimensions", json!([800, 600])),
            ("native_picker_title", json!("different title")),
            ("listing_exported_bytes", json!(1200)),
        ] {
            let mut invalid = request.clone();
            invalid[key] = value;
            assert!(
                validate_request(&invalid, "14-listing-save-panel", 41).is_err(),
                "{key}"
            );
        }
    }

    #[test]
    fn an_alert_about_temporary_copies_ends_with_cancel_and_may_be_titled_by_its_question() {
        let observed = json!({"temporary_alert": {
            "question": "Do you want to keep the changes made to “Handbook.txt”?",
            "actions": ["Keep…", "Delete"],
        }});
        assert_eq!(alert_buttons(&observed), ["Keep…", "Delete", "Cancel"]);
        assert!(alert_title(&observed, "ArcForge"));
        assert_eq!(
            alert_title(
                &observed,
                "Do you want to keep the changes made to “Handbook.txt”?"
            ),
            cfg!(target_os = "linux")
        );
        assert!(!alert_title(&observed, "Do you want to keep it?"));
    }

    #[test]
    fn a_rar_check_ends_with_cancel_and_a_repair_with_ok() {
        let mut observed = json!({"recovery_alert": {
            "question": "Rebuild the missing volume of “rev5.part1.rar”?",
            "actions": ["Rebuild", "Rebuild into folder…"],
            "dismiss": "Cancel",
        }});
        assert_eq!(
            alert_buttons(&observed),
            ["Rebuild", "Rebuild into folder…", "Cancel"]
        );
        assert!(alert_title(&observed, "ArcForge"));
        assert_eq!(
            alert_title(&observed, "Rebuild the missing volume of “rev5.part1.rar”?"),
            cfg!(target_os = "linux")
        );
        observed["recovery_alert"] = json!({
            "question": "Repaired “Notes.rar”.",
            "actions": ["Open repaired archive", "Open file location"],
            "dismiss": "OK",
        });
        let buttons = alert_buttons(&observed);
        assert_eq!(
            buttons,
            ["Open repaired archive", "Open file location", "OK"]
        );
        // OK closes the report as Cancel closes a question: the task
        // dialog gives it IDCANCEL.
        let mut alert = report("windows");
        alert["title"] = json!("ArcForge");
        alert["window_role"] = json!("alert");
        alert["dialog_backend"] = json!("TaskDialogIndirect");
        alert["button_labels"] = json!(buttons);
        alert["button_ids"] = json!([100, 101, 2]);
        let validate = |value: &Value| {
            validate_report(
                value,
                41,
                "ArcForge",
                [800, 600],
                "windows",
                "alert",
                &buttons,
            )
        };
        assert!(validate(&alert).is_ok());
        alert["button_labels"] = json!(["Open repaired archive", "Open file location", "Cancel"]);
        assert!(validate(&alert).is_err());
    }

    #[test]
    fn password_prompt_requires_its_secure_field_and_ok_cancel() {
        let observed = json!({"password_prompt": {"buttons": ["OK", "Cancel"]}});
        let buttons = alert_buttons(&observed);
        assert_eq!(buttons, ["OK", "Cancel"]);
        for os in ["windows", "linux"] {
            let mut prompt = report(os);
            prompt["title"] = json!("ArcForge");
            prompt["window_role"] = json!("password-prompt");
            prompt["parent_process_verified"] = json!(true);
            prompt["password_field_verified"] = json!(true);
            if os == "windows" {
                prompt["dialog_backend"] = json!("DialogBoxIndirectParamW");
                prompt["button_labels"] = json!(["OK", "Cancel"]);
                prompt["button_ids"] = json!([1, 2]);
            } else {
                prompt["dialog_backend"] = json!("arcforge-alert-gtk");
            }
            let validate = |value: &Value, role: &str| {
                validate_report(value, 41, "ArcForge", [800, 600], os, role, &buttons)
            };
            assert!(validate(&prompt, "password-prompt").is_ok(), "{os}");
            // An alert report does not stand for the prompt, nor the
            // prompt for an alert.
            assert!(validate(&prompt, "alert").is_err(), "{os}");
            let mut invalid = prompt.clone();
            invalid["password_field_verified"] = json!(false);
            assert!(validate(&invalid, "password-prompt").is_err(), "{os}");
            let mut invalid = prompt.clone();
            invalid["dialog_backend"] = json!(if os == "windows" {
                "TaskDialogIndirect"
            } else {
                "zenity"
            });
            assert!(validate(&invalid, "password-prompt").is_err(), "{os}");
            if os == "windows" {
                for (key, value) in [
                    ("button_ids", json!([100, 2])),
                    ("button_labels", json!(["Cancel", "OK"])),
                ] {
                    let mut invalid = prompt.clone();
                    invalid[key] = value;
                    assert!(validate(&invalid, "password-prompt").is_err(), "{key}");
                }
            }
        }
    }
}
