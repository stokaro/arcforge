//! Scene 166 (#1055): Settings with the list of formats searched and
//! sorted, in the window that the platform draws. Scene 167 (#1057): the
//! question before a file that is an archive of another app opens. Scenes
//! 170 and 171 (#1108): Ask for macOS metadata, in Settings and when an
//! extraction asks.

use std::io::{Cursor, Write};
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use serde_json::{Value, json};
use zip::write::SimpleFileOptions;

use super::native_workspace::verify_linux;
use super::{case_of, file_sha256, logged_command, native_png_dimensions, read_json};
use crate::Result;

pub(super) const FORMATS_SCENE: &str = "166-sorted-formats";
pub(super) const CHOICE_SCENE: &str = "167-open-choice";
pub(super) const METADATA_SETTING_SCENE: &str = "170-macos-metadata-setting";
pub(super) const METADATA_QUESTION_SCENE: &str = "171-macos-metadata-question";

const FIXTURE: &str = "Phone backup.zip";
const ENTRY: &str = "Weather.xapk";
const STAND_IN: &str = "App Player";

/// Write the ZIP of scene 167 and return its record.
pub(super) fn write_fixture(directory: &Path) -> Result<Value> {
    let path = directory.join(FIXTURE);
    std::fs::write(&path, fixture()?)?;
    Ok(json!({
        "file": FIXTURE,
        "entry": ENTRY,
        "stand_in_app": STAND_IN,
        "sha256": file_sha256(&path)?,
    }))
}

/// Fail unless the fixture still has the bytes its record names.
pub(super) fn verify_fixture(directory: &Path, record: &Value) -> Result<()> {
    if record["sha256"] != file_sha256(&directory.join(FIXTURE))? {
        return Err(format!("native capture changed {FIXTURE}").into());
    }
    Ok(())
}

/// A text file, and an app bundle for Android as the stores there make it:
/// a ZIP with a manifest and the app. The app here is only a line of text.
fn fixture() -> Result<Vec<u8>> {
    let options = SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .last_modified_time(zip::DateTime::from_date_and_time(2026, 11, 28, 9, 30, 0)?);
    let archive = |entries: &[(&str, &[u8])]| -> Result<Vec<u8>> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in entries {
            writer.start_file(*name, options)?;
            writer.write_all(bytes)?;
        }
        Ok(writer.finish()?.into_inner())
    };
    let bundle = archive(&[
        (
            "manifest.json",
            b"{\"xapk_version\":2,\"package_name\":\"org.example.weather\",\"name\":\"Weather\"}\n",
        ),
        (
            "org.example.weather.apk",
            b"A stand-in for the app package.\n",
        ),
    ])?;
    archive(&[
        ("Read me.txt", b"The apps of the old phone.\n"),
        (ENTRY, &bundle),
    ])
}

// Both Settings scenes now belong to the archive window on Windows.
// Other forms, including Activity and New Archive, still need their own HWND.
fn settings_host_matches(value: &Value) -> bool {
    if value["os"] == "windows" {
        return value["settings_in_workspace"] == true
            && value["form_window_id"].is_null()
            && value["window_title"]
                .as_str()
                .is_some_and(|title| !title.is_empty());
    }
    value["settings_in_workspace"] != true
        && (!cfg!(any(windows, target_os = "macos"))
            || value["form_window_id"]
                .as_u64()
                .is_some_and(|id| id != 0 && Some(id) != value["native_window_id"].as_u64()))
}

/// Scene 166: the text is in the search field, each row has it in one of
/// its cells, and the names go from the last to the first. On macOS the
/// app that opens a disk image can be the cell, as DiskImageMounter is.
pub(super) fn validate_formats(value: &Value) -> Result<()> {
    let list = &value["format_list"];
    let rows: Vec<Vec<String>> = list["formats"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| {
            let cells = row.as_array().into_iter().flatten();
            cells
                .filter_map(Value::as_str)
                .map(str::to_lowercase)
                .collect()
        })
        .collect();
    if !settings_host_matches(value)
        || list["window_title"].as_str().is_none_or(str::is_empty)
        || list["search"] != "image"
        || list["sorted_by"] != "Format"
        || list["descending"] != true
        || rows.len() < 6
        || rows
            .iter()
            .any(|cells| !cells.iter().any(|cell| cell.contains("image")))
        || !rows.is_sorted_by(|before, after| before.first() >= after.first())
    {
        return Err(
            format!("Settings does not show the searched and sorted formats: {list}").into(),
        );
    }
    Ok(())
}

/// Scene 167: the alert names the file and the app, and Return opens the
/// file as an archive.
pub(super) fn validate_choice(value: &Value) -> Result<()> {
    let choice = &value["open_choice"];
    let detail = choice["detail"].as_str().unwrap_or_default();
    let open_in = format!("Open in {STAND_IN}");
    let actions = json!([case_of(value, "Open as Archive"), open_in]);
    if value["archive_open"] != true
        || value["snapshot_id"].as_str().is_none_or(str::is_empty)
        || choice["entry"] != ENTRY
        || choice["stand_in_app"] != STAND_IN
        || choice["question"] != format!("How do you want to open “{ENTRY}”?")
        || choice["actions"] != actions
        || choice["default_button"] != actions[0]
        || !detail.contains("This file is an archive")
        || !detail.contains(&format!("{open_in} gives that app a temporary copy."))
    {
        return Err(format!("the question does not say what each button does: {choice}").into());
    }
    Ok(())
}

/// The choices for macOS metadata that `os` has, with its default first.
fn metadata_choices(value: &Value) -> &'static [&'static str] {
    if value["os"] == "macos" {
        &["Apply to Files", "Keep as ._ Files", "Leave Out"]
    } else {
        &["Leave Out", "Keep as ._ Files"]
    }
}

/// Scene 170: Settings shows Ask beside the choices of the system.
pub(super) fn validate_metadata_setting(value: &Value) -> Result<()> {
    let setting = &value["metadata_setting"];
    let mut offered: Vec<&str> = setting["options"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let mut expected: Vec<String> = metadata_choices(value)
        .iter()
        .map(|choice| case_of(value, choice))
        .chain(["Ask".to_owned()])
        .collect();
    offered.sort_unstable();
    expected.sort_unstable();
    if !settings_host_matches(value)
        || setting["window_title"].as_str().is_none_or(str::is_empty)
        || setting["label"] != "macOS metadata in archives"
        || setting["selected"] != "Ask"
        || offered != expected
    {
        return Err(format!("Settings does not show Ask for macOS metadata: {setting}").into());
    }
    Ok(())
}

/// Scene 171: the alert counts the files and has the choices of the system,
/// with its default first. The Finder ZIP has one more `._` file, which
/// describes nothing.
pub(super) fn validate_metadata_question(value: &Value) -> Result<()> {
    let question = &value["metadata_question"];
    let choices: Vec<String> = metadata_choices(value)
        .iter()
        .map(|choice| case_of(value, choice))
        .collect();
    if value["archive_open"] != true
        || value["archive_name"] != "Notes from Finder.zip"
        || value["snapshot_id"].as_str().is_none_or(str::is_empty)
        || question["question"] != "This archive has 5 files with macOS metadata."
        || question["actions"] != json!(choices)
        || question["default_button"] != choices[0]
        || !question["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains("Finder tags, icons"))
    {
        return Err(format!("the question does not say what it is about: {question}").into());
    }
    Ok(())
}

/// The title of the window that the scene shows beside the archive.
fn form_title(observed: &Value) -> Option<&str> {
    [
        "format_list",
        "new_names",
        "metadata_setting",
        "new_archive_page",
    ]
    .iter()
    .find_map(|view| observed[view]["window_title"].as_str())
}

/// The window of a scene that shows one, with its frame, on Windows and
/// Linux.
pub(super) fn capture_form(
    root: &Path,
    directory: &Path,
    scene: &str,
    pid: u32,
    observed: &Value,
) -> Result<Value> {
    if cfg!(windows) && matches!(scene, FORMATS_SCENE | METADATA_SETTING_SCENE) {
        if observed["os"] != "windows" || !settings_host_matches(observed) {
            return Err("Settings is missing from the archive window".into());
        }
        return super::native_workspace::capture_checked(root, directory, scene, pid, observed);
    }
    let title = form_title(observed).ok_or("the title of the window is missing")?;
    let stem = format!("{scene}-native-window");
    let png = directory.join(format!("{stem}.png"));
    let (helper, mut command) = if cfg!(windows) {
        let helper = "scripts/capture_windows_workspace.ps1";
        let window = observed["form_window_id"]
            .as_u64()
            .ok_or_else(|| format!("the {title} window has no handle"))?;
        let mut command = Command::new("pwsh");
        command
            .args(["-NoProfile", "-NonInteractive", "-File"])
            .arg(root.join(helper))
            .args(["-AppProcessId", &pid.to_string(), "-Title", title])
            .args(["-DialogWindow", &window.to_string(), "-Output"])
            .arg(&png);
        (helper, command)
    } else {
        let helper = "scripts/capture_linux_dialog.py";
        let mut command = Command::new("/usr/bin/python3");
        command
            .arg(root.join(helper))
            .args(["--app-pid", &pid.to_string(), "--title", title])
            .args(["--kind", "workspace", "--output"])
            .arg(&png);
        (helper, command)
    };
    command.current_dir(root);
    logged_command(&mut command, directory, &stem, Duration::from_secs(25))?;
    let mut report = read_json(&directory.join(format!("{stem}.stdout.log")))?;
    let dimensions = native_png_dimensions(&png, false)?;
    if cfg!(windows) {
        verify_windows_form(&report, pid, observed, dimensions)?;
    } else {
        // The workspace knows only the frame of its own window, so the
        // observed inner size stands for the client's.
        let inner = &report["client_bounds"];
        let client = json!({
            "window_title": title,
            "pixel_dimensions": [inner["width"], inner["height"]],
        });
        verify_linux(&report, pid, &client, dimensions, &mut None)?;
    }
    report["png"] = json!(format!("{stem}.png"));
    report["sha256"] = json!(file_sha256(&png)?);
    report["helper"] = json!(helper);
    report["helper_sha256"] = json!(file_sha256(&root.join(helper))?);
    Ok(report)
}

fn verify_windows_form(
    report: &Value,
    pid: u32,
    observed: &Value,
    dimensions: [u32; 2],
) -> Result<()> {
    if report["status"] != "captured"
        || report["capture_kind"] != "native-window"
        || report["native_window_chrome"] != true
        || report["ownership_verified"] != true
        || report["app_process_id"] != pid
        || report["window_title"].as_str() != form_title(observed)
        || report["dialog_window"] != observed["form_window_id"]
        || report["pixel_dimensions"] != json!(dimensions)
    {
        return Err("the Windows observer did not verify the window of the scene".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::super::{alert_scene, mac_sheet_flag, validate_alert_state, validate_sheet_buttons};
    use super::*;

    #[test]
    fn the_fixture_has_an_app_that_is_a_zip() {
        let bytes = fixture().unwrap();
        assert_eq!(bytes, fixture().unwrap());
        let mut outer = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut inner = Vec::new();
        outer
            .by_name(ENTRY)
            .unwrap()
            .read_to_end(&mut inner)
            .unwrap();
        let mut inner = zip::ZipArchive::new(Cursor::new(inner)).unwrap();
        assert!(inner.by_name("manifest.json").is_ok());
    }

    #[test]
    fn the_formats_scene_needs_the_search_and_the_order() {
        const FALLING: [[&str; 2]; 6] = [
            ["Windows image", "None"],
            ["UDF image", ""],
            ["Raw disk image", "DiskImageMounter"],
            ["Nero image", "None"],
            ["DMG (UDIF)", "DiskImageMounter"],
            ["Alcohol 120% image", "None"],
        ];
        let ready = json!({
            "native_window_id": 7,
            "form_window_id": 9,
            "format_list": {
                "window_title": "Settings",
                "search": "image",
                "sorted_by": "Format",
                "descending": true,
                "formats": FALLING,
            },
        });
        let mut inline = ready.clone();
        inline["os"] = json!("windows");
        inline["form_window_id"] = Value::Null;
        inline["window_title"] = json!("Demo.zip - ArcForge");
        assert!(validate_formats(&inline).is_err());
        inline["settings_in_workspace"] = json!(true);
        validate_formats(&inline).unwrap();
        inline["form_window_id"] = json!(9);
        assert!(validate_formats(&inline).is_err());
        validate_formats(&ready).unwrap();
        for (field, wrong) in [
            ("window_title", json!("")),
            ("search", json!("")),
            ("sorted_by", json!("Extensions")),
            ("descending", json!(false)),
            (
                "formats",
                json!(FALLING.into_iter().rev().collect::<Vec<_>>()),
            ),
            ("formats", json!(&FALLING[..2])),
            ("formats", json!(vec![["ZIP", "Archive Utility"]; 6])),
        ] {
            let mut changed = ready.clone();
            changed["format_list"][field] = wrong;
            assert!(validate_formats(&changed).is_err(), "{field}");
        }
        if cfg!(any(windows, target_os = "macos")) {
            for id in [Value::Null, json!(0), json!(7)] {
                let mut changed = ready.clone();
                changed["form_window_id"] = id;
                assert!(validate_formats(&changed).is_err());
            }
        }
    }

    #[test]
    fn the_windows_observer_reports_the_dialog_of_the_app() {
        let observed = json!({
            "form_window_id": 9,
            "format_list": {"window_title": "Settings"},
        });
        let report = json!({
            "status": "captured", "capture_kind": "native-window",
            "native_window_chrome": true, "ownership_verified": true,
            "app_process_id": 42, "window_title": "Settings", "dialog_window": 9,
            "pixel_dimensions": [800, 600],
        });
        verify_windows_form(&report, 42, &observed, [800, 600]).unwrap();
        for (field, wrong) in [
            ("status", json!("unavailable")),
            ("ownership_verified", json!(false)),
            ("app_process_id", json!(43)),
            ("window_title", json!("Activity")),
            ("dialog_window", json!(7)),
            ("pixel_dimensions", json!([800, 601])),
        ] {
            let mut changed = report.clone();
            changed[field] = wrong;
            assert!(
                verify_windows_form(&changed, 42, &observed, [800, 600]).is_err(),
                "{field}"
            );
        }
    }

    #[test]
    fn the_question_names_the_file_the_app_and_both_answers() {
        let ready = json!({
            "os": "macos",
            "archive_open": true,
            "snapshot_id": "backup",
            "open_choice": {
                "entry": ENTRY,
                "stand_in_app": STAND_IN,
                "question": "How do you want to open “Weather.xapk”?",
                "detail": "This file is an archive, and another app can open it. \
                    Open as Archive shows its files in this window. \
                    Open in App Player gives that app a temporary copy.",
                "actions": ["Open as Archive", "Open in App Player"],
                "default_button": "Open as Archive",
            },
        });
        assert!(alert_scene(CHOICE_SCENE));
        validate_alert_state(&ready, CHOICE_SCENE).unwrap();
        for (field, wrong) in [
            ("question", json!("Open this file?")),
            ("detail", json!("This file is an archive.")),
            ("actions", json!(["Open as Archive", "Open"])),
            ("default_button", json!("Cancel")),
        ] {
            let mut changed = ready.clone();
            changed["open_choice"][field] = wrong;
            assert!(
                validate_alert_state(&changed, CHOICE_SCENE).is_err(),
                "{field}"
            );
        }
        assert_eq!(mac_sheet_flag(CHOICE_SCENE), Some("--sheet-region"));
        let sheet = json!({"default_button": "Open as Archive", "answer": "button 1"});
        validate_sheet_buttons(&sheet, CHOICE_SCENE).unwrap();
        for wrong in [
            json!({"default_button": "Cancel", "answer": "button 1"}),
            json!({"default_button": "Open as Archive", "answer": "button 0"}),
        ] {
            assert!(validate_sheet_buttons(&wrong, CHOICE_SCENE).is_err());
        }
    }

    #[test]
    fn settings_show_ask_beside_the_choices_of_the_system() {
        let ready = |os: &str, options: &[&str]| {
            json!({
                "os": os,
                "native_window_id": 7,
                "window_title": "Demo.zip - ArcForge",
                "settings_in_workspace": os == "windows",
                "form_window_id": (os != "windows").then_some(9),
                "metadata_setting": {
                    "window_title": "Settings",
                    "label": "macOS metadata in archives",
                    "options": options,
                    "selected": "Ask",
                },
            })
        };
        let macos = ["Ask", "Apply to Files", "Keep as ._ Files", "Leave Out"];
        validate_metadata_setting(&ready("macos", &macos)).unwrap();
        validate_metadata_setting(&ready("linux", &["Ask", "Keep as ._ Files", "Leave Out"]))
            .unwrap();
        validate_metadata_setting(&ready("windows", &["Ask", "Keep as ._ files", "Leave out"]))
            .unwrap();
        assert!(validate_metadata_setting(&ready("linux", &macos)).is_err());
        assert!(validate_metadata_setting(&ready("macos", &macos[1..])).is_err());
        let mut other = ready("macos", &macos);
        other["metadata_setting"]["selected"] = json!("Leave Out");
        assert!(validate_metadata_setting(&other).is_err());
    }

    #[test]
    fn the_question_counts_the_files_and_offers_the_choices_of_the_system() {
        let ready = |os: &str, actions: &[&str]| {
            json!({
                "os": os,
                "archive_open": true,
                "archive_name": "Notes from Finder.zip",
                "snapshot_id": "finder",
                "metadata_question": {
                    "question": "This archive has 5 files with macOS metadata.",
                    "detail": "These ._ files hold Finder tags, icons and other attributes \
                        of the files and folders they belong to.",
                    "actions": actions,
                    "default_button": actions[0],
                },
            })
        };
        let macos = ready(
            "macos",
            &["Apply to Files", "Keep as ._ Files", "Leave Out"],
        );
        assert!(alert_scene(METADATA_QUESTION_SCENE));
        validate_alert_state(&macos, METADATA_QUESTION_SCENE).unwrap();
        validate_alert_state(
            &ready("windows", &["Leave out", "Keep as ._ files"]),
            METADATA_QUESTION_SCENE,
        )
        .unwrap();
        // The other systems cannot apply the metadata.
        assert!(
            validate_metadata_question(&ready("linux", &["Apply to Files", "Leave Out"])).is_err()
        );
        for (field, wrong) in [
            (
                "question",
                json!("This archive has 6 files with macOS metadata."),
            ),
            ("detail", json!("")),
            ("actions", json!(["Leave Out"])),
            ("default_button", json!("Cancel")),
        ] {
            let mut changed = macos.clone();
            changed["metadata_question"][field] = wrong;
            assert!(validate_metadata_question(&changed).is_err(), "{field}");
        }
        assert_eq!(
            mac_sheet_flag(METADATA_QUESTION_SCENE),
            Some("--sheet-region")
        );
        let sheet = json!({"default_button": "Apply to Files", "answer": "button 1"});
        validate_sheet_buttons(&sheet, METADATA_QUESTION_SCENE).unwrap();
        let pressed = json!({"default_button": "Apply to Files", "answer": "button 0"});
        assert!(validate_sheet_buttons(&pressed, METADATA_QUESTION_SCENE).is_err());
    }
}
