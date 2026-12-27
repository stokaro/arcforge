//! Scenes 188 and 189: the Inspector with a damaged picture (#1122) and with
//! a PDF whose second page is broken (#1129).

use std::io::{Cursor, Write};
use std::path::Path;

use serde_json::{Value, json};
use zip::write::SimpleFileOptions;

use super::file_sha256;
use crate::Result;

pub(super) const PICTURE_SCENE: &str = "188-damaged-picture";
pub(super) const PDF_SCENE: &str = "189-damaged-pdf";

const FIXTURE: &str = "Ferry trip.zip";
const PICTURE: &str = "Harbor.jpg";
const DOCUMENT: &str = "Boarding passes.pdf";
const GENERATOR: &str = "scripts/generate_preview_fixtures.py";

/// Write the ZIP with both files and return its record.
pub(super) fn write_fixture(directory: &Path) -> Result<Value> {
    let path = directory.join(FIXTURE);
    std::fs::write(&path, fixture()?)?;
    Ok(json!({
        "file": FIXTURE,
        "entries": [PICTURE, DOCUMENT],
        "generator": GENERATOR,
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

fn fixture() -> Result<Vec<u8>> {
    let options = SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .last_modified_time(zip::DateTime::from_date_and_time(2026, 12, 27, 9, 30, 0)?);
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in [
        (
            PICTURE,
            &include_bytes!("../../../tests/fixtures/previews/harbor-cut.jpg")[..],
        ),
        (
            DOCUMENT,
            &include_bytes!("../../../tests/fixtures/previews/boarding-passes.pdf")[..],
        ),
    ] {
        writer.start_file(name, options)?;
        writer.write_all(bytes)?;
    }
    Ok(writer.finish()?.into_inner())
}

pub(super) fn validate(value: &Value, scene: &str) -> Result<()> {
    let shown = &value["damaged_preview"];
    let name = if scene == PICTURE_SCENE {
        PICTURE
    } else {
        DOCUMENT
    };
    if value["archive_open"] != true
        || value["archive_name"] != FIXTURE
        || value["snapshot_id"].as_str().is_none_or(str::is_empty)
        || value["selected_entry_name"] != name
    {
        return Err(format!("{scene} does not show {name}").into());
    }
    if scene == PICTURE_SCENE {
        // Each decoder may count the row of blocks that is cut in its own way.
        let rows = shown["note"]
            .as_str()
            .and_then(|note| note.strip_prefix("The file ends too early: "))
            .and_then(|note| note.strip_suffix(" rows are missing."))
            .and_then(|rows| rows.parse::<u32>().ok());
        if value["preview_image_size"] != json!([480, 320])
            || !rows.is_some_and(|rows| (90..=120).contains(&rows))
        {
            return Err(
                format!("the picture does not say that a third is missing: {shown}").into(),
            );
        }
    } else {
        // The third page is asked for only if the pane has room for it.
        let pages = shown["pages"].as_array().map_or(&[][..], Vec::as_slice);
        let ([Value::Null, Value::String(reason)]
        | [Value::Null, Value::String(reason), Value::Null]) = pages
        else {
            return Err(format!("the PDF does not show its first two pages: {shown}").into());
        };
        if shown["page_count"] != 3 {
            return Err(format!("the PDF does not have three pages: {shown}").into());
        }
        if !reason.starts_with("This page cannot be shown.") {
            return Err(format!("page 2 has no reason in its place: {shown}").into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fixture_has_a_cut_jpeg_and_a_pdf_without_its_second_page() {
        let bytes = fixture().unwrap();
        assert_eq!(bytes, fixture().unwrap());
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut read = |name| {
            let mut bytes = Vec::new();
            std::io::copy(&mut archive.by_name(name).unwrap(), &mut bytes).unwrap();
            bytes
        };
        let picture = read(PICTURE);
        assert!(picture.starts_with(b"\xff\xd8") && !picture.ends_with(b"\xff\xd9"));
        let document = String::from_utf8(read(DOCUMENT)).unwrap();
        assert!(document.contains("/Kids [3 0 R 40 0 R 5 0 R]"));
        assert!(!document.contains("40 0 obj"));
    }

    #[test]
    fn a_damaged_file_needs_its_note_and_its_places() {
        let ready = |entry: &str, size: Value, note: Value, pages: Value| {
            json!({
                "archive_open": true,
                "archive_name": FIXTURE,
                "snapshot_id": "ferry",
                "selected_entry_name": entry,
                "preview_image_size": size,
                "damaged_preview": {"note": note, "page_count": 3, "pages": pages},
            })
        };
        let note = json!("The file ends too early: 104 rows are missing.");
        let picture = |note| ready(PICTURE, json!([480, 320]), note, json!([]));
        validate(&picture(note.clone()), PICTURE_SCENE).unwrap();
        for wrong in [
            Value::Null,
            json!("The file ends too early: 1 row is missing."),
            json!("The file ends too early: 300 rows are missing."),
        ] {
            assert!(validate(&picture(wrong), PICTURE_SCENE).is_err());
        }
        assert!(validate(&picture(note), PDF_SCENE).is_err());

        let reason = "This page cannot be shown. It is damaged, or the preview cannot draw it.";
        let document = |pages| ready(DOCUMENT, Value::Null, Value::Null, pages);
        validate(&document(json!([null, reason, null])), PDF_SCENE).unwrap();
        validate(&document(json!([null, reason])), PDF_SCENE).unwrap();
        let mut two = document(json!([null, reason]));
        two["damaged_preview"]["page_count"] = json!(2);
        assert!(validate(&two, PDF_SCENE).is_err());
        for wrong in [
            json!([null]),
            json!([null, null]),
            json!([null, reason, reason]),
            json!([reason, null, null]),
            json!([null, "Loading page…", null]),
        ] {
            assert!(
                validate(&document(wrong.clone()), PDF_SCENE).is_err(),
                "{wrong}"
            );
        }
    }
}
