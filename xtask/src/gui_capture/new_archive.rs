//! The pages of New Archive (#1124), each once in the light appearance and
//! once in the dark one, the question about a name that is taken, and the
//! two archives that it creates.

use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use super::{
    AGENDA_BYTES, CREATED_STREAM, CREATED_ZIP, LINK_INPUT, OCCUPIED_BYTES, OCCUPIED_ZIP,
    RAR_FIXTURE, RAR_INPUT, RAR_INPUT_FILES, TAR_FIXTURE, link_input_intact, os_case, read_json,
    reject_save_staging,
};
use crate::Result;

pub(super) const SHORT_SCENE: &str = "192-new-archive-simple";
pub(super) const FILES_SCENE: &str = "172-new-archive-files";
pub(super) const NAME_SCENE: &str = "178-new-archive-name-taken";
pub(super) const CREATED_SCENE: &str = "60-new-archive-created";
pub(super) const STREAM_SCENE: &str = "69-new-stream-created";
pub(super) const EACH_SCENE: &str = "179-new-archive-each";
pub(super) const RECOVERY_SCENE: &str = "180-new-archive-recovery";
pub(super) const ADVANCED_SCENE: &str = "181-new-archive-advanced";
/// The first and the last page in the dark appearance.
pub(super) const DARK_SCENES: [&str; 6] = [
    "182-dark-new-archive-files",
    "183-dark-new-archive-purpose",
    "184-dark-new-archive-compression",
    "185-dark-new-archive-protection",
    "186-dark-new-archive-parts",
    "187-dark-new-archive-save",
];
const STEPS: [&str; 6] = [
    "Files",
    "Purpose",
    "Compression",
    "Protection",
    "Parts",
    "Save",
];
const DEMO: &str = "workspace-demo.zip";

/// What the page of a scene must show.
struct Expected {
    scene: &'static str,
    /// The archive behind the window.
    archive: &'static str,
    step: usize,
    question: &'static str,
    /// What is chosen, from the top of the page.
    chosen: &'static [&'static str],
    texts: &'static [&'static str],
    can_finish: bool,
}

const FILES: &str = "What goes into the archive?";
const PURPOSE: &str = "What is the archive for?";
const COMPRESSION: &str = "Fast or small?";
const PROTECTION: &str = "Does it need a password?";
const PARTS: &str = "One file, or several parts?";
const SAVE: &str = "Where does it go?";

const PAGES: [Expected; 15] = [
    Expected {
        scene: FILES_SCENE,
        archive: DEMO,
        step: 0,
        question: FILES,
        chosen: &[],
        texts: &["Agenda.txt", RAR_INPUT, LINK_INPUT, "Add Files…"],
        can_finish: true,
    },
    Expected {
        scene: "173-new-archive-purpose",
        archive: DEMO,
        step: 1,
        question: PURPOSE,
        chosen: &["Send it to anyone"],
        texts: &["As small as possible", "A backup that can be repaired"],
        can_finish: true,
    },
    Expected {
        scene: "174-new-archive-compression",
        archive: DEMO,
        step: 2,
        question: COMPRESSION,
        chosen: &["Normal"],
        texts: &["Faster", "Smaller", "Advanced"],
        can_finish: true,
    },
    Expected {
        scene: "175-new-archive-protection",
        archive: DEMO,
        step: 3,
        question: PROTECTION,
        chosen: &["A password for the files"],
        texts: &["ZIP cannot hide names. 7z and RAR can.", "Use 7z"],
        can_finish: false,
    },
    Expected {
        scene: "176-new-archive-parts",
        archive: DEMO,
        step: 4,
        question: PARTS,
        chosen: &["Several parts", "10 MB (mail)"],
        texts: &["One file"],
        can_finish: true,
    },
    Expected {
        scene: "177-new-archive-save",
        archive: DEMO,
        step: 5,
        question: SAVE,
        chosen: &[],
        texts: &["Name", "Folder", "Summary"],
        can_finish: true,
    },
    Expected {
        scene: EACH_SCENE,
        archive: CREATED_STREAM,
        step: 5,
        question: SAVE,
        chosen: &[],
        texts: &[
            "Each archive is named after its item.",
            "Folders are left out: each file holds one file.",
        ],
        can_finish: true,
    },
    Expected {
        scene: RECOVERY_SCENE,
        archive: RAR_FIXTURE,
        step: 4,
        question: PARTS,
        chosen: &["Several parts", "100 MB", "5%", "10% of the parts"],
        texts: &[
            "If the Archive Gets Damaged",
            "Recovery data",
            "Spare parts",
        ],
        can_finish: true,
    },
    Expected {
        scene: ADVANCED_SCENE,
        archive: RAR_FIXTURE,
        step: 2,
        question: COMPRESSION,
        chosen: &["Normal", "Advanced", "RAR 4", "Solid"],
        texts: &[
            "Some programs, such as tar on Windows, cannot open a solid RAR 4.",
            "Use RAR 5",
            "What RAR keeps",
        ],
        can_finish: true,
    },
    Expected {
        scene: DARK_SCENES[0],
        archive: TAR_FIXTURE,
        step: 0,
        question: FILES,
        chosen: &[],
        texts: &["Agenda.txt", RAR_INPUT],
        can_finish: true,
    },
    Expected {
        scene: DARK_SCENES[1],
        archive: TAR_FIXTURE,
        step: 1,
        question: PURPOSE,
        chosen: &["As small as possible"],
        texts: &["Send it to anyone"],
        can_finish: true,
    },
    Expected {
        scene: DARK_SCENES[2],
        archive: TAR_FIXTURE,
        step: 2,
        question: COMPRESSION,
        chosen: &["Smallest", "Advanced", "Solid"],
        texts: &["Dictionary limit", "What 7z keeps"],
        can_finish: true,
    },
    Expected {
        scene: DARK_SCENES[3],
        archive: TAR_FIXTURE,
        step: 3,
        question: PROTECTION,
        chosen: &["A password for the files and their names"],
        texts: &["A forgotten password cannot be recovered."],
        can_finish: false,
    },
    Expected {
        scene: DARK_SCENES[4],
        archive: TAR_FIXTURE,
        step: 4,
        question: PARTS,
        chosen: &["Several parts", "100 MB"],
        texts: &["If the Archive Gets Damaged"],
        can_finish: true,
    },
    Expected {
        scene: DARK_SCENES[5],
        archive: TAR_FIXTURE,
        step: 5,
        question: SAVE,
        chosen: &[],
        texts: &["Name", "Folder", "Summary"],
        can_finish: true,
    },
];

/// The scene shows a page of New Archive in a window of its own.
pub(super) fn is_page(scene: &str) -> bool {
    scene == SHORT_SCENE
        || PAGES.iter().any(|page| page.scene == scene)
        || scene == super::workflows::COLLECTION_ARCHIVE_SCENE
}

fn strings(value: &Value) -> Vec<&str> {
    let values = value.as_array().into_iter().flatten();
    values.filter_map(Value::as_str).collect()
}

/// The window of the platform is there, apart from the archive window. On
/// Linux the app draws it.
pub(super) fn has_window(value: &Value) -> bool {
    !cfg!(any(windows, target_os = "macos"))
        || value["form_window_id"]
            .as_u64()
            .is_some_and(|id| id != 0 && Some(id) != value["native_window_id"].as_u64())
}

/// The list of steps and the title are those of New Archive.
pub(super) fn has_steps(value: &Value) -> bool {
    let page = &value["new_archive_page"];
    let steps = page["steps"].as_array().cloned().unwrap_or_default();
    let os = value["os"].as_str().unwrap_or_default();
    page["window_title"] == os_case(os, "New Archive")
        && steps.len() == STEPS.len()
        && steps.iter().zip(STEPS).all(|(step, name)| {
            step[0] == name && step[1].as_str().is_some_and(|state| !state.is_empty())
        })
}

/// The archive behind New Archive with its staged edit, which stays until a
/// new one opens.
fn has_archive(value: &Value, archive: &str) -> bool {
    let staged = match (archive == DEMO, value["os"].as_str()) {
        (false, _) => Value::Null,
        (true, Some("macos")) => json!("Revised.txt"),
        (true, _) => json!("Agenda.txt"),
    };
    value["archive_open"] == true
        && value["archive_name"] == archive
        && value["snapshot_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
        && value["document_dirty"] == (archive == DEMO)
        && value["staged_path"] == staged
        && value["workspace_error"].is_null()
}

pub(super) fn validate_page(value: &Value, scene: &str) -> Result<()> {
    if scene == SHORT_SCENE {
        let os = value["os"].as_str().unwrap_or_default();
        let title = os_case(os, "New Archive");
        let page = &value["new_archive_page"];
        let texts = strings(&page["texts"]);
        let essentials = [
            "Name",
            "Folder",
            "Send it to anyone",
            "Password",
            "More Options",
        ];
        if !has_archive(value, DEMO)
            || !has_window(value)
            || page["step"] != title
            || page["window_title"] != title
            || page["steps"] != json!([[title, ""]])
            || page["can_finish"] != true
            || page["finish"] != "Create"
            || !essentials
                .iter()
                .all(|text| texts.contains(&os_case(os, text).as_str()))
        {
            return Err(format!("the one-page archive form is incomplete: {page}").into());
        }
        return Ok(());
    }
    let expected = PAGES
        .iter()
        .find(|page| page.scene == scene)
        .ok_or_else(|| format!("{scene} is no page of New Archive"))?;
    let os = value["os"].as_str().unwrap_or_default();
    let page = &value["new_archive_page"];
    let texts = strings(&page["texts"]);
    let chosen = strings(&page["chosen"]);
    let missing: Vec<&&str> = expected
        .texts
        .iter()
        .filter(|wanted| {
            let cased = os_case(os, wanted);
            let shows = |text: &&str| text.contains(**wanted) || text.contains(&cased);
            !texts.iter().any(shows)
        })
        .collect();
    if !has_archive(value, expected.archive)
        || !has_window(value)
        || !has_steps(value)
        || page["step"] != STEPS[expected.step]
        || page["question"] != expected.question
        || !chosen.starts_with(expected.chosen)
        || page["can_finish"] != expected.can_finish
        || !missing.is_empty()
    {
        return Err(format!("{scene} lacks {missing:?} or shows another page: {page}").into());
    }
    let links = scene == FILES_SCENE;
    if links && !texts.iter().any(|text| text.contains(LINK_TARGET)) {
        return Err(format!("{scene} does not name the link with an absolute target").into());
    }
    Ok(())
}

/// The target of the link that points out of the folder.
const LINK_TARGET: &str = super::LINK_INPUT_LINKS[1].2;

/// The question names the file that is there and offers a free name.
pub(super) fn validate_question(value: &Value) -> Result<()> {
    let question = &value["new_archive_question"];
    let os = value["os"].as_str().unwrap_or_default();
    let actions = [
        "Save as “Occupied (1).zip”".to_owned(),
        os_case(os, "Change Name…"),
    ];
    if !has_archive(value, DEMO)
        || question["question"] != format!("“{OCCUPIED_ZIP}” is there already.")
        || question["actions"] != json!(actions)
        || question["default_button"] != actions[0]
        || !question["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains("ArcForge does not replace it."))
    {
        return Err(format!("{NAME_SCENE} does not offer a free name: {question}").into());
    }
    Ok(())
}

/// The new ZIP or the new stream in the place of the archive before.
pub(super) fn validate_created(value: &Value, scene: &str) -> Result<()> {
    let is_stream = scene == STREAM_SCENE;
    let name = if is_stream {
        CREATED_STREAM
    } else {
        CREATED_ZIP
    };
    let stream = !is_stream
        || value["provider"] == "stream-rs"
            && value["format"] == "xz"
            && value["outline_rows"] == json!(["Agenda.txt"])
            && value["entry_codec"] == "lzma2"
            && value["entry_size_recorded"] == true
            && value["inspector_visible"] == true
            && value["inspector_tab"] == 1
            && value["format_details"] == json!(["Check: CRC-64 of each block"]);
    if !has_archive(value, name)
        || !value["new_archive_page"].is_null()
        || !value["new_archive_question"].is_null()
        || !value["workspace_status"]
            .as_str()
            .is_some_and(|status| status.starts_with(&format!("Created {name} · 1 entry")))
        || !stream
    {
        return Err(format!("{scene} did not open the new {name}").into());
    }
    Ok(())
}

/// Nothing is written before Create, and Create writes one file. `clients`
/// has the records of the scenes before.
pub(super) fn verify_files(
    directory: &Path,
    clients: &Path,
    scene: &str,
    observed: &Value,
) -> Result<()> {
    let changed = |what: &str| -> Result<()> { Err(format!("{scene}: {what}").into()) };
    let inputs = fs::read(directory.join("Agenda.txt"))? == AGENDA_BYTES
        && fs::read(directory.join(OCCUPIED_ZIP))? == OCCUPIED_BYTES
        && RAR_INPUT_FILES.iter().all(|(name, bytes)| {
            fs::read(directory.join(RAR_INPUT).join(name)).is_ok_and(|read| read == *bytes)
        });
    if !inputs {
        return changed("a file for the new archive changed");
    }
    let is_there = |name: &str| directory.join(name).try_exists();
    let after_zip = !(scene == NAME_SCENE || has_archive(observed, DEMO));
    let after_stream = after_zip && scene != CREATED_SCENE;
    if is_there(CREATED_ZIP)? != after_zip || is_there(CREATED_STREAM)? != after_stream {
        return changed("New Archive wrote before Create or not after it");
    }
    let folder = |suffix: &str| format!("{RAR_INPUT}.{suffix}");
    for name in [
        "Agenda.txt.gz",
        "Occupied (1).zip",
        &folder("rar"),
        &folder("7z"),
    ] {
        if is_there(name)? {
            return changed(&format!("New Archive wrote {name}"));
        }
    }
    if !after_zip && !link_input_intact(directory)? {
        return changed("the folder with links changed");
    }
    // The same archive stays open through each run of pages.
    let first = match scene {
        RECOVERY_SCENE | ADVANCED_SCENE => "71-rar-archive-info",
        EACH_SCENE => STREAM_SCENE,
        scene if DARK_SCENES.contains(&scene) => "88-compressed-tar-info",
        SHORT_SCENE | CREATED_SCENE | STREAM_SCENE => return reject_save_staging(directory),
        FILES_SCENE => SHORT_SCENE,
        _ => FILES_SCENE,
    };
    let before = read_json(&clients.join(format!("{first}.json")))?;
    if before["snapshot_id"] != observed["snapshot_id"] {
        return changed("another archive is open behind New Archive");
    }
    reject_save_staging(directory)
}

#[cfg(test)]
mod tests {
    use super::super::{
        SCENES, alert_scene, expected_theme, mac_sheet_flag, validate_alert_state,
        validate_sheet_buttons,
    };
    use super::*;

    fn page(scene: &str, os: &str) -> Value {
        let expected = PAGES.iter().find(|page| page.scene == scene).unwrap();
        let demo = expected.archive == DEMO;
        let staged = if os == "macos" {
            "Revised.txt"
        } else {
            "Agenda.txt"
        };
        let mut texts: Vec<String> = expected.texts.iter().map(|it| os_case(os, it)).collect();
        texts.push(format!("“Linked Notes/hosts” points to {LINK_TARGET}."));
        json!({
            "os": os,
            "archive_open": true,
            "archive_name": expected.archive,
            "snapshot_id": "before",
            "document_dirty": demo,
            "staged_path": if demo { json!(staged) } else { Value::Null },
            "workspace_error": null,
            "native_window_id": 7,
            "form_window_id": 9,
            "new_archive_page": {
                "window_title": os_case(os, "New Archive"),
                "step": STEPS[expected.step],
                "question": expected.question,
                "steps": STEPS.map(|step| [step, "ZIP"]),
                "texts": texts,
                "chosen": expected.chosen,
                "status": "",
                "finish": "Create",
                "can_finish": expected.can_finish,
            },
        })
    }

    #[test]
    fn short_archive_capture_requires_one_page_and_the_way_to_the_full_form() {
        let scene = "192-new-archive-simple";
        for os in ["macos", "windows", "linux"] {
            let mut ready = page(FILES_SCENE, os);
            assert!(validate_page(&ready, scene).is_err());
            let title = os_case(os, "New Archive");
            let form = &mut ready["new_archive_page"];
            form["steps"] = json!([[title, ""]]);
            form["step"] = json!(title);
            form["question"] = json!(title);
            form["texts"] = json!(["Name", "Folder", "Send it to anyone", "Password"]);
            assert!(validate_page(&ready, scene).is_err());
            ready["new_archive_page"]["texts"]
                .as_array_mut()
                .unwrap()
                .push(json!(os_case(os, "More Options")));
            validate_page(&ready, scene).unwrap();
            ready["new_archive_page"]["can_finish"] = json!(false);
            assert!(validate_page(&ready, scene).is_err());
        }
    }

    #[test]
    fn every_page_is_a_scene_and_needs_its_question_and_choices() {
        for expected in &PAGES {
            let scene = expected.scene;
            assert!(SCENES.iter().any(|(name, _)| *name == scene), "{scene}");
            assert!(!alert_scene(scene), "{scene}");
            let dark = DARK_SCENES.contains(&scene);
            assert_eq!(expected_theme(scene), if dark { "dark" } else { "light" });
            for os in ["macos", "windows", "linux"] {
                let ready = page(scene, os);
                validate_page(&ready, scene).unwrap();
                for (pointer, wrong) in [
                    ("/new_archive_page/question", json!("New Archive")),
                    ("/new_archive_page/step", json!("Password")),
                    ("/new_archive_page/texts", json!([])),
                    ("/new_archive_page/can_finish", json!(!expected.can_finish)),
                    ("/new_archive_page/steps", json!([])),
                    ("/archive_name", json!("Other.zip")),
                    ("/document_dirty", json!(expected.archive != DEMO)),
                    ("/workspace_error", json!("failed")),
                ] {
                    let mut changed = ready.clone();
                    *changed.pointer_mut(pointer).unwrap() = wrong;
                    assert!(validate_page(&changed, scene).is_err(), "{scene} {pointer}");
                }
                if !expected.chosen.is_empty() {
                    let mut changed = ready.clone();
                    changed["new_archive_page"]["chosen"] = json!(["Other"]);
                    assert!(validate_page(&changed, scene).is_err(), "{scene}");
                }
            }
        }
    }

    #[test]
    fn both_appearances_show_every_step() {
        let steps = |scenes: &[&str]| -> Vec<usize> {
            let shown = PAGES.iter().filter(|page| scenes.contains(&page.scene));
            shown.map(|page| page.step).collect()
        };
        assert_eq!(steps(&DARK_SCENES), [0, 1, 2, 3, 4, 5]);
        let light: Vec<&str> = PAGES[..6].iter().map(|page| page.scene).collect();
        assert_eq!(steps(&light), [0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn a_taken_name_is_a_question_with_a_free_name_as_the_default() {
        for os in ["macos", "windows", "linux"] {
            let mut ready = page(FILES_SCENE, os);
            ready["new_archive_page"] = Value::Null;
            ready["new_archive_question"] = json!({
                "question": "“Occupied.zip” is there already.",
                "detail": "ArcForge does not replace it. The new archive can be saved as “Occupied (1).zip”.",
                "actions": ["Save as “Occupied (1).zip”", os_case(os, "Change Name…")],
                "default_button": "Save as “Occupied (1).zip”",
            });
            validate_alert_state(&ready, NAME_SCENE).unwrap();
            for (field, wrong) in [
                ("question", json!("Replace “Occupied.zip”?")),
                ("actions", json!(["Replace"])),
                ("default_button", json!("Cancel")),
                ("detail", json!("")),
            ] {
                let mut changed = ready.clone();
                changed["new_archive_question"][field] = wrong;
                assert!(validate_question(&changed).is_err(), "{os} {field}");
            }
        }
        assert!(alert_scene(NAME_SCENE));
        assert_eq!(mac_sheet_flag(NAME_SCENE), Some("--sheet-region"));
        let sheet = |answer: &str| json!({"default_button": "Save as “Occupied (1).zip”", "answer": answer});
        assert!(validate_sheet_buttons(&sheet("button 1"), NAME_SCENE).is_ok());
        assert!(validate_sheet_buttons(&sheet("button 0"), NAME_SCENE).is_err());
    }

    #[test]
    fn the_created_archives_open_clean_with_their_facts() {
        let zip = json!({
            "archive_open": true,
            "archive_name": CREATED_ZIP,
            "snapshot_id": "zip",
            "document_dirty": false,
            "staged_path": null,
            "workspace_error": null,
            "workspace_status": "Created Meeting Pack.zip · 1 entry · 140 bytes",
        });
        validate_created(&zip, CREATED_SCENE).unwrap();
        assert!(validate_created(&zip, STREAM_SCENE).is_err());
        let mut stream = zip.clone();
        for (field, value) in [
            ("archive_name", json!(CREATED_STREAM)),
            ("provider", json!("stream-rs")),
            ("format", json!("xz")),
            ("outline_rows", json!(["Agenda.txt"])),
            ("entry_codec", json!("lzma2")),
            ("entry_size_recorded", json!(true)),
            ("inspector_visible", json!(true)),
            ("inspector_tab", json!(1)),
            ("format_details", json!(["Check: CRC-64 of each block"])),
            (
                "workspace_status",
                json!("Created Agenda.txt.xz · 1 entry · 84 bytes"),
            ),
        ] {
            stream[field] = value;
        }
        validate_created(&stream, STREAM_SCENE).unwrap();
        for (field, wrong) in [
            ("format_details", json!([])),
            ("document_dirty", json!(true)),
            ("archive_name", json!(CREATED_ZIP)),
            ("workspace_status", json!("Ready")),
        ] {
            let mut changed = stream.clone();
            changed[field] = wrong;
            assert!(validate_created(&changed, STREAM_SCENE).is_err(), "{field}");
        }
    }
}
