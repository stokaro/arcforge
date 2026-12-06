//! The fixture and readiness checks of scenes 107 and 108, the alerts that
//! ask before a decoder takes more memory than is available (#579).
//!
//! The file is a Zstandard frame with a 512 MiB window and no content
//! size, as a program writing from a pipe leaves it. The capture build says
//! 64 MiB is available through the core's capture-only source, so the
//! alerts ask on any machine; each observer cancels, so nothing is decoded.

use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use super::{file_sha256, storage};
use crate::Result;

pub(super) const MEMORY_FIXTURE: &str = "Long Window.zst";
/// The frame's window, 2^29 bytes, as `zstd --long=29` writes it.
const WINDOW_LOG: u8 = 29;
const TEXT: &[u8] = b"Field notes, kept in a frame with a 512 MiB window.\n";
/// What ArcForge names for that window: ruzstd's ring buffer of the window
/// and 256 KiB, and 2 MiB of tables.
const NEEDED: &str = "514 MiB";
/// What the capture says is available.
const AVAILABLE: &str = "64 MiB";

/// The frame: its magic number; a header without a content size, checksum
/// or dictionary, with the window; then the text as one raw block, the
/// last.
fn frame() -> Vec<u8> {
    let mut frame = vec![0x28, 0xb5, 0x2f, 0xfd, 0x00, (WINDOW_LOG - 10) << 3];
    let size = u32::try_from(TEXT.len()).expect("a short line");
    frame.extend_from_slice(&(1 | size << 3).to_le_bytes()[..3]);
    frame.extend_from_slice(TEXT);
    frame
}

/// Write the frame into the storage scenes' folder, which scene 79 lists
/// as one folder row, and describe it for the evidence.
pub(super) fn write_fixture(storage_directory: &Path) -> Result<Value> {
    let path = storage_directory.join(MEMORY_FIXTURE);
    fs::write(&path, frame())?;
    Ok(json!({
        "folder": storage::STORAGE_FOLDER,
        "file": MEMORY_FIXTURE,
        "zstandard_window_bytes": 1_u64 << WINDOW_LOG,
        "content_size_recorded": false,
        "capture_available_memory": AVAILABLE,
        "sha256": file_sha256(&path)?,
    }))
}

/// The tests and the open read the frame and write nothing.
pub(super) fn verify_unchanged(storage_directory: &Path, evidence: &Value) -> Result<()> {
    if evidence["sha256"] != file_sha256(&storage_directory.join(MEMORY_FIXTURE))? {
        return Err("native capture changed the memory scenes' fixture".into());
    }
    Ok(())
}

fn reveal(os: &str) -> &'static str {
    match os {
        "macos" => "Show in Finder",
        "windows" => "Open file location",
        _ => "Show in Folder",
    }
}

/// The amounts every memory message names.
fn names_the_amounts(text: &Value) -> bool {
    text.as_str().is_some_and(|text| {
        text.contains(&format!("needs {NEEDED} of memory"))
            && text.contains(&format!("{AVAILABLE} is available now"))
    })
}

/// Scene 107: opening the frame from the empty window stops before it
/// decodes anything. The alert names what the decoder needs and what is
/// available, keeps the technical reason under Details, and offers Open
/// Anyway first and showing the file; Cancel comes from the shell.
pub(super) fn validate_open_alert(value: &Value) -> Result<()> {
    let failure = &value["open_failure"];
    let os = value["os"].as_str().unwrap_or_default();
    let open_anyway = if os == "windows" {
        "Open anyway"
    } else {
        "Open Anyway"
    };
    let question = format!("“{MEMORY_FIXTURE}” needs {NEEDED} of memory to open.");
    if value["archive_open"] == false
        && value["archive_name"] == MEMORY_FIXTURE
        && failure["question"] == question.as_str()
        && names_the_amounts(&failure["detail"])
        && failure["details"] == true
        && failure["actions"] == json!([open_anyway, reveal(os)])
        && value["workspace_status"] == question.as_str()
        && value["workspace_error"].is_null()
    {
        Ok(())
    } else {
        Err(format!("the memory open alert does not name the window's need: {value}").into())
    }
}

/// Scene 108: the frame is open, and Test Archive stopped before decoding.
/// The memory alert names the amounts, says nothing has been written, and
/// offers Continue before the shell's Cancel. The error bar behind it
/// names the refusal.
pub(super) fn validate_alert(value: &Value) -> Result<()> {
    let alert = &value["memory_alert"];
    if value["archive_open"] == true
        && value["archive_name"] == MEMORY_FIXTURE
        && value["snapshot_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
        && alert["question"] == format!("Allow ArcForge to use {NEEDED} of memory?").as_str()
        && names_the_amounts(&alert["detail"])
        && alert["detail"]
            .as_str()
            .is_some_and(|detail| detail.ends_with("Nothing has been written yet."))
        && alert["actions"] == json!(["Continue"])
        && alert["kind"] == "warning"
        && alert["dismiss"] == "Cancel"
        && value["workspace_error"].as_str().is_some_and(|error| {
            error.contains(&format!(
                "decoding needs {NEEDED} of memory, and {AVAILABLE} is available now"
            ))
        })
    {
        Ok(())
    } else {
        Err(format!("the memory alert does not name the test's need: {value}").into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Scene 107 runs in the chain of open-failure scenes that start from
    /// the empty window and leave it empty; scene 108 opens its file in
    /// place of scene 65's archive, and scene 46 closes it.
    #[test]
    fn the_memory_scenes_are_light_alerts_in_their_place() {
        let names: Vec<&str> = super::super::SCENES.iter().map(|(name, _)| *name).collect();
        let open = names
            .iter()
            .position(|name| *name == "107-memory-open-alert")
            .unwrap();
        assert_eq!(
            names[open - 1..=open + 1],
            [
                "97-split-zip-damaged",
                "107-memory-open-alert",
                "45-open-failure-alert"
            ]
        );
        let test = names
            .iter()
            .position(|name| *name == "108-memory-alert")
            .unwrap();
        assert_eq!(
            names[test - 1..=test + 1],
            [
                "65-scanned-archive-info",
                "108-memory-alert",
                "46-test-damaged-alert"
            ]
        );
        for scene in ["107-memory-open-alert", "108-memory-alert"] {
            assert!(super::super::alert_scene(scene), "{scene}");
            assert!(!super::super::password_scene(scene), "{scene}");
            assert!(!super::super::temporary_scene(scene), "{scene}");
            assert_eq!(super::super::expected_theme(scene), "light");
        }
    }

    #[test]
    fn the_frame_declares_a_512_mib_window_and_no_content_size() {
        let frame = frame();
        assert_eq!(frame[..4], [0x28, 0xb5, 0x2f, 0xfd]);
        // No content size, single segment, checksum or dictionary.
        assert_eq!(frame[4], 0);
        // Exponent 19 and mantissa 0: a window of 2^(10 + 19) bytes.
        assert_eq!(frame[5], 19 << 3);
        let header = u32::from(frame[6]) | u32::from(frame[7]) << 8 | u32::from(frame[8]) << 16;
        assert_eq!(header & 1, 1, "the last block");
        assert_eq!(header >> 1 & 3, 0, "a raw block");
        assert_eq!((header >> 3) as usize, TEXT.len());
        assert_eq!(&frame[9..], TEXT);
    }

    fn open_alert(os: &str) -> Value {
        let question = format!("“{MEMORY_FIXTURE}” needs {NEEDED} of memory to open.");
        json!({
            "os": os,
            "archive_open": false,
            "archive_name": MEMORY_FIXTURE,
            "workspace_status": question,
            "workspace_error": null,
            "open_failure": {
                "question": question,
                "detail": "Decoding it needs 514 MiB of memory for its dictionary, window or header, and 64 MiB is available now. ArcForge can go on; the computer may then move memory to disk and slow down.",
                "actions": [if os == "windows" { "Open anyway" } else { "Open Anyway" }, reveal(os)],
                "details": true,
            },
        })
    }

    #[test]
    fn the_open_alert_names_the_amounts_and_offers_open_anyway() {
        for os in ["macos", "windows", "linux"] {
            assert!(validate_open_alert(&open_alert(os)).is_ok(), "{os}");
        }
        for (pointer, value) in [
            ("/archive_open", json!(true)),
            ("/archive_name", json!("Download.zip")),
            (
                "/open_failure/question",
                json!("“Long Window.zst” could not be opened."),
            ),
            (
                "/open_failure/detail",
                json!("Decoding it needs 514 MiB of memory."),
            ),
            ("/open_failure/details", json!(false)),
            ("/open_failure/actions", json!(["Show in Finder"])),
            (
                "/open_failure/actions",
                json!(["Open Anyway", "Show in Finder", "Cancel"]),
            ),
            (
                "/workspace_error",
                json!("decoding needs 514 MiB of memory"),
            ),
        ] {
            let mut invalid = open_alert("macos");
            *invalid.pointer_mut(pointer).unwrap() = value;
            assert!(validate_open_alert(&invalid).is_err(), "{pointer}");
        }
        // Windows writes the action in sentence case.
        let mut title_case = open_alert("windows");
        title_case["open_failure"]["actions"] = json!(["Open Anyway", "Open file location"]);
        assert!(validate_open_alert(&title_case).is_err());
    }

    fn memory_alert() -> Value {
        json!({
            "archive_open": true,
            "archive_name": MEMORY_FIXTURE,
            "snapshot_id": "opened",
            "workspace_status": "“Long Window.zst” could not be tested.",
            "workspace_error": "decoding needs 514 MiB of memory, and 64 MiB is available now",
            "memory_alert": {
                "question": "Allow ArcForge to use 514 MiB of memory?",
                "detail": "Decoding this archive needs 514 MiB of memory for its dictionary, window or header, and 64 MiB is available now. ArcForge can go on; the computer may then move memory to disk and slow down. Nothing has been written yet.",
                "actions": ["Continue"],
                "kind": "warning",
                "dismiss": "Cancel",
            },
        })
    }

    #[test]
    fn the_memory_alert_names_the_amounts_and_offers_continue() {
        assert!(validate_alert(&memory_alert()).is_ok());
        for (pointer, value) in [
            ("/archive_open", json!(false)),
            ("/snapshot_id", json!("")),
            (
                "/memory_alert/question",
                json!("Allow ArcForge to use 64 MiB of memory?"),
            ),
            (
                "/memory_alert/detail",
                json!("Decoding this archive needs 514 MiB of memory."),
            ),
            ("/memory_alert/actions", json!(["Continue", "Cancel"])),
            ("/memory_alert/kind", json!("error")),
            ("/memory_alert/dismiss", json!("OK")),
            ("/workspace_error", json!(null)),
        ] {
            let mut invalid = memory_alert();
            *invalid.pointer_mut(pointer).unwrap() = value;
            assert!(validate_alert(&invalid).is_err(), "{pointer}");
        }
    }
}
