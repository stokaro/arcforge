//! Scenes 115 to 117 (#54): an archive inside another opens in the same
//! window, its copy shows progress, and Back returns to the parent with
//! the entry selected. Scenes 130 and 131 show staging and separate Save As.

use std::io::{Cursor, Read, Seek, Write};
use std::path::Path;

use serde_json::{Value, json};
use zip::write::SimpleFileOptions;

use super::file_sha256;
use crate::Result;

pub(super) const NESTED_FIXTURE: &str = "Project files.zip";
const INNER_ENTRY: &str = "Releases/Field Notes 1.0.zip";
const INNER_NAME: &str = "Field Notes 1.0.zip";
const CHILD_COPY: &str = "Field Notes edited.zip";
const PARENT_COPY: &str = "Project files edited.zip";
/// The stored file that makes the inner ZIP long enough for its copy to
/// report part way.
const SAMPLES_BYTES: usize = 6 * 1024 * 1024;
pub(super) const SCENES: [&str; 5] = [
    "115-nested-open-progress",
    "116-nested-archive",
    "117-nested-archive-return",
    "130-nested-child-staged",
    "131-nested-parent-saved",
];

/// Write `NESTED_FIXTURE` and return its record.
pub(super) fn write_fixture(directory: &Path) -> Result<Value> {
    let path = directory.join(NESTED_FIXTURE);
    let (outer, inner) = fixture()?;
    std::fs::write(&path, outer)?;
    Ok(json!({
        "file": NESTED_FIXTURE,
        "entry": INNER_ENTRY,
        "entry_bytes": inner,
        "sha256": file_sha256(&path)?,
    }))
}

/// Fail unless the fixture still has the bytes its record names.
pub(super) fn verify_fixture(directory: &Path, record: &Value) -> Result<()> {
    if record["sha256"] != file_sha256(&directory.join(NESTED_FIXTURE))? {
        return Err("native capture changed the nested archive fixture".into());
    }
    Ok(())
}

/// Check the child copy and the enclosing copy with the fixture's
/// independent ZIP reader. The enclosing source is checked separately.
pub(super) fn verify_saved_copies(directory: &Path, parent_saved: bool) -> Result<Value> {
    fn member<R: Read + Seek>(archive: &mut zip::ZipArchive<R>, name: &str) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        archive.by_name(name)?.read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    let child_path = directory.join(CHILD_COPY);
    let parent_path = directory.join(PARENT_COPY);
    let mut original = zip::ZipArchive::new(std::fs::File::open(directory.join(NESTED_FIXTURE))?)?;
    let original_child = member(&mut original, INNER_ENTRY)?;
    let mut previous = zip::ZipArchive::new(Cursor::new(original_child))?;
    let mut edited = zip::ZipArchive::new(std::fs::File::open(&child_path)?)?;
    if member(&mut previous, "Notes/Station log.txt")?
        != member(&mut edited, "Notes/Survey log.txt")?
        || edited.by_name("Notes/Station log.txt").is_ok()
        || member(&mut previous, "Notes/Readings.csv")?
            != member(&mut edited, "Notes/Readings.csv")?
    {
        return Err(
            "the saved child did not preserve the renamed log and its neighboring entry".into(),
        );
    }
    let mut record = json!({ "child": CHILD_COPY, "child_sha256": file_sha256(&child_path)? });
    if parent_saved {
        let mut parent = zip::ZipArchive::new(std::fs::File::open(&parent_path)?)?;
        if member(&mut parent, INNER_ENTRY)? != std::fs::read(&child_path)?
            || member(&mut parent, "Releases/Field Notes 1.1.zip")?
                != member(&mut original, "Releases/Field Notes 1.1.zip")?
        {
            return Err("the saved parent did not replace just the selected child".into());
        }
        record["parent"] = json!(PARENT_COPY);
        record["parent_sha256"] = json!(file_sha256(&parent_path)?);
    } else if parent_path.exists() {
        return Err("saving the child also published the enclosing archive".into());
    }
    Ok(record)
}

/// The outer ZIP and the length of the inner ZIP it stores: a README and
/// a plan, then two ZIPs in Releases. Every entry is stored, with fixed
/// times, so the bytes are the same on every run.
fn fixture() -> Result<(Vec<u8>, usize)> {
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
    // Bytes that look like recorded samples, from a fixed xorshift.
    let mut state = 0x2545_f491_u32;
    let samples: Vec<u8> = (0..SAMPLES_BYTES)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state.to_le_bytes()[0]
        })
        .collect();
    let notes: &[(&str, &[u8])] = &[
        ("About.txt", b"Field notes from the station, release 1.0.\n"),
        (
            "Notes/Readings.csv",
            b"time,depth,temperature\n09:00,4.2,11.8\n09:30,4.6,11.9\n10:00,5.1,12.1\n",
        ),
        (
            "Notes/Station log.txt",
            b"09:00 Calm sea, light wind from the west.\n10:00 Buoy checked.\n",
        ),
    ];
    let mut first = notes.to_vec();
    first.push(("Data/samples.bin", samples.as_slice()));
    let first = archive(&first)?;
    let second = archive(&[
        ("About.txt", b"Field notes from the station, release 1.1.\n"),
        (
            "Notes/Readings.csv",
            b"time,depth,temperature\n09:00,4.4,11.6\n",
        ),
    ])?;
    let outer = archive(&[
        (
            "README.txt",
            b"Project files: the plan and each release of the field notes.\n",
        ),
        ("Documents/Plan.txt", b"Survey the bay in three visits.\n"),
        (INNER_ENTRY, &first),
        ("Releases/Field Notes 1.1.zip", &second),
    ])?;
    Ok((outer, first.len()))
}

/// The window title on Windows and Linux for `names`, innermost first.
fn window_title(names: &[&str]) -> String {
    let separator = if cfg!(windows) { " - " } else { " — " };
    names.join(separator)
}

/// Scenes 115 to 117: the copy running with the parent on screen, the
/// child with its chain, and the parent again with the entry selected.
pub(super) fn validate_state(value: &Value, scene: &str, entry_bytes: Option<u64>) -> Result<()> {
    let nested = &value["nested"];
    let common = value["archive_open"] == true
        && value["archive_name"]
            == if scene == "131-nested-parent-saved" {
                PARENT_COPY
            } else {
                NESTED_FIXTURE
            }
        && value["snapshot_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
        && value["workspace_error"].is_null();
    let rows = |expected: &[&str]| {
        value["visible_rows"].as_array().is_some_and(|rows| {
            expected
                .iter()
                .all(|row| rows.iter().any(|shown| shown == row))
        })
    };
    let parent = |forward: bool| {
        nested["depth"] == 0
            && nested["title"] == NESTED_FIXTURE
            && nested["subtitle"] == ""
            && nested["folder"] == "Releases/"
            && value["selected_entry_name"] == INNER_ENTRY
            && nested["path"] == json!([NESTED_FIXTURE, "Releases", INNER_NAME])
            && nested["inside"].is_null()
            && value["inspector_tab"] == 0
            && nested["can_go_forward"] == forward
            && rows(&[INNER_ENTRY, "Releases/Field Notes 1.1.zip"])
            && (cfg!(target_os = "macos")
                || nested["window_title"] == window_title(&[NESTED_FIXTURE, "ArcForge"]))
    };
    let valid = common
        && match scene {
            "115-nested-open-progress" => {
                let copied = &nested["copied"];
                let total = copied["total_bytes"].as_u64().unwrap_or(0);
                let bytes = copied["bytes"].as_u64().unwrap_or(0);
                parent(false)
                    && value["open_running"] == true
                    && entry_bytes.is_none_or(|expected| total == expected)
                    && total > SAMPLES_BYTES as u64
                    && (1..total).contains(&bytes)
                    && value["workspace_status"].as_str().is_some_and(|status| {
                        status.starts_with("Copying the archive to a private file… ")
                            && status.ends_with(&format!(" ({}%)", bytes * 100 / total))
                    })
            }
            "116-nested-archive" => {
                nested["depth"] == 1
                    && value["open_running"] == false
                    && nested["title"] == INNER_NAME
                    && nested["subtitle"] == format!("in {NESTED_FIXTURE} › Releases")
                    && (cfg!(target_os = "macos")
                        || nested["window_title"]
                            == window_title(&[INNER_NAME, NESTED_FIXTURE, "ArcForge"]))
                    && nested["folder"] == "Notes/"
                    && nested["path"] == json!([NESTED_FIXTURE, "Releases", INNER_NAME, "Notes"])
                    && value["selected_entry_name"].is_null()
                    && value["inspector_tab"] == 1
                    && nested["inside"] == format!("{NESTED_FIXTURE} › {INNER_ENTRY}")
                    && nested["read_only"].is_null()
                    && nested["can_edit"] == true
                    && nested["can_go_back"] == true
                    && nested["can_go_forward"] == false
                    && rows(&["Notes/Readings.csv", "Notes/Station log.txt"])
            }
            "117-nested-archive-return" => parent(true) && value["open_running"] == false,
            "130-nested-child-staged" => {
                nested["depth"] == 0
                    && nested["staged_inner"] == true
                    && nested["folder"] == "Releases/"
                    && value["selected_entry_name"] == INNER_ENTRY
                    && value["open_running"] == false
                    && rows(&[INNER_ENTRY, "Releases/Field Notes 1.1.zip"])
            }
            "131-nested-parent-saved" => {
                nested["depth"] == 0
                    && nested["title"] == PARENT_COPY
                    && nested["staged_inner"] == false
                    && value["open_running"] == false
                    && rows(&["Releases/"])
            }
            _ => false,
        };
    if valid {
        Ok(())
    } else {
        Err(
            format!("{scene} lacks the archive inside another as the scene shows it: {value}")
                .into(),
        )
    }
}

/// Scene 116 shows a document of its own; scene 117 shows scene 115's
/// parent again, the same snapshot.
pub(super) fn validate_sequence(scene: &str, observed: &Value, progress: &Value) -> Result<()> {
    let same = observed["snapshot_id"] == progress["snapshot_id"];
    match scene {
        "116-nested-archive" if same => {
            Err("the archive inside another shows its parent's snapshot".into())
        }
        "117-nested-archive-return" if !same => {
            Err("Back did not return to the parent's own snapshot".into())
        }
        "130-nested-child-staged" if !same => {
            Err("staging the child did not restore the parent's snapshot".into())
        }
        "131-nested-parent-saved" if same => {
            Err("saving the parent did not install the new snapshot".into())
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(scene: &str) -> Value {
        let mut value = json!({
            "archive_open": true,
            "archive_name": NESTED_FIXTURE,
            "snapshot_id": "parent",
            "workspace_error": null,
            "open_running": false,
            "selected_entry_name": INNER_ENTRY,
            "inspector_tab": 0,
            "visible_rows": [INNER_ENTRY, "Releases/Field Notes 1.1.zip"],
            "workspace_status": "Opened Project files.zip",
            "nested": {
                "depth": 0,
                "title": NESTED_FIXTURE,
                "subtitle": "",
                "window_title": window_title(&[NESTED_FIXTURE, "ArcForge"]),
                "folder": "Releases/",
                "path": [NESTED_FIXTURE, "Releases", INNER_NAME],
                "inside": null,
                "read_only": null,
                "copied": null,
                "can_go_back": true,
                "can_go_forward": true,
            },
        });
        match scene {
            "115-nested-open-progress" => {
                value["open_running"] = json!(true);
                value["nested"]["can_go_forward"] = json!(false);
                value["nested"]["copied"] = json!({"bytes": 65_536, "total_bytes": 6_300_000});
                value["workspace_status"] =
                    json!("Copying the archive to a private file… 64.0 KiB of 6.0 MiB (1%)");
            }
            "116-nested-archive" => {
                value["snapshot_id"] = json!("child");
                value["selected_entry_name"] = json!(null);
                value["inspector_tab"] = json!(1);
                value["visible_rows"] = json!(["Notes/Readings.csv", "Notes/Station log.txt"]);
                value["workspace_status"] = json!("Opened Field Notes 1.0.zip");
                let nested = &mut value["nested"];
                nested["depth"] = json!(1);
                nested["title"] = json!(INNER_NAME);
                nested["subtitle"] = json!("in Project files.zip › Releases");
                nested["window_title"] =
                    json!(window_title(&[INNER_NAME, NESTED_FIXTURE, "ArcForge"]));
                nested["folder"] = json!("Notes/");
                nested["path"] = json!([NESTED_FIXTURE, "Releases", INNER_NAME, "Notes"]);
                nested["inside"] = json!("Project files.zip › Releases/Field Notes 1.0.zip");
                nested["can_edit"] = json!(true);
                nested["can_go_forward"] = json!(false);
            }
            "130-nested-child-staged" => value["nested"]["staged_inner"] = json!(true),
            "131-nested-parent-saved" => {
                value["archive_name"] = json!(PARENT_COPY);
                value["visible_rows"] = json!(["Releases/"]);
                value["nested"]["title"] = json!(PARENT_COPY);
                value["nested"]["staged_inner"] = json!(false);
            }
            _ => {}
        }
        value
    }

    #[test]
    fn the_fixture_stores_an_inner_zip_with_its_notes_and_samples() {
        let (outer, inner_len) = fixture().unwrap();
        assert_eq!(
            fixture().unwrap().0,
            outer,
            "the bytes are the same each run"
        );
        let mut archive = zip::ZipArchive::new(Cursor::new(outer)).unwrap();
        let names: Vec<_> = archive
            .file_names()
            .map(|name| name.unwrap().into_owned())
            .collect();
        assert_eq!(
            names,
            [
                "README.txt",
                "Documents/Plan.txt",
                INNER_ENTRY,
                "Releases/Field Notes 1.1.zip"
            ]
        );
        let mut inner = Vec::new();
        std::io::Read::read_to_end(&mut archive.by_name(INNER_ENTRY).unwrap(), &mut inner).unwrap();
        assert_eq!(inner.len(), inner_len);
        let inner = zip::ZipArchive::new(Cursor::new(inner)).unwrap();
        let names: Vec<_> = inner
            .file_names()
            .map(|name| name.unwrap().into_owned())
            .collect();
        assert_eq!(
            names,
            [
                "About.txt",
                "Notes/Readings.csv",
                "Notes/Station log.txt",
                "Data/samples.bin"
            ]
        );
    }

    #[test]
    fn each_nested_scene_requires_what_it_shows() {
        for scene in SCENES {
            let value = record(scene);
            validate_state(&value, scene, Some(6_300_000)).unwrap();
        }
        let invalid = [
            ("115-nested-open-progress", "/open_running", json!(false)),
            ("115-nested-open-progress", "/nested/copied/bytes", json!(0)),
            (
                "115-nested-open-progress",
                "/nested/copied/bytes",
                json!(6_300_000),
            ),
            (
                "115-nested-open-progress",
                "/workspace_status",
                json!("Opening"),
            ),
            ("115-nested-open-progress", "/nested/depth", json!(1)),
            ("116-nested-archive", "/nested/depth", json!(0)),
            ("116-nested-archive", "/nested/subtitle", json!("")),
            (
                "116-nested-archive",
                "/nested/path/0",
                json!("Field Notes 1.0.zip"),
            ),
            ("116-nested-archive", "/nested/can_edit", json!(false)),
            (
                "130-nested-child-staged",
                "/nested/staged_inner",
                json!(false),
            ),
            (
                "131-nested-parent-saved",
                "/nested/staged_inner",
                json!(true),
            ),
            ("116-nested-archive", "/nested/inside", json!(null)),
            ("116-nested-archive", "/inspector_tab", json!(0)),
            (
                "117-nested-archive-return",
                "/selected_entry_name",
                json!(null),
            ),
            ("117-nested-archive-return", "/nested/folder", json!(null)),
            (
                "117-nested-archive-return",
                "/nested/can_go_forward",
                json!(false),
            ),
            ("117-nested-archive-return", "/inspector_tab", json!(1)),
            (
                "117-nested-archive-return",
                "/workspace_error",
                json!("failed"),
            ),
        ];
        for (scene, pointer, replacement) in invalid {
            let mut value = record(scene);
            *value.pointer_mut(pointer).unwrap() = replacement;
            assert!(
                validate_state(&value, scene, Some(6_300_000)).is_err(),
                "{scene} {pointer}"
            );
        }
        let progress = record("115-nested-open-progress");
        assert!(
            validate_state(&progress, "115-nested-open-progress", Some(7_000_000)).is_err(),
            "the copy's length is the entry's"
        );
        validate_sequence(
            "116-nested-archive",
            &record("116-nested-archive"),
            &progress,
        )
        .unwrap();
        validate_sequence(
            "117-nested-archive-return",
            &record("117-nested-archive-return"),
            &progress,
        )
        .unwrap();
        assert!(validate_sequence("116-nested-archive", &progress, &progress).is_err());
        assert!(
            validate_sequence(
                "117-nested-archive-return",
                &record("116-nested-archive"),
                &progress
            )
            .is_err()
        );
    }
}
