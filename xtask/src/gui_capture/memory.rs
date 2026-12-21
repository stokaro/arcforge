//! The fixture and readiness checks of scenes 107 and 108, the alerts that
//! ask before a decoder takes more memory than is available (#579).
//!
//! The file is a Zstandard frame with a 512 MiB window and no content
//! size, as a program writing from a pipe leaves it. The capture build says
//! 64 MiB is available through the core's capture-only source, so the
//! alerts ask on any machine. Each observer approves the owned alert,
//! then the capture records the operation that finished.

use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use super::{file_sha256, storage};
use crate::Result;

pub(super) const MEMORY_FIXTURE: &str = "Long Window.zst";
/// The frame's window, 2^29 bytes, as `zstd --long=29` writes it.
const WINDOW_LOG: u8 = 29;
const TEXT: &[u8] = b"Field notes, kept in a frame with a 512 MiB window.\n";
/// The low 32 bits of the content's XXH64, as emitted by zstd --check.
const CONTENT_CHECKSUM: [u8; 4] = [0x4d, 0xf8, 0xfa, 0xd8];
/// What ArcForge names for that window: ruzstd's ring buffer of the window
/// and 256 KiB, and 2 MiB of tables.
const NEEDED: &str = "514 MiB";
/// What the capture says is available.
const AVAILABLE: &str = "64 MiB";
const REPLAY: &str = "Memory replay";
const OUTPUT: &str = "Long Window";
// A 512 MiB window, 256 KiB and a ring-buffer slot, plus 2 MiB of tables.
const AGREED_BYTES: u64 = 514 * 1024 * 1024 + 256 * 1024 + 1;

/// The frame has a window and checksum but no declared content size or
/// dictionary. Its payload is one raw block.
fn frame() -> Vec<u8> {
    let mut frame = vec![0x28, 0xb5, 0x2f, 0xfd, 0x04, (WINDOW_LOG - 10) << 3];
    let size = u32::try_from(TEXT.len()).expect("a short line");
    frame.extend_from_slice(&(1 | size << 3).to_le_bytes()[..3]);
    frame.extend_from_slice(TEXT);
    frame.extend_from_slice(&CONTENT_CHECKSUM);
    frame
}

/// Write the frame into the storage scenes' folder, which scene 79 lists
/// as one folder row, and describe it for the evidence.
pub(super) fn write_fixture(storage_directory: &Path) -> Result<Value> {
    let path = storage_directory.join(MEMORY_FIXTURE);
    fs::write(&path, frame())?;
    let replay = storage_directory.join(REPLAY);
    fs::create_dir(&replay)?;
    fs::write(replay.join(MEMORY_FIXTURE), frame())?;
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

/// Prove the fixture finished opening or passed Test Archive.
pub(super) fn validate_result(value: &Value, tested: bool) -> Result<()> {
    let valid_test = if tested {
        value["verified_bytes"] == TEXT.len()
            && value["workspace_status"]
                == format!("Tested “{MEMORY_FIXTURE}”: the entry is intact.")
    } else {
        value["verified_bytes"].is_null()
    };
    if value["archive_open"] == true
        && value["archive_name"] == MEMORY_FIXTURE
        && value["entry_count"] == 1
        && value["agreed_memory_bytes"] == AGREED_BYTES
        && value["snapshot_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
        && value["workspace_error"].is_null()
        && valid_test
    {
        Ok(())
    } else {
        Err(format!("the native memory approval did not complete its operation: {value}").into())
    }
}

pub(super) fn validate_extraction(value: &Value) -> Result<()> {
    let report = &value["memory_extraction"];
    let copy = super::os_case(value["os"].as_str().unwrap_or_default(), "Copy Destination");
    if report["question"] == "Extraction complete"
        && report["actions"] == json!([copy])
        && report["default_button"] == "Done"
        && report["detail"]
            .as_str()
            .is_some_and(|text| text.contains(REPLAY))
        && report["bytes_written"] == TEXT.len()
        && value["agreed_memory_bytes"] == AGREED_BYTES
        && value["snapshot_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
    {
        Ok(())
    } else {
        Err(format!("the extraction report lacks the approved output: {value}").into())
    }
}

/// Check the actual folder before each response and again after Done.
pub(super) fn verify_extraction(storage_directory: &Path, completed: bool) -> Result<Value> {
    let replay = storage_directory.join(REPLAY);
    if fs::read(replay.join(MEMORY_FIXTURE))? != frame() {
        return Err("the memory replay's source was modified".into());
    }
    if !completed {
        storage::require_names(&replay, &[MEMORY_FIXTURE])?;
        return Ok(json!({"files_written": 0}));
    }
    storage::require_names(&replay, &[OUTPUT, MEMORY_FIXTURE])?;
    let output = replay.join(OUTPUT);
    if !output.symlink_metadata()?.is_file() || fs::read(&output)? != TEXT {
        return Err("the memory replay did not write the expected line".into());
    }
    Ok(json!({"files_written": 1, "bytes": TEXT.len(), "sha256": file_sha256(&output)?}))
}

/// Continue must finish work on the same snapshot visible behind the alert.
pub(super) fn validate_same_document(result: &Value, before: &Value) -> Result<()> {
    if result["snapshot_id"] != before["snapshot_id"] {
        Err("the operation after memory approval did not use the same snapshot".into())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_and_extraction_memory_checks_use_the_same_bytes() {
        let hex = include_str!("../../../tests/fixtures/long-window-zstd.hex");
        assert_eq!(frame(), super::super::decode_hex(hex).unwrap());
    }

    /// The actual operation must settle after each native answer before
    /// another archive can replace the fixture.
    #[test]
    fn native_memory_consent_records_completed_operations_before_leaving() {
        let names: Vec<&str> = super::super::SCENES.iter().map(|(name, _)| *name).collect();
        let open = names
            .iter()
            .position(|name| *name == "107-memory-open-alert")
            .unwrap();
        assert_eq!(
            names[open - 1..=open + 2],
            [
                "97-split-zip-damaged",
                "107-memory-open-alert",
                "128-memory-opened",
                "45-open-failure-alert"
            ]
        );
        let test = names
            .iter()
            .position(|name| *name == "108-memory-alert")
            .unwrap();
        assert_eq!(
            names[test - 1..=test + 5],
            [
                "65-scanned-archive-info",
                "108-memory-alert",
                "129-memory-test-completed",
                "156-memory-extract-cancel",
                "157-memory-extract-alert",
                "158-memory-extracted",
                "46-test-damaged-alert"
            ]
        );
        for scene in [
            "107-memory-open-alert",
            "108-memory-alert",
            "156-memory-extract-cancel",
            "157-memory-extract-alert",
            "158-memory-extracted",
        ] {
            assert!(super::super::alert_scene(scene), "{scene}");
            assert!(!super::super::password_scene(scene), "{scene}");
            assert!(!super::super::temporary_scene(scene), "{scene}");
            assert_eq!(super::super::expected_theme(scene), "light");
        }
    }

    #[test]
    fn a_success_message_cannot_replace_the_actual_extracted_bytes() {
        let directory = std::env::temp_dir().join(format!(
            "arcforge-memory-replay-test-{}",
            std::process::id()
        ));
        fs::create_dir(&directory).unwrap();
        write_fixture(&directory).unwrap();
        let replay = directory.join(REPLAY);
        verify_extraction(&directory, false).unwrap();
        assert!(verify_extraction(&directory, true).is_err());
        fs::write(replay.join(OUTPUT), vec![0; TEXT.len()]).unwrap();
        assert!(verify_extraction(&directory, false).is_err());
        assert!(verify_extraction(&directory, true).is_err());
        fs::write(replay.join(OUTPUT), TEXT).unwrap();
        verify_extraction(&directory, true).unwrap();
        fs::write(replay.join("extra"), []).unwrap();
        assert!(verify_extraction(&directory, true).is_err());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_memory_extraction_sheets_record_cancel_continue_and_done() {
        for (scene, flag, default, answer) in [
            ("156-memory-extract-cancel", "--sheet", "Continue", "escape"),
            ("157-memory-extract-alert", "--sheet", "Continue", "return"),
            ("158-memory-extracted", "--sheet-region", "Done", "button 0"),
        ] {
            assert_eq!(super::super::mac_sheet_flag(scene), Some(flag));
            let alert = json!({"default_button": default, "answer": answer});
            super::super::validate_sheet_buttons(&alert, scene).unwrap();
            let wrong = json!({"default_button": "Cancel", "answer": answer});
            assert!(super::super::validate_sheet_buttons(&wrong, scene).is_err());
            let wrong = json!({"default_button": default, "answer":"button 1"});
            assert!(super::super::validate_sheet_buttons(&wrong, scene).is_err());
        }
    }

    #[test]
    fn macos_memory_test_dismisses_the_native_success_sheet() {
        let scene = "129-memory-test-completed";
        assert_eq!(super::super::alert_scene(scene), cfg!(target_os = "macos"));
        assert_eq!(super::super::mac_sheet_flag(scene), Some("--sheet"));
        for (default, answer, accepted) in [
            ("OK", "return", true),
            ("Cancel", "return", false),
            ("OK", "button 0", false),
        ] {
            let alert = json!({"default_button": default, "answer": answer});
            assert_eq!(
                super::super::validate_sheet_buttons(&alert, scene).is_ok(),
                accepted
            );
        }
    }

    #[test]
    fn the_frame_declares_a_512_mib_window_and_no_content_size() {
        let frame = frame();
        assert_eq!(frame[..4], [0x28, 0xb5, 0x2f, 0xfd]);
        // A checksum is present. No content size, single segment or dictionary.
        assert_eq!(frame[4], 0x04);
        // Exponent 19 and mantissa 0: a window of 2^(10 + 19) bytes.
        assert_eq!(frame[5], 19 << 3);
        let header = u32::from(frame[6]) | u32::from(frame[7]) << 8 | u32::from(frame[8]) << 16;
        assert_eq!(header & 1, 1, "the last block");
        assert_eq!(header >> 1 & 3, 0, "a raw block");
        assert_eq!((header >> 3) as usize, TEXT.len());
        assert_eq!(&frame[9..9 + TEXT.len()], TEXT);
        assert_eq!(frame[9 + TEXT.len()..], CONTENT_CHECKSUM);
    }

    #[test]
    fn memory_consent_evidence_requires_the_finished_fixture_and_its_verified_bytes() {
        let opened = json!({
            "archive_open": true,
            "archive_name": "Long Window.zst",
            "entry_count": 1,
            "agreed_memory_bytes": 539230209_u64,
            "snapshot_id": "original-snapshot",
            "workspace_status": "Archive opened",
            "verified_bytes": null,
        });
        validate_result(&opened, false).unwrap();
        assert!(validate_result(&opened, true).is_err());

        let mut tested = opened;
        tested["workspace_status"] = json!("Tested “Long Window.zst”: the entry is intact.");
        tested["verified_bytes"] = json!(TEXT.len());
        validate_result(&tested, true).unwrap();
        let same = json!({"snapshot_id": "original-snapshot"});
        validate_same_document(&tested, &same).unwrap();
        let replaced = json!({"snapshot_id": "replacement-snapshot"});
        assert!(validate_same_document(&tested, &replaced).is_err());

        for (field, invalid) in [
            ("agreed_memory_bytes", json!(null)),
            ("verified_bytes", json!(TEXT.len() - 1)),
            ("workspace_error", json!("Memory was refused")),
        ] {
            let mut lost = tested.clone();
            lost[field] = invalid;
            assert!(validate_result(&lost, true).is_err(), "{field}");
        }
    }

    #[test]
    fn macos_memory_capture_requires_return_on_the_correct_default_button() {
        for (scene, label) in [
            ("107-memory-open-alert", "Open Anyway"),
            ("108-memory-alert", "Continue"),
        ] {
            let alert = json!({"answer": "return", "default_button": label});
            super::super::validate_sheet_buttons(&alert, scene).unwrap();
            let cancel = json!({"answer": "return", "default_button": "Cancel"});
            assert!(super::super::validate_sheet_buttons(&cancel, scene).is_err());
            let ended = json!({"answer": "button 0", "default_button": label});
            assert!(super::super::validate_sheet_buttons(&ended, scene).is_err());
        }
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
