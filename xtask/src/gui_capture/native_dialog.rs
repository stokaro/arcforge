//! CI-only observation of real Windows/Linux Save dialogs and document alerts.
//!
//! Application readiness only proves that rfd has a pending request. A separate
//! OS observer must identify the dialog and its owner, capture actual pixels,
//! and cancel that same window before the parent acknowledges the scene.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use serde_json::{Value, json};

use super::{
    Result, file_sha256, logged_command, png_dimensions, png_dimensions_with_minimum, read_json,
    valid_source, validate_edit_state, validate_filename_workflow, validate_listing_state,
};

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

fn capture_checked(
    root: &Path,
    directory: &Path,
    scene: &str,
    app_pid: u32,
    observed: &Value,
) -> Result<Value> {
    let title = validate_request(observed, scene, app_pid)?;
    let alert = scene == "06-discard-prompt";
    let kind = if alert { "message-box" } else { "save-panel" };
    let role = if alert { "alert" } else { "save-panel" };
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
    command.current_dir(root);
    logged_command(&mut command, directory, &stem, Duration::from_secs(35))?;
    let mut report = read_json(&directory.join(format!("{stem}.stdout.log")))?;
    let dimensions = native_png_dimensions(&png, role)?;
    validate_report(
        &report,
        app_pid,
        title,
        dimensions,
        std::env::consts::OS,
        role,
    )?;
    report["png"] = json!(format!("{stem}.png"));
    report["sha256"] = json!(file_sha256(&png)?);
    report["helper"] = json!(helper);
    report["helper_sha256"] = json!(file_sha256(&root.join(helper))?);
    Ok(report)
}

fn native_png_dimensions(path: &Path, role: &str) -> Result<[u32; 2]> {
    // A complete native document alert can be shorter than a file panel.
    // Match the observer's lower bounds only for the verified alert scene.
    if role == "alert" {
        png_dimensions_with_minimum(path, [240, 100])
    } else {
        png_dimensions(path)
    }
}

fn validate_request<'a>(value: &'a Value, scene: &str, app_pid: u32) -> Result<&'a str> {
    let alert = scene == "06-discard-prompt";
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
    if !matches!(
        scene,
        "06-discard-prompt" | "14-listing-save-panel" | "26-filename-conversion-save-panel"
    ) || !matches!(std::env::consts::OS, "windows" | "linux")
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
        || (alert && title != Some("ArcForge"))
        || title.is_none()
    {
        return Err("native dialog capture lacks a matching application request".into());
    }
    if alert {
        validate_edit_state(value, scene)?;
    } else if scene == "26-filename-conversion-save-panel" {
        validate_filename_workflow(value, scene)?;
    } else {
        validate_listing_state(value, false)?;
    }
    Ok(title.expect("bounded title validated"))
}

fn validate_report(
    value: &Value,
    app_pid: u32,
    title: &str,
    dimensions: [u32; 2],
    os: &str,
    role: &str,
) -> Result<()> {
    let window = value["window_id"].as_u64().filter(|id| *id != 0);
    let parent = value["parent_window_id"].as_u64().filter(|id| *id != 0);
    let process = value["process_id"]
        .as_u64()
        .filter(|pid| *pid != 0 && *pid <= u64::from(u32::MAX));
    if value["status"] != "captured"
        || value["os"] != os
        || value["capture_kind"] != "native-window"
        || value["native_window_chrome"] != true
        || !matches!(role, "save-panel" | "alert")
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
        || value["cancellation"]["window_closed"] != true
        || value["cancellation"]["method"]
            .as_str()
            .is_none_or(str::is_empty)
    {
        return Err("native dialog capture lacks verified window, pixels or cancellation".into());
    }
    match os {
        "windows"
            if process == Some(u64::from(app_pid))
                && value["window_class"] == "#32770"
                && value["native_controls_verified"] == true
                && (role != "alert"
                    || (value["dialog_backend"] == "TaskDialogIndirect"
                        && valid_windows_alert_buttons(value, app_pid, window, parent))) =>
        {
            Ok(())
        }
        "linux"
            if process != Some(u64::from(app_pid))
                && ((role == "save-panel"
                    && value["dialog_backend"] == "xdg-desktop-portal-gtk"
                    && value["transient_for_verified"] == true)
                    || (role == "alert"
                        && value["dialog_backend"] == "zenity"
                        && value["parent_process_verified"] == true)) =>
        {
            Ok(())
        }
        _ => Err("native dialog capture did not prove the platform dialog's ownership".into()),
    }
}

fn valid_windows_alert_buttons(
    value: &Value,
    app_pid: u32,
    window: Option<u64>,
    parent: Option<u64>,
) -> bool {
    let unique_native_handles = value["button_window_ids"]
        .as_array()
        .is_some_and(|handles| {
            handles.len() == 3
                && handles.iter().all(|handle| {
                    handle
                        .as_u64()
                        .is_some_and(|id| id != 0 && Some(id) != window && Some(id) != parent)
                })
                && handles[0] != handles[1]
                && handles[0] != handles[2]
                && handles[1] != handles[2]
        });
    unique_native_handles
        && value["button_labels"] == json!(["Save", "Don't Save", "Cancel"])
        && value["button_process_ids"] == json!([app_pid, app_pid, app_pid])
        && value["button_ids"]
            .as_array()
            .is_some_and(|ids| ids.len() == 3 && ids.iter().all(|id| id.as_i64().is_some()))
        && value["button_lookup"] == "unique-owned-visible-enabled-Button-HWND-by-exact-label"
        && value["cancel_active_window_verified"] == true
        && value["cancellation"]["method"] == "BM_CLICK (verified native Cancel button HWND)"
}

#[cfg(test)]
mod tests {
    use super::*;

    struct PngHeader(std::path::PathBuf);

    impl PngHeader {
        fn new(dimensions: [u32; 2]) -> Result<Self> {
            use std::io::Write;
            use std::time::{SystemTime, UNIX_EPOCH};

            let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
            let path = std::env::temp_dir().join(format!(
                "arcforge-native-png-test-{}-{nonce}.png",
                std::process::id()
            ));
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)?;
            let fixture = Self(path);
            file.write_all(b"\x89PNG\r\n\x1a\n")?;
            file.write_all(&13u32.to_be_bytes())?;
            file.write_all(b"IHDR")?;
            for dimension in dimensions {
                file.write_all(&dimension.to_be_bytes())?;
            }
            Ok(fixture)
        }
    }

    impl Drop for PngHeader {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[test]
    fn compact_native_alert_preserves_panel_minimum_and_pixel_limit() -> Result<()> {
        // Actual Windows TaskDialog from workflow run 46250694922.
        let alert = PngHeader::new([446, 148])?;
        assert_eq!(native_png_dimensions(&alert.0, "alert")?, [446, 148]);
        assert!(native_png_dimensions(&alert.0, "save-panel").is_err());
        assert!(png_dimensions(&alert.0).is_err());

        let smallest_alert = PngHeader::new([240, 100])?;
        assert_eq!(
            native_png_dimensions(&smallest_alert.0, "alert")?,
            [240, 100]
        );
        for dimensions in [[239, 148], [446, 99], [4096, 4097]] {
            let invalid = PngHeader::new(dimensions)?;
            assert!(native_png_dimensions(&invalid.0, "alert").is_err());
        }
        let panel = PngHeader::new([320, 240])?;
        assert_eq!(native_png_dimensions(&panel.0, "save-panel")?, [320, 240]);
        Ok(())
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
    fn document_alert_requires_its_actual_backend_and_save_labels() {
        for os in ["windows", "linux"] {
            let mut alert = report(os);
            alert["title"] = json!("ArcForge");
            alert["window_role"] = json!("alert");
            alert["dialog_backend"] = json!(if os == "windows" {
                "TaskDialogIndirect"
            } else {
                "zenity"
            });
            alert["button_labels"] = json!(["Save", "Don't Save", "Cancel"]);
            // Observed TaskDialog HWNDs in run 46249790058 expose zero control
            // IDs. Distinct logical rfd IDs are not these native HWND IDs.
            alert["button_ids"] = json!([0, 0, 0]);
            alert["button_window_ids"] = json!([101, 102, 103]);
            alert["button_process_ids"] = json!([41, 41, 41]);
            alert["button_lookup"] =
                json!("unique-owned-visible-enabled-Button-HWND-by-exact-label");
            alert["cancel_active_window_verified"] = json!(true);
            alert["cancellation"]["method"] =
                json!("BM_CLICK (verified native Cancel button HWND)");
            alert["parent_process_verified"] = json!(true);
            alert["transient_for_verified"] = json!(false);
            let validate =
                |value: &Value| validate_report(value, 41, "ArcForge", [800, 600], os, "alert");
            assert!(validate(&alert).is_ok());
            assert!(validate_report(&alert, 41, "ArcForge", [800, 600], os, "save-panel").is_err());
            for (key, value) in [
                ("dialog_backend", json!("unrelated-dialog")),
                ("parent_process_id", json!(43)),
                ("title", json!("Other")),
                ("window_role", json!("save-panel")),
            ] {
                let mut invalid = alert.clone();
                invalid[key] = value;
                assert!(validate(&invalid).is_err(), "{os}: {key}");
            }
            if os == "windows" {
                for (key, value) in [
                    ("button_window_ids", json!([])),
                    ("button_window_ids", json!([101, 102])),
                    ("button_window_ids", json!([101, 101, 103])),
                    ("button_window_ids", json!([101, 102, 0])),
                    ("button_window_ids", json!([101, 102, 100])),
                    ("button_window_ids", json!([101, 102, 99])),
                    ("button_process_ids", json!([41, 42, 41])),
                    ("button_ids", json!([0, 0, null])),
                    ("button_lookup", json!("guessed-logical-IDs")),
                    ("cancel_active_window_verified", json!(false)),
                    ("button_labels", json!(["Save", "Cancel", "Cancel"])),
                    (
                        "cancellation",
                        json!({"method": "global click", "window_closed": true}),
                    ),
                ] {
                    let mut invalid = alert.clone();
                    invalid[key] = value;
                    assert!(validate(&invalid).is_err(), "Windows alert: {key}");
                }
                alert["button_labels"] = json!(["Yes", "No", "Cancel"]);
            } else {
                alert["parent_process_verified"] = json!(false);
            }
            assert!(validate(&alert).is_err());
        }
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
                "save-panel"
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
}
