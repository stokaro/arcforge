//! Scenes 150 to 154 of the Windows and Linux runs: the rendered Markdown
//! preview (#330), Direct Mode saving a rename at once (#102), and Collect
//! Mode gathering two copied files for New Archive (#103).
//!
//! Direct Mode saves over its own copy of the demo archive; the observer
//! chooses Turn On in the platform's alert, and Python's zipfile reads the
//! file the save replaced. For Collect Mode the capture controller puts two
//! files of the capture directory on the system clipboard through
//! ArcForge's file clipboard, as a file manager's Copy does, and the mode's
//! own look at the clipboard takes them. The New Archive alert is canceled,
//! so nothing is written.

use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};

use super::{case_of, cased, file_sha256, reject_save_staging};
use crate::Result;

pub(super) const MARKDOWN_SCENE: &str = "150-rendered-markdown";
pub(super) const DIRECT_ALERT_SCENE: &str = "151-direct-mode-alert";
pub(super) const DIRECT_RENAME_SCENE: &str = "152-direct-mode-rename";
pub(super) const COLLECT_SCENE: &str = "153-collect-mode";
pub(super) const COLLECTION_ARCHIVE_SCENE: &str = "154-archive-from-collection";

/// The demo archive's Markdown entry, as scripts/generate_ui_fixture.py
/// writes it.
const RELEASE_NOTES: &[u8] = b"# Release notes\n\n- ZIP and ZIP64 browsing\n- Text and hexadecimal previews\n- Selected or complete extraction\n";
pub(super) const DIRECT_FIXTURE: &str = "workspace-direct.zip";
const RENAMED_FROM: &str = "Documents/Release-notes.md";
const RENAMED_TO: &str = "Documents/Changes.md";
const ACTIVE: &str = "Direct Mode: each change is saved at once";
const DIRECT_MODE_DETAIL: &str = "Each change you make is saved to the archive on disk at once, with the same checks as Save. Undo is not available while Direct Mode is on.";
const COLLECT_FOLDER: &str = "Collect inputs";
const ITINERARY: &str = "Itinerary.txt";
const ITINERARY_BYTES: &[u8] = b"Synthetic travel itinerary.\n";
/// What the capture copies, relative to the capture directory: the
/// Agenda the Add scenes use, and a file in a folder of its own.
const COLLECTED: [&str; 2] = ["Agenda.txt", "Collect inputs/Itinerary.txt"];

/// Copy the demo archive for Direct Mode and write the second file Collect
/// Mode gathers. Returns the evidence of both.
pub(super) fn write_fixtures(directory: &Path, demo: &Path) -> Result<Value> {
    let direct = directory.join(DIRECT_FIXTURE);
    fs::copy(demo, &direct)?;
    let folder = directory.join(COLLECT_FOLDER);
    fs::create_dir(&folder)?;
    fs::write(folder.join(ITINERARY), ITINERARY_BYTES)?;
    Ok(json!({
        "direct_mode": {
            "file": DIRECT_FIXTURE,
            "copied_from": "workspace-demo.zip",
            "sha256": file_sha256(&direct)?,
        },
        "collected": COLLECTED,
    }))
}

/// Scene 150 previews the Markdown entry in its rendered view.
pub(super) fn validate_markdown(value: &Value) -> Result<()> {
    if value["selected_entry_name"] != RENAMED_FROM
        || value["preview_rendered"] != true
        || value["preview_bytes"] != RELEASE_NOTES.len()
        || !value["preview_image_size"].is_null()
    {
        return Err("the Markdown preview is not shown in its rendered view".into());
    }
    Ok(())
}

/// Scene 151 asks before Direct Mode turns on for the clean copy; scene
/// 152 shows the rename it saved, selected and previewed, with the
/// window saying the mode is on.
pub(super) fn validate_direct_mode(value: &Value, saved: bool) -> Result<()> {
    let entries = value["archive_entries"]
        .as_array()
        .ok_or("the Direct Mode scene does not list the archive")?;
    let lists = |name: &str| entries.iter().any(|entry| entry == name);
    let common = value["archive_open"] == true
        && value["archive_name"] == DIRECT_FIXTURE
        && value["snapshot_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
        && value["document_dirty"] == false
        && value["workspace_error"].is_null()
        && lists(if saved { RENAMED_TO } else { RENAMED_FROM })
        && !lists(if saved { RENAMED_FROM } else { RENAMED_TO });
    if !saved {
        let alert = &value["direct_mode_alert"];
        if !common
            || value["direct_mode"] != false
            || !value["direct_mode_indicator"].is_null()
            || alert["question"] != format!("Turn on Direct Mode for “{DIRECT_FIXTURE}”?")
            || alert["detail"] != DIRECT_MODE_DETAIL
            || alert["actions"] != json!(["Turn On"])
            || alert["default_button"] != "Turn On"
            || alert["kind"] != "question"
        {
            return Err("the Direct Mode alert does not ask about the clean copy".into());
        }
        return Ok(());
    }
    if !common
        || value["direct_mode"] != true
        || value["direct_mode_indicator"] != ACTIVE
        || value["window_subtitle"] != ACTIVE
        || value["selected_entry_name"] != RENAMED_TO
        || value["preview_rendered"] != true
        || !value["direct_mode_alert"].is_null()
    {
        return Err("Direct Mode did not save the rename with the mode shown as on".into());
    }
    Ok(())
}

/// Scene 153 collects the two copied files in a window without an
/// archive; scene 154 has New Archive's alert for them in front of it.
pub(super) fn validate_collect(value: &Value, review: bool) -> Result<()> {
    let alert = &value["new_archive_review"];
    if value["archive_open"] != false
        || value["collected_items"] != json!(COLLECTED)
        || value["collect_indicator"] != "Collecting copied files: 2 items"
        || value["collect_clipboard_source"] != "capture-controller"
        || !value["workspace_error"].is_null()
        || alert.is_null() == review
    {
        return Err("Collect Mode did not gather the two copied files".into());
    }
    if !review {
        if value["workspace_status"] != "Collected 2 items: 2 in all." {
            return Err("Collect Mode did not report the two copied files".into());
        }
        return Ok(());
    }
    let actions = cased(value, &["Add Files…", "Add Folders…", "Review Contents…"]);
    if alert["question"] != case_of(value, "New Archive")
        || !alert["detail"]
            .as_str()
            .is_some_and(|detail| detail.starts_with("2 items selected."))
        || alert["actions"] != actions
        || alert["default_button"] != actions[0]
        || alert["kind"] != "question"
    {
        return Err("New Archive from Collection did not ask about the two items".into());
    }
    Ok(())
}

/// Before Turn On, the copy is the demo archive's bytes.
pub(super) fn verify_unsaved(directory: &Path, demo_sha256: &str) -> Result<()> {
    if file_sha256(&directory.join(DIRECT_FIXTURE))? != demo_sha256 {
        return Err("Direct Mode wrote its copy before Turn On".into());
    }
    Ok(())
}

/// Read the copy Direct Mode saved over with Python's zipfile: the same
/// entries, payloads and metadata, with the one rename.
pub(super) fn verify_saved(root: &Path, directory: &Path, demo: &Path) -> Result<Value> {
    let saved = directory.join(DIRECT_FIXTURE);
    let mut verify = Command::new(if cfg!(windows) { "python" } else { "python3" });
    verify
        .current_dir(root)
        .arg("-c")
        .arg(
            r#"
import sys
import zipfile

renamed_from, renamed_to = sys.argv[3], sys.argv[4]
with zipfile.ZipFile(sys.argv[1]) as source, zipfile.ZipFile(sys.argv[2]) as saved:
    names = source.namelist()
    expected = [renamed_to if name == renamed_from else name for name in names]
    if renamed_from not in names or sorted(saved.namelist()) != sorted(expected):
        raise SystemExit('the Direct Mode save differs from the rename')
    if saved.comment != source.comment or saved.testzip() is not None:
        raise SystemExit('the Direct Mode save failed comment or CRC verification')
    for name in names:
        before = source.getinfo(name)
        after = saved.getinfo(renamed_to if name == renamed_from else name)
        if saved.read(after) != source.read(before):
            raise SystemExit(f'the Direct Mode save changed the payload of {name}')
        kept = (before.date_time, before.external_attr, before.comment)
        if (after.date_time, after.external_attr, after.comment) != kept:
            raise SystemExit(f'the Direct Mode save changed the metadata of {name}')
        if name != renamed_from and (after.create_system, after.extra) != (before.create_system, before.extra):
            raise SystemExit(f'the Direct Mode save changed the fields of {name}')
"#,
        )
        .arg(demo)
        .arg(&saved)
        .arg(RENAMED_FROM)
        .arg(RENAMED_TO);
    crate::run(&mut verify)?;
    reject_save_staging(directory)?;
    Ok(json!({
        "file": DIRECT_FIXTURE,
        "sha256": file_sha256(&saved)?,
        "renamed": {"from": RENAMED_FROM, "to": RENAMED_TO},
        "retained_entry_metadata_verified": true,
        "staging_removed": true,
        "verified_independently_with": "Python zipfile",
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn direct(saved: bool) -> Value {
        let (present, alert, indicator) = if saved {
            (RENAMED_TO, Value::Null, json!(ACTIVE))
        } else {
            (
                RENAMED_FROM,
                json!({
                    "question": "Turn on Direct Mode for “workspace-direct.zip”?",
                    "detail": DIRECT_MODE_DETAIL,
                    "actions": ["Turn On"],
                    "default_button": "Turn On",
                    "kind": "question",
                }),
                Value::Null,
            )
        };
        json!({
            "archive_open": true,
            "archive_name": DIRECT_FIXTURE,
            "snapshot_id": "snapshot",
            "direct_mode": saved,
            "direct_mode_indicator": indicator,
            "window_subtitle": if saved { ACTIVE } else { "" },
            "archive_entries": ["Documents/Guide.txt", present, "README.txt"],
            "selected_entry_name": if saved { RENAMED_TO } else { "" },
            "preview_rendered": saved,
            "document_dirty": false,
            "workspace_error": null,
            "direct_mode_alert": alert,
        })
    }

    #[test]
    fn the_markdown_scene_requires_the_rendered_view_of_the_fixture() {
        let ready = json!({
            "selected_entry_name": RENAMED_FROM,
            "preview_rendered": true,
            "preview_bytes": RELEASE_NOTES.len(),
            "preview_image_size": null,
        });
        validate_markdown(&ready).unwrap();
        for (pointer, wrong) in [
            ("/preview_rendered", json!(false)),
            ("/preview_bytes", json!(1)),
            ("/selected_entry_name", json!("Documents/Guide.txt")),
            ("/preview_image_size", json!([1, 1])),
        ] {
            let mut invalid = ready.clone();
            *invalid.pointer_mut(pointer).unwrap() = wrong;
            assert!(validate_markdown(&invalid).is_err(), "{pointer}");
        }
    }

    #[test]
    fn direct_mode_asks_first_then_shows_the_saved_rename() {
        validate_direct_mode(&direct(false), false).unwrap();
        validate_direct_mode(&direct(true), true).unwrap();
        // Each state is only valid for its own scene.
        assert!(validate_direct_mode(&direct(false), true).is_err());
        assert!(validate_direct_mode(&direct(true), false).is_err());
        for (saved, pointer, wrong) in [
            (false, "/direct_mode", json!(true)),
            (false, "/document_dirty", json!(true)),
            (false, "/direct_mode_alert/default_button", json!("Cancel")),
            (false, "/direct_mode_alert/actions", json!(["Turn on"])),
            (false, "/archive_name", json!("workspace-demo.zip")),
            (true, "/direct_mode_indicator", json!(null)),
            (true, "/window_subtitle", json!("")),
            (true, "/selected_entry_name", json!(RENAMED_FROM)),
            (true, "/preview_rendered", json!(false)),
            (true, "/document_dirty", json!(true)),
            (true, "/archive_entries", json!([RENAMED_FROM, RENAMED_TO])),
            (true, "/workspace_error", json!("failed")),
        ] {
            let mut invalid = direct(saved);
            *invalid.pointer_mut(pointer).unwrap() = wrong;
            assert!(validate_direct_mode(&invalid, saved).is_err(), "{pointer}");
        }
    }

    fn collect(os: &str, review: bool) -> Value {
        let case = |text: &str| super::super::os_case(os, text);
        let mut value = json!({
            "os": os,
            "archive_open": false,
            "collected_items": COLLECTED,
            "collect_indicator": "Collecting copied files: 2 items",
            "collect_clipboard_source": "capture-controller",
            "workspace_status": "Collected 2 items: 2 in all.",
            "workspace_error": null,
            "new_archive_review": null,
        });
        if review {
            value["new_archive_review"] = json!({
                "question": case("New Archive"),
                "detail": "2 items selected. Add files or folders, then review the archive contents.\nZIP write limits · No Limits",
                "actions": [case("Add Files…"), case("Add Folders…"), case("Review Contents…")],
                "default_button": case("Add Files…"),
                "kind": "question",
            });
        }
        value
    }

    #[test]
    fn collect_mode_shows_the_copied_files_then_new_archive_asks_about_them() {
        for os in ["windows", "linux"] {
            validate_collect(&collect(os, false), false).unwrap();
            validate_collect(&collect(os, true), true).unwrap();
            assert!(validate_collect(&collect(os, true), false).is_err());
            assert!(validate_collect(&collect(os, false), true).is_err());
        }
        // Windows writes the alert in sentence case.
        let windows = collect("windows", true);
        assert_eq!(windows["new_archive_review"]["question"], "New archive");
        let mut title_case = windows.clone();
        title_case["new_archive_review"]["question"] = json!("New Archive");
        assert!(validate_collect(&title_case, true).is_err());
        for (review, pointer, wrong) in [
            (false, "/collected_items", json!(["Agenda.txt"])),
            (
                false,
                "/collect_indicator",
                json!("Collecting copied files"),
            ),
            (false, "/workspace_status", json!("Collect Mode is on.")),
            (false, "/archive_open", json!(true)),
            (false, "/collect_clipboard_source", json!(null)),
            (
                true,
                "/new_archive_review/detail",
                json!("1 item selected."),
            ),
            (true, "/new_archive_review/default_button", json!("Cancel")),
        ] {
            let mut invalid = collect("linux", review);
            *invalid.pointer_mut(pointer).unwrap() = wrong;
            assert!(validate_collect(&invalid, review).is_err(), "{pointer}");
        }
    }

    #[test]
    fn the_fixtures_copy_the_demo_archive_and_add_a_second_folder() {
        let directory =
            std::env::temp_dir().join(format!("arcforge-workflow-fixtures-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir(&directory).unwrap();
        let demo = directory.join("workspace-demo.zip");
        fs::write(&demo, b"PK demo").unwrap();
        let evidence = write_fixtures(&directory, &demo).unwrap();
        let demo_sha256 = file_sha256(&demo).unwrap();
        assert_eq!(evidence["direct_mode"]["sha256"], demo_sha256);
        verify_unsaved(&directory, &demo_sha256).unwrap();
        assert_eq!(
            fs::read(directory.join(COLLECT_FOLDER).join(ITINERARY)).unwrap(),
            ITINERARY_BYTES
        );
        fs::write(directory.join(DIRECT_FIXTURE), b"PK saved").unwrap();
        assert!(verify_unsaved(&directory, &demo_sha256).is_err());
        fs::remove_dir_all(&directory).unwrap();
    }
}
