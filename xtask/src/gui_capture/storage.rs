//! Fixtures and readiness checks for split ZIP and AppleDouble scenes.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::Path;

use serde_json::{Value, json};

use super::{decode_hex, file_sha256};
use crate::Result;

const SPLIT_FIXTURE: &str = "tests/fixtures/split-zip-sets.hex";
const APPLE_DOUBLE_FIXTURE: &str = "tests/fixtures/bsdtar-3.5.3-macos-appledouble.hex";
pub(super) const STORAGE_FOLDER: &str = "Storage scene fixtures";
const COMPLETE: &str = "Complete split ZIP";
const MISSING: &str = "Missing ZIP volume";
const DAMAGED: &str = "Damaged split ZIP";
const FIRST: &str = "Field.z01";
const MIDDLE: &str = "Field.z02";
const LAST: &str = "Field.zip";
const TAR: &str = "Notes from macOS.tar.gz";
const EXTRACTION_FOLDER: &str = "Extracted Notes";

pub(super) struct Fixtures {
    inputs: BTreeMap<String, String>,
}

impl Fixtures {
    pub(super) fn write(directory: &Path) -> Result<Self> {
        let volumes = field_volumes()?;
        let mut inputs = BTreeMap::new();
        for folder in [COMPLETE, MISSING, DAMAGED] {
            fs::create_dir(directory.join(folder))?;
            for name in [FIRST, MIDDLE, LAST] {
                if folder == MISSING && name == MIDDLE {
                    continue;
                }
                let source = if folder == DAMAGED {
                    match name {
                        FIRST => MIDDLE,
                        MIDDLE => FIRST,
                        _ => name,
                    }
                } else {
                    name
                };
                let relative = format!("{folder}/{name}");
                let path = directory.join(&relative);
                fs::write(&path, &volumes[source])?;
                inputs.insert(relative, file_sha256(&path)?);
            }
        }
        let tar = directory.join(TAR);
        fs::write(
            &tar,
            decode_hex(include_str!(
                "../../../tests/fixtures/bsdtar-3.5.3-macos-appledouble.hex"
            ))?,
        )?;
        inputs.insert(TAR.to_owned(), file_sha256(&tar)?);
        fs::create_dir(directory.join(EXTRACTION_FOLDER))?;
        Ok(Self { inputs })
    }

    pub(super) fn evidence(&self) -> Value {
        json!({
            "folder": STORAGE_FOLDER,
            "split_zip_source": SPLIT_FIXTURE,
            "appledouble_source": APPLE_DOUBLE_FIXTURE,
            "sha256": self.inputs,
        })
    }

    pub(super) fn verify_unwritten(&self, directory: &Path) -> Result<()> {
        if fs::read_dir(directory.join(EXTRACTION_FOLDER))?
            .next()
            .is_some()
        {
            return Err("AppleDouble extraction wrote files before confirmation".into());
        }
        Ok(())
    }

    pub(super) fn verify_after_capture(&self, directory: &Path) -> Result<()> {
        for (relative, hash) in &self.inputs {
            if file_sha256(&directory.join(relative))? != *hash {
                return Err(format!("capture changed input {relative}").into());
            }
        }
        for (folder, names) in [
            (COMPLETE, &[FIRST, MIDDLE, LAST][..]),
            (MISSING, &[FIRST, LAST]),
            (DAMAGED, &[FIRST, MIDDLE, LAST]),
        ] {
            require_names(&directory.join(folder), names)?;
        }
        let target = directory.join(EXTRACTION_FOLDER);
        require_names(&target, &["Notes"])?;
        let notes = target.join("Notes");
        require_names(&notes, &["a.txt", "b.txt", "c.txt"])?;
        for (name, bytes) in [
            ("a.txt", b"alpha\n".as_slice()),
            ("b.txt", b"bravo\n".as_slice()),
            ("c.txt", b"charlie\n".as_slice()),
        ] {
            if fs::read(notes.join(name))? != bytes {
                return Err(format!("AppleDouble extraction changed {name}").into());
            }
        }
        Ok(())
    }
}

fn require_names(directory: &Path, names: &[&str]) -> Result<()> {
    let mut actual = fs::read_dir(directory)?
        .map(|entry| entry.map(|entry| entry.file_name()))
        .collect::<std::io::Result<Vec<_>>>()?;
    actual.sort();
    if actual
        .iter()
        .map(|name| name.to_str())
        .ne(names.iter().copied().map(Some))
    {
        return Err(format!("unexpected outputs in {}: {actual:?}", directory.display()).into());
    }
    Ok(())
}

fn field_volumes() -> Result<BTreeMap<&'static str, Vec<u8>>> {
    const LIMIT: u64 = 128 * 1024;
    let text = include_str!("../../../tests/fixtures/split-zip-sets.hex");
    [FIRST, MIDDLE, LAST]
        .into_iter()
        .map(|name| {
            let marker = format!("{name}\n");
            let (_, encoded) = text
                .split_once(&marker)
                .ok_or("missing split ZIP fixture")?;
            let packed = decode_hex(
                &encoded
                    .lines()
                    .take_while(|line| !line.contains('.'))
                    .collect::<String>(),
            )?;
            let mut output = Vec::new();
            flate2::read::DeflateDecoder::new(packed.as_slice())
                .take(LIMIT + 1)
                .read_to_end(&mut output)?;
            if output.is_empty() || output.len() as u64 > LIMIT {
                return Err(format!("unexpected split ZIP fixture size for {name}").into());
            }
            Ok((name, output))
        })
        .collect()
}

pub(super) fn validate_split_zip_info(value: &Value) -> Result<()> {
    let state = &value["split_zip"];
    let rows = state["rows"].as_array();
    let row = |label: &str| rows?.iter().find(|row| row[0] == label)?[1].as_str();
    if value["snapshot_id"]
        .as_str()
        .is_some_and(|id| !id.is_empty())
        && state["format"] == "zip"
        && state["entries"] == 28
        && state["inspector_tab"] == 1
        && row("Opened from") == Some("volume 1 (Field.z01)")
        && row("Size of all volumes").is_some_and(|text| !text.is_empty())
        && row("Volume files").is_some_and(|text| {
            text.contains("1. Field.z01 (")
                && text.contains("2. Field.z02 (")
                && text.contains("3. Field.zip (")
        })
        && state["unavailable_reasons"]
            .as_array()
            .is_some_and(|reasons| !reasons.is_empty())
    {
        Ok(())
    } else {
        Err(format!("split ZIP readiness lacks its Info rows or read-only reason: {state}").into())
    }
}

pub(super) fn validate_split_zip_failure(value: &Value, scene: &str) -> Result<()> {
    let failure = &value["open_failure"];
    let missing = scene == "96-split-zip-missing";
    let windows = value["os"] == "windows";
    let choose = if windows {
        "Choose file…"
    } else {
        "Choose File…"
    };
    let actions = failure["actions"]
        .as_array()
        .ok_or("missing split ZIP actions")?;
    let question = if missing {
        "“Field.z01” needs its volume 2, which is missing."
    } else {
        "“Field.z01” is damaged."
    };
    let reveal = match value["os"].as_str() {
        Some("macos") => "Show in Finder",
        Some("windows") => "Open file location",
        _ => "Show in Folder",
    };
    let actions_match = if missing {
        failure["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains(MIDDLE))
            && actions.first().is_some_and(|action| action == choose)
            && actions.len() == 2
            && actions[1] == reveal
    } else {
        actions.len() == 1 && actions[0] == reveal
    };
    if value["archive_open"] == false
        && value["archive_name"] == FIRST
        && failure["question"] == question
        && failure["details"] == true
        && actions_match
        && value["workspace_status"] == question
        && value["workspace_error"].is_null()
    {
        Ok(())
    } else {
        Err(format!("split ZIP alert does not describe the expected failure: {failure}").into())
    }
}

pub(super) fn validate_apple_double_review(value: &Value) -> Result<()> {
    let review = &value["appledouble_review"];
    if review["question"] == "Review Extraction Metadata"
        && review["actions"]
            .get(0)
            .is_some_and(|action| action == "Extract with Metadata")
        && review["detail"].as_str().is_some_and(|detail| {
            detail.contains(EXTRACTION_FOLDER) && detail.contains(apple_double_summary(value))
        })
    {
        Ok(())
    } else {
        Err(format!("native extraction review is missing its AppleDouble summary: {review}").into())
    }
}

pub(super) fn validate_apple_double_report(value: &Value) -> Result<()> {
    let report = &value["appledouble_report"];
    let expected_permissions = if value["os"] == "windows" { 0 } else { 4 };
    if report["files_written"] == 3
        && report["modification_times_restored"] == 4
        && report["permissions_restored"] == expected_permissions
        && report["members"] == 5
        && report["summary"].as_str().is_some_and(|summary| {
            summary.starts_with("AppleDouble members (._ files)")
                && summary.contains(apple_double_summary(value))
        })
    {
        Ok(())
    } else {
        Err(format!("extraction report is missing its AppleDouble outcomes: {report}").into())
    }
}

fn apple_double_summary(value: &Value) -> &'static str {
    if value["os"] == "macos" {
        "4 applied as macOS metadata · 1 left out (the folder it describes existed before and keeps its own metadata)"
    } else {
        "5 left out (this system does not store macOS metadata)"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apple_double_report_requires_platform_outcomes_and_all_outputs() {
        for os in ["macos", "windows", "linux"] {
            let mut ready = json!({"os": os});
            ready["appledouble_report"] = json!({
                "files_written": 3,
                "modification_times_restored": 4,
                "permissions_restored": if os == "windows" { 0 } else { 4 },
                "members": 5,
                "summary": format!("AppleDouble members (._ files) are not written as files: {}", apple_double_summary(&ready)),
            });
            assert!(validate_apple_double_report(&ready).is_ok());
            let mut fewer = ready.clone();
            fewer["appledouble_report"]["members"] = json!(4);
            assert!(validate_apple_double_report(&fewer).is_err());
            ready["appledouble_report"]["modification_times_restored"] = json!(0);
            assert!(validate_apple_double_report(&ready).is_err());
        }
    }

    #[test]
    fn storage_fixture_verifies_complete_outputs_and_rejects_an_extra_sidecar() {
        let directory = std::env::temp_dir().join(format!(
            "arcforge-storage-fixture-check-{}",
            std::process::id()
        ));
        fs::create_dir(&directory).unwrap();
        let fixtures = Fixtures::write(&directory).unwrap();
        fixtures.verify_unwritten(&directory).unwrap();
        let notes = directory.join(EXTRACTION_FOLDER).join("Notes");
        fs::create_dir(&notes).unwrap();
        for (name, bytes) in [
            ("a.txt", "alpha\n"),
            ("b.txt", "bravo\n"),
            ("c.txt", "charlie\n"),
        ] {
            fs::write(notes.join(name), bytes).unwrap();
        }
        let complete = fixtures.verify_after_capture(&directory);
        fs::write(notes.join("._a.txt"), "unexpected output").unwrap();
        let extra = fixtures.verify_after_capture(&directory);
        fs::remove_dir_all(&directory).unwrap();
        complete.unwrap();
        assert!(extra.is_err());
    }

    #[test]
    fn split_zip_alert_requires_the_correct_action_for_each_failure() {
        let mut ready = json!({
            "os": "windows",
            "archive_open": false,
            "archive_name": FIRST,
            "workspace_status": "“Field.z01” needs its volume 2, which is missing.",
            "open_failure": {
                "question": "“Field.z01” needs its volume 2, which is missing.",
                "detail": "Choose Field.z02.",
                "actions": ["Choose file…", "Open file location"],
                "details": true,
            }
        });
        assert!(validate_split_zip_failure(&ready, "96-split-zip-missing").is_ok());
        ready["workspace_status"] = json!("“Field.z01” is damaged.");
        ready["open_failure"]["question"] = json!("“Field.z01” is damaged.");
        assert!(validate_split_zip_failure(&ready, "97-split-zip-damaged").is_err());
        ready["open_failure"]["actions"] = json!(["Open file location"]);
        assert!(validate_split_zip_failure(&ready, "97-split-zip-damaged").is_ok());
    }
}
