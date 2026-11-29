//! The selected row's context menu (scene 11). macOS and Windows show the
//! platform's own menu, a separate window the client image does not contain,
//! so an OS observer captures it while the application keeps it open. Linux
//! draws the menu inside the window.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde_json::{Value, json};

use super::{Result, file_sha256, logged_command, png_dimensions, read_json};

pub(super) const SCENE: &str = "11-entry-context-menu";

/// Items the row menu of a selected file must offer, in this order.
const REQUIRED_ITEMS: [&str; 6] = [
    "Open in Default App",
    "Extract Selected…",
    "Rename…",
    "Copy",
    "Delete Selected",
    "Show Info",
];

/// macOS `kCGPopUpMenuWindowLevel`.
const MAC_MENU_LAYER: u64 = 101;

/// The presentation scene 11 must use on `os`.
fn expected_presentation(os: &str) -> &'static str {
    if matches!(os, "macos" | "windows") {
        "native"
    } else {
        "drawn"
    }
}

/// The menu items the application reports, separators as "-". The menu
/// must be the platform's own where one exists and offer the row commands.
pub(super) fn validate_metadata(observed: &Value, os: &str) -> Result<Vec<String>> {
    let menu = &observed["entry_context_menu"];
    let presentation = expected_presentation(os);
    if menu["presentation"] != presentation {
        return Err(format!(
            "the row menu must be {presentation} on {os}, not {}",
            menu["presentation"]
        )
        .into());
    }
    let items = menu["items"]
        .as_array()
        .ok_or("the row menu metadata has no items")?
        .iter()
        .map(|item| item.as_str().map(str::to_owned))
        .collect::<Option<Vec<_>>>()
        .ok_or("the row menu items are not all text")?;
    let mut remaining = items.iter();
    for required in REQUIRED_ITEMS {
        if !remaining.any(|item| item == required) {
            return Err(format!("the row menu lacks {required} in its place: {items:?}").into());
        }
    }
    if items.first().is_none_or(|item| item == "-")
        || items.last().is_none_or(|item| item == "-")
        || items
            .windows(2)
            .any(|pair| pair[0] == "-" && pair[1] == "-")
    {
        return Err(format!("the row menu has stray separators: {items:?}").into());
    }
    Ok(items)
}

/// Check the observer's report against the application's items.
pub(super) fn validate_report(
    report: &Value,
    app_pid: u32,
    os: &str,
    items: &[String],
    dimensions: [u32; 2],
) -> Result<()> {
    if report["status"] != "captured"
        || report["process_id"].as_u64() != Some(u64::from(app_pid))
        || dimensions[0] < 80
        || dimensions[1] < 40
    {
        return Err("the native row menu capture is missing or not the application's".into());
    }
    match os {
        "macos" => {
            if report["capture_presentation"] != "menu"
                || report["window_layer"].as_u64() != Some(MAC_MENU_LAYER)
            {
                return Err("the macOS capture is not a pop-up menu window".into());
            }
        }
        "windows" => {
            let expected: Vec<&str> = items
                .iter()
                .map(String::as_str)
                .filter(|item| *item != "-")
                .collect();
            let reported: Option<Vec<&str>> = report["menu_items"]
                .as_array()
                .and_then(|names| names.iter().map(Value::as_str).collect());
            if report["window_class"] != "#32768"
                || report["ownership_verified"] != true
                || reported.as_deref() != Some(expected.as_slice())
            {
                return Err(format!(
                    "the Win32 menu does not show the application's items: {:?}",
                    report["menu_items"]
                )
                .into());
            }
        }
        _ => return Err(format!("no native row menu on {os}").into()),
    }
    Ok(())
}

/// Capture the open native row menu, or None where the menu is drawn in the
/// client image.
pub(super) fn capture(
    root: &Path,
    mac_helper: &Result<PathBuf>,
    directory: &Path,
    app_pid: u32,
    observed: &Value,
) -> Result<Option<Value>> {
    let os = std::env::consts::OS;
    let items = validate_metadata(observed, os)?;
    if expected_presentation(os) == "drawn" {
        return Ok(None);
    }
    let stem = format!("{SCENE}-native-menu");
    let png = directory.join(format!("{stem}.png"));
    let helper = if cfg!(windows) {
        "scripts/capture_windows_menu.ps1"
    } else {
        "scripts/capture_macos_window.swift"
    };
    let mut command = if cfg!(windows) {
        let mut command = Command::new("pwsh");
        command
            .args(["-NoProfile", "-NonInteractive", "-File"])
            .arg(root.join(helper))
            .arg("-AppProcessId")
            .arg(app_pid.to_string())
            .arg("-Output")
            .arg(&png);
        command
    } else {
        let binary = mac_helper
            .as_ref()
            .map_err(|error| format!("the macOS capture helper is unavailable: {error}"))?;
        let mut command = Command::new(binary);
        command.arg(app_pid.to_string()).arg(&png).arg("--menu");
        command
    };
    command.current_dir(root);
    logged_command(&mut command, directory, &stem, Duration::from_secs(35))?;
    let mut report = read_json(&directory.join(format!("{stem}.stdout.log")))?;
    let dimensions = png_dimensions(&png)?;
    validate_report(&report, app_pid, os, &items, dimensions)?;
    report["window_role"] = json!("context-menu");
    report["png"] = json!(format!("{stem}.png"));
    report["sha256"] = json!(file_sha256(&png)?);
    report["pixel_dimensions"] = json!(dimensions);
    report["helper"] = json!(helper);
    report["helper_sha256"] = json!(file_sha256(&root.join(helper))?);
    Ok(Some(report))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items() -> Vec<String> {
        [
            "Open in Default App",
            "Preview",
            "-",
            "Extract Selected…",
            "-",
            "Rename…",
            "New Folder",
            "-",
            "Cut",
            "Copy",
            "Paste",
            "-",
            "Delete Selected",
            "-",
            "Show Info",
        ]
        .map(str::to_owned)
        .to_vec()
    }

    fn observed(presentation: &str, items: &[String]) -> Value {
        json!({"entry_context_menu": {"presentation": presentation, "items": items}})
    }

    #[test]
    fn the_menu_is_native_on_macos_and_windows_and_drawn_on_linux() {
        for (os, presentation) in [
            ("macos", "native"),
            ("windows", "native"),
            ("linux", "drawn"),
        ] {
            assert_eq!(
                validate_metadata(&observed(presentation, &items()), os).unwrap(),
                items()
            );
            let other = if presentation == "native" {
                "drawn"
            } else {
                "native"
            };
            assert!(
                validate_metadata(&observed(other, &items()), os).is_err(),
                "{os}"
            );
        }
    }

    #[test]
    fn the_menu_must_offer_the_row_commands_without_stray_separators() {
        let mut missing = items();
        missing.retain(|item| item != "Delete Selected");
        assert!(validate_metadata(&observed("drawn", &missing), "linux").is_err());
        let mut reordered = items();
        reordered.swap(0, 14);
        assert!(validate_metadata(&observed("drawn", &reordered), "linux").is_err());
        let mut doubled = items();
        doubled.insert(3, "-".into());
        assert!(validate_metadata(&observed("drawn", &doubled), "linux").is_err());
        assert!(validate_metadata(&json!({}), "linux").is_err());
    }

    #[test]
    fn a_windows_report_must_list_the_same_items_from_the_app_process() {
        let names: Vec<String> = items().into_iter().filter(|item| item != "-").collect();
        let report = json!({
            "status": "captured", "process_id": 7, "window_class": "#32768",
            "ownership_verified": true, "menu_items": names,
        });
        validate_report(&report, 7, "windows", &items(), [200, 300]).unwrap();
        assert!(validate_report(&report, 8, "windows", &items(), [200, 300]).is_err());
        assert!(validate_report(&report, 7, "windows", &items(), [20, 300]).is_err());
        let mut renamed = report.clone();
        renamed["menu_items"][0] = json!("&Open in Default App");
        assert!(validate_report(&renamed, 7, "windows", &items(), [200, 300]).is_err());
        let mut dialog = report.clone();
        dialog["window_class"] = json!("#32770");
        assert!(validate_report(&dialog, 7, "windows", &items(), [200, 300]).is_err());
    }

    #[test]
    fn a_macos_report_must_be_a_pop_up_menu_window() {
        let report = json!({
            "status": "captured", "process_id": 7, "capture_presentation": "menu",
            "window_layer": 101,
        });
        validate_report(&report, 7, "macos", &items(), [200, 300]).unwrap();
        let mut window = report.clone();
        window["window_layer"] = json!(0);
        assert!(validate_report(&window, 7, "macos", &items(), [200, 300]).is_err());
        let mut sheet = report.clone();
        sheet["capture_presentation"] = json!("sheet");
        assert!(validate_report(&sheet, 7, "macos", &items(), [200, 300]).is_err());
        assert!(validate_report(&report, 7, "linux", &items(), [200, 300]).is_err());
    }
}
