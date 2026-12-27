//! Native GUI evidence, separate from release packaging and headless unit tests.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant, UNIX_EPOCH};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{Options, Result};

#[path = "../../tests/support/native_capture_time.rs"]
mod capture_time;
mod choices;
#[path = "../../tests/support/many_entries.rs"]
mod many_entries;
mod memory;
mod native_dialog;
mod native_menu;
mod native_workspace;
mod nested;
#[cfg(target_os = "macos")]
mod outline_scroll;
mod previews;
mod storage;
pub(crate) mod type_capture;
mod workflows;

const SCENES: &[(&str, Option<&str>)] = &[
    // The window before anything is opened; scene 01 opens the fixture
    // from it.
    ("00-fresh-start", None),
    ("01-text-preview", Some("Documents/Guide.txt")),
    ("159-filtered-workspace", Some("Documents/Guide.txt")),
    ("61-compact-toolbar", Some("Documents/Guide.txt")),
    ("62-zoomed-workspace", Some("Documents/Guide.txt")),
    #[cfg(target_os = "macos")]
    ("63-pane-motion", Some("Documents/Guide.txt")),
    #[cfg(not(target_os = "macos"))]
    ("63-restored-workspace", Some("Documents/Guide.txt")),
    ("11-entry-context-menu", Some("Documents/Guide.txt")),
    #[cfg(not(any(target_os = "macos", windows)))]
    ("44-open-with-submenu", None),
    ("12-rename-editor", None),
    ("13-staged-rename", None),
    ("10-open-in-default-app", Some("Documents/Handbook.txt")),
    ("02-image-preview", Some("Photos/Color-study.png")),
    ("05-staged-delete", None),
    ("06-discard-prompt", None),
    #[cfg(target_os = "macos")]
    ("07-save-panel", None),
    ("08-save-collision", None),
    ("09-saved-copy", None),
    ("14-listing-save-panel", None),
    ("15-listing-exported", None),
    ("16-cp850-fallback", Some("Søren.txt")),
    ("17-filename-conflict", None),
    ("18-filename-selected", None),
    ("19-filename-group-preview", None),
    ("20-filename-cancelled", None),
    ("21-filename-remembered", None),
    ("22-filename-reset", None),
    ("23-filename-restored", None),
    ("24-filename-conversion-preview", None),
    ("25-filename-conversion-staged", None),
    ("26-filename-conversion-save-panel", None),
    ("27-filename-conversion-saved", None),
    ("28-filename-collision", None),
    ("29-saved-in-place", None),
    ("30-source-changed", None),
    ("31-archive-comment", None),
    ("32-move-drag", None),
    ("33-moved-entries", None),
    ("34-new-folder", None),
    ("35-extract-options", None),
    ("36-extract-conflicts", None),
    ("112-extract-progress", None),
    ("113-extract-progress-canceled", None),
    // Continue the extraction in the background before starting a test.
    // Scene 37 stops both jobs first.
    ("127-extract-writing-progress", None),
    ("120-two-operations", None),
    ("37-staged-copies", None),
    ("38-staged-changes", None),
    ("39-background-context-menu", None),
    ("40-unselected-row-menu", None),
    ("41-dark-staged-changes", None),
    ("42-dark-discard-prompt", None),
    ("43-dark-row-menu", None),
    ("03-empty-window", None),
    // Scenes 82 and 86 start from the empty window and leave it empty for
    // the next.
    ("82-open-as-alert", None),
    ("169-pdf-alert", None),
    ("86-missing-volume-alert", None),
    ("96-split-zip-missing", None),
    ("97-split-zip-damaged", None),
    // Open Anyway lets the fixture open before the next scene closes it.
    ("107-memory-open-alert", None),
    ("128-memory-opened", None),
    ("45-open-failure-alert", None),
    ("65-scanned-archive-info", None),
    // Continue lets the test finish on the same document before it closes.
    ("108-memory-alert", None),
    ("129-memory-test-completed", None),
    ("156-memory-extract-cancel", None),
    ("157-memory-extract-alert", None),
    ("158-memory-extracted", None),
    ("46-test-damaged-alert", None),
    ("47-before-add", None),
    ("64-write-limits", None),
    ("48-add-review", None),
    ("49-add-cancelled", None),
    ("50-save-review", None),
    ("51-save-review-expired", None),
    #[cfg(any(windows, target_os = "linux"))]
    ("52-add-picker", None),
    #[cfg(any(windows, target_os = "linux"))]
    ("53-add-picked-review", None),
    #[cfg(any(windows, target_os = "linux"))]
    ("54-add-staged", None),
    ("55-new-archive-review", None),
    ("56-new-archive-format", None),
    ("57-new-archive-method", None),
    ("58-new-archive-destination", None),
    ("59-new-archive-error", None),
    ("60-new-archive-created", None),
    ("66-new-stream-default-level", None),
    ("67-new-stream-level", None),
    ("68-new-stream-review", None),
    ("69-new-stream-created", None),
    // Scene 94 plans Separate Outputs from scene 69's stream; its review
    // is canceled, and scene 70 opens its RAR in place of the stream.
    ("94-separate-streams-review", None),
    // Scene 155 plans a folder with symbolic links from the same stream
    // (#867); its review is canceled too.
    ("155-created-links-review", None),
    ("70-rar-entry-details", None),
    ("71-rar-archive-info", None),
    ("72-new-rar-solid", None),
    // The review Solid leads to opens its Options… first (#502).
    ("93-new-rar-options", None),
    ("73-new-rar-review", None),
    ("74-encrypted-open-alert", None),
    // Scene 75 starts only after scene 81's prompt was canceled, as scene
    // 81 does after scene 74's.
    ("81-wrong-password-retry", None),
    ("75-rar-staged-edit", None),
    ("76-rar-save-review", None),
    ("77-rar-save-canceled", None),
    ("78-rar-saved-copy", None),
    ("79-files-sidebar-archives", None),
    // Scene 105 opens a self-extracting RAR with a long program and is
    // captured while the search for the archive runs; scene 80 opens the
    // short one in its place.
    ("105-archive-search-status", None),
    ("80-sfx-archive-info", None),
    ("83-changed-copy-question", None),
    ("84-recovery-alert", None),
    ("85-volume-set-info", None),
    ("87-compressed-tar-entry", None),
    ("88-compressed-tar-info", None),
    // Scene 100 asks for the macOS metadata choice in front of scene 88's
    // TAR and is canceled.
    ("100-macos-metadata-choice", None),
    // Scenes 89 and 90 keep scene 88's TAR open behind New Archive; scene
    // 91 closes it, and scene 92 opens its RAR in the empty window.
    ("89-new-rar-recovery-record", None),
    ("90-new-rar-recovery-volumes", None),
    ("91-rebuild-volumes-check", None),
    ("92-repair-result", None),
    ("132-compound-stream", None),
    ("133-installer-file", None),
    ("134-installer-media", None),
    ("135-resource-bitmap", None),
    ("136-nsis-file", None),
    ("137-inno-file", None),
    ("138-apple-archive-file", None),
    ("139-apple-package-file", None),
    ("140-uefi-section", None),
    ("141-hex-address-range", None),
    ("142-gpt-partition", None),
    ("143-qcow-inside", None),
    ("144-dmg-inside", None),
    ("145-exfat-file", None),
    ("146-ntfs-file", None),
    ("147-ext4-file", None),
    ("148-squash-file", None),
    ("149-cram-file", None),
    ("150-wim-image", None),
    ("160-apfs-snapshots", None),
    // The next scene closes the Activity window of this one.
    ("162-extract-new-names", None),
    ("161-mac-binhex", None),
    ("163-extract-unread-report", None),
    ("168-extract-damaged-report", None),
    // The next scene takes the change of this one back.
    ("164-app-archive-change", None),
    ("165-message-export-report", None),
    ("95-split-zip-info", None),
    ("98-appledouble-review", None),
    ("99-appledouble-report", None),
    // Scenes 101 to 104 open the Finder ZIP in place of scene 99's TAR;
    // scene 102 is dark at the inspector's narrowest width, and scene 103
    // returns to light and the width before.
    ("101-macos-metadata-item", None),
    ("102-macos-metadata-narrow-dark", None),
    ("103-appledouble-file", None),
    ("104-appledouble-orphan", None),
    ("106-list-preparation", None),
    // Scene 118 opens a long `.tar.gz` and is captured while its entries
    // are read; scene 121 creates the editor's ZIP in its place.
    ("118-decoded-open-status", None),
    ("121-editor-created", Some("Documents/Guide.txt")),
    ("109-editor-handoff", Some("Documents/Guide.txt")),
    ("110-editor-update", None),
    ("122-editor-add-review", None),
    ("123-editor-edits", None),
    ("124-editor-undo", None),
    ("111-editor-saved-copy", Some("Documents/Guide.txt")),
    ("125-editor-extract-review", None),
    ("126-editor-extract-report", None),
    // After extracting the editor's saved copy, open the nested archive
    // fixture, open the ZIP inside it and return.
    ("115-nested-open-progress", None),
    ("116-nested-archive", None),
    ("117-nested-archive-return", None),
    ("130-nested-child-staged", None),
    ("131-nested-parent-saved", None),
    // Scene 166 opens Settings in front of scene 131's archive (#1055), and
    // scene 167 closes it and opens a ZIP with an Android app (#1057).
    (choices::FORMATS_SCENE, None),
    (choices::CHOICE_SCENE, None),
    // Scene 170 chooses Ask in Settings, and scene 171 extracts the Finder
    // ZIP of scene 101 until it asks about the macOS metadata (#1108).
    (choices::METADATA_SETTING_SCENE, None),
    (choices::METADATA_QUESTION_SCENE, None),
    // The Inspector with a picture that is cut off (#1122) and with a PDF
    // whose second page is broken (#1129).
    (previews::PICTURE_SCENE, None),
    (previews::PDF_SCENE, None),
    // Scene 119 opens the demo ZIP, and scene 150 keeps it.
    ("119-archive-conversion-review", None),
    // The rendered Markdown preview (#330), Direct Mode (#102) and Collect
    // Mode (#103). Their macOS frames come from runs of the packaged app.
    #[cfg(not(target_os = "macos"))]
    (
        workflows::MARKDOWN_SCENE,
        Some("Documents/Release-notes.md"),
    ),
    #[cfg(not(target_os = "macos"))]
    (workflows::DIRECT_ALERT_SCENE, None),
    #[cfg(not(target_os = "macos"))]
    (workflows::DIRECT_RENAME_SCENE, None),
    #[cfg(not(target_os = "macos"))]
    (workflows::COLLECT_SCENE, None),
    #[cfg(not(target_os = "macos"))]
    (workflows::COLLECTION_ARCHIVE_SCENE, None),
    #[cfg(target_os = "macos")]
    ("04-open-panel", None),
];
// The observer starts its clock before AppKit initializes the app.
const PROCESS_DEADLINE: Duration =
    capture_time::session(SCENES.len()).saturating_add(Duration::from_secs(60));
// A stopped event loop cannot report its own scene timeout. Allow time
// for one scene, external observation and the acknowledgement.
const NO_PROGRESS: Duration = Duration::from_secs(120);

fn watchdog(elapsed: Duration, idle: Duration, completed: usize) -> Option<String> {
    let (reason, limit) = if elapsed >= PROCESS_DEADLINE {
        ("exceeded the process limit", PROCESS_DEADLINE)
    } else if idle >= NO_PROGRESS {
        ("made no progress", NO_PROGRESS)
    } else {
        return None;
    };
    let next = SCENES.get(completed).map_or("shutdown", |(name, _)| name);
    Some(format!(
        "native GUI {reason} ({} seconds) waiting for {next} after {completed}/{} scenes; inspect app.stderr.log",
        limit.as_secs(),
        SCENES.len()
    ))
}

/// Scenes whose subject is a native alert: unsaved changes, a file that
/// did not open, a test that found damage, more memory than is available,
/// a password prompt, a question
/// about temporary copies, a setting's choices, or a RAR set's check and a
/// RAR's repair.
pub(super) fn alert_scene(scene: &str) -> bool {
    matches!(
        scene,
        "06-discard-prompt"
            | "42-dark-discard-prompt"
            | "45-open-failure-alert"
            | "46-test-damaged-alert"
            | "64-write-limits"
            | "100-macos-metadata-choice"
            | "119-archive-conversion-review"
            | choices::CHOICE_SCENE
            | choices::METADATA_QUESTION_SCENE
            | "151-direct-mode-alert"
            | "154-archive-from-collection"
            | "82-open-as-alert"
            | "169-pdf-alert"
            | "86-missing-volume-alert"
            | "96-split-zip-missing"
            | "97-split-zip-damaged"
            | "107-memory-open-alert"
            | "108-memory-alert"
            | "156-memory-extract-cancel"
            | "157-memory-extract-alert"
            | "158-memory-extracted"
            | "163-extract-unread-report"
            | "168-extract-damaged-report"
            | "164-app-archive-change"
            | "165-message-export-report"
            | "98-appledouble-review"
            | "99-appledouble-report"
            | "48-add-review"
            | "50-save-review"
            | "53-add-picked-review"
            | "55-new-archive-review"
            | "57-new-archive-method"
            | "58-new-archive-destination"
            | "59-new-archive-error"
            | "66-new-stream-default-level"
            | "67-new-stream-level"
            | "68-new-stream-review"
            | "94-separate-streams-review"
            | "155-created-links-review"
            | "72-new-rar-solid"
            | "93-new-rar-options"
            | "73-new-rar-review"
            | "74-encrypted-open-alert"
            | "76-rar-save-review"
            | "81-wrong-password-retry"
            | "83-changed-copy-question"
            | "84-recovery-alert"
            | "110-editor-update"
            | "122-editor-add-review"
            | "125-editor-extract-review"
            | "126-editor-extract-report"
            | "89-new-rar-recovery-record"
            | "90-new-rar-recovery-volumes"
            | "91-rebuild-volumes-check"
            | "92-repair-result"
    ) || (cfg!(target_os = "macos") && scene == "129-memory-test-completed")
}

/// Scenes whose subject is the alert after checking a RAR set against its
/// recovery volumes, or after repairing a RAR from its recovery record
/// (#83).
pub(super) fn rar_recovery_scene(scene: &str) -> bool {
    matches!(scene, "91-rebuild-volumes-check" | "92-repair-result")
}

/// Scenes whose subject is an alert about temporary copies (#39): the
/// question before a changed copy is deleted, and the recovery offer.
pub(super) fn temporary_scene(scene: &str) -> bool {
    matches!(scene, "83-changed-copy-question" | "84-recovery-alert")
}

/// Scenes whose subject is the platform's password prompt for the RAR
/// whose headers are encrypted.
pub(super) fn password_scene(scene: &str) -> bool {
    matches!(scene, "74-encrypted-open-alert" | "81-wrong-password-retry")
}

/// The appearance a scene is captured in: the dark scenes choose Dark as
/// View > Appearance does, and the harness keeps every other scene light
/// whatever the runner's system uses.
pub(super) fn expected_theme(scene: &str) -> &'static str {
    if matches!(
        scene,
        "41-dark-staged-changes"
            | "42-dark-discard-prompt"
            | "43-dark-row-menu"
            | "102-macos-metadata-narrow-dark"
    ) {
        "dark"
    } else {
        "light"
    }
}
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// The largest program that is captured. A debug build has its debug
/// information in the file, and the one for x86-64 Linux passed 1 GiB in
/// December 2026. It is hashed in pieces, so its size takes no memory.
const MAX_PROGRAM_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const EDITOR_INPUTS: &str = "Editor acceptance inputs";
const EDITOR_SOURCE: &str = "workspace-editor-source.zip";
const EDITOR_GUIDE: &str = "ZIP acceptance guide.\n";
const EDITOR_INPUT_UTC_SECONDS: u64 = 1_768_473_000;
const EDITOR_SAVED_COPY: &str = "workspace-editor-saved.zip";
const EDITOR_EXTRACTED: &str = "workspace-editor-saved-extracted";
const NEIGHBOR_TEMP_DIRECTORY: &str = "arcforge-open-capture-neighbor";
const NEIGHBOR_TEMP_CONTENTS: &[u8] = b"Outside the ArcForge session";
const TEMPORARY_HANDBOOK: &str = "entry/Documents/Handbook.txt";
/// What scene 83 appends to a copy of Handbook.txt, as another app saving
/// it would.
const COPY_EDIT: &[u8] = b"\nEdited in another app.\n";
/// A reproducible editor-save time, distinct from the original entry's DOS time.
const EDITOR_SAVE_UTC_SECONDS: u64 = 1_782_986_706;
/// The copy in the session scene 84 leaves, as a crashed process would.
const RECOVERED_COPY: &str = "entry/Field Notes/Data/readings.csv";
const CP850_FIXTURE: &str = "workspace-cp850.zip";
/// The demo archive cut off before its central directory, as an interrupted
/// download leaves it, for the open-failure alert of scene 45.
const INCOMPLETE_FIXTURE: &str = "Download.zip";
/// A PNG signature and padding with the demo archive appended, for the
/// Open As alert of scene 82.
const OPEN_AS_FIXTURE: &str = "Cover.png";
/// Where the demo archive starts in it.
const OPEN_AS_OFFSET: usize = 1024;
/// [`OPEN_AS_OFFSET`] as the alert writes it.
const OPEN_AS_OFFSET_TEXT: &str = "1,024";
/// A copy of [`PDF_BYTES`], for the alert of scene 169.
const PDF_FIXTURE: &str = "Report.pdf";
/// A PDF with attachments, notes, scripts and images.
const PDF_BYTES: &[u8] = include_bytes!("../../tests/fixtures/pdf/files.pdf");
/// The demo archive with one byte of a file's data changed, for the test
/// alert of scene 46.
const DAMAGED_FIXTURE: &str = "Damaged.zip";
const DAMAGED_ENTRY: &str = "Documents/Guide.txt";
/// Copy of the demo archive that the in-place Save scenes replace.
const IN_PLACE_FIXTURE: &str = "workspace-save.zip";
const SAVE_REVIEW_TARGET: &str = "save-review-target.zip";
const CREATED_ZIP: &str = "Meeting Pack.zip";
const OCCUPIED_ZIP: &str = "Occupied.zip";
const OCCUPIED_BYTES: &[u8] = b"Existing synthetic output\n";
const AGENDA_BYTES: &[u8] = b"Synthetic meeting agenda.\n";
/// Scenes 66 to 69 choose XZ at level 0 for the same Agenda.txt.
const CREATED_STREAM: &str = "Agenda.txt.xz";
const STREAM_SETTINGS: &str = "XZ level 0 · One file, without a ZIP";
/// Scene 94 makes Agenda.txt and the Station Log folder separate gzip
/// files at the default level (#379); the review is canceled, so this
/// output is never written.
const SEPARATE_STREAM: &str = "Agenda.txt.gz";
const SEPARATE_STREAM_SETTINGS: &str = "gzip level 6 · Each file on its own, without a ZIP";
/// The folder scene 155 plans as a ZIP (#867): a file, a link to it and a
/// link to an absolute path. The review is canceled, so no ZIP of it is
/// written, and the driver removes the folder once the scene is checked,
/// so that no link is left in the capture folder and Files lists that
/// folder in scene 79 as before.
const LINK_INPUT: &str = "Linked Notes";
const LINK_INPUT_FILE: (&str, &[u8]) = ("readme.txt", b"Notes kept next to their links.\n");
/// Each link of [`LINK_INPUT`]: its name, the target it is made with and
/// the target the archive stores, with `/` between its parts.
#[cfg(not(windows))]
const LINK_INPUT_LINKS: [(&str, &str, &str); 2] = [
    ("latest", "readme.txt", "readme.txt"),
    ("hosts", "/etc/hosts", "/etc/hosts"),
];
#[cfg(windows)]
const LINK_INPUT_LINKS: [(&str, &str, &str); 2] = [
    ("latest", "readme.txt", "readme.txt"),
    ("hosts", r"C:\Windows\win.ini", "C:/Windows/win.ini"),
];
const AGENDA_UTC_SECONDS: u64 = 1_000;
#[cfg(unix)]
const AGENDA_SOURCE_MODE: u32 = 0o1644;
#[cfg(unix)]
const AGENDA_SOURCE_LABEL: &str = "Disk mode 1644";
#[cfg(windows)]
const AGENDA_SOURCE_LABEL: &str = "Disk read-only flag is set";
#[cfg(unix)]
const AGENDA_ZIP_MODE: u32 = 0o644;
#[cfg(windows)]
const AGENDA_ZIP_MODE: u32 = 0o444;
/// The archive the official RAR 6.24 made for scenes 70 to 73, decoded from
/// tests/fixtures/rar-field-notes.hex; scripts/generate_rar_fixture_inputs.py
/// records how.
const RAR_FIXTURE: &str = "Field Notes.rar";
const RAR_FIXTURE_SHA256: &str = "85fadb8bee14db75fa7fd3b779e25640a9aad544482dc3f095be25e49837c77a";
const RAR_ENTRY: &str = "Field Notes/Data/readings.csv";
/// rars's RAR 5 test archive whose headers are encrypted, for scenes 74
/// and 81.
const LOCKED_FIXTURE: &str = "locked.rar";
/// The wrong password scene 81 opens the encrypted RAR with.
const WRONG_PASSWORD: &str = "capture-wrong";
const LOCKED_SOURCE: &str = "tests/fixtures/rars/rar50/header_encrypted.rar";
/// The folder scenes 72 and 73 plan as a solid RAR 4 archive.
const RAR_INPUT: &str = "Station Log";
const RAR_INPUT_FILES: [(&str, &[u8]); 2] = [
    ("readings.csv", b"time,depth\n09:00,4.2\n09:30,4.6\n"),
    ("notes.txt", b"Calm sea; the buoy light is out.\n"),
];
/// The settings scene 73 reviews after the capture chose RAR 4 and Normal
/// and the observer chose Solid.
const RAR_SETTINGS: &str = "RAR 4 · Normal · Solid · RAR archive";
const SOLID_RAR4_WARNING: &str =
    "Programs built on libarchive, such as tar on Windows, cannot open solid RAR 4 archives.";
/// Scenes 75 to 78 delete one file of the RAR and rename another.
const RAR_REMOVED: &str = "Field Notes/Journal/2026-11-28.txt";
const RAR_RENAMED_FROM: &str = "Field Notes/README.txt";
const RAR_RENAMED: &str = "Field Notes/About.txt";
const RAR_RENAMED_BYTES: u64 = 368;
/// The Outline with every folder expanded, the same before and after Save.
const RAR_EDIT_ROWS: [&str; 6] = [
    "Field Notes/",
    "Field Notes/About.txt",
    "Field Notes/Data/",
    "Field Notes/Data/readings.csv",
    "Field Notes/Journal/",
    "Field Notes/Journal/2026-11-29.txt",
];
const RAR_COMMENT: &str = "Field Notes: a sample made by RAR for ArcForge's screenshots.\n";
/// The existing file scene 76's Save As would replace.
const RAR_REVIEW_TARGET: &str = "Field Notes copy.rar";
const RAR_REVIEW_TARGET_SOURCE: &str = "tests/fixtures/rars/rar50/multifile.rar";
/// The new file scene 78 saves.
const RAR_SAVED_COPY: &str = "Field Notes edited.rar";
/// The plain file scenes 48 to 69 add and compress. Files must not list it.
const AGENDA_INPUT: &str = "Agenda.txt";
/// The Station Log folder, as scene 79 records a folder row.
const RAR_INPUT_ROW: &str = "Station Log/";
/// Scene 80's self-extracting RAR: `sfx_stub` followed by the bytes of
/// `RAR_FIXTURE`. The name is the same on every OS. A Windows program is
/// what the stub imitates, and Files does not list `.exe` files, so scene
/// 79's rows stay the same.
const SFX_FIXTURE: &str = "Field Notes SFX.exe";
/// The stub's length: the archive starts at this byte.
const SFX_STUB_BYTES: usize = 4_096;
/// The Info row for that start, with the digits grouped as Info shows them.
const SFX_ARCHIVE_START: &str = "Archive starts at: byte 4,096";
/// Scene 105's self-extracting RAR: the same archive after a program of
/// `SEARCH_STUB_BYTES`, so the search for the archive reads more than the
/// 1 MiB from which it reports what it has read (#563).
const SEARCH_FIXTURE: &str = "Field Notes Setup.exe";
const PREPARATION_FIXTURE: &str = "Large listing.zip";
const PREPARATION_ENTRIES: u32 = 40_000;
/// Scene 118's archive: CSV files in a TAR in gzip, large enough that the
/// open reports its progress several times.
const LONG_TAR_FIXTURE: &str = "Station Readings.tar.gz";
const LONG_TAR_MEMBERS: [&str; 4] = [
    "Station Readings/Spring.csv",
    "Station Readings/Summer.csv",
    "Station Readings/Autumn.csv",
    "Station Readings/Winter.csv",
];
const LONG_TAR_LINES: usize = 200_000;
const LONG_TAR_LINE_BYTES: usize = 29;
const SEARCH_STUB_BYTES: usize = 3 * 1024 * 1024;
/// The status line while that search runs, before the bytes it has read.
const SEARCH_STATUS: &str = "Looking for the archive… ";
/// The folder of the capture folder that holds the volume sets of scenes
/// 85 and 86, so that Files in scene 79 shows one row for them.
const VOLUME_FOLDER: &str = "Volume sets";
/// Scene 85's set: the six volumes RAR 7 wrote as rars's
/// `rar50/solid_multivol.part01.rar` to `part06`, renamed `Survey.partNN.rar`,
/// opened from the last.
const VOLUME_SET_SOURCE: &str = "tests/fixtures/rars/rar50/solid_multivol";
const VOLUME_SET_STEM: &str = "Survey";
const VOLUME_SET_PARTS: usize = 6;
const VOLUME_SET_FIXTURE: &str = "Survey.part06.rar";
/// Scene 86's set: rars's `rar50/multivol.part1.rar` and `part3`, renamed
/// `Holiday.partN.rar`, without the second volume.
const MISSING_VOLUME_SOURCE: &str = "tests/fixtures/rars/rar50/multivol";
const MISSING_VOLUME_FIXTURE: &str = "Holiday.part1.rar";
const MISSING_VOLUME_NAME: &str = "Holiday.part2.rar";
/// Scene 91's set: the RAR 5 set with recovery volumes that RAR 6.24 wrote
/// as `rev5.part1.rar` to `part4` and `rev5.part1.rev` and `part2.rev`,
/// decoded from this fixture into `VOLUME_FOLDER` without its second
/// volume. The names stay as RAR wrote them.
const RECOVERY_SET_SOURCE: &str = "tests/fixtures/rar-recovery-volumes.hex";
const RECOVERY_SET_FILES: [&str; 5] = [
    "rev5.part1.rar",
    "rev5.part3.rar",
    "rev5.part4.rar",
    "rev5.part1.rev",
    "rev5.part2.rev",
];
const RECOVERY_SET_FIXTURE: &str = "rev5.part1.rar";
const RECOVERY_SET_MISSING: &str = "rev5.part2.rar";
/// Scene 92's RAR: rars's RAR 3.00 archive with a recovery record, with
/// one byte of its packed data XORed, which Repair Archive… restores.
const REPAIR_SOURCE: &str = "tests/fixtures/rars/rar15_40/rar300/with_recovery_rar300.rar";
const REPAIR_FIXTURE: &str = "Notes.rar";
const REPAIR_DAMAGED_OFFSET: usize = 5_000;
const REPAIR_DAMAGE_MASK: u8 = 0x55;
/// The copy scene 92 writes beside it, the name the save panel suggests.
const REPAIRED_COPY: &str = "Notes repaired.rar";
/// Scenes 87 and 88's TAR, which `tar_fixture` writes with the `tar` and
/// `flate2` crates, not with ArcForge. Files lists it in scene 79 too.
const TAR_FIXTURE: &str = "Field Notes.tar.gz";
const TAR_ENTRY: &str = "Field Notes/Data/readings.csv";
const TAR_FILES: [(&str, &[u8]); 2] = [
    ("Field Notes/About.txt", b"Field notes from the station.\n"),
    (TAR_ENTRY, b"time,depth\n09:00,4.2\n09:30,4.6\n"),
];
/// 2025-11-30 00:00:00 UTC, the members' time; the PAX record adds a
/// quarter of a second.
const TAR_MTIME: u64 = 1_764_460_800;

pub(crate) fn run(root: &Path, options: &Options) -> Result<()> {
    let output = Output::prepare(root, options, "gui-capture", "native-gui")?;
    let mut command = vec![
        "cargo",
        "build",
        "--locked",
        "--target",
        output.target.as_str(),
        "-p",
        "arcforge",
        "--features",
        "native-capture",
    ];
    if output.target.contains("linux") {
        command.extend(["-p", "arcforge-alert-gtk"]);
    }
    let mut evidence = json!({
        "schema_version": 1,
        "status": "preparing",
        "target": output.target,
        "host_target": output.target,
        "source_commit": output.source.0,
        "source_dirty": output.source.1,
        "build": {
            "command": command,
            "profile": "debug",
            "feature": "native-capture",
            "release_bundle": false,
        },
        "runtime": runtime_provenance(),
        "scenes": [],
    });
    output.record(root, &mut evidence, |evidence| {
        capture(
            root,
            &output.target,
            &output.target_directory,
            &output.directory,
            evidence,
        )
    })?;
    println!(
        "Captured native workspace and first-use scenes for {}: {}",
        output.target,
        output.directory.display()
    );
    Ok(())
}

/// A native capture's target and its new output directory.
pub(super) struct Output {
    pub(super) target: String,
    pub(super) target_directory: PathBuf,
    pub(super) directory: PathBuf,
    source: (Option<String>, bool),
}

impl Output {
    /// Check that `target` is the native host and create the new output
    /// directory, by default `<target dir>/<default_folder>/<target>`.
    pub(super) fn prepare(
        root: &Path,
        options: &Options,
        command: &str,
        default_folder: &str,
    ) -> Result<Self> {
        let host = crate::package::host_target(root)?;
        let target = options.target.clone().unwrap_or_else(|| host.clone());
        crate::release::Manifest::load(root)?.target(&target)?;
        if crate::package::execution(&host, &target).is_none() {
            return Err(
                format!("{command} requires the native host {host}, received {target}").into(),
            );
        }
        if let Some((architecture, _)) = target.split_once('-') {
            // One capture command, and so one target, per process.
            let _ = CAPTURE_ARCHITECTURE.set(architecture.to_owned());
        }
        let metadata = crate::metadata(root, false)?;
        let target_directory = PathBuf::from(
            metadata["target_directory"]
                .as_str()
                .ok_or("Cargo metadata lacks target_directory")?,
        );
        let directory = options.directory.as_ref().map_or_else(
            || target_directory.join(default_folder).join(&target),
            |path| root.join(path),
        );
        if let Some(parent) = directory.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::create_dir(&directory).map_err(|error| {
            format!(
                "native capture requires a new output directory {}: {error}",
                directory.display()
            )
        })?;
        let source = crate::release::source_state(root)?;
        Ok(Self {
            target,
            target_directory,
            directory,
            source,
        })
    }

    pub(super) fn source_commit(&self) -> Option<&str> {
        self.source.0.as_deref()
    }

    /// Run `capture` on a clean checkout and record its outcome in
    /// capture-run.json, also when it fails.
    pub(super) fn record(
        &self,
        root: &Path,
        evidence: &mut Value,
        capture: impl FnOnce(&mut Value) -> Result<()>,
    ) -> Result<()> {
        let path = self.directory.join("capture-run.json");
        write_json(&path, evidence)?;
        let result = require_clean_source(&self.source).and_then(|()| capture(evidence));
        let source_after = crate::release::source_state(root);
        let result = result.and_then(|()| {
            if source_after? != self.source {
                Err("source revision or worktree cleanliness changed during native capture".into())
            } else {
                Ok(())
            }
        });
        match &result {
            Ok(()) => evidence["status"] = json!("completed"),
            Err(error) => {
                evidence["status"] = json!("failed");
                evidence["error"] = json!(error.to_string());
            }
        }
        write_json(&path, evidence)?;
        result
    }
}

/// Build the desktop app with the developer capture feature.
fn build_capture_binary(root: &Path, target: &str, target_directory: &Path) -> Result<PathBuf> {
    let mut build = crate::cargo(root);
    build.args([
        "build",
        "--locked",
        "--target",
        target,
        "-p",
        "arcforge",
        "--features",
        "native-capture",
    ]);
    // The Linux alert is the GTK helper, found next to the executable.
    if target.contains("linux") {
        build.args(["-p", "arcforge-alert-gtk"]);
    }
    crate::run(&mut build)?;
    let suffix = if cfg!(windows) { ".exe" } else { "" };
    let binary = target_directory
        .join(target)
        .join("debug")
        .join(format!("arcforge{suffix}"));
    crate::package::verify_binary(&binary, target)?;
    Ok(binary)
}

fn write_agenda(path: &Path) -> Result<()> {
    let modified = UNIX_EPOCH + Duration::from_secs(AGENDA_UTC_SECONDS);
    let mut file = File::create_new(path)?;
    file.write_all(AGENDA_BYTES)?;
    file.set_modified(modified)?;
    drop(file);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // A sticky bit distinguishes the observed mode without executable or set-ID bits.
        fs::set_permissions(path, fs::Permissions::from_mode(AGENDA_SOURCE_MODE))?;
        if fs::metadata(path)?.permissions().mode() & 0o7777 != AGENDA_SOURCE_MODE {
            return Err(
                "the native capture fixture filesystem did not retain the POSIX mode".into(),
            );
        }
    }
    #[cfg(windows)]
    {
        let mut permissions = fs::metadata(path)?.permissions();
        permissions.set_readonly(true);
        fs::set_permissions(path, permissions)?;
        if !fs::metadata(path)?.permissions().readonly() {
            return Err(
                "the native capture fixture filesystem did not retain the read-only flag".into(),
            );
        }
    }
    if fs::metadata(path)?.modified()? != modified {
        return Err(
            "the native capture fixture filesystem did not retain the UTC timestamp".into(),
        );
    }
    Ok(())
}

fn capture(
    root: &Path,
    target: &str,
    target_directory: &Path,
    directory: &Path,
    evidence: &mut Value,
) -> Result<()> {
    let binary = build_capture_binary(root, target, target_directory)?;
    evidence["binary_sha256"] = json!(bounded_sha256(&binary, MAX_PROGRAM_BYTES)?);
    if cfg!(target_os = "linux")
        && std::env::var("ARCFORGE_CAPTURE_ISOLATED_X11").as_deref() == Ok("1")
    {
        let report = directory.join("linux-zip-association.json");
        crate::run(
            Command::new("python3")
                .current_dir(root)
                .args(["-B", "scripts/test_linux_desktop_entry.py", "-v"])
                .env("ARCFORGE_ZIP_ASSOCIATION_APP", &binary)
                .env("ARCFORGE_ZIP_ASSOCIATION_REPORT", &report),
        )?;
        evidence["linux_zip_association"] = read_json(&report)?;

        let drop_evidence = directory.join("linux-native-file-drop");
        crate::run(
            Command::new("/usr/bin/python3")
                .current_dir(root)
                .args([
                    "-B",
                    "scripts/check_linux_native_file_drop.py",
                    "--application",
                ])
                .arg(&binary)
                .arg("--output")
                .arg(&drop_evidence),
        )?;
        evidence["linux_native_file_drop"] = read_json(&drop_evidence.join("replay.json"))?;
    }

    let fixture = directory.join("workspace-demo.zip");
    let mut generate = Command::new(if cfg!(windows) { "python" } else { "python3" });
    generate
        .current_dir(root)
        .arg(root.join("scripts/generate_ui_fixture.py"))
        .arg(&fixture)
        .arg("--images");
    crate::run(&mut generate)?;
    let fixture_hash = file_sha256(&fixture)?;
    let editor_archive = directory.join(EDITOR_SOURCE);
    write_agenda(&directory.join("Agenda.txt"))?;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(directory.join(OCCUPIED_ZIP))?
        .write_all(OCCUPIED_BYTES)?;
    if directory.join(CREATED_ZIP).try_exists()? || directory.join(CREATED_STREAM).try_exists()? {
        return Err("the New Archive output already exists before capture".into());
    }
    let save_review_target = directory.join(SAVE_REVIEW_TARGET);
    crate::run(
        Command::new(generate.get_program())
            .current_dir(root)
            .arg(root.join("scripts/generate_ui_fixture.py"))
            .arg(&save_review_target),
    )?;
    let save_review_target_hash = file_sha256(&save_review_target)?;
    if save_review_target_hash == fixture_hash {
        return Err("the Save review fixtures must contain different ZIP bytes".into());
    }
    evidence["fixture"] = json!({
        "file": "workspace-demo.zip",
        "generator": "scripts/generate_ui_fixture.py --images",
        "generator_sha256": file_sha256(&root.join("scripts/generate_ui_fixture.py"))?,
        "sha256": fixture_hash,
        "original_content": true,
    });
    let in_place_fixture = directory.join(IN_PLACE_FIXTURE);
    fs::copy(&fixture, &in_place_fixture)?;
    if !cfg!(target_os = "macos") {
        evidence["workflow_fixtures"] = workflows::write_fixtures(directory, &fixture)?;
    }
    evidence["in_place_fixture"] = json!({
        "file": IN_PLACE_FIXTURE,
        "copied_from": "workspace-demo.zip",
        "sha256": file_sha256(&in_place_fixture)?,
    });
    let cp850_fixture = directory.join(CP850_FIXTURE);
    fs::write(
        &cp850_fixture,
        decode_hex(include_str!("../../tests/fixtures/python-cp850.hex"))?,
    )?;
    let cp850_hash = file_sha256(&cp850_fixture)?;
    evidence["cp850_fixture"] = json!({
        "file": CP850_FIXTURE,
        "generator": "scripts/generate_zip_fixture.py",
        "generator_sha256": file_sha256(&root.join("scripts/generate_zip_fixture.py"))?,
        "fixture_source": "tests/fixtures/python-cp850.hex",
        "sha256": cp850_hash,
        "original_content": true,
    });
    let incomplete_fixture = directory.join(INCOMPLETE_FIXTURE);
    let demo = fs::read(&fixture)?;
    let cut = demo
        .windows(4)
        .position(|window| window == b"PK\x01\x02")
        .ok_or("the demo fixture has no central directory")?;
    fs::write(&incomplete_fixture, &demo[..cut])?;
    evidence["incomplete_fixture"] = json!({
        "file": INCOMPLETE_FIXTURE,
        "derived_from": "workspace-demo.zip",
        "truncated_at_central_directory": cut,
        "sha256": file_sha256(&incomplete_fixture)?,
    });
    let open_as_fixture = directory.join(OPEN_AS_FIXTURE);
    let mut cover = b"\x89PNG\r\n\x1a\n".to_vec();
    cover.resize(OPEN_AS_OFFSET, 0);
    cover.extend_from_slice(&demo);
    fs::write(&open_as_fixture, &cover)?;
    evidence["open_as_fixture"] = json!({
        "file": OPEN_AS_FIXTURE,
        "derived_from": "workspace-demo.zip",
        "png_signature_then_zeros": OPEN_AS_OFFSET,
        "sha256": file_sha256(&open_as_fixture)?,
    });
    let pdf_fixture = directory.join(PDF_FIXTURE);
    fs::write(&pdf_fixture, PDF_BYTES)?;
    evidence["pdf_fixture"] = json!({
        "file": PDF_FIXTURE,
        "derived_from": "tests/fixtures/pdf/files.pdf",
        "sha256": file_sha256(&pdf_fixture)?,
    });
    let damaged_fixture = directory.join(DAMAGED_FIXTURE);
    let mut damaged = demo.clone();
    let changed_byte = damage_entry(&mut damaged, DAMAGED_ENTRY.as_bytes())?;
    fs::write(&damaged_fixture, &damaged)?;
    evidence["damaged_fixture"] = json!({
        "file": DAMAGED_FIXTURE,
        "derived_from": "workspace-demo.zip",
        "damaged_entry": DAMAGED_ENTRY,
        "inverted_byte_offset": changed_byte,
        "sha256": file_sha256(&damaged_fixture)?,
    });
    let rar_fixture = directory.join(RAR_FIXTURE);
    fs::write(
        &rar_fixture,
        decode_hex(include_str!("../../tests/fixtures/rar-field-notes.hex"))?,
    )?;
    if file_sha256(&rar_fixture)? != RAR_FIXTURE_SHA256 {
        return Err("the decoded RAR fixture differs from the archive RAR made".into());
    }
    evidence["rar_fixture"] = json!({
        "file": RAR_FIXTURE,
        "fixture_source": "tests/fixtures/rar-field-notes.hex",
        "made_by": "RAR 6.24: rar a -ma5 -m3 -s -rr3% -zcomment.txt -tl -idq",
        "inputs": "scripts/generate_rar_fixture_inputs.py",
        "sha256": RAR_FIXTURE_SHA256,
        "original_content": true,
    });
    let search_fixture = directory.join(SEARCH_FIXTURE);
    fs::write(
        &search_fixture,
        [program_stub(SEARCH_STUB_BYTES), fs::read(&rar_fixture)?].concat(),
    )?;
    let search_hash = file_sha256(&search_fixture)?;
    evidence["search_status_fixture"] = json!({
        "file": SEARCH_FIXTURE,
        "program": "synthetic: the first bytes of a Windows program, then zeros; not a RAR self-extractor module",
        "program_bytes": SEARCH_STUB_BYTES,
        "archive": RAR_FIXTURE,
        "archive_sha256": RAR_FIXTURE_SHA256,
        "sha256": search_hash,
    });
    let sfx_fixture = directory.join(SFX_FIXTURE);
    fs::write(&sfx_fixture, [sfx_stub(), fs::read(&rar_fixture)?].concat())?;
    let sfx_hash = file_sha256(&sfx_fixture)?;
    evidence["sfx_rar_fixture"] = json!({
        "file": SFX_FIXTURE,
        "program": "synthetic: the first bytes of a Windows program, then zeros; not a RAR self-extractor module",
        "program_bytes": SFX_STUB_BYTES,
        "archive": RAR_FIXTURE,
        "archive_sha256": RAR_FIXTURE_SHA256,
        "sha256": sfx_hash,
    });
    let storage_directory = directory.join(storage::STORAGE_FOLDER);
    fs::create_dir(&storage_directory)?;
    let storage_fixtures = storage::Fixtures::write(&storage_directory)?;
    evidence["split_zip_and_appledouble_fixtures"] = storage_fixtures.evidence();
    evidence["memory_fixture"] = memory::write_fixture(&storage_directory)?;
    let volume_hashes = write_volume_fixtures(root, directory)?;
    evidence["volume_set_fixture"] = json!({
        "folder": VOLUME_FOLDER,
        "opened": VOLUME_SET_FIXTURE,
        "copied_from": format!("{VOLUME_SET_SOURCE}.part01.rar to .part06.rar"),
        "made_by": "RAR 7, rar a -ma5 -s -v2k (see tests/fixtures/rars/README.md)",
        "sha256": volume_hashes,
    });
    evidence["missing_volume_fixture"] = json!({
        "folder": VOLUME_FOLDER,
        "opened": MISSING_VOLUME_FIXTURE,
        "copied_from": format!("{MISSING_VOLUME_SOURCE}.part1.rar and .part3.rar"),
        "missing": MISSING_VOLUME_NAME,
    });
    evidence["recovery_set_fixture"] = json!({
        "folder": VOLUME_FOLDER,
        "checked": RECOVERY_SET_FIXTURE,
        "fixture_source": RECOVERY_SET_SOURCE,
        "made_by": "RAR 6.24, a RAR 5 set of four volumes with two recovery volumes",
        "files": RECOVERY_SET_FILES,
        "missing": RECOVERY_SET_MISSING,
    });
    let repair_source_hash = file_sha256(&root.join(REPAIR_SOURCE))?;
    evidence["repair_fixture"] = json!({
        "folder": VOLUME_FOLDER,
        "file": REPAIR_FIXTURE,
        "derived_from": REPAIR_SOURCE,
        "derived_from_sha256": repair_source_hash,
        "xor_byte_offset": REPAIR_DAMAGED_OFFSET,
        "xor_mask": REPAIR_DAMAGE_MASK,
        "repaired_copy": REPAIRED_COPY,
    });
    let tar_fixture_path = directory.join(TAR_FIXTURE);
    fs::write(&tar_fixture_path, tar_fixture()?)?;
    let tar_hash = file_sha256(&tar_fixture_path)?;
    evidence["tar_fixture"] = json!({
        "file": TAR_FIXTURE,
        "made_by": "the tar 0.4 crate (USTAR headers, PAX records for each file) and flate2's gzip encoder, in xtask",
        "members": ["Field Notes/", "Field Notes/Data/", TAR_FILES[0].0, TAR_FILES[1].0],
        "sha256": tar_hash,
    });
    let locked_fixture = directory.join(LOCKED_FIXTURE);
    fs::copy(root.join(LOCKED_SOURCE), &locked_fixture)?;
    let locked_hash = file_sha256(&locked_fixture)?;
    evidence["encrypted_rar_fixture"] = json!({
        "file": LOCKED_FIXTURE,
        "copied_from": LOCKED_SOURCE,
        "sha256": locked_hash,
    });
    let rar_review_target = directory.join(RAR_REVIEW_TARGET);
    fs::copy(root.join(RAR_REVIEW_TARGET_SOURCE), &rar_review_target)?;
    let rar_target_hash = file_sha256(&rar_review_target)?;
    if rar_target_hash == RAR_FIXTURE_SHA256 {
        return Err("the RAR Save review target must differ from its source".into());
    }
    evidence["rar_save_review_target"] = json!({
        "file": RAR_REVIEW_TARGET,
        "copied_from": RAR_REVIEW_TARGET_SOURCE,
        "sha256": rar_target_hash,
    });
    let rar_input = directory.join(RAR_INPUT);
    fs::create_dir(&rar_input)?;
    for (name, bytes) in RAR_INPUT_FILES {
        fs::write(rar_input.join(name), bytes)?;
    }
    evidence["rar_input"] = json!({
        "folder": RAR_INPUT,
        "files": RAR_INPUT_FILES.map(|(name, _)| name),
    });
    write_link_input(directory)?;
    evidence["link_input"] = json!({
        "folder": LINK_INPUT,
        "file": LINK_INPUT_FILE.0,
        "links": LINK_INPUT_LINKS.map(|(name, _, stored)| json!({"name": name, "target": stored})),
    });
    let filename_fixture = directory.join("filename-evidence.zip");
    let mut generate = Command::new(if cfg!(windows) { "python" } else { "python3" });
    generate
        .current_dir(root)
        .arg(root.join("scripts/generate_name_evidence_fixture.py"))
        .arg(&filename_fixture);
    crate::run(&mut generate)?;
    let filename_fixture_hash = file_sha256(&filename_fixture)?;
    evidence["filename_fixture"] = json!({
        "file": "filename-evidence.zip",
        "generator": "scripts/generate_name_evidence_fixture.py",
        "generator_sha256": file_sha256(&root.join("scripts/generate_name_evidence_fixture.py"))?,
        "sha256": filename_fixture_hash,
        "original_content": true,
    });
    let workflow_fixture = directory.join("filename-workflow.zip");
    let collision_fixture = directory.join("filename-collisions.zip");
    let mut generate = Command::new(if cfg!(windows) { "python" } else { "python3" });
    generate
        .current_dir(root)
        .arg(root.join("scripts/generate_filename_workflow_fixture.py"))
        .arg(&workflow_fixture)
        .arg("--collision-output")
        .arg(&collision_fixture);
    crate::run(&mut generate)?;
    let workflow_hash = file_sha256(&workflow_fixture)?;
    let collision_hash = file_sha256(&collision_fixture)?;
    evidence["filename_workflow_fixture"] = json!({
        "file": "filename-workflow.zip", "sha256": workflow_hash,
        "collision_file": "filename-collisions.zip", "collision_sha256": collision_hash,
        "generator": "scripts/generate_filename_workflow_fixture.py",
        "generator_sha256": file_sha256(&root.join("scripts/generate_filename_workflow_fixture.py"))?,
        "original_content": true,
    });
    let mac_helper = prepare_mac_helper(root, directory);
    let editor = NativeEditorReplay::prepare(root, directory)?;
    let editor_guide = match &editor {
        Some(
            NativeEditorReplay::Notepad { guide_tag, .. }
            | NativeEditorReplay::Mousepad { guide_tag, .. },
        ) => {
            format!("{EDITOR_GUIDE}Replay {guide_tag}.\n")
        }
        _ => EDITOR_GUIDE.to_owned(),
    };
    evidence["display_configuration"] = configure_mac_display(&mac_helper, directory);
    let clients = directory.join("client");
    let stdout = directory.join("app.stdout.log");
    let stderr = directory.join("app.stderr.log");
    let temporary = directory.join("open-copy-temp");
    let neighbor = temporary.join(NEIGHBOR_TEMP_DIRECTORY);
    fs::create_dir(&temporary)?;
    fs::create_dir(&neighbor)?;
    let marker = neighbor.join("keep.txt");
    fs::write(&marker, NEIGHBOR_TEMP_CONTENTS)?;
    let mut command = Command::new(&binary);
    command
        .current_dir(root)
        .arg("--capture-native")
        .arg(&clients)
        .arg("--")
        .arg(&fixture)
        .env("TMPDIR", &temporary)
        .env("TMP", &temporary)
        .env("TEMP", &temporary)
        // The window shows recorded moments in the local time zone (#744).
        .env("TZ", "UTC")
        .stdin(Stdio::null())
        .stdout(File::create(&stdout)?)
        .stderr(File::create(&stderr)?);
    #[cfg(target_os = "linux")]
    configure_capture_file_handler(&mut command, directory)?;
    let mut child = ChildGuard(command.spawn()?);
    evidence["process_id"] = json!(child.0.id());
    evidence["status"] = json!("capturing");
    write_json(&directory.join("capture-run.json"), evidence)?;
    let mut captured = Vec::new();
    let mut linux_workspace = None;
    let mut opened_copies = Vec::new();
    let started = Instant::now();
    let mut last_acknowledged = started;
    loop {
        if let Some(error) = watchdog(
            started.elapsed(),
            last_acknowledged.elapsed(),
            captured.len(),
        ) {
            return Err(error.into());
        }
        for path in [&stdout, &stderr] {
            if fs::metadata(path)?.len() > MAX_FILE_BYTES {
                return Err("native GUI log exceeded 64 MiB".into());
            }
        }
        if let Some((scene, entry)) = SCENES.get(captured.len())
            && clients.join(format!("{scene}.ready")).try_exists()?
        {
            let scene_json = clients.join(format!("{scene}.json"));
            let observed = read_json(&scene_json)?;
            if observed["process_id"].as_u64() != Some(u64::from(child.0.id())) {
                return Err(
                    "scene provenance does not belong to the launched native process".into(),
                );
            }
            let mut recorded = json!({
                "scene": scene,
                "metadata": format!("client/{scene}.json"),
                "metadata_sha256": file_sha256(&scene_json)?,
            });
            if matches!(*scene, "50-save-review" | "76-rar-save-review") {
                if !has_save_staging(directory)? {
                    return Err("the Save review did not have a private stage while open".into());
                }
                recorded["private_staging_observed"] = json!(true);
            }
            if *scene == "98-appledouble-review" {
                storage_fixtures.verify_unwritten(&storage_directory)?;
            }
            if *scene == "163-extract-unread-report" {
                recorded["unread_output"] = storage::verify_unread_output(&storage_directory)?;
            }
            if *scene == "168-extract-damaged-report" {
                recorded["damaged_output"] = storage::verify_damaged_output(&storage_directory)?;
            }
            // Before the answer, and in the next scene after Cancel.
            if matches!(
                *scene,
                "164-app-archive-change" | "165-message-export-report"
            ) {
                recorded["app_archive_sha256"] =
                    json!(storage::verify_app_archive(&storage_directory)?);
            }
            if *scene == "165-message-export-report" {
                recorded["messages"] = storage::verify_messages(&storage_directory)?;
            }
            if *scene == workflows::DIRECT_ALERT_SCENE {
                workflows::verify_unsaved(directory, &fixture_hash)?;
            }
            if *scene == "125-editor-extract-review"
                && directory.join(EDITOR_EXTRACTED).try_exists()?
            {
                return Err("editor ZIP extraction wrote output before native confirmation".into());
            }
            if temporary_scene(scene) {
                recorded["temporary_copies"] =
                    verify_temporary_scene(&temporary, &opened_copies, scene, &observed)?;
            }
            if matches!(
                *scene,
                "156-memory-extract-cancel" | "157-memory-extract-alert" | "158-memory-extracted"
            ) {
                if *scene != "156-memory-extract-cancel" {
                    let before = read_json(&clients.join("156-memory-extract-cancel.json"))?;
                    memory::validate_same_document(&observed, &before)?;
                }
                recorded["memory_output"] = memory::verify_extraction(
                    &storage_directory,
                    *scene == "158-memory-extracted",
                )?;
            }
            if matches!(*scene, "128-memory-opened" | "129-memory-test-completed") {
                if *scene == "129-memory-test-completed" {
                    let before = read_json(&clients.join("108-memory-alert.json"))?;
                    memory::validate_same_document(&observed, &before)?;
                }
                memory::verify_unchanged(&storage_directory, &evidence["memory_fixture"])?;
            }
            if alert_scene(scene) {
                let mut alert = if cfg!(target_os = "macos") {
                    let alert_id = validate_alert_sheet(&observed, scene)?;
                    let report = capture_mac_window(
                        &mac_helper,
                        directory,
                        scene,
                        child.0.id(),
                        Some(alert_id),
                        None,
                    );
                    if *scene == "48-add-review" && report["status"] == "captured" {
                        let parent = observed["native_window_id"]
                            .as_u64()
                            .and_then(|id| u32::try_from(id).ok());
                        let workspace = capture_mac_window(
                            &mac_helper,
                            directory,
                            "48-add-workspace",
                            child.0.id(),
                            parent,
                            Some(alert_id),
                        );
                        if workspace["status"] != "captured"
                            || workspace["capture_presentation"] != "workspace-with-sheet"
                            || workspace["window_id"].as_u64() != parent.map(u64::from)
                            || workspace["visible_sheet_id"].as_u64() != Some(u64::from(alert_id))
                            || workspace["process_id"].as_u64() != Some(u64::from(child.0.id()))
                        {
                            return Err(format!("the Add workspace and native sheet could not be captured together: {workspace}").into());
                        }
                        recorded["workspace_with_alert"] = workspace;
                    }
                    if report["status"] == "captured"
                        && report["capture_presentation"] == "sheet"
                        && report["window_id"].as_u64() == Some(u64::from(alert_id))
                        && report["process_id"].as_u64() == Some(u64::from(child.0.id()))
                    {
                        report
                    } else {
                        json!({"status": "unavailable", "reason": "native alert identity did not match its request", "capture": report})
                    }
                } else {
                    native_dialog::capture(root, directory, scene, child.0.id(), &observed)
                };
                if alert["status"] != "captured" {
                    recorded["native_window"] = alert;
                    captured.push(recorded);
                    evidence["scenes"] = json!(captured);
                    return Err(format!("the actual native {scene} alert could not be captured; inspect its native-window logs").into());
                }
                if expected_theme(scene) == "dark" {
                    if cfg!(windows) {
                        // Windows draws task dialogs light in every mode.
                        alert["appearance"] = json!("light: the task dialog has no dark style");
                    } else {
                        let png = alert["png"]
                            .as_str()
                            .map(|name| directory.join(name))
                            .ok_or("the alert capture names no image")?;
                        alert["mean_luma"] = json!(dark_luma(&png, &format!("the {scene} alert"))?);
                    }
                }
                alert["window_role"] = json!(if password_scene(scene) {
                    "password-prompt"
                } else {
                    "alert"
                });
                recorded["native_window"] = alert;
            } else if matches!(
                *scene,
                "04-open-panel"
                    | "07-save-panel"
                    | "14-listing-save-panel"
                    | "26-filename-conversion-save-panel"
                    | "52-add-picker"
                    | "56-new-archive-format"
            ) {
                let mut panel = if cfg!(target_os = "macos") {
                    let panel_id = validate_file_panel(&observed, scene)?;
                    let report = capture_mac_window(
                        &mac_helper,
                        directory,
                        scene,
                        child.0.id(),
                        Some(panel_id),
                        None,
                    );
                    if report["status"] == "captured"
                        && report["capture_presentation"] == "sheet"
                        && report["window_id"].as_u64() == Some(u64::from(panel_id))
                        && report["process_id"].as_u64() == Some(u64::from(child.0.id()))
                    {
                        report
                    } else {
                        json!({"status": "unavailable", "reason": "native sheet identity did not match its request", "capture": report})
                    }
                } else {
                    native_dialog::capture(root, directory, scene, child.0.id(), &observed)
                };
                if panel["status"] != "captured" {
                    recorded["native_window"] = panel;
                    captured.push(recorded);
                    evidence["scenes"] = json!(captured);
                    return Err(format!("the actual native {scene} could not be captured; inspect its native-window logs").into());
                }
                panel["window_role"] =
                    json!(if matches!(*scene, "04-open-panel" | "52-add-picker") {
                        "open-panel"
                    } else {
                        "save-panel"
                    });
                recorded["native_window"] = panel;
            } else {
                let png = clients.join(format!("{scene}.png"));
                let dimensions = png_dimensions(&png)?;
                validate_scene(&observed, scene, *entry, dimensions)?;
                if matches!(*scene, "121-editor-created" | "109-editor-handoff")
                    && observed["preview_bytes"] != editor_guide.len()
                {
                    return Err("the editor capture did not preview the new guide".into());
                }
                if cfg!(target_os = "macos")
                    && let Some((outer_width, zoom)) = match *scene {
                        "01-text-preview" | "159-filtered-workspace" | "63-pane-motion" => {
                            Some((1280.0, 1.0))
                        }
                        "61-compact-toolbar" => Some((900.0, 1.0)),
                        "62-zoomed-workspace" => Some((900.0, 2.0)),
                        _ => None,
                    }
                {
                    if observed["ui_zoom"].as_f64() != Some(zoom) {
                        return Err(
                            format!("the AppKit scene {scene} needs {zoom}x UI zoom").into()
                        );
                    }
                    let width = outer_width / zoom;
                    let band = validate_macos_toolbar_layout(
                        &observed["viewport"],
                        width,
                        observed["native_titlebar_inset_points"].as_f64(),
                    )?;
                    recorded["titlebar_and_toolbar_height_points"] = json!(band * zoom);
                }
                if matches!(
                    *scene,
                    "159-filtered-workspace"
                        | "61-compact-toolbar"
                        | "62-zoomed-workspace"
                        | "63-pane-motion"
                        | "63-restored-workspace"
                        | "11-entry-context-menu"
                ) {
                    let wide = read_json(&clients.join("01-text-preview.json"))?;
                    validate_workspace_transition(scene, &observed, &wide)?;
                    if matches!(*scene, "63-pane-motion" | "63-restored-workspace") {
                        let before = decode_png(&clients.join("01-text-preview.png"))?;
                        let after = decode_png(&png)?;
                        let bounds =
                            verify_restored_preview_rows(&wide, &observed, &before, &after)?;
                        recorded["verified_preview_rows_pixels"] = json!(bounds);
                        if cfg!(target_os = "linux")
                            && *scene == "63-restored-workspace"
                            && std::env::var("ARCFORGE_CAPTURE_ACCESSIBILITY").as_deref() == Ok("1")
                        {
                            recorded["workspace_accessibility"] =
                                capture_linux_archive_accessibility(root, directory, &observed)?;
                        }
                    }
                    if *scene == "63-pane-motion" {
                        if observed["pane_motion"]["initial_selection"]
                            != json!([wide["snapshot_id"], wide["selected_entry_id"]])
                        {
                            return Err("pane controls started with a different selection".into());
                        }
                        validate_pane_motion(
                            &observed["pane_motion"],
                            &wide["pane_widths_points"],
                        )?;
                    }
                }
                if cfg!(target_os = "macos") && *scene == "35-extract-options" {
                    validate_macos_extraction_form(&observed)?;
                }
                if cfg!(target_os = "macos") && *scene == "36-extract-conflicts" {
                    let options = read_json(&clients.join("35-extract-options.json"))?;
                    validate_macos_extraction_replay(&options, &observed)?;
                }
                if cfg!(windows)
                    && matches!(
                        *scene,
                        "112-extract-progress" | "127-extract-writing-progress"
                    )
                {
                    recorded["native_window"] = native_dialog::capture_windows_extraction_progress(
                        root,
                        directory,
                        scene,
                        child.0.id(),
                        &observed,
                    )?;
                }
                if cfg!(target_os = "linux")
                    && matches!(
                        *scene,
                        "112-extract-progress" | "127-extract-writing-progress"
                    )
                {
                    recorded["native_window"] = native_dialog::capture_linux_extraction_progress(
                        root,
                        directory,
                        scene,
                        child.0.id(),
                        &observed,
                    )?;
                }
                if *scene == "113-extract-progress-canceled" {
                    let before = read_json(&clients.join("112-extract-progress.json"))?;
                    validate_extraction_progress_transition(&before, &observed)?;
                    if file_sha256(&fixture)? != fixture_hash {
                        return Err(
                            "canceling the destination check changed the fixture ZIP".into()
                        );
                    }
                    recorded["fixture_and_destination_unchanged"] = json!(true);
                }
                if *scene == "120-two-operations" {
                    let before = read_json(&clients.join("127-extract-writing-progress.json"))?;
                    validate_background_extraction_transition(&before, &observed)?;
                    if file_sha256(&fixture)? != fixture_hash {
                        return Err("background extraction changed the fixture ZIP".into());
                    }
                    recorded["same_extraction_continued"] = json!(true);
                }
                if cfg!(windows) && *scene == "36-extract-conflicts" {
                    let options = captured
                        .iter()
                        .find(|status| status["scene"] == "35-extract-options")
                        .ok_or("missing Windows extraction options capture")?;
                    recorded["native_window"] = native_dialog::windows_extraction_conflict_capture(
                        &options["native_window"],
                        &observed,
                    )?
                    .clone();
                }
                let appkit_sheet = match *scene {
                    "19-filename-group-preview"
                    | "24-filename-conversion-preview"
                    | "28-filename-collision" => {
                        Some(("native_filename_review", "filename-review"))
                    }
                    "35-extract-options" => Some(("native_extraction_form", "extraction-form")),
                    "36-extract-conflicts" => {
                        Some(("native_extraction_conflicts", "extraction-conflicts"))
                    }
                    "112-extract-progress" | "127-extract-writing-progress" => {
                        Some(("native_extraction_progress", "extraction-progress"))
                    }
                    _ => None,
                };
                if cfg!(target_os = "macos")
                    && let Some((field, role)) = appkit_sheet
                {
                    let review = &observed[field];
                    let sheet = review["window_id"]
                        .as_u64()
                        .and_then(|id| u32::try_from(id).ok())
                        .filter(|id| *id != 0);
                    let parent = review["parent_window_id"]
                        .as_u64()
                        .filter(|id| *id != 0 && Some(*id) != sheet.map(u64::from));
                    if sheet.is_none()
                        || parent.is_none()
                        || parent != observed["native_window_id"].as_u64()
                    {
                        return Err(format!(
                            "the {scene} AppKit sheet was not attached to its archive"
                        )
                        .into());
                    }
                    let mut capture = if matches!(
                        role,
                        "extraction-form" | "extraction-conflicts" | "extraction-progress"
                    ) {
                        let parent = parent.and_then(|id| u32::try_from(id).ok());
                        let capture = capture_mac_window(
                            &mac_helper,
                            directory,
                            scene,
                            child.0.id(),
                            parent,
                            sheet,
                        );
                        validate_macos_extraction_capture(&capture, parent, sheet)?;
                        capture
                    } else {
                        capture_mac_window(&mac_helper, directory, scene, child.0.id(), sheet, None)
                    };
                    if capture["status"] != "captured"
                        || capture["process_id"].as_u64() != Some(u64::from(child.0.id()))
                        || (role == "filename-review"
                            && (capture["capture_presentation"] != "sheet"
                                || capture["window_id"].as_u64() != sheet.map(u64::from)))
                    {
                        return Err(format!(
                            "the actual {scene} AppKit sheet was not captured: {capture}"
                        )
                        .into());
                    }
                    capture["window_role"] = json!(role);
                    recorded["native_window"] = capture;
                }
                if cfg!(windows) && *scene == "35-extract-options" {
                    recorded["native_window"] = native_dialog::capture_windows_extraction_options(
                        root,
                        directory,
                        child.0.id(),
                        &observed,
                    )?;
                }
                if *scene == "162-extract-new-names" {
                    recorded["extracted"] =
                        storage::verify_new_names(&storage_directory, &observed)?;
                }
                if matches!(
                    *scene,
                    choices::FORMATS_SCENE
                        | choices::METADATA_SETTING_SCENE
                        | "162-extract-new-names"
                ) {
                    let mut form = if cfg!(target_os = "macos") {
                        let window = observed["form_window_id"]
                            .as_u64()
                            .and_then(|id| u32::try_from(id).ok());
                        capture_mac_window(
                            &mac_helper,
                            directory,
                            scene,
                            child.0.id(),
                            window,
                            None,
                        )
                    } else if cfg!(windows) || native_workspace::isolated_x11() {
                        choices::capture_form(root, directory, scene, child.0.id(), &observed)?
                    } else {
                        json!({"status": "unavailable", "reason": "the window needs scripts/run_linux_gui_capture.sh"})
                    };
                    if cfg!(target_os = "macos")
                        && (form["status"] != "captured"
                            || form["window_id"] != observed["form_window_id"]
                            || form["process_id"].as_u64() != Some(u64::from(child.0.id())))
                    {
                        return Err(
                            format!("the window of {scene} was not captured: {form}").into()
                        );
                    }
                    form["window_role"] = json!(if *scene == "162-extract-new-names" {
                        "activity"
                    } else {
                        "settings"
                    });
                    recorded["native_window"] = form;
                }
                if expected_theme(scene) == "dark" {
                    recorded["client_mean_luma"] =
                        json!(dark_luma(&png, &format!("the {scene} client image"))?);
                }
                if matches!(*scene, "17-filename-conflict" | "18-filename-selected") {
                    let current_hash = file_sha256(&filename_fixture)?;
                    if current_hash != filename_fixture_hash {
                        return Err(
                            "filename fixture changed between conflict and selection scenes".into(),
                        );
                    }
                    recorded["fixture_sha256"] = json!(current_hash);
                }
                if *scene == "18-filename-selected" {
                    let before = read_json(&clients.join("17-filename-conflict.json"))?;
                    validate_filename_transition(&before, &observed)?;
                    evidence["filename_selection_identity_preserved"] = json!(true);
                }
                if scene.starts_with("19-")
                    || scene.starts_with("20-")
                    || scene.starts_with("21-")
                    || scene.starts_with("22-")
                    || scene.starts_with("23-")
                    || scene.starts_with("24-")
                    || scene.starts_with("25-")
                    || scene.starts_with("27-")
                    || scene.starts_with("28-")
                {
                    if file_sha256(&workflow_fixture)? != workflow_hash
                        || file_sha256(&collision_fixture)? != collision_hash
                    {
                        return Err("native filename workflow changed an original fixture".into());
                    }
                    recorded["fixture_sha256"] = json!(if *scene == "28-filename-collision" {
                        &collision_hash
                    } else {
                        &workflow_hash
                    });
                }
                if *scene == "29-saved-in-place" {
                    evidence["saved_in_place"] =
                        verify_saved_in_place(root, directory, &fixture, &in_place_fixture)?;
                }
                if *scene == workflows::MARKDOWN_SCENE {
                    workflows::validate_markdown(&observed)?;
                }
                if *scene == workflows::DIRECT_RENAME_SCENE {
                    evidence["direct_mode_save"] =
                        workflows::verify_saved(root, directory, &fixture)?;
                }
                if *scene == "30-source-changed" {
                    if file_sha256(&in_place_fixture)? != fixture_hash {
                        return Err(
                            "the source conflict did not keep the other application's bytes".into(),
                        );
                    }
                    reject_save_staging(directory)?;
                    evidence["source_conflict"] = json!({
                        "file": IN_PLACE_FIXTURE,
                        "external_bytes_sha256": fixture_hash,
                        "kept_external_bytes": true,
                        "staged_deletions_kept": observed["pending_deletions"],
                    });
                }
                if *scene == "10-open-in-default-app" {
                    opened_copies = temporary_open_copies(&temporary)?;
                    if opened_copies.len() != 2 {
                        return Err(format!(
                            "expected two independent temporary copies, found {}",
                            opened_copies.len()
                        )
                        .into());
                    }
                    for copy in &opened_copies {
                        let file = fs::metadata(copy.join(TEMPORARY_HANDBOOK))?;
                        if !file.is_file()
                            || Some(file.len()) != observed["opened_copy_bytes"].as_u64()
                        {
                            return Err("temporary copy does not match the opened entry".into());
                        }
                    }
                    evidence["temporary_open_cleanup"]["copies_observed"] =
                        json!(opened_copies.len());
                }
                if *scene == "03-empty-window" {
                    if opened_copies.is_empty()
                        || temporary_open_copies(&temporary)? != opened_copies
                    {
                        return Err(
                            "closing the archive changed the session's temporary directories"
                                .into(),
                        );
                    }
                    for copy in &opened_copies {
                        if !copy.join(TEMPORARY_HANDBOOK).is_file() {
                            return Err("closing the archive removed an opened file".into());
                        }
                    }
                    evidence["temporary_open_cleanup"]["retained_after_archive_close"] =
                        json!(true);
                }
                recorded["client_png"] = json!(format!("client/{scene}.png"));
                recorded["client_sha256"] = json!(file_sha256(&png)?);
                // An owned sheet capture already supplied this scene's
                // native window. A second capture would overwrite the PNG
                // and replace its sheet identity with the archive window.
                if recorded["native_window"].is_null() {
                    let window_id = observed["native_window_id"]
                        .as_u64()
                        .and_then(|id| u32::try_from(id).ok());
                    recorded["native_window"] = if native_workspace::windows_scene(scene) {
                        native_workspace::capture(root, directory, scene, child.0.id(), &observed)
                    } else if native_workspace::linux_scene(scene) {
                        native_workspace::capture_linux(
                            root,
                            directory,
                            scene,
                            child.0.id(),
                            &observed,
                            &mut linux_workspace,
                        )?
                    } else {
                        capture_mac_window(
                            &mac_helper,
                            directory,
                            scene,
                            child.0.id(),
                            window_id,
                            None,
                        )
                    };
                }
                if recorded["titlebar_and_toolbar_height_points"].is_number()
                    && recorded["native_window"]["status"] != "captured"
                {
                    captured.push(recorded);
                    evidence["scenes"] = json!(captured);
                    return Err(format!(
                        "the actual AppKit window for {scene} was not captured; inspect its native-window logs"
                    )
                    .into());
                }
                if let Some(menu_scene) = native_menu::menu_scene(scene)
                    && let Some(menu) = native_menu::capture(
                        root,
                        &mac_helper,
                        directory,
                        menu_scene,
                        child.0.id(),
                        &observed,
                    )?
                {
                    recorded["native_menu"] = menu;
                }
            }
            if matches!(
                *scene,
                "47-before-add" | "48-add-review" | "49-add-cancelled"
            ) {
                let before = read_json(&clients.join("47-before-add.json"))?;
                if observed["outline_rows"] != before["outline_rows"]
                    || observed["snapshot_id"] != before["snapshot_id"]
                    || file_sha256(&fixture)? != fixture_hash
                {
                    return Err(
                        "the native Add review changed the visible outline or source ZIP".into(),
                    );
                }
                recorded["fixture_sha256"] = json!(fixture_hash);
            }
            if matches!(*scene, "50-save-review" | "51-save-review-expired") {
                let review = read_json(&clients.join("50-save-review.json"))?;
                if observed["snapshot_id"] != review["snapshot_id"]
                    || file_sha256(&fixture)? != fixture_hash
                    || file_sha256(&save_review_target)? != save_review_target_hash
                {
                    return Err(
                        "the Save review changed its source ZIP or replacement target".into(),
                    );
                }
                recorded["source_and_target_bytes_unchanged"] = json!(true);
                if *scene == "51-save-review-expired" {
                    reject_save_staging(directory)?;
                    recorded["staging_removed"] = json!(true);
                    if cfg!(windows) {
                        let review =
                            &captured.last().ok_or("missing owned Save review")?["native_window"];
                        recorded["focus_evidence"] = json!(
                            if review["owner_foreground_after_close"] == true {
                                "verified foreground archive window"
                            } else {
                                "archive window enabled while another application remained foreground"
                            }
                        );
                    }
                }
            }
            if matches!(
                *scene,
                "52-add-picker" | "53-add-picked-review" | "54-add-staged"
            ) {
                let before = read_json(&clients.join("47-before-add.json"))?;
                let original_outline: Vec<_> = observed["outline_rows"]
                    .as_array()
                    .ok_or("the native picker capture has no archive outline")?
                    .iter()
                    .filter(|row| *row != "Agenda.txt")
                    .cloned()
                    .collect();
                if json!(original_outline) != before["outline_rows"]
                    || observed["snapshot_id"] != before["snapshot_id"]
                    || file_sha256(&fixture)? != fixture_hash
                    || fs::read(directory.join("Agenda.txt"))? != AGENDA_BYTES
                {
                    return Err("the native Add picker changed the original archive, outline, or disk input".into());
                }
                recorded["archive_and_input_bytes_unchanged"] = json!(true);
            }
            if scene.contains("-new-archive-") {
                let before = read_json(&clients.join("55-new-archive-review.json"))?;
                let created = *scene == "60-new-archive-created";
                if (before["snapshot_id"] != observed["snapshot_id"]) != created
                    || (before["staged_path"] != observed["staged_path"]) != created
                    || file_sha256(&fixture)? != fixture_hash
                    || fs::read(directory.join("Agenda.txt"))? != AGENDA_BYTES
                    || fs::read(directory.join(OCCUPIED_ZIP))? != OCCUPIED_BYTES
                    || directory.join(CREATED_ZIP).try_exists()? != created
                {
                    return Err("New Archive changed an existing file or published outside the success scene".into());
                }
                recorded["prior_archive_input_and_conflict_bytes_unchanged"] = json!(true);
                if !created {
                    recorded["prior_staged_path"] = observed["staged_path"].clone();
                }
            }
            if scene.contains("-new-stream-") {
                let created = *scene == "69-new-stream-created";
                if fs::read(directory.join("Agenda.txt"))? != AGENDA_BYTES
                    || !directory.join(CREATED_ZIP).try_exists()?
                    || directory.join(CREATED_STREAM).try_exists()? != created
                {
                    return Err("the stream walkthrough changed its input or published outside the success scene".into());
                }
                recorded["input_unchanged_and_stream_published_only_on_success"] = json!(true);
            }
            // Scenes 94 and 155 review from scene 69's stream and write
            // nothing; scene 70 checks that the canceled reviews wrote
            // nothing either.
            if matches!(
                *scene,
                "94-separate-streams-review" | "155-created-links-review" | "70-rar-entry-details"
            ) {
                if fs::read(directory.join("Agenda.txt"))? != AGENDA_BYTES
                    || !directory.join(CREATED_STREAM).try_exists()?
                    || directory.join(SEPARATE_STREAM).try_exists()?
                    || directory.join(format!("{LINK_INPUT}.zip")).try_exists()?
                    || RAR_INPUT_FILES.iter().any(|(name, bytes)| {
                        fs::read(directory.join(RAR_INPUT).join(name))
                            .ok()
                            .as_deref()
                            != Some(*bytes)
                    })
                {
                    return Err(format!(
                        "{scene} changed an input or wrote a Separate Outputs file or a ZIP of {LINK_INPUT}"
                    )
                    .into());
                }
                if matches!(
                    *scene,
                    "94-separate-streams-review" | "155-created-links-review"
                ) {
                    let opened = read_json(&clients.join("69-new-stream-created.json"))?;
                    if observed["snapshot_id"] != opened["snapshot_id"] {
                        return Err(format!("{scene} no longer shows scene 69's stream").into());
                    }
                }
                recorded["inputs_unchanged_and_no_separate_output_written"] = json!(true);
            }
            // Scene 155's folder keeps its file and links, and then goes:
            // the review that planned it is canceled and reads it no more.
            if *scene == "155-created-links-review" {
                if !link_input_intact(directory)? {
                    return Err(format!("{scene} changed {LINK_INPUT} or its links").into());
                }
                fs::remove_dir_all(directory.join(LINK_INPUT))?;
                recorded["link_input_unchanged_and_removed"] = json!(true);
            }
            if matches!(
                *scene,
                "70-rar-entry-details"
                    | "71-rar-archive-info"
                    | "72-new-rar-solid"
                    | "93-new-rar-options"
                    | "73-new-rar-review"
                    | "74-encrypted-open-alert"
                    | "81-wrong-password-retry"
            ) {
                // Scenes 71 to 73 and 93 keep the archive scene 70 opened;
                // the password scenes open none.
                if matches!(
                    *scene,
                    "71-rar-archive-info"
                        | "72-new-rar-solid"
                        | "93-new-rar-options"
                        | "73-new-rar-review"
                ) {
                    let opened = read_json(&clients.join("70-rar-entry-details.json"))?;
                    if observed["snapshot_id"] != opened["snapshot_id"] {
                        return Err(
                            format!("{scene} no longer shows the RAR scene 70 opened").into()
                        );
                    }
                }
                verify_rar_inputs(directory, &locked_hash, &rar_target_hash, false)?;
                recorded["rar_fixtures_and_input_unchanged_and_no_rar_written"] = json!(true);
            }
            if matches!(
                *scene,
                "75-rar-staged-edit"
                    | "76-rar-save-review"
                    | "77-rar-save-canceled"
                    | "78-rar-saved-copy"
            ) {
                // Scenes 76 and 77 keep the edits scene 75 staged; scene 78
                // shows the saved copy in their place.
                let saved = *scene == "78-rar-saved-copy";
                if *scene != "75-rar-staged-edit" {
                    let staged = read_json(&clients.join("75-rar-staged-edit.json"))?;
                    if (observed["snapshot_id"] == staged["snapshot_id"]) == saved {
                        return Err(format!(
                            "{scene} does not show the document it should after scene 75"
                        )
                        .into());
                    }
                }
                // The review target and the source keep their bytes, and only
                // scene 78 publishes a RAR.
                verify_rar_inputs(directory, &locked_hash, &rar_target_hash, saved)?;
                recorded["rar_source_and_review_target_unchanged"] = json!(true);
                // Scene 76's stage was observed before the observer canceled.
                if *scene != "76-rar-save-review" {
                    reject_save_staging(directory)?;
                    recorded["staging_removed"] = json!(true);
                }
            }
            if *scene == "79-files-sidebar-archives" {
                // Files pinned the capture folder itself, with scene 78's
                // saved copy still open, and its rows name what the folder
                // holds. Pinning and listing change no file.
                if observed["files_place"]["label"].as_str()
                    != directory.file_name().and_then(|name| name.to_str())
                {
                    return Err("scene 79 pinned a folder other than the capture folder".into());
                }
                let saved = read_json(&clients.join("78-rar-saved-copy.json"))?;
                if observed["snapshot_id"] != saved["snapshot_id"] {
                    return Err("scene 79 does not keep scene 78's saved copy open".into());
                }
                verify_files_sidebar_rows(directory, &observed)?;
                recorded["files_rows_match_the_folder"] = json!(true);
                verify_rar_inputs(directory, &locked_hash, &rar_target_hash, true)?;
                if fs::read(directory.join(AGENDA_INPUT))? != AGENDA_BYTES {
                    return Err("scene 79 changed Agenda.txt".into());
                }
                recorded["rar_source_and_review_target_unchanged"] = json!(true);
                reject_save_staging(directory)?;
                recorded["staging_removed"] = json!(true);
            }
            if matches!(*scene, "85-volume-set-info" | "86-missing-volume-alert") {
                // Opening a set reads its volumes and writes nothing.
                verify_volume_fixtures(directory, &volume_hashes, None)?;
                recorded["volume_fixtures_unchanged_and_staging_removed"] = json!(true);
            }
            if *scene == "105-archive-search-status" {
                // The open is held while it searches; it has written
                // nothing.
                verify_program_fixture(directory, SEARCH_FIXTURE, &search_hash)?;
                recorded["search_fixture_unchanged_and_staging_removed"] = json!(true);
            }
            if *scene == "80-sfx-archive-info" {
                // The self-extracting RAR replaced scene 79's saved copy.
                // Opening and reading it change no file and leave no stage.
                let files = read_json(&clients.join("79-files-sidebar-archives.json"))?;
                if observed["snapshot_id"] == files["snapshot_id"] {
                    return Err("scene 80 still shows scene 79's saved copy".into());
                }
                verify_program_fixture(directory, SFX_FIXTURE, &sfx_hash)?;
                verify_program_fixture(directory, SEARCH_FIXTURE, &search_hash)?;
                recorded["sfx_fixture_unchanged_and_staging_removed"] = json!(true);
                verify_rar_inputs(directory, &locked_hash, &rar_target_hash, true)?;
                recorded["rar_source_and_review_target_unchanged"] = json!(true);
            }
            if matches!(*scene, "87-compressed-tar-entry" | "88-compressed-tar-info") {
                // Scene 87 opened the TAR in place of scene 85's volume
                // set, and scene 88 keeps it. Reading it changes no file.
                let (previous, same) = if *scene == "87-compressed-tar-entry" {
                    ("85-volume-set-info", false)
                } else {
                    ("87-compressed-tar-entry", true)
                };
                let before = read_json(&clients.join(format!("{previous}.json")))?;
                if (observed["snapshot_id"] == before["snapshot_id"]) != same {
                    return Err(format!(
                        "{scene} does not show the document it should after {previous}"
                    )
                    .into());
                }
                if file_sha256(&directory.join(TAR_FIXTURE))? != tar_hash {
                    return Err(format!("{scene} changed {TAR_FIXTURE}").into());
                }
                reject_save_staging(directory)?;
                recorded["tar_fixture_unchanged_and_staging_removed"] = json!(true);
            }
            if *scene == "100-macos-metadata-choice" {
                // The choice is asked in front of scene 88's TAR and
                // canceled; asking reads and writes no archive.
                let tar = read_json(&clients.join("88-compressed-tar-info.json"))?;
                if observed["snapshot_id"] != tar["snapshot_id"] {
                    return Err(format!("{scene} no longer shows scene 88's TAR").into());
                }
                if file_sha256(&directory.join(TAR_FIXTURE))? != tar_hash {
                    return Err(format!("{scene} changed {TAR_FIXTURE}").into());
                }
                reject_save_staging(directory)?;
                recorded["tar_fixture_unchanged_and_staging_removed"] = json!(true);
            }
            if matches!(
                *scene,
                "89-new-rar-recovery-record" | "90-new-rar-recovery-volumes"
            ) {
                // New Archive runs in front of scene 88's TAR, and the
                // observer cancels each step, so no RAR is written.
                let tar = read_json(&clients.join("88-compressed-tar-info.json"))?;
                if observed["snapshot_id"] != tar["snapshot_id"] {
                    return Err(format!("{scene} no longer shows scene 88's TAR").into());
                }
                if file_sha256(&directory.join(TAR_FIXTURE))? != tar_hash {
                    return Err(format!("{scene} changed {TAR_FIXTURE}").into());
                }
                verify_rar_inputs(directory, &locked_hash, &rar_target_hash, true)?;
                reject_save_staging(directory)?;
                recorded["tar_and_rar_inputs_unchanged_and_no_rar_written"] = json!(true);
            }
            if rar_recovery_scene(scene) {
                // The check writes nothing; the repair writes only its copy,
                // which is the archive before it was damaged.
                let repaired = *scene == "92-repair-result";
                verify_volume_fixtures(
                    directory,
                    &volume_hashes,
                    repaired.then_some(repair_source_hash.as_str()),
                )?;
                verify_rar_inputs(directory, &locked_hash, &rar_target_hash, true)?;
                recorded[if repaired {
                    "repaired_copy_matches_the_undamaged_archive_and_sources_unchanged"
                } else {
                    "volume_fixtures_unchanged_and_nothing_rebuilt"
                }] = json!(true);
            }
            if *scene == "118-decoded-open-status" {
                if editor_archive.try_exists()? {
                    return Err("the editor ZIP exists before the New Archive scene".into());
                }
                crate::run(
                    editor_fixture_command(root)
                        .arg("prepare")
                        .arg(directory.join(EDITOR_INPUTS))
                        .arg(EDITOR_INPUT_UTC_SECONDS.to_string())
                        .arg(&editor_guide),
                )?;
            }
            if *scene == "121-editor-created" {
                crate::run(
                    editor_fixture_command(root)
                        .arg("created")
                        .arg(&editor_archive)
                        .arg(EDITOR_INPUT_UTC_SECONDS.to_string())
                        .arg(&editor_guide),
                )?;
                evidence["editor_source"] = json!({
                    "file": EDITOR_SOURCE,
                    "input_utc_seconds": EDITOR_INPUT_UTC_SECONDS,
                    "sha256": file_sha256(&editor_archive)?,
                    "verified_independently_with": "Python zipfile",
                });
            }
            if *scene == "109-editor-handoff" {
                let created = read_json(&clients.join("121-editor-created.json"))?;
                if created["snapshot_id"] != observed["snapshot_id"]
                    || evidence["editor_source"]["sha256"] != file_sha256(&editor_archive)?
                {
                    return Err("editor handoff replaced the newly created ZIP".into());
                }
                evidence["editor_edit"] = if let Some(editor) = &editor {
                    let path = editor_copy_path(&temporary, &observed)?;
                    editor.save(directory, &path, &observed, child.0.id())?
                } else {
                    let reader =
                        cfg!(target_os = "linux").then(|| directory.join("opened-guide.txt"));
                    write_editor_save(&temporary, &observed, reader.as_deref())?;
                    json!({
                        "method": "capture-driver-write",
                        "modification_utc_seconds": EDITOR_SAVE_UTC_SECONDS,
                        "linux_handler_read_verified": reader.is_some(),
                    })
                };
            }
            if *scene == "110-editor-update" {
                let handoff = read_json(&clients.join("109-editor-handoff.json"))?;
                if handoff["snapshot_id"] != observed["snapshot_id"]
                    || evidence["editor_source"]["sha256"] != file_sha256(&editor_archive)?
                {
                    return Err("the editor alert lost the newly created archive snapshot".into());
                }
            }
            if matches!(
                *scene,
                "122-editor-add-review" | "123-editor-edits" | "124-editor-undo"
            ) {
                let handoff = read_json(&clients.join("109-editor-handoff.json"))?;
                validate_editor_staged_source(&handoff, &observed)?;
                if evidence["editor_source"]["sha256"] != file_sha256(&editor_archive)? {
                    return Err("staging changed the original editor ZIP on disk".into());
                }
            }
            if *scene == "111-editor-saved-copy" {
                let handoff = read_json(&clients.join("109-editor-handoff.json"))?;
                if handoff["snapshot_id"] == observed["snapshot_id"]
                    || evidence["editor_source"]["sha256"] != file_sha256(&editor_archive)?
                {
                    return Err("Save As did not preserve the source archive".into());
                }
                evidence["editor_saved_copy"] =
                    verify_editor_save(root, directory, &editor_archive)?;
                // Add this only now so it cannot change the earlier Files captures.
                evidence["nested_archive_fixture"] = nested::write_fixture(directory)?;
                evidence["open_choice_fixture"] = choices::write_fixture(directory)?;
                evidence["damaged_preview_fixture"] = previews::write_fixture(directory)?;
            }
            if matches!(
                *scene,
                "125-editor-extract-review" | "126-editor-extract-report"
            ) {
                let saved = read_json(&clients.join("111-editor-saved-copy.json"))?;
                if saved["snapshot_id"] != observed["snapshot_id"]
                    || evidence["editor_saved_copy"]["sha256"]
                        != file_sha256(&directory.join(EDITOR_SAVED_COPY))?
                    || evidence["editor_source"]["sha256"] != file_sha256(&editor_archive)?
                {
                    return Err("extraction lost the editor's saved ZIP or changed an input".into());
                }
            }
            if *scene == "126-editor-extract-report" {
                let edited_utc = evidence["editor_edit"]["modification_utc_seconds"]
                    .as_u64()
                    .ok_or("the editor save did not report a modification time")?;
                evidence["editor_extraction"] =
                    verify_editor_extraction(root, directory, edited_utc)?;
            }
            if *scene == "115-nested-open-progress" {
                // The copy's length is the entry's.
                let record = &evidence["nested_archive_fixture"];
                nested::validate_state(&observed, scene, record["entry_bytes"].as_u64())?;
                nested::verify_fixture(directory, record)?;
            }
            if matches!(*scene, "116-nested-archive" | "117-nested-archive-return") {
                let progress = read_json(&clients.join("115-nested-open-progress.json"))?;
                nested::validate_sequence(scene, &observed, &progress)?;
                nested::verify_fixture(directory, &evidence["nested_archive_fixture"])?;
            }
            if matches!(
                *scene,
                "130-nested-child-staged" | "131-nested-parent-saved"
            ) {
                let progress = read_json(&clients.join("115-nested-open-progress.json"))?;
                nested::validate_sequence(scene, &observed, &progress)?;
                nested::verify_fixture(directory, &evidence["nested_archive_fixture"])?;
                evidence["nested_save_back"] =
                    nested::verify_saved_copies(directory, *scene == "131-nested-parent-saved")?;
            }
            if *scene == choices::CHOICE_SCENE {
                choices::verify_fixture(directory, &evidence["open_choice_fixture"])?;
                recorded["archive_unchanged"] = json!(true);
            }
            if *scene == "104-appledouble-orphan" {
                // Add this only now so it cannot change the earlier Files captures.
                let long_tar = directory.join(LONG_TAR_FIXTURE);
                fs::write(&long_tar, long_tar_fixture()?)?;
                evidence["decoded_status_fixture"] = json!({
                    "file": LONG_TAR_FIXTURE,
                    "made_by": "the tar 0.4 crate and flate2's gzip encoder, in xtask",
                    "members": LONG_TAR_MEMBERS,
                    "member_bytes": LONG_TAR_LINES * LONG_TAR_LINE_BYTES,
                    "sha256": file_sha256(&long_tar)?,
                });
                let path = directory.join(PREPARATION_FIXTURE);
                many_entries::write_many_entries(&path, PREPARATION_ENTRIES, 0)?;
                evidence["list_preparation_fixture"] = json!({
                    "file": PREPARATION_FIXTURE,
                    "entries": PREPARATION_ENTRIES,
                    "generator": "tests/support/many_entries.rs",
                    "sha256": file_sha256(&path)?,
                });
            }
            captured.push(recorded);
            // The application advances only after the exact scene's native
            // window capture attempt has finished and its outcome is recorded.
            evidence["scenes"] = json!(captured);
            write_json(&directory.join("capture-run.json"), evidence)?;
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(clients.join(format!("{scene}.continue")))?;
            last_acknowledged = Instant::now();
        }
        if let Some(status) = child.0.try_wait()? {
            if !status.success() {
                return Err(
                    format!("native GUI exited with {status}; inspect app.stderr.log").into(),
                );
            }
            if captured.len() != SCENES.len() {
                return Err("native GUI exited before all required scenes were captured".into());
            }
            evidence["temporary_open_cleanup"]["native_exit_code"] = json!(status.code());
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let remaining = temporary_open_copies(&temporary)?;
    evidence["temporary_open_cleanup"]["remaining_after_exit"] = json!(remaining.len());
    if !remaining.is_empty() {
        return Err(format!(
            "normal ArcForge exit left {} temporary open directories",
            remaining.len()
        )
        .into());
    }
    if fs::read(marker)? != NEIGHBOR_TEMP_CONTENTS {
        return Err("normal ArcForge exit modified an unrelated temporary directory".into());
    }
    evidence["temporary_open_cleanup"]["unrelated_directory_preserved"] = json!(true);
    if file_sha256(&fixture)? != fixture_hash {
        return Err("native capture changed its source ZIP fixture".into());
    }
    evidence["fixture"]["unchanged_after_capture"] = json!(true);
    if directory.join("Workspace converted.tar").exists() {
        return Err("canceling the archive conversion review left an output archive".into());
    }
    evidence["conversion_review"]["source_unchanged_and_no_output"] = json!(true);
    if file_sha256(&cp850_fixture)? != cp850_hash {
        return Err("native capture changed its CP850 ZIP fixture".into());
    }
    evidence["cp850_fixture"]["unchanged_after_capture"] = json!(true);
    if file_sha256(&filename_fixture)? != filename_fixture_hash {
        return Err("native capture changed its filename-evidence ZIP fixture".into());
    }
    evidence["filename_fixture"]["unchanged_after_capture"] = json!(true);
    if file_sha256(&workflow_fixture)? != workflow_hash
        || file_sha256(&collision_fixture)? != collision_hash
    {
        return Err("native filename workflow changed its source ZIPs".into());
    }
    evidence["filename_workflow_fixture"]["unchanged_after_capture"] = json!(true);
    verify_rar_inputs(directory, &locked_hash, &rar_target_hash, true)?;
    evidence["rar_fixture"]["unchanged_after_capture"] = json!(true);
    evidence["encrypted_rar_fixture"]["unchanged_after_capture"] = json!(true);
    evidence["rar_save_review_target"]["unchanged_after_capture"] = json!(true);
    verify_program_fixture(directory, SFX_FIXTURE, &sfx_hash)?;
    evidence["sfx_rar_fixture"]["unchanged_after_capture"] = json!(true);
    verify_program_fixture(directory, SEARCH_FIXTURE, &search_hash)?;
    evidence["search_status_fixture"]["unchanged_after_capture"] = json!(true);
    if evidence["list_preparation_fixture"]["sha256"]
        != file_sha256(&directory.join(PREPARATION_FIXTURE))?
    {
        return Err("native capture changed the list preparation fixture".into());
    }
    evidence["list_preparation_fixture"]["unchanged_after_capture"] = json!(true);
    if evidence["decoded_status_fixture"]["sha256"]
        != file_sha256(&directory.join(LONG_TAR_FIXTURE))?
    {
        return Err(format!("the capture changed {LONG_TAR_FIXTURE}").into());
    }
    evidence["decoded_status_fixture"]["unchanged_after_capture"] = json!(true);
    nested::verify_fixture(directory, &evidence["nested_archive_fixture"])?;
    evidence["nested_archive_fixture"]["unchanged_after_capture"] = json!(true);
    choices::verify_fixture(directory, &evidence["open_choice_fixture"])?;
    evidence["open_choice_fixture"]["unchanged_after_capture"] = json!(true);
    previews::verify_fixture(directory, &evidence["damaged_preview_fixture"])?;
    evidence["damaged_preview_fixture"]["unchanged_after_capture"] = json!(true);
    verify_volume_fixtures(directory, &volume_hashes, Some(&repair_source_hash))?;
    evidence["volume_set_fixture"]["unchanged_after_capture"] = json!(true);
    evidence["recovery_set_fixture"]["unchanged_and_missing_volume_not_rebuilt"] = json!(true);
    evidence["repair_fixture"]["unchanged_and_repaired_copy_matches_source"] = json!(true);
    if file_sha256(&directory.join(TAR_FIXTURE))? != tar_hash {
        return Err(format!("the capture changed {TAR_FIXTURE}").into());
    }
    evidence["tar_fixture"]["unchanged_after_capture"] = json!(true);
    storage_fixtures.verify_after_capture(&storage_directory)?;
    storage::verify_unread_output(&storage_directory)?;
    memory::verify_unchanged(&storage_directory, &evidence["memory_fixture"])?;
    evidence["memory_fixture"]["unchanged_after_capture"] = json!(true);
    evidence["memory_fixture"]["extraction"] = memory::verify_extraction(&storage_directory, true)?;
    evidence["split_zip_and_appledouble_fixtures"]["inputs_preserved"] = json!(true);
    evidence["split_zip_and_appledouble_fixtures"]["extracted_files_verified"] = json!(true);
    verify_filename_conversion(root, directory, evidence)?;
    #[cfg(target_os = "linux")]
    verify_capture_file_handler(root, directory, &fixture, evidence)?;
    verify_saved_copy(root, directory, &fixture, evidence)?;
    verify_new_archive(
        root,
        target,
        target_directory,
        directory,
        &fixture,
        evidence,
    )?;
    verify_new_stream(root, target, target_directory, directory, evidence)?;
    verify_rar_saved_copy(root, target, target_directory, directory, evidence)?;
    #[cfg(target_os = "macos")]
    if std::env::var("ARCFORGE_VERIFY_OUTLINE_SCROLL").as_deref() == Ok("1") {
        outline_scroll::capture(root, &binary, directory, &mac_helper, evidence)?;
    }
    evidence["binary_sha256_after_capture"] = json!(bounded_sha256(&binary, MAX_PROGRAM_BYTES)?);
    if evidence["binary_sha256"] != evidence["binary_sha256_after_capture"] {
        return Err("native executable changed during capture".into());
    }
    Ok(())
}

/// The copy folders of every ArcForge session in the capture's temporary
/// folder: `copy-*` in `session-*` in the recovery root, which is
/// `arcforge-<uid>` on macOS and Linux and `arcforge-sessions` on Windows.
fn temporary_open_copies(temporary: &Path) -> Result<Vec<PathBuf>> {
    let folders = |parent: &Path, prefix: &[u8]| -> Result<Vec<PathBuf>> {
        let mut found = Vec::new();
        for entry in fs::read_dir(parent)? {
            let entry = entry?;
            if entry.file_name().as_encoded_bytes().starts_with(prefix)
                && entry.file_type()?.is_dir()
            {
                found.push(entry.path());
            }
        }
        Ok(found)
    };
    let mut copies = Vec::new();
    for root in folders(temporary, b"arcforge-")? {
        let name = root.file_name().unwrap_or_default().as_encoded_bytes();
        let user = name.strip_prefix(b"arcforge-").unwrap_or_default();
        if name != b"arcforge-sessions" && (user.is_empty() || !user.iter().all(u8::is_ascii_digit))
        {
            continue;
        }
        for session in folders(&root, b"session-")? {
            copies.extend(folders(&session, b"copy-")?);
        }
    }
    copies.sort_unstable();
    Ok(copies)
}

/// What scenes 83 and 84 leave on disk while their alert is open. Quitting
/// in scene 83 removed scene 10's unchanged copy at once, and the changed
/// one waits for the answer. In scene 84 the session the capture left holds
/// its changed copy, next to scene 83's copy, which is unchanged again.
fn verify_temporary_scene(
    temporary: &Path,
    opened: &[PathBuf],
    scene: &str,
    observed: &Value,
) -> Result<Value> {
    let copies = temporary_open_copies(temporary)?;
    let edited = |file: &Path| -> Result<bool> { Ok(fs::read(file)?.ends_with(COPY_EDIT)) };
    if scene == "83-changed-copy-question" {
        match copies.as_slice() {
            [changed] if opened.contains(changed) && edited(&changed.join(TEMPORARY_HANDBOOK))? => {
                return Ok(json!({
                    "unchanged_copy_removed_when_quitting": true,
                    "changed_copy_kept_while_asking": true,
                }));
            }
            _ => {
                return Err(format!(
                    "quitting should leave only scene 10's changed copy, found {copies:?}"
                )
                .into());
            }
        }
    }
    let session = observed["temporary_alert"]["abandoned_session"]
        .as_str()
        .ok_or("scene 84 names no ended session")?;
    let (left, kept): (Vec<_>, Vec<_>) = copies.iter().partition(|copy| {
        copy.parent()
            .and_then(Path::file_name)
            .is_some_and(|name| name == session)
    });
    match (left.as_slice(), kept.as_slice()) {
        ([left], [kept])
            if opened.contains(kept)
                && !edited(&kept.join(TEMPORARY_HANDBOOK))?
                && edited(&left.join(RECOVERED_COPY))? =>
        {
            Ok(json!({
                "abandoned_session": session,
                "abandoned_changed_copy_present": true,
                "scene_83_copy_restored_and_kept": true,
            }))
        }
        _ => Err(format!(
            "scene 84 should find the ended session's changed copy and scene 83's copy, found {copies:?}"
        )
        .into()),
    }
}

/// The architecture the captured application runs as. It is the target's,
/// which differs from xtask's own when x86_64 macOS runs under Rosetta 2.
static CAPTURE_ARCHITECTURE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

fn capture_architecture() -> &'static str {
    CAPTURE_ARCHITECTURE
        .get()
        .map_or(std::env::consts::ARCH, String::as_str)
}

fn valid_source(value: &Value, scene: &str) -> bool {
    value["schema_version"] == 2
        && value["scene"] == scene
        && value["os"] == std::env::consts::OS
        && value["architecture"] == capture_architecture()
}

/// The platform file manager's name for a new folder, which New Folder uses.
fn default_folder_name(os: &str) -> &'static str {
    match os {
        "macos" => "untitled folder",
        "windows" => "New folder",
        _ => "Untitled Folder",
    }
}

/// New Folder inside `Documents` after the staged move: the new row has its
/// name editor open with the platform's default name.
fn validate_new_folder_state(value: &Value) -> Result<()> {
    let name = default_folder_name(value["os"].as_str().unwrap_or_default());
    if value["archive_open"] == true
        && value["archive_name"] == "workspace-demo.zip"
        && value["snapshot_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
        && value["new_folder"] == format!("Documents/{name}/").as_str()
        && value["rename_editor_text"] == name
        && value["new_folders"] == 1
        && value["pending_renames"] == 1
        && value["document_dirty"] == true
        && value["workspace_error"].is_null()
    {
        Ok(())
    } else {
        Err("new-folder capture lacks the named new folder inside Documents".into())
    }
}

/// Scan for Entries on the cut-off demo archive, with the Info tab: the
/// support record names the implementation and says why saving is off.
fn validate_scanned_info_state(value: &Value) -> Result<()> {
    let reasons = value["unavailable_reasons"].as_array();
    if value["archive_open"] == true
        && value["archive_name"] == "Download.zip"
        && value["snapshot_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
        && value["provider"] == "zip-scan"
        && value["format"] == "zip-recovered"
        && value["entry_count"].as_u64().is_some_and(|count| {
            let noun = if count == 1 { "entry" } else { "entries" };
            count > 0
                && value["workspace_status"]
                    == format!("{count} {noun} recovered from local headers · Read-only · “{INCOMPLETE_FIXTURE}”")
        })
        && value["inspector_tab"] == 1
        && value["inspector_visible"] == true
        && value["implementation"] == "Native Rust, bundled"
        && reasons.is_some_and(|reasons| {
            reasons.iter().any(|reason| {
                reason
                    .as_str()
                    .is_some_and(|text| text.contains("does not support saving"))
            })
        })
        && value["document_dirty"] == false
        && value["damage_warning"] == "The archive's directory is missing or damaged."
        && value.get("workspace_error") == Some(&Value::Null)
    {
        Ok(())
    } else {
        Err(format!(
            "expected the scanned Info tab, its saving reason, the damage warning and read-only status without a scan failure: {value}"
        )
        .into())
    }
}

/// The platform file manager's name for the first copy of `README.txt`.
fn first_copy_name(os: &str) -> &'static str {
    match os {
        "macos" => "README copy.txt",
        "windows" => "README - Copy.txt",
        _ => "README (copy).txt",
    }
}

/// Copy and Paste of the moved README into `Documents`, which holds it: the
/// one staged copy takes the copy name, is selected and drawn with its
/// marker.
fn validate_copies_state(value: &Value) -> Result<()> {
    let copy = format!(
        "Documents/{}",
        first_copy_name(value["os"].as_str().unwrap_or_default())
    );
    let one = json!([copy]);
    if value["archive_open"] == true
        && value["archive_name"] == "workspace-demo.zip"
        && value["snapshot_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
        && value["staged_copies"] == one
        && value["selected_staged"] == one
        && value["marked_rows"] == one
        && value["document_dirty"] == true
        && value["workspace_error"].is_null()
    {
        Ok(())
    } else {
        Err("copy capture lacks the selected, marked copy of README.txt in Documents".into())
    }
}

/// View > Only Staged Changes after scene 37: exactly the moved README, its
/// copy, the new folder, and `Documents` above them without a marker. Each
/// changed row carries the marker of its kind.
fn validate_staged_changes_state(value: &Value) -> Result<()> {
    let os = value["os"].as_str().unwrap_or_default();
    let pair = |path: String, mark: &str| (path, mark.to_owned());
    let mut expected = vec![
        pair("Documents/".into(), ""),
        pair("Documents/README.txt".into(), "moved"),
        pair(format!("Documents/{}", first_copy_name(os)), "added"),
        pair(format!("Documents/{}/", default_folder_name(os)), "added"),
    ];
    let mut observed: Vec<(String, String)> = value["change_rows"]
        .as_array()
        .map(|rows| {
            rows.iter()
                .map(|row| {
                    pair(
                        row["path"].as_str().unwrap_or_default().to_owned(),
                        row["mark"].as_str().unwrap_or_default(),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    expected.sort();
    observed.sort();
    let moved_text = value["change_rows"].as_array().and_then(|rows| {
        rows.iter()
            .find(|row| row["path"] == "Documents/README.txt")
            .and_then(|row| row["text"].as_str())
    });
    if value["archive_open"] == true
        && value["archive_name"] == "workspace-demo.zip"
        && value["snapshot_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
        && value["showing_changes"] == true
        && observed == expected
        && moved_text == Some("Moved from the top level")
        && value["document_dirty"] == true
        && value["workspace_error"].is_null()
    {
        Ok(())
    } else {
        Err(
            "staged-changes capture does not list exactly the changed rows with their markers"
                .into(),
        )
    }
}

/// The extraction scenes extract `Documents` directly into a folder named
/// `Projects` that holds older copies of two of its files. Scene 35 shows
/// the options; scene 36 lists the two files with Keep Both chosen for one.
/// Neither scene writes into the folder.
fn validate_extraction_state(value: &Value, conflicts: bool) -> Result<()> {
    let listed = if conflicts {
        json!(["Documents/README.txt", "Documents/Release-notes.md"])
    } else {
        json!([])
    };
    let chosen = if conflicts {
        json!(["Documents/README.txt=keep-both"])
    } else {
        json!([])
    };
    if value["archive_open"] == true
        && value["archive_name"] == "workspace-demo.zip"
        && value["snapshot_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
        && value["selected_folders"] == json!(["Documents/"])
        && value["extraction_placement"] == "existing_directory"
        && value["extraction_destination"] == "Projects"
        && value["extraction_top_level"] == "Documents"
        && value["extraction_files"] == "stop"
        && value["extraction_folders"] == "merge"
        && value["extraction_state"] == if conflicts { "conflicts" } else { "editing" }
        && value["extraction_conflicts"] == listed
        && value["extraction_chosen"] == chosen
        && value["extraction_nothing_written"] == true
        && value["workspace_error"].is_null()
    {
        Ok(())
    } else if conflicts {
        Err("extract-conflicts capture lacks the two listed files with one choice".into())
    } else {
        Err("extract-options capture lacks the sheet for extracting directly into Projects".into())
    }
}

fn validate_macos_extraction_capture(
    capture: &Value,
    parent: Option<u32>,
    sheet: Option<u32>,
) -> Result<()> {
    let bounds = &capture["window_bounds"];
    let dimensions = &capture["pixel_dimensions"];
    let workspace_size = [bounds["Width"].as_u64(), bounds["Height"].as_u64()];
    let pixels = [dimensions[0].as_u64(), dimensions[1].as_u64()];
    if capture["capture_presentation"] == "workspace-with-sheet"
        && capture["capture_api"] == "/usr/sbin/screencapture -x -o -l"
        && capture["capture_region"].is_null()
        && parent.is_some_and(|id| id > 0)
        && sheet.is_some_and(|id| id > 0)
        && parent != sheet
        && capture["window_id"].as_u64() == parent.map(u64::from)
        && capture["visible_sheet_id"].as_u64() == sheet.map(u64::from)
        && capture["window_capture_id"].as_u64() == sheet.map(u64::from)
        && workspace_size
            .into_iter()
            .all(|length| length.is_some_and(|length| length > 0))
        && [1, 2].into_iter().any(|scale| {
            workspace_size.map(|size| size.and_then(|size| size.checked_mul(scale))) == pixels
        })
    {
        Ok(())
    } else {
        Err(format!("the AppKit extraction sheet and archive window were not isolated from the desktop: {capture}").into())
    }
}

fn validate_extraction_progress_state(value: &Value, canceled: bool) -> Result<()> {
    if value["archive_open"] != true
        || value["archive_name"] != "workspace-demo.zip"
        || value["snapshot_id"].as_str().is_none_or(str::is_empty)
        || value["extraction_progress_serial"]
            .as_u64()
            .is_none_or(|serial| serial == 0)
        || value["extraction_nothing_written"] != true
        || value["extraction_progress_canceled"] != canceled
        || (canceled && value["workspace_status"] != "Extraction canceled.")
    {
        return Err(
            "the destination-check capture lacks verified progress, cancellation, or clean output"
                .into(),
        );
    }
    Ok(())
}

fn validate_extraction_writing_state(value: &Value) -> Result<()> {
    if value["archive_open"] != true
        || value["archive_name"] != "workspace-demo.zip"
        || value["snapshot_id"].as_str().is_none_or(str::is_empty)
        || value["extraction_progress_serial"]
            .as_u64()
            .unwrap_or_default()
            == 0
        || value["extraction_job"].as_u64().unwrap_or_default() == 0
        || value["extraction_bytes_written"]
            .as_u64()
            .unwrap_or_default()
            == 0
        || value["extraction_nothing_written"] != false
        || value["extraction_progress_canceled"] != false
    {
        return Err("the progress capture does not show a writing extraction".into());
    }
    Ok(())
}

/// Scene 120: the extraction and the archive test run beside the window.
fn validate_operations_state(value: &Value) -> Result<()> {
    let lines: Vec<&str> = value["operations"]
        .as_array()
        .map(|lines| lines.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if value["archive_open"] != true
        || value["archive_name"] != "workspace-demo.zip"
        || value["snapshot_id"].as_str().is_none_or(str::is_empty)
        || value["operations_button"] != "2 Operations…"
        || lines.len() != 2
        || !lines
            .iter()
            .any(|line| line.starts_with("Extract “workspace-demo.zip” · Extracting "))
        || !lines.contains(&"Test “workspace-demo.zip” · Running…")
        || value["extraction_job"].as_u64().unwrap_or_default() == 0
        || value["worker_idle"] != true
        || value["archive_can_open"] != true
        || value["workspace_status"] != "Testing “workspace-demo.zip”…"
    {
        return Err(format!(
            "the operations capture does not show the extraction and the test running: {:?} {:?}",
            value["operations"], value["workspace_status"]
        )
        .into());
    }
    Ok(())
}

fn validate_background_extraction_transition(before: &Value, after: &Value) -> Result<()> {
    validate_extraction_writing_state(before)?;
    validate_operations_state(after)?;
    if before["snapshot_id"] != after["snapshot_id"]
        || before["extraction_job"] != after["extraction_job"]
    {
        return Err("the background extraction does not match the observed job and archive".into());
    }
    Ok(())
}

fn validate_extraction_progress_transition(before: &Value, after: &Value) -> Result<()> {
    validate_extraction_progress_state(before, false)?;
    validate_extraction_progress_state(after, true)?;
    if before["snapshot_id"] != after["snapshot_id"]
        || before["extraction_progress_serial"] != after["extraction_progress_serial"]
    {
        return Err("the canceled destination check was not the captured extraction stage".into());
    }
    Ok(())
}

/// The sheet's folder name field shows the name the workspace would use.
fn validate_macos_extraction_form(options: &Value) -> Result<()> {
    let shown = options["native_extraction_form"]["folder_name"].as_str();
    let expected = options["extraction_folder_name"].as_str();
    if expected.is_some_and(|name| !name.is_empty()) && shown == expected {
        Ok(())
    } else {
        Err(format!(
            "the AppKit Extract sheet shows the folder name {shown:?}, the workspace has {expected:?}"
        )
        .into())
    }
}

fn validate_macos_extraction_replay(options: &Value, conflicts: &Value) -> Result<()> {
    let replay = &conflicts["native_extraction_replay"];
    let draft = options["native_extraction_form"]["window_id"].as_u64();
    let owner = options["native_window_id"].as_u64();
    let confirmation = replay["confirmation_window_id"].as_u64();
    if draft.is_some_and(|id| id > 0)
        && owner.is_some_and(|id| id > 0)
        && draft == replay["options_window_id"].as_u64()
        && owner == conflicts["native_window_id"].as_u64()
        && options["snapshot_id"] == conflicts["snapshot_id"]
        && confirmation.is_some_and(|id| id > 0 && Some(id) != draft && Some(id) != owner)
    {
        Ok(())
    } else {
        Err(
            "extraction conflicts did not follow the captured AppKit options and confirmation"
                .into(),
        )
    }
}

/// The drag scene holds one dragged row over `Documents` with nothing staged
/// yet; the next scene shows `README.txt` staged inside `Documents`.
fn validate_move_state(value: &Value, dragging: bool) -> Result<()> {
    let common = value["archive_open"] == true
        && value["archive_name"] == "workspace-demo.zip"
        && value["snapshot_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
        && value["workspace_error"].is_null();
    // The drag rests on the collapsed Documents folder until it springs
    // open; the outline then holds the folder row and its rows.
    let mut group: Vec<&str> = value["drop_group"]
        .as_array()
        .map(|rows| rows.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    group.sort_unstable();
    let state = if dragging {
        value["dragged_rows"] == 1
            && value["drop_target"] == "Documents"
            && value["drop_target_expanded"] == true
            && group
                == [
                    "Documents/",
                    "Documents/Guide.txt",
                    "Documents/Notes/",
                    "Documents/Release-notes.md",
                ]
            && value["moved_entry"].is_null()
            && value["pending_renames"] == 0
            && value["document_dirty"] == false
    } else {
        value["dragged_rows"] == 0
            && value["drop_target"].is_null()
            && value["drop_target_expanded"] == false
            && group.is_empty()
            && value["moved_entry"] == "Documents/README.txt"
            && value["pending_renames"] == 1
            && value["document_dirty"] == true
    };
    if common && state {
        Ok(())
    } else if dragging {
        Err("move drag capture lacks one row held over the opened Documents folder".into())
    } else {
        Err("moved-entries capture lacks README.txt staged inside Documents".into())
    }
}

/// Scene 40 right-clicks a file outside the selection. macOS keeps the
/// selection and acts on the clicked row alone, as Finder does; Windows and
/// Linux select the clicked row, as Explorer and GNOME Files do.
fn validate_unselected_row_menu_state(value: &Value, os: &str) -> Result<()> {
    let clicked = value["menu_anchor_path"]
        .as_str()
        .filter(|path| !path.is_empty() && !path.ends_with('/'))
        .ok_or("the menu did not open on a file row")?;
    let selected: Vec<&str> = value["selected_paths"]
        .as_array()
        .ok_or("the scene has no selected paths")?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let valid = value["archive_open"] == true
        && value["unselected_row_context_menu"].is_object()
        && value["workspace_error"].is_null()
        && selected.len() == 1
        && if os == "macos" {
            value["menu_target_path"] == clicked && selected[0] != clicked
        } else {
            value["menu_target_path"].is_null() && selected[0] == clicked
        };
    if !valid {
        return Err(format!(
            "the menu for an unselected row on {os} has selection {selected:?}, target {}, clicked {clicked}",
            value["menu_target_path"]
        )
        .into());
    }
    Ok(())
}

fn validate_macos_toolbar_layout(
    viewport: &Value,
    width: f64,
    full_size_inset: Option<f64>,
) -> Result<f64> {
    // Both rectangles are expressed in screen points, from the top left.
    let [inner_x, inner_y, inner_width, inner_height]: [f64; 4] =
        serde_json::from_value(viewport["inner_rect_points"].clone())?;
    let [outer_x, outer_y, outer_width, outer_height]: [f64; 4] =
        serde_json::from_value(viewport["outer_rect_points"].clone())?;
    let standard_inset = inner_y - outer_y;
    let full_size = (inner_x - outer_x).abs() < 1.0
        && (inner_y - outer_y).abs() < 1.0
        && (inner_width - outer_width).abs() < 1.0
        && (inner_height - outer_height).abs() < 1.0;
    let toolbar_height = if full_size {
        full_size_inset.filter(|inset| *inset >= 1.0)
    } else {
        (standard_inset >= 1.0).then_some(standard_inset)
    };
    if viewport["focused"] != true
        || (inner_width - width).abs() >= 1.0
        || (outer_width - width).abs() >= 1.0
        || (inner_x - outer_x).abs() >= 1.0
        || (inner_y + inner_height - (outer_y + outer_height)).abs() >= 1.0
        || toolbar_height.is_none()
    {
        return Err(format!(
            "expected an active {width}-point AppKit window with measured full-size titlebar underlap, got viewport={viewport}, inset={full_size_inset:?}"
        )
        .into());
    }
    Ok(toolbar_height.expect("checked above"))
}

fn validate_zoomed_archive_layout(panes: &Value, width: f64) -> Result<()> {
    let [favorites, archive, inspector]: [f64; 3] = serde_json::from_value(panes.clone())?;
    if favorites > 0.0
        && inspector > 0.0
        && archive >= 279.0
        && (favorites + archive + inspector - width).abs() < 1.0
    {
        Ok(())
    } else {
        Err(format!(
            "the zoomed archive needs a usable central pane between two side panes, got {panes}"
        )
        .into())
    }
}

fn validate_workspace_transition(scene: &str, observed: &Value, wide: &Value) -> Result<()> {
    for key in [
        "process_id",
        "native_window_id",
        "snapshot_id",
        "selected_entry_id",
    ] {
        if observed[key] != wide[key] {
            return Err(format!("{scene} changed the workspace's {key}").into());
        }
    }
    let size = |image: &Value| -> Result<[f64; 2]> {
        let [_, _, width, height]: [f64; 4] =
            serde_json::from_value(image["viewport"]["inner_rect_points"].clone())?;
        Ok([width, height])
    };
    let [width, height] = size(observed)?;
    let [wide_width, wide_height] = size(wide)?;
    let zoom = if scene == "62-zoomed-workspace" {
        2.0
    } else {
        1.0
    };
    let compact = matches!(scene, "61-compact-toolbar" | "62-zoomed-workspace");
    let expected_width = if compact { 900.0 } else { wide_width };
    if observed["ui_zoom"].as_f64() != Some(zoom)
        || (width * zoom - expected_width).abs() >= 1.0
        || (height * zoom - wide_height).abs() >= 1.0
        || (!compact && observed["pane_widths_points"] != wide["pane_widths_points"])
    {
        return Err(format!("{scene} did not reach the expected workspace size and zoom").into());
    }
    if zoom == 2.0 {
        validate_zoomed_archive_layout(&observed["pane_widths_points"], width)?;
    }
    Ok(())
}

fn capture_linux_archive_accessibility(
    root: &Path,
    directory: &Path,
    observed: &Value,
) -> Result<Value> {
    if std::env::var("ARCFORGE_CAPTURE_ISOLATED_X11").as_deref() != Ok("1") {
        return Err("the archive accessibility observer needs the isolated X11 session".into());
    }
    let pid = observed["process_id"]
        .as_u64()
        .ok_or("the restored workspace names no process")?;
    let title = observed["window_title"]
        .as_str()
        .ok_or("the restored workspace names no window")?;
    let mut command = Command::new("/usr/bin/python3");
    command
        .arg("-B")
        .arg(root.join("scripts/linux_accessibility_audit.py"))
        .arg(pid.to_string())
        .arg(title);
    let stem = "63-restored-workspace-at-spi";
    logged_command(&mut command, directory, stem, Duration::from_secs(15))?;
    let report = read_json(&directory.join(format!("{stem}.stdout.log")))?;
    validate_linux_archive_accessibility(&report, observed)?;
    Ok(report)
}

fn validate_linux_archive_accessibility(report: &Value, observed: &Value) -> Result<()> {
    let list = report["lists"]
        .as_array()
        .and_then(|lists| match lists.as_slice() {
            [list] => Some(list),
            _ => None,
        });
    let row = report["selected_rows"]
        .as_array()
        .and_then(|rows| match rows.as_slice() {
            [row] => Some(row),
            _ => None,
        });
    let selected = observed["selected_entry_name"]
        .as_str()
        .and_then(|path| path.rsplit('/').next())
        .ok_or("the restored workspace names no selected entry")?;
    let has = |value: &Value, field: &str, expected: &str| {
        value[field]
            .as_array()
            .is_some_and(|items| items.iter().any(|item| item.as_str() == Some(expected)))
    };
    if report["observer"] == "AT-SPI2"
        && report["process_id"].is_u64()
        && report["process_id"] == observed["process_id"]
        && report["window_title"].is_string()
        && report["window_title"] == observed["window_title"]
        && list
            .is_some_and(|list| list["role"] == "tree table" && list["name"] == "Archive contents")
        && row.is_some_and(|row| {
            row["role"] == "table row"
                && row["name"] == selected
                && has(row, "ancestors", "tree table:Archive contents")
                && has(row, "states", "selected")
                && has(row, "states", "focusable")
        })
    {
        Ok(())
    } else {
        Err("AT-SPI2 did not expose the restored window's unique selected, focusable archive row; inspect 63-restored-workspace-at-spi.stdout.log".into())
    }
}

/// Compare the same visible rows at the same scale before and after restoring
/// the workspace. Require identical pixels in the fixture's rendered row
/// bounds, without relying on the asynchronous icons farther down the list.
fn verify_restored_preview_rows(
    wide: &Value,
    restored: &Value,
    before: &Raster,
    after: &Raster,
) -> Result<[usize; 4]> {
    let bounds = &wide["preview_rows_points"];
    let scale = &wide["pixels_per_point"];
    if bounds != &restored["preview_rows_points"]
        || scale != &restored["pixels_per_point"]
        || [before.width, before.height] != [after.width, after.height]
    {
        return Err("restoring the workspace moved or rescaled the visible preview rows".into());
    }
    let [left, top, right, bottom]: [f64; 4] = serde_json::from_value(bounds.clone())?;
    let scale = scale
        .as_f64()
        .filter(|scale| *scale > 0.0)
        .ok_or("missing preview row scale")?;
    let [left, top, right, bottom] = [
        (left * scale).ceil(),
        (top * scale).ceil(),
        (right * scale).floor(),
        (bottom * scale).floor(),
    ];
    if left < 0.0
        || top < 0.0
        || right > before.width as f64
        || bottom > before.height as f64
        || right <= left
        || bottom <= top
    {
        return Err("preview row bounds lie outside the client image or have no pixels".into());
    }
    let bounds = [left, top, right, bottom].map(|point| point as usize);
    let [left, top, right, bottom] = bounds;
    for y in top..bottom {
        let first = (y * before.width + left) * 4;
        let last = (y * before.width + right) * 4;
        if before.rgba[first..last] != after.rgba[first..last] {
            return Err(format!(
                "the visible preview rows changed after restoring the workspace at image row {y}"
            )
            .into());
        }
    }
    Ok(bounds)
}

const PANE_MOTION_INPUTS: [&str; 8] = [
    "appkit-toolbar-sidebar",
    "appkit-toolbar-sidebar",
    "appkit-toolbar-sidebar",
    "appkit-toolbar-sidebar",
    "appkit-view-menu-favorites",
    "appkit-command-b",
    "appkit-toolbar-inspector",
    "appkit-toolbar-inspector",
];

fn validate_pane_motion(report: &Value, baseline: &Value) -> Result<()> {
    let frames = report["frames"]
        .as_array()
        .ok_or("the AppKit pane report has no rendered frames")?;
    let reduced = report["reduce_motion"]
        .as_bool()
        .ok_or("the pane report is missing the motion preference")?;
    let endpoints = frames
        .first()
        .zip(frames.last())
        .is_some_and(|(first, last)| {
            first["stage"] == "open"
                && last["stage"] == "restored"
                && first["widths_points"] == *baseline
                && last["widths_points"] == *baseline
                && first["fractions"] == json!([1.0, 1.0])
                && last["fractions"] == json!([1.0, 1.0])
        });
    if report["inputs"] != json!(PANE_MOTION_INPUTS) || !endpoints {
        return Err(
            "the capture did not exercise the attached pane controls and restore both widths"
                .into(),
        );
    }
    for (stage, pane, end) in [
        ("favorites-closing", 0, Some(0.0)),
        ("favorites-opening", 0, Some(1.0)),
        ("favorites-closing-again", 0, Some(0.0)),
        ("favorites-opening-again", 0, Some(1.0)),
        ("favorites-reversing-close", 0, None),
        ("favorites-reversing-open", 0, Some(1.0)),
        ("inspector-closing", 1, Some(0.0)),
        ("inspector-opening", 1, Some(1.0)),
    ] {
        let samples = || frames.iter().filter(|frame| frame["stage"] == stage);
        let moving = samples().any(|frame| {
            frame["fractions"][pane]
                .as_f64()
                .is_some_and(|value| value > 0.0 && value < 1.0)
        });
        if moving == reduced {
            return Err(format!(
                "the rendered {stage} frames do not match Reduce Motion={reduced}"
            )
            .into());
        }
        let actual_end = samples()
            .next_back()
            .and_then(|frame| frame["fractions"][pane].as_f64());
        if actual_end.is_none() || end.is_some_and(|end| actual_end != Some(end)) {
            return Err(
                format!("the {stage} transition did not reach its expected endpoint").into(),
            );
        }
        if !reduced && !stage.starts_with("favorites-reversing") {
            let intermediate = samples()
                .filter(|frame| {
                    frame["fractions"][pane]
                        .as_f64()
                        .is_some_and(|value| value > 0.0 && value < 1.0)
                })
                .count();
            let times: Option<Vec<_>> = samples()
                .map(|frame| frame["time_seconds"].as_f64())
                .collect();
            let Some(times) = times else {
                return Err(format!("the rendered {stage} frames have no timestamps").into());
            };
            let duration = times
                .first()
                .zip(times.last())
                .map(|(first, last)| last - first)
                .unwrap_or_default();
            let monotonic = times.windows(2).all(|pair| pair[0] <= pair[1]);
            if intermediate < 8 || !(0.18..=0.40).contains(&duration) || !monotonic {
                return Err(format!(
                    "the rendered {stage} motion was not a smooth AppKit-length transition: \
                     {intermediate} intermediate frames over {duration:.3} seconds"
                )
                .into());
            }
        }
    }
    Ok(())
}

fn expected_capture_renderer() -> &'static str {
    if cfg!(target_os = "macos") {
        "eframe Metal"
    } else {
        "eframe Glow"
    }
}

fn validate_scene(
    value: &Value,
    scene: &str,
    entry: Option<&str>,
    dimensions: [u32; 2],
) -> Result<()> {
    if !valid_source(value, scene)
        || value["theme"] != expected_theme(scene)
        || value["capture_kind"] != "native-client-area"
        || value["native_window_chrome"] != false
        || value["renderer"] != expected_capture_renderer()
        || value["rendered_frames_after_ready"] != 2
        || value["pixel_dimensions"] != json!(dimensions)
        || !value["pixels_per_point"]
            .as_f64()
            .is_some_and(|scale| scale.is_finite() && scale > 0.0)
    {
        return Err(format!("invalid native scene provenance for {scene}").into());
    }
    if cfg!(target_os = "macos")
        && (value["native_shell_attached"] != true
            || value["native_window_id"]
                .as_u64()
                .is_none_or(|id| id == 0 || id > u64::from(u32::MAX)))
    {
        return Err("macOS capture did not use the required AppKit shell".into());
    }
    if let Some(entry) = entry {
        if value["archive_open"] != true
            || value["selected_entry_name"] != entry
            || value["preview_crc32_verified"] != true
            || value["snapshot_id"].as_str().is_none_or(str::is_empty)
            || value["metadata_revision"].as_str().is_none_or(|revision| {
                revision.len() != 64
                    || !revision
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            })
        {
            return Err(format!("invalid archive preview provenance for {scene}").into());
        }
    } else if scene == "00-fresh-start" {
        validate_fresh_start(value)?;
    } else if matches!(scene, "17-filename-conflict" | "18-filename-selected") {
        validate_filename_state(value, scene)?;
    } else if scene.contains("filename-") && scene != "16-cp850-fallback" {
        validate_filename_workflow(value, scene)?;
    } else if matches!(scene, "12-rename-editor" | "13-staged-rename") {
        let staged = scene == "13-staged-rename";
        let name = if staged {
            "Documents/Handbook.txt"
        } else {
            "Documents/Guide.txt"
        };
        if value["archive_open"] != true
            || value["snapshot_id"].as_str().is_none_or(str::is_empty)
            || value["selected_entry_id"].as_u64().is_none()
            || value["selected_entry_name"] != name
            || value["pending_renames"] != u8::from(staged)
            || value["rename_editor_text"] != json!(if staged { None } else { Some("Guide.txt") })
        {
            return Err("rename capture lacks the intended focused editor or staged name".into());
        }
    } else if matches!(
        scene,
        "05-staged-delete" | "06-discard-prompt" | "08-save-collision" | "09-saved-copy"
    ) {
        validate_edit_state(value, scene)?;
    } else if matches!(scene, "29-saved-in-place" | "30-source-changed") {
        validate_in_place_state(value, scene)?;
    } else if scene == workflows::DIRECT_RENAME_SCENE {
        workflows::validate_direct_mode(value, true)?;
    } else if scene == workflows::COLLECT_SCENE {
        workflows::validate_collect(value, false)?;
    } else if scene == "31-archive-comment" {
        if value["archive_open"] != true
            || value["archive_name"] != "workspace-demo.zip"
            || value["snapshot_id"].as_str().is_none_or(str::is_empty)
            || value["comment_draft"].as_str().is_none_or(str::is_empty)
            || value["comment_editor_enabled"] != true
            || value["selection_count"] != 0
            || value["document_dirty"] != false
            || !value["workspace_error"].is_null()
        {
            return Err("comment capture lacks the editable draft in the archive inspector".into());
        }
    } else if matches!(scene, "32-move-drag" | "33-moved-entries") {
        validate_move_state(value, scene == "32-move-drag")?;
    } else if scene == "34-new-folder" {
        validate_new_folder_state(value)?;
    } else if matches!(scene, "35-extract-options" | "36-extract-conflicts") {
        validate_extraction_state(value, scene == "36-extract-conflicts")?;
    } else if matches!(
        scene,
        "112-extract-progress" | "113-extract-progress-canceled"
    ) {
        validate_extraction_progress_state(value, scene == "113-extract-progress-canceled")?;
    } else if scene == "127-extract-writing-progress" {
        validate_extraction_writing_state(value)?;
    } else if scene == "120-two-operations" {
        validate_operations_state(value)?;
    } else if scene == "37-staged-copies" {
        validate_copies_state(value)?;
    } else if matches!(scene, "128-memory-opened" | "129-memory-test-completed") {
        memory::validate_result(value, scene == "129-memory-test-completed")?;
    } else if scene == "65-scanned-archive-info" {
        validate_scanned_info_state(value)?;
    } else if scene == "38-staged-changes" {
        validate_staged_changes_state(value)?;
    } else if scene == "41-dark-staged-changes" {
        validate_staged_changes_state(value)?;
        if value["selected_path"] != "Documents/README.txt"
            || value["preview_shown"] != true
            || value["discard_prompt"] != false
        {
            return Err("the dark staged-changes capture does not preview the moved README".into());
        }
    } else if scene == "40-unselected-row-menu" {
        validate_unselected_row_menu_state(value, std::env::consts::OS)?;
    } else if scene == "43-dark-row-menu" {
        // The moved README, selected in scene 41, is right-clicked; the
        // menu acts on the selection. native_menu checks the menu itself.
        if value["archive_open"] != true
            || value["dark_row_context_menu"].is_null()
            || value["selected_paths"] != json!(["Documents/README.txt"])
            || value["menu_anchor_path"] != "Documents/README.txt"
            || !value["menu_target_path"].is_null()
            || !value["workspace_error"].is_null()
        {
            return Err("the dark row menu did not open on the selected README".into());
        }
    } else if scene == "39-background-context-menu" {
        // A right-click on the empty part of the list clears the selection;
        // native_menu checks the menu itself.
        if value["archive_open"] != true
            || value["selection_count"] != 0
            || value["background_context_menu"].is_null()
            || !value["workspace_error"].is_null()
        {
            return Err("the empty-area menu did not open on a cleared selection".into());
        }
    } else if scene == "15-listing-exported" {
        validate_listing_state(value, true)?;
    } else if scene == "44-open-with-submenu" {
        validate_open_with_state(value)?;
    } else if matches!(scene, "47-before-add" | "49-add-cancelled") {
        validate_add_state(value, scene)?;
    } else if scene == "51-save-review-expired" {
        validate_save_review(value, true)?;
    } else if scene == "54-add-staged" {
        validate_add_state(value, scene)?;
    } else if matches!(scene, "123-editor-edits" | "124-editor-undo") {
        validate_editor_edits(value, scene)?;
    } else if scene == "60-new-archive-created" {
        validate_new_archive_state(value, scene)?;
    } else if scene == "69-new-stream-created" {
        validate_new_stream_state(value, scene)?;
    } else if matches!(scene, "70-rar-entry-details" | "71-rar-archive-info") {
        validate_rar_state(value, scene)?;
    } else if matches!(
        scene,
        "75-rar-staged-edit" | "77-rar-save-canceled" | "78-rar-saved-copy"
    ) {
        validate_rar_edit_state(value, scene)?;
    } else if scene == "79-files-sidebar-archives" {
        validate_files_sidebar_state(value)?;
    } else if scene == "80-sfx-archive-info" {
        validate_sfx_info_state(value)?;
    } else if scene == "105-archive-search-status" {
        validate_search_status_state(value)?;
    } else if scene == "118-decoded-open-status" {
        validate_decoded_status_state(value)?;
    } else if scene == "106-list-preparation" {
        validate_list_preparation_state(value)?;
    } else if nested::SCENES.contains(&scene) {
        nested::validate_state(value, scene, None)?;
    } else if scene == choices::FORMATS_SCENE {
        choices::validate_formats(value)?;
    } else if scene == choices::METADATA_SETTING_SCENE {
        choices::validate_metadata_setting(value)?;
    } else if matches!(scene, previews::PICTURE_SCENE | previews::PDF_SCENE) {
        previews::validate(value, scene)?;
    } else if scene == "85-volume-set-info" {
        validate_volume_set_info_state(value)?;
    } else if matches!(
        scene,
        "132-compound-stream"
            | "133-installer-file"
            | "134-installer-media"
            | "135-resource-bitmap"
            | "136-nsis-file"
            | "137-inno-file"
            | "138-apple-archive-file"
            | "139-apple-package-file"
            | "140-uefi-section"
            | "141-hex-address-range"
            | "142-gpt-partition"
            | "143-qcow-inside"
            | "144-dmg-inside"
            | "145-exfat-file"
            | "146-ntfs-file"
            | "147-ext4-file"
            | "148-squash-file"
            | "149-cram-file"
            | "150-wim-image"
            | "160-apfs-snapshots"
            | "161-mac-binhex"
    ) {
        storage::validate_compound(value, scene)?;
    } else if scene == "162-extract-new-names" {
        storage::validate_new_names(value, std::env::consts::OS)?;
    } else if scene == "95-split-zip-info" {
        storage::validate_split_zip_info(value)?;
    } else if matches!(
        scene,
        "101-macos-metadata-item"
            | "102-macos-metadata-narrow-dark"
            | "103-appledouble-file"
            | "104-appledouble-orphan"
    ) {
        storage::validate_metadata_view(value, scene)?;
    } else if matches!(scene, "87-compressed-tar-entry" | "88-compressed-tar-info") {
        validate_tar_state(value, scene)?;
    } else if scene != "03-empty-window"
        || value["archive_open"] != false
        || value["native_picker_pending"] != false
        || !value["snapshot_id"].is_null()
        || !value["selected_entry_name"].is_null()
    {
        return Err("empty scene retained archive, selection, or picker state".into());
    }
    if scene == "159-filtered-workspace"
        && (value["archive_query"] != "guide"
            || value["visible_files"] != json!(["Documents/Guide.txt"])
            || value["preview_bytes"].as_u64().is_none_or(|size| size == 0))
    {
        return Err("archive search did not leave only Guide.txt and its preview".into());
    }
    if scene == "02-image-preview" && value["preview_image_size"] != json!([960, 640]) {
        return Err("image scene did not show the fixture's decoded 960×640 PNG".into());
    }
    if scene == "11-entry-context-menu" && value["entry_context_menu_open"] != true {
        return Err("the selected archive row's context menu did not open".into());
    }
    if scene == "16-cp850-fallback"
        && (value["selected_entry_id"] != 0
            || value["raw_name_hex"] != "539b72656e2e747874"
            || value["filename_encoding"] != "cp850"
            || value["filename_encoding_label"]
                .as_str()
                .is_none_or(str::is_empty)
            || value["preview_bytes"] != b"Legacy filename fixture.\n".len())
    {
        return Err(
            "the CP850 capture lacks the chosen encoding, original bytes or verified payload"
                .into(),
        );
    }
    if matches!(scene, "10-open-in-default-app" | "109-editor-handoff")
        && (value["system_open_succeeded"] != true
            || !value["opened_copy_bytes"]
                .as_u64()
                .is_some_and(|bytes| bytes > 0)
            || value["opened_copy_bytes"] != value["preview_bytes"])
    {
        return Err("file-open scene lacks a verified copy and a successful system handoff".into());
    }
    Ok(())
}

/// Scene 00: a new process shows Files, the drop target and both startup
/// actions, enabled, before any archive was opened in it.
fn validate_fresh_start(value: &Value) -> Result<()> {
    let fresh = &value["fresh_start"];
    let presentation = if cfg!(target_os = "macos") {
        "appkit"
    } else {
        "drawn"
    };
    if value["archive_open"] != false
        || value["native_picker_pending"] != false
        || !value["snapshot_id"].is_null()
        || !value["selected_entry_name"].is_null()
        || value["inspector_visible"] != true
        || fresh["recent_archives"] != 0
        || fresh["startup_actions_enabled"] != true
        || fresh["startup_actions"] != presentation
        || fresh["native_startup_actions_in_view"] != if cfg!(target_os = "macos") { 2 } else { 0 }
        || fresh["files_places"]
            .as_u64()
            .is_none_or(|places| places == 0)
    {
        return Err(format!("the fresh start is not an empty, ready window: {fresh}").into());
    }
    Ok(())
}

/// Scene 44: the drawn Open With submenu the keyboard opened from scene 11's
/// menu, filled with what the desktop lists for Guide.txt, never with
/// invented applications.
fn validate_open_with_state(value: &Value) -> Result<()> {
    const OTHER: &str = "Other Application…";
    const NONE_FOUND: &str = "No Applications Found";
    let submenu = &value["open_with_submenu"];
    let items: Vec<&str> = submenu["items"]
        .as_array()
        .map(|items| items.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let applications = submenu["applications"].as_u64().unwrap_or(u64::MAX);
    let listed = items
        .iter()
        .filter(|item| !matches!(**item, "-" | OTHER | NONE_FOUND))
        .count() as u64;
    let shape = match submenu["listing"].as_str() {
        // Each application once, then the chooser where the desktop has
        // one, or the dimmed line when there is nothing to choose.
        Some("found") => {
            listed == applications
                && (items.last() == Some(&OTHER) || (applications == 0 && items == [NONE_FOUND]))
        }
        // The reason, dimmed, and the chooser where there is one.
        Some("unavailable") => applications == 0 && listed == 1,
        _ => false,
    };
    let first_enabled = if applications > 0 {
        items.first().copied()
    } else {
        items.iter().copied().find(|item| *item == OTHER)
    };
    if value["archive_open"] != true
        || !value["workspace_error"].is_null()
        || submenu["presentation"] != "drawn"
        || submenu["title"] != "Open With"
        || items.is_empty()
        || items.first() == Some(&"-")
        || items.last() == Some(&"-")
        || items.windows(2).any(|pair| pair == ["-", "-"])
        || items.iter().any(|item| item.starts_with("Looking"))
        || !shape
        || submenu["focused"].as_str() != first_enabled
    {
        return Err(format!(
            "the Open With submenu is not the desktop's list with the keyboard on its first line: {submenu}"
        )
        .into());
    }
    Ok(())
}

fn validate_filename_state(value: &Value, scene: &str) -> Result<()> {
    let selected = scene == "18-filename-selected";
    if value["archive_open"] != true
        || value["snapshot_id"].as_str().is_none_or(str::is_empty)
        || value["metadata_revision"].as_str().is_none_or(|revision| {
            revision.len() != 64
                || !revision
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        })
        || value["selected_entry_id"] != 0
        || value["selected_entry_name"]
            .as_str()
            .is_none_or(str::is_empty)
        || value["filename_state"] != if selected { "resolved" } else { "conflict" }
        || !value["filename_candidate_count"]
            .as_u64()
            .is_some_and(|count| (2..=64).contains(&count))
        || value["filename_selected_candidate"]
            != json!(if selected {
                Some("local-unicode:0")
            } else {
                None
            })
        || value["filename_control_visible"] != true
        || value["pending_renames"] != 0
        || value["pending_deletions"] != 0
        || (selected && value["selected_entry_name"] != "Local name.txt")
    {
        return Err(
            "filename capture lacks the expected original evidence and explicit selection".into(),
        );
    }
    Ok(())
}

fn validate_filename_transition(before: &Value, after: &Value) -> Result<()> {
    for field in ["snapshot_id", "metadata_revision", "selected_entry_id"] {
        if before[field].is_null() || before[field] != after[field] {
            return Err(format!("filename selection changed the captured {field}").into());
        }
    }
    Ok(())
}

fn validate_filename_workflow(value: &Value, scene: &str) -> Result<()> {
    if value["archive_open"] != true
        || value["snapshot_id"].as_str().is_none_or(str::is_empty)
        || value["metadata_revision"].as_str().is_none_or(|revision| {
            revision.len() != 64 || !revision.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
    {
        return Err("filename workflow lacks verified snapshot provenance".into());
    }
    let collision = scene == "28-filename-collision";
    let paths = value["filename_paths"]
        .as_array()
        .ok_or("filename workflow lacks observed entry paths")?;
    if paths.len() != if collision { 2 } else { 4 }
        || paths
            .iter()
            .enumerate()
            .any(|(id, row)| row[0].as_u64() != Some(id as u64))
    {
        return Err("filename workflow changed entry identities".into());
    }
    if collision {
        if value["filename_review_open"] != true
            || value["filename_can_apply"] != false
            || value["filename_can_place"] != false
            || value["filename_collision_count"]
                .as_u64()
                .is_none_or(|count| count == 0)
            || value["document_dirty"] != false
        {
            return Err("filename collision review did not block the concrete paths".into());
        }
        return Ok(());
    }
    let staged = matches!(
        scene,
        "25-filename-conversion-staged" | "26-filename-conversion-save-panel"
    );
    let saved = scene == "27-filename-conversion-saved";
    let provisional = matches!(
        scene,
        "19-filename-group-preview" | "20-filename-cancelled" | "22-filename-reset"
    );
    let review = matches!(
        scene,
        "19-filename-group-preview" | "24-filename-conversion-preview"
    );
    let remembered = matches!(
        scene,
        "21-filename-remembered"
            | "23-filename-restored"
            | "24-filename-conversion-preview"
            | "25-filename-conversion-staged"
            | "26-filename-conversion-save-panel"
    );
    if !matches!(
        scene,
        "19-filename-group-preview"
            | "20-filename-cancelled"
            | "21-filename-remembered"
            | "22-filename-reset"
            | "23-filename-restored"
            | "24-filename-conversion-preview"
            | "25-filename-conversion-staged"
            | "26-filename-conversion-save-panel"
            | "27-filename-conversion-saved"
    ) || value["document_dirty"] != staged
        || value["pending_conversions"] != u8::from(staged)
        || value["filename_review_open"] != review
        || value["filename_remembered"] != remembered
        || paths[0][1]
            != if provisional {
                "Group/S¢ren.txt"
            } else {
                "Group/Søren.txt"
            }
        || paths[0][2]
            != if provisional {
                "provisional"
            } else {
                "resolved"
            }
        || paths[1][1] != "Group/café.txt"
        || paths[1][2] != "resolved"
        || paths[2][1] != "Other/S¢ren.txt"
        || paths[2][2] != "provisional"
        || paths[2][3] != "4f746865722f539b72656e2e747874"
        || paths[2][4] != 0
        || paths[3][1] != "plain.txt"
    {
        return Err(format!("filename workflow lost scope, dirty state, remembered state or raw-preserved entries in {scene}").into());
    }
    if review
        && (value["filename_proposed_paths"]
            .as_array()
            .is_none_or(|rows| rows.len() != 2)
            || value["filename_proposed_paths"][0][0] != 0
            || value["filename_proposed_paths"][0][2] != "Group/Søren.txt"
            || value["filename_proposed_paths"][1][0] != 1
            || value["filename_proposed_paths"][1][2] != "Group/café.txt"
            || value["filename_can_apply"] != true
            || value["filename_can_place"] != true)
    {
        return Err("filename group preview does not contain complete intended paths".into());
    }
    if scene == "20-filename-cancelled" && value["filename_selected_folders"] != json!(["Group/"]) {
        return Err("keyboard Cancel changed the selected group".into());
    }
    if scene == "25-filename-conversion-staged"
        && (value["conversion_undo_redo_verified"] != true
            || value["filename_selected_folders"] != json!(["Group/"])
            || value["filename_selected_ids"] != json!([]))
    {
        return Err(
            "conversion capture lacks observed keyboard Undo/Redo and the selected group".into(),
        );
    }
    if saved
        && (paths[0][4].as_u64().is_none_or(|flags| flags & 0x0800 == 0)
            || paths[0][3] != "47726f75702f53c3b872656e2e747874")
    {
        return Err("saved UTF-8 entry lacks its intended UTF-8 bytes and EFS flag".into());
    }
    if scene == "26-filename-conversion-save-panel"
        && (value["native_picker_pending"] != true || value["native_picker_title"] != "Save ZIP As")
    {
        return Err("conversion has no pending native Save As picker".into());
    }
    Ok(())
}

fn verify_filename_conversion(root: &Path, directory: &Path, evidence: &mut Value) -> Result<()> {
    let clients = directory.join("client");
    let first = read_json(&clients.join("19-filename-group-preview.json"))?;
    for scene in [
        "20-filename-cancelled",
        "21-filename-remembered",
        "22-filename-reset",
    ] {
        let observed = read_json(&clients.join(format!("{scene}.json")))?;
        for field in ["snapshot_id", "metadata_revision"] {
            if first[field] != observed[field] {
                return Err(format!("filename review changed its {field} at {scene}").into());
            }
        }
    }
    let restored = read_json(&clients.join("23-filename-restored.json"))?;
    if restored["metadata_revision"] != first["metadata_revision"] {
        return Err("remembered reopen did not match verified source metadata".into());
    }
    for scene in [
        "24-filename-conversion-preview",
        "25-filename-conversion-staged",
        "26-filename-conversion-save-panel",
    ] {
        let observed = read_json(&clients.join(format!("{scene}.json")))?;
        for field in ["snapshot_id", "metadata_revision"] {
            if restored[field] != observed[field] {
                return Err(format!("conversion changed the source {field} before Save As").into());
            }
        }
    }
    let saved = directory.join("filename-workflow-utf8.zip");
    let mut verify = Command::new(if cfg!(windows) { "python" } else { "python3" });
    verify.current_dir(root).arg("-c").arg(r#"
import platform, sys, zipfile
from hashlib import sha256
with zipfile.ZipFile(sys.argv[1]) as source, zipfile.ZipFile(sys.argv[2]) as saved:
    old, new = source.infolist(), saved.infolist()
    assert len(old) == len(new) == 4
    assert new[0].filename == 'Group/Søren.txt' and new[0].flag_bits & 0x800
    assert [item.filename for item in new[1:]] == [item.filename for item in old[1:]]
    assert source.comment == saved.comment and saved.testzip() is None
    for index, (before, after) in enumerate(zip(old, new)):
        assert sha256(source.read(before)).digest() == sha256(saved.read(after)).digest()
        assert before.comment == after.comment and before.compress_type == after.compress_type
        if index != 0:
            assert before.flag_bits == after.flag_bits and before.extra == after.extra
    print('CPython ' + platform.python_version() + '; zipfile.ZipFile default read; testzip + all payload SHA256, comments, methods and unselected flags/extras verified')
"#).arg(directory.join("filename-workflow.zip")).arg(&saved);
    logged_command(
        &mut verify,
        directory,
        "filename-conversion-verification",
        Duration::from_secs(20),
    )?;
    let report = fs::read_to_string(directory.join("filename-conversion-verification.stdout.log"))?;
    evidence["filename_conversion"] = json!({
        "file": "filename-workflow-utf8.zip", "sha256": file_sha256(&saved)?,
        "independent_verification": report.trim(), "source_and_staged_id_transitions_verified": true,
        "native_save_panel_scene": "26-filename-conversion-save-panel",
    });
    Ok(())
}

#[cfg(target_os = "linux")]
fn configure_capture_file_handler(command: &mut Command, directory: &Path) -> Result<()> {
    let applications = directory.join("capture-xdg/share/applications");
    let config = directory.join("capture-xdg/config");
    fs::create_dir_all(&applications)?;
    fs::create_dir_all(&config)?;
    let working_directory = directory
        .to_str()
        .ok_or("Linux capture requires a UTF-8 output path")?
        .replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace('\r', "\\r");
    fs::write(
        directory.join("capture-xdg/read-copy.sh"),
        r#"#!/bin/sh
set -eu
case "${1##*/}" in
    Handbook.txt) output=opened-handbook.txt ;;
    Guide.txt) output=opened-guide.txt ;;
    *) exit 2 ;;
esac
stage="$output.$$"
trap 'rm -f -- "$stage"' 0
cp -- "$1" "$stage"
mv -f -- "$stage" "$output"
"#,
    )?;
    fs::write(
        applications.join("arcforge-capture-reader.desktop"),
        format!(
            "[Desktop Entry]\nType=Application\nName=ArcForge Capture Reader\nExec=/bin/sh ./capture-xdg/read-copy.sh %f\nPath={working_directory}\nMimeType=text/plain;\nNoDisplay=true\n"
        ),
    )?;
    fs::write(
        config.join("mimeapps.list"),
        "[Default Applications]\ntext/plain=arcforge-capture-reader.desktop;\n",
    )?;
    command
        .env_remove("WAYLAND_DISPLAY")
        .env("XDG_CONFIG_HOME", config)
        .env("XDG_DATA_HOME", directory.join("capture-xdg/share"));
    Ok(())
}

#[cfg(target_os = "linux")]
fn verify_capture_file_handler(
    root: &Path,
    directory: &Path,
    fixture: &Path,
    evidence: &mut Value,
) -> Result<()> {
    let opened = directory.join("opened-handbook.txt");
    let mut verify = Command::new("python3");
    verify
        .current_dir(root)
        .arg("-c")
        .arg(
            "import pathlib, sys, zipfile\nwith zipfile.ZipFile(sys.argv[1]) as archive:\n    if archive.read('Documents/Guide.txt') != pathlib.Path(sys.argv[2]).read_bytes():\n        raise SystemExit('registered reader received the wrong ZIP payload')",
        )
        .arg(fixture)
        .arg(&opened);
    crate::run(&mut verify)?;
    evidence["file_open_handoff"] = json!({
        "handler": "capture-only XDG text/plain association",
        "entry": "Documents/Handbook.txt",
        "received_sha256": file_sha256(&opened)?,
        "verified_independently_with": "Python zipfile",
    });
    Ok(())
}

fn validate_edit_state(value: &Value, scene: &str) -> Result<()> {
    let saved = scene == "09-saved-copy";
    let source = if saved {
        "workspace-demo-edited.zip"
    } else {
        "workspace-demo.zip"
    };
    let error = &value["workspace_error"];
    if value["archive_open"] != true
        || value["archive_name"] != source
        || value["pending_deletions"] != u8::from(!saved)
        || value["pending_renames"] != u8::from(!saved)
        || value["visible_entry_count"] != 13
        || value["discard_prompt"] != (scene == "06-discard-prompt")
        || value["native_picker_pending"] != (scene == "07-save-panel")
        || value["snapshot_id"].as_str().is_none_or(str::is_empty)
        || !value["selected_entry_name"].is_null()
        || if scene == "08-save-collision" {
            error
                .as_str()
                .is_none_or(|message| !message.contains("already exists"))
        } else {
            !error.is_null()
        }
    {
        return Err(format!("invalid staged-edit provenance for {scene}").into());
    }
    Ok(())
}

fn validate_in_place_state(value: &Value, scene: &str) -> Result<()> {
    let conflict = scene == "30-source-changed";
    if value["archive_open"] != true
        || value["archive_name"] != IN_PLACE_FIXTURE
        || value["snapshot_id"].as_str().is_none_or(str::is_empty)
        || value["visible_entry_count"] != if conflict { 12 } else { 13 }
        || value["pending_deletions"] != u8::from(conflict)
        || value["pending_renames"] != 0
        || value["discard_prompt"] != false
        || value["native_picker_pending"] != false
        || value["source_changed"] != conflict
        || !value["workspace_error"].is_null()
        || (!conflict
            && value["workspace_status"] != format!("Saved {IN_PLACE_FIXTURE} · 1 removed"))
    {
        return Err(format!("invalid in-place save provenance for {scene}").into());
    }
    Ok(())
}

/// Independently read the archive that Save replaced in place.
fn verify_saved_in_place(
    root: &Path,
    directory: &Path,
    fixture: &Path,
    saved: &Path,
) -> Result<Value> {
    let mut verify = Command::new(if cfg!(windows) { "python" } else { "python3" });
    verify
        .current_dir(root)
        .arg("-c")
        .arg(
            r#"
import sys
import zipfile

with zipfile.ZipFile(sys.argv[1]) as source, zipfile.ZipFile(sys.argv[2]) as saved:
    removed = 'Photos/Color-study.png'
    expected = [name for name in source.namelist() if name != removed]
    if len(expected) + 1 != len(source.namelist()) or saved.namelist() != expected:
        raise SystemExit('in-place save differs from the intended deletion')
    if saved.comment != source.comment or saved.testzip() is not None:
        raise SystemExit('in-place save failed archive comment or CRC verification')
    for name in expected:
        before, after = source.getinfo(name), saved.getinfo(name)
        if saved.read(after) != source.read(before):
            raise SystemExit(f'in-place save modified the payload for {name}')
        if (after.date_time, after.create_system, after.external_attr, after.comment, after.extra) != (
            before.date_time, before.create_system, before.external_attr, before.comment, before.extra
        ):
            raise SystemExit(f'in-place save changed metadata for {name}')
"#,
        )
        .arg(fixture)
        .arg(saved);
    crate::run(&mut verify)?;
    reject_save_staging(directory)?;
    Ok(json!({
        "file": IN_PLACE_FIXTURE,
        "sha256": file_sha256(saved)?,
        "removed_entry": "Photos/Color-study.png",
        "retained_entry_metadata_verified": true,
        "staging_removed": true,
        "verified_independently_with": "Python zipfile",
    }))
}

/// A committed or refused save leaves no private staging directory behind.
fn reject_save_staging(directory: &Path) -> Result<()> {
    if has_save_staging(directory)? {
        return Err("a save left its private staging directory behind".into());
    }
    Ok(())
}

fn has_save_staging(directory: &Path) -> Result<bool> {
    for entry in fs::read_dir(directory)? {
        if entry?
            .file_name()
            .as_encoded_bytes()
            .starts_with(b".arcforge-save-")
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn validate_listing_state(value: &Value, exported: bool) -> Result<()> {
    if value["archive_open"] != true
        || value["snapshot_id"].as_str().is_none_or(str::is_empty)
        || value["listing_scope"] != "archive"
        || value["listing_format"] != "csv"
        || value["listing_record_count"] != 13
        || value["native_picker_pending"] != !exported
        || value["listing_destination_source"]
            != if exported {
                "capture-controller"
            } else {
                "native-save-panel"
            }
        || if exported {
            value["listing_exported_bytes"]
                .as_u64()
                .is_none_or(|bytes| bytes == 0)
        } else {
            !value["listing_exported_bytes"].is_null()
        }
    {
        return Err("listing capture lacks its prepared scope or completed export evidence".into());
    }
    Ok(())
}

/// The document alert sheet that ArcForge attached to its window.
fn validate_alert_sheet(value: &Value, scene: &str) -> Result<u32> {
    let alert = &value["native_alert"];
    let window = alert["window_id"]
        .as_u64()
        .and_then(|id| u32::try_from(id).ok());
    let parent = alert["parent_window_id"]
        .as_u64()
        .and_then(|id| u32::try_from(id).ok());
    if !valid_source(value, scene)
        || value["theme"] != expected_theme(scene)
        || value["os"] != "macos"
        || value["capture_kind"] != "native-alert-request"
        || value["native_shell_attached"] != true
        || value["native_window_id"].as_u64() != parent.map(u64::from)
        || value["rendered_frames_after_ready"] != 0
        || !value["pixel_dimensions"].is_null()
        || window.is_none_or(|id| id == 0)
        || parent.is_none_or(|id| id == 0)
        || window == parent
    {
        return Err(
            format!("native {scene} readiness did not identify an owned alert sheet").into(),
        );
    }
    validate_alert_state(value, scene)?;
    validate_sheet_buttons(alert, scene)?;
    Ok(window.expect("nonzero window ID validated"))
}

/// What AppKit reported about the sheet's buttons. A save review that
/// replaces a file has Cancel as its default button (#434): AppKit draws it
/// with the accent fill and Return chooses it. Scene 76 is answered with
/// Escape, which has to choose Cancel too; scene 77 checks that it did.
fn validate_sheet_buttons(alert: &Value, scene: &str) -> Result<()> {
    if !(alert["default_button"].is_null() || alert["default_button"].is_string())
        || !alert["answer"].is_string()
    {
        return Err(format!("native {scene} readiness lacks the sheet's default button").into());
    }
    let destructive_review = matches!(
        scene,
        "50-save-review"
            | "76-rar-save-review"
            | "119-archive-conversion-review"
            | "164-app-archive-change"
    );
    if destructive_review && alert["default_button"] != "Cancel" {
        return Err(format!(
            "the {scene} sheet's default button is {}, not Cancel",
            alert["default_button"]
        )
        .into());
    }
    if scene == choices::CHOICE_SCENE && alert["default_button"] != "Open as Archive" {
        return Err("the question must default to Open as Archive".into());
    }
    if scene == "110-editor-update" && alert["default_button"] != "Update" {
        return Err("the editor sheet must default to Update".into());
    }
    if scene == "122-editor-add-review" && alert["default_button"] != "Stage Changes" {
        return Err("the editor Add review must default to Stage Changes".into());
    }
    if scene == "125-editor-extract-review" && alert["default_button"] != "Extract with Metadata" {
        return Err("the editor extraction sheet must default to Extract with Metadata".into());
    }
    if matches!(
        scene,
        "99-appledouble-report"
            | "126-editor-extract-report"
            | "158-memory-extracted"
            | "163-extract-unread-report"
            | "168-extract-damaged-report"
    ) && alert["default_button"] != "Done"
    {
        return Err("the extraction report sheet must default to Done".into());
    }
    let memory_default = match scene {
        "107-memory-open-alert" => Some("Open Anyway"),
        "108-memory-alert" | "156-memory-extract-cancel" | "157-memory-extract-alert" => {
            Some("Continue")
        }
        "129-memory-test-completed" | "165-message-export-report" => Some("OK"),
        _ => None,
    };
    if memory_default.is_some_and(|expected| alert["default_button"] != expected) {
        return Err(format!("the {scene} sheet lacks its expected default action").into());
    }
    let answer = match scene {
        "107-memory-open-alert"
        | "108-memory-alert"
        | "129-memory-test-completed"
        | "157-memory-extract-alert" => "return",
        "156-memory-extract-cancel" => "escape",
        "50-save-review" => "expiry",
        "76-rar-save-review" | "119-archive-conversion-review" | "164-app-archive-change" => {
            "escape"
        }
        // AppKit puts Cancel after the first action of the recovery steps,
        // of the check, of the reviews of scenes 94 and 155, of the macOS
        // metadata choice and of the questions of scenes 167 and 171, so
        // button 1 cancels: nothing is written, no app opens and the choice
        // stays.
        "89-new-rar-recovery-record"
        | "90-new-rar-recovery-volumes"
        | "91-rebuild-volumes-check"
        | "94-separate-streams-review"
        | "155-created-links-review"
        | "100-macos-metadata-choice"
        | choices::METADATA_QUESTION_SCENE
        | choices::CHOICE_SCENE => "button 1",
        // The reports and AppleDouble review put their default first.
        "92-repair-result"
        | "98-appledouble-review"
        | "99-appledouble-report"
        | "110-editor-update"
        | "122-editor-add-review"
        | "125-editor-extract-review"
        | "126-editor-extract-report"
        | "158-memory-extracted"
        | "163-extract-unread-report"
        | "168-extract-damaged-report"
        | "165-message-export-report" => "button 0",
        _ => return Ok(()),
    };
    if alert["answer"] != answer {
        return Err(format!("the {scene} sheet is not answered with {answer}").into());
    }
    Ok(())
}

/// Scene 6 asks about the staged rename and deletion; scene 42 about the
/// staged changes of scene 38, in the dark appearance.
pub(super) fn validate_alert_state(value: &Value, scene: &str) -> Result<()> {
    if scene == "45-open-failure-alert" {
        return validate_open_failure_state(value);
    }
    if scene == "82-open-as-alert" {
        return validate_open_as_state(value);
    }
    if scene == "169-pdf-alert" {
        return validate_pdf_alert_state(value);
    }
    if scene == "86-missing-volume-alert" {
        return validate_missing_volume_state(value);
    }
    if matches!(scene, "96-split-zip-missing" | "97-split-zip-damaged") {
        return storage::validate_split_zip_failure(value, scene);
    }
    if scene == "107-memory-open-alert" {
        return memory::validate_open_alert(value);
    }
    if matches!(
        scene,
        "108-memory-alert" | "156-memory-extract-cancel" | "157-memory-extract-alert"
    ) {
        return memory::validate_alert(value);
    }
    if scene == "158-memory-extracted" {
        return memory::validate_extraction(value);
    }
    if scene == "163-extract-unread-report" {
        return storage::validate_unread_report(value);
    }
    if scene == "168-extract-damaged-report" {
        return storage::validate_damaged_report(value);
    }
    if scene == "164-app-archive-change" {
        return storage::validate_change_alert(value);
    }
    if scene == "165-message-export-report" {
        return storage::validate_message_export(value);
    }
    if scene == "129-memory-test-completed" {
        return memory::validate_result(value, true);
    }
    if scene == "98-appledouble-review" {
        return storage::validate_apple_double_review(value);
    }
    if scene == "99-appledouble-report" {
        return storage::validate_apple_double_report(value);
    }
    if scene == "46-test-damaged-alert" {
        return validate_test_failure_state(value);
    }
    if matches!(
        scene,
        "48-add-review" | "53-add-picked-review" | "122-editor-add-review"
    ) {
        return validate_add_state(value, scene);
    }
    if scene == "50-save-review" {
        return validate_save_review(value, false);
    }
    if scene == "64-write-limits" {
        return validate_write_limits_state(value);
    }
    if scene == "100-macos-metadata-choice" {
        return validate_mac_metadata_state(value);
    }
    if scene == workflows::DIRECT_ALERT_SCENE {
        return workflows::validate_direct_mode(value, false);
    }
    if scene == workflows::COLLECTION_ARCHIVE_SCENE {
        return workflows::validate_collect(value, true);
    }
    if scene == choices::CHOICE_SCENE {
        return choices::validate_choice(value);
    }
    if scene == choices::METADATA_QUESTION_SCENE {
        return choices::validate_metadata_question(value);
    }
    if scene == "119-archive-conversion-review" {
        let review = &value["conversion_review"];
        let detail = review["detail"].as_str().unwrap_or_default();
        if value["archive_open"] != true
            || value["archive_name"] != "workspace-demo.zip"
            || value["snapshot_id"].as_str().is_none_or(str::is_empty)
            || review["question"] != "Convert this archive?"
            || review["default_button"] != "Cancel"
            || review["actions"] != cased(value, &["Convert", "Review Entries…"])
            || !detail.contains("Workspace converted.tar")
            || !detail.contains("TAR Archive (PAX)")
            || !detail.contains("Omit archive and entry comments.")
        {
            return Err("the conversion review did not show the source, PAX target and loss of comments with Cancel as the default".into());
        }
        return Ok(());
    }
    if scene.contains("-new-archive-") {
        return validate_new_archive_state(value, scene);
    }
    if scene.contains("-new-stream-") {
        return validate_new_stream_state(value, scene);
    }
    if scene == "94-separate-streams-review" {
        return validate_separate_streams_state(value);
    }
    if scene == "155-created-links-review" {
        return validate_created_links_state(value);
    }
    if matches!(
        scene,
        "89-new-rar-recovery-record" | "90-new-rar-recovery-volumes"
    ) {
        return validate_new_rar_recovery_state(value, scene);
    }
    if rar_recovery_scene(scene) {
        return validate_rar_recovery_state(value, scene);
    }
    if scene.contains("-new-rar-") {
        return validate_new_rar_state(value, scene);
    }
    if password_scene(scene) {
        return validate_password_state(value, scene);
    }
    if temporary_scene(scene) {
        return validate_temporary_alert_state(value, scene);
    }
    if scene == "110-editor-update" {
        return validate_editor_update(value);
    }
    if matches!(
        scene,
        "125-editor-extract-review" | "126-editor-extract-report"
    ) {
        return validate_editor_extraction(value, scene);
    }
    if scene == "76-rar-save-review" {
        return validate_rar_edit_state(value, scene);
    }
    if scene != "42-dark-discard-prompt" {
        return validate_edit_state(value, scene);
    }
    validate_staged_changes_state(value)?;
    if value["discard_prompt"] != true {
        return Err("the dark alert capture has no pending unsaved-changes alert".into());
    }
    Ok(())
}

fn validate_write_limits_state(value: &Value) -> Result<()> {
    let alert = &value["zip_write_limits"];
    // Windows writes the title and buttons in sentence case (#502).
    if value["archive_open"] != true
        || alert["question"] != case_of(value, "ZIP Write Limits")
        || !alert["detail"].as_str().is_some_and(|detail| {
            detail.contains("Active · No Limits · no entry, size, read or time limit.")
                && detail.contains(
                    "Standard · 1 GiB per entry, 4 GiB total, 8 GiB read, 5 minutes, up to 100,000 entries.",
                )
                && detail.contains(
                    "Large Archives · 16 GiB per entry, 64 GiB total, 160 GiB read, 30 minutes, any number of entries.",
                )
                && detail.contains("Applies to New Archive, Add and Replace, and Save.")
        })
        || alert["actions"] != cased(value, &["Use Standard", "Use Large Archives"])
    {
        return Err("ZIP Write Limits did not present the expected native profile review".into());
    }
    Ok(())
}

/// Scene 100: Archive > macOS Metadata in Archives… in front of scene 88's TAR
/// (#494). The system's default choice is active, named first and the
/// default button; macOS offers all four choices, Windows and Linux,
/// which cannot apply the metadata, three.
fn validate_mac_metadata_state(value: &Value) -> Result<()> {
    let alert = &value["mac_metadata"];
    let macos = value["os"] == "macos";
    let actions: &[&str] = if macos {
        &["Apply to Files", "Ask", "Keep as ._ Files", "Leave Out"]
    } else {
        &["Leave Out", "Ask", "Keep as ._ Files"]
    };
    let active = format!("Active · {} · ", case_of(value, actions[0]));
    if value["snapshot_id"].as_str().is_none_or(str::is_empty) {
        return Err("macOS Metadata in Archives did not record the open archive snapshot".into());
    }
    if value["archive_open"] != true
        || value["archive_name"] != TAR_FIXTURE
        || alert["question"] != case_of(value, "macOS Metadata in Archives")
        || alert["actions"] != cased(value, actions)
        || alert["default_button"] != case_of(value, actions[0])
        || !alert["detail"].as_str().is_some_and(|detail| {
            detail.starts_with(
                "An archive made on a Mac can hold the metadata of its files and folders in ._ files (AppleDouble), beside each item or in a __MACOSX folder.",
            ) && detail.contains(&active)
                && detail.contains("Applies to Extract.")
        })
    {
        return Err(
            "macOS Metadata in Archives did not present the system's choices with its default active"
                .into(),
        );
    }
    Ok(())
}

/// `text` as New Archive and ZIP Write Limits write it on `os`: Windows
/// writes titles and buttons in sentence case, where every word after the
/// first that is capitalized as in a title and not a name starts in lower
/// case; macOS and GNOME keep title case (#502). The same rule as the
/// application's.
pub(super) fn os_case(os: &str, text: &str) -> String {
    const NAMES: [&str; 3] = ["Zstandard", "Brotli", "Unix"];
    if os != "windows" {
        return text.to_owned();
    }
    let mut words = text.split(' ');
    let mut sentence = words.next().unwrap_or_default().to_owned();
    for word in words {
        sentence.push(' ');
        let mut letters = word.chars();
        let titled = letters
            .next()
            .is_some_and(|first| first.is_ascii_uppercase())
            && letters.all(|letter| !letter.is_uppercase() && !letter.is_ascii_digit());
        if titled && !NAMES.contains(&word.trim_end_matches(['…', ',', '.'])) {
            let mut chars = word.chars();
            if let Some(first) = chars.next() {
                sentence.extend(first.to_lowercase());
                sentence.push_str(chars.as_str());
            }
        } else {
            sentence.push_str(word);
        }
    }
    sentence
}

/// Labels as the readiness record's platform writes them.
fn cased(value: &Value, labels: &[&str]) -> Value {
    let os = value["os"].as_str().unwrap_or_default();
    json!(
        labels
            .iter()
            .map(|label| os_case(os, label))
            .collect::<Vec<_>>()
    )
}

/// A label or question as the readiness record's platform writes it.
fn case_of(value: &Value, text: &str) -> String {
    os_case(value["os"].as_str().unwrap_or_default(), text)
}

/// Scene 56: the review's Choose Destination opened the save panel, whose
/// Format control offers each type with the reviewed ZIP selected and the
/// one-file plan named after its file (#502). Nothing is written.
pub(super) fn validate_new_archive_panel(value: &Value) -> Result<()> {
    validate_new_archive_document(value, false)?;
    let panel = &value["new_archive_panel"];
    let formats = panel["formats"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let offered = |name: &str, extension: &str| {
        formats
            .iter()
            .any(|format| format["name"] == name && format["extension"] == extension)
    };
    // Only ArcForge for Windows carries the program a self-extracting 7z
    // starts with, so only its panel offers one, after 7z (#120).
    let windows = value["os"] == "windows";
    let sfx_at = formats
        .iter()
        .position(|format| format["name"] == "Self-extracting 7z archive");
    let sfx = if windows {
        sfx_at == Some(2) && offered("Self-extracting 7z archive", "exe")
    } else {
        sfx_at.is_none()
    };
    if value["native_picker_pending"] != true
        || value["native_picker_title"] != case_of(value, "Create Archive")
        || !value["new_archive_review"].is_null()
        || !value["workspace_error"].is_null()
        || panel["name"] != "Agenda.txt.zip"
        || panel["selected"] != 0
        || formats.len() != 20 + usize::from(windows)
        || !sfx
        || formats.first() != Some(&json!({"name": "ZIP archive", "extension": "zip"}))
        || !offered("7z archive", "7z")
        || !offered("RAR archive", "rar")
        || !offered("CAB archive", "cab")
        || !offered("WIM image", "wim")
        || !offered("TAR archive", "tar")
        || !offered("TAR archive with gzip", "tar.gz")
        || !offered("XZ file", "xz")
    {
        return Err("56-new-archive-format did not request the save panel with its types".into());
    }
    // On macOS the harness read the pop-up from the actual sheet: each type
    // with its suffix, ZIP selected.
    if value["os"] == "macos" {
        let items: Vec<_> = formats
            .iter()
            .map(|format| {
                json!(format!(
                    "{} (.{})",
                    format["name"].as_str().unwrap_or_default(),
                    format["extension"].as_str().unwrap_or_default()
                ))
            })
            .collect();
        let sheet = &value["native_panel"];
        if sheet["formats"] != json!(items) || sheet["selected_format"] != "ZIP archive (.zip)" {
            return Err("the save sheet's Format pop-up does not list the requested types".into());
        }
    }
    Ok(())
}

/// The document behind New Archive: the prior archive with its staged edit
/// until the success scene publishes and opens the new ZIP.
fn validate_new_archive_document(value: &Value, created: bool) -> Result<()> {
    if value["archive_open"] != true
        || value["archive_name"]
            != if created {
                CREATED_ZIP
            } else {
                "workspace-demo.zip"
            }
        || value["snapshot_id"].as_str().is_none_or(str::is_empty)
        || value["document_dirty"] != !created
    {
        return Err("New Archive scene has the wrong document or dirty state".into());
    }
    let staged_path = match (value["os"].as_str(), created) {
        (_, true) => Value::Null,
        (Some("macos"), false) => json!("Revised.txt"),
        (_, false) => json!("Agenda.txt"),
    };
    if value["staged_path"] != staged_path {
        return Err("New Archive did not retain the expected prior edit until publication".into());
    }
    Ok(())
}

fn validate_new_archive_state(value: &Value, scene: &str) -> Result<()> {
    let created = scene == "60-new-archive-created";
    validate_new_archive_document(value, created)?;
    let review = &value["new_archive_review"];
    let problem = &value["workspace_error"];
    let detail = review["detail"].as_str().unwrap_or_default();
    // The review asks one question; the ZIP's settings are behind
    // Options… (#502).
    let review_actions = cased(
        value,
        &["Choose Destination…", "Add More Inputs…", "Options…"],
    );
    let review_options = cased(
        value,
        &[
            "Compression…",
            "Password…",
            "One ZIP per Input…",
            "ZIP Write Limits…",
        ],
    );
    let valid = match scene {
        "55-new-archive-review" | "58-new-archive-destination" | "59-new-archive-error" => {
            let initial = scene == "55-new-archive-review";
            let error = scene == "59-new-archive-error";
            review["question"] == case_of(value, "Review New ZIP Archive")
                && review["actions"] == review_actions
                && review["options"] == review_options
                && detail.contains("1 entry")
                && detail.lines().any(|line| line == "No password.")
                && detail.contains(if initial {
                    "Deflate level"
                } else {
                    "Store · ZIP64 when needed"
                })
                && agenda_review_has_metadata(review, "Agenda.txt")
                && if error {
                    problem.as_str().is_some_and(|message| {
                        message.starts_with("destination already exists:")
                            && message.ends_with(OCCUPIED_ZIP)
                            && detail.contains(message)
                    })
                } else {
                    problem.is_null()
                }
        }
        // The ZIP's own methods: the save panel chooses another type.
        "57-new-archive-method" => {
            review["question"] == case_of(value, "Compression Method")
                && review["actions"] == cased(value, &["Deflate…", "Store"])
                && problem.is_null()
        }
        "60-new-archive-created" => {
            review.is_null()
                && problem.is_null()
                && value["workspace_status"]
                    .as_str()
                    .is_some_and(|status| status.starts_with("Created Meeting Pack.zip · 1 entry"))
        }
        _ => false,
    };
    if !valid {
        return Err(format!("{scene} did not present the expected New Archive state").into());
    }
    Ok(())
}

/// Scene 94 (#379): Separate Outputs of Agenda.txt and the Station Log
/// folder as gzip files. The review names the one output, lists the
/// folder as skipped and says why, and offers Use Eligible Items… in place
/// of Choose Destination…; Format… comes first behind Options…. Scene
/// 69's stream stays open and clean.
fn validate_separate_streams_state(value: &Value) -> Result<()> {
    let scene = "94-separate-streams-review";
    if value["archive_open"] != true
        || value["archive_name"] != CREATED_STREAM
        || value["snapshot_id"].as_str().is_none_or(str::is_empty)
        || value["document_dirty"] != false
        || !value["staged_path"].is_null()
        || !value["workspace_error"].is_null()
    {
        return Err(format!("{scene} has the wrong document, edits or error").into());
    }
    let review = &value["new_archive_review"];
    let detail = review["detail"].as_str().unwrap_or_default();
    let rows = review["details"].as_str().unwrap_or_default();
    // The rows are in the detail or, where the platform scrolls them, in
    // the details.
    let row = |text: &str| detail.contains(text) || rows.contains(text);
    let valid = review["question"] == case_of(value, "Review New Compressed Files")
        && review["kind"] == "warning"
        && review["actions"]
            == cased(
                value,
                &["Use Eligible Items…", "Add More Inputs…", "Options…"],
            )
        && review["options"]
            == cased(value, &["Format…", "Compression…", "Combine in One ZIP…"])
        && detail.contains(SEPARATE_STREAM_SETTINGS)
        && detail.contains("1 item will be skipped.")
        && detail.contains(
            "Each gzip file is verified and saved separately. If the operation stops, the files already saved stay in the destination folder.",
        )
        && detail.contains("A selected folder is skipped: each gzip file holds one file.")
        && row(SEPARATE_STREAM)
        && row(&format!(
            "{RAR_INPUT}/ · Skip · is a folder, and a compressed file holds one file"
        ))
        && !row("ZIP mode");
    if !valid {
        return Err(format!("{scene} did not present the Separate Outputs review").into());
    }
    Ok(())
}

/// Scene 155 (#867): the default ZIP review of the Linked Notes folder.
/// The rows name each link's target, the absolute one marked as such, and
/// the review warns about that link in full. The actions and the settings
/// behind Options… are the ZIP review's, and scene 69's stream stays open
/// and clean.
fn validate_created_links_state(value: &Value) -> Result<()> {
    let scene = "155-created-links-review";
    if value["archive_open"] != true
        || value["archive_name"] != CREATED_STREAM
        || value["snapshot_id"].as_str().is_none_or(str::is_empty)
        || value["document_dirty"] != false
        || !value["staged_path"].is_null()
        || !value["workspace_error"].is_null()
    {
        return Err(format!("{scene} has the wrong document, edits or error").into());
    }
    let review = &value["new_archive_review"];
    let detail = review["detail"].as_str().unwrap_or_default();
    // The rows are in the detail or, where the platform scrolls them, in
    // the details.
    let rows = format!(
        "{detail}\n{}",
        review["details"].as_str().unwrap_or_default()
    );
    let row = |path: &str| {
        let name = format!("{LINK_INPUT}/{path}");
        rows.lines()
            .map(str::trim)
            .find(|line| {
                line.strip_prefix(name.as_str())
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with(" · "))
            })
            .map(str::to_owned)
    };
    let [
        (relative, _, relative_target),
        (absolute, _, absolute_target),
    ] = LINK_INPUT_LINKS;
    let warning = format!(
        "\"{LINK_INPUT}/{absolute}\" is a link to the absolute path \"{absolute_target}\". \
         It is stored as it is, as tar stores it, so the archive shows a path of this computer."
    );
    let valid = review["question"] == case_of(value, "Review New ZIP Archive")
        && review["kind"] == "warning"
        && review["actions"]
            == cased(
                value,
                &["Choose Destination…", "Add More Inputs…", "Options…"],
            )
        && review["options"]
            == cased(
                value,
                &[
                    "Compression…",
                    "Password…",
                    "One ZIP per Input…",
                    "ZIP Write Limits…",
                ],
            )
        && detail.contains("Deflate level")
        && detail.lines().any(|line| line == "No password.")
        && detail.contains(&warning)
        && row(LINK_INPUT_FILE.0).is_some_and(|line| !line.contains("Link to"))
        && row(relative).is_some_and(|line| {
            line.contains(&format!("· Link to {relative_target}"))
                && !line.contains("absolute target")
        })
        && row(absolute).is_some_and(|line| {
            line.contains(&format!("· Link to {absolute_target} · absolute target"))
        });
    if !valid {
        return Err(format!(
            "{scene} did not show both links with their targets and the warning about the absolute one"
        )
        .into());
    }
    Ok(())
}

/// Scenes 66 to 69: the save panel chose an XZ file for the one-file plan,
/// whose level pages follow, the default first. The prior ZIP stays open
/// and clean until the verified stream replaces it.
fn validate_new_stream_state(value: &Value, scene: &str) -> Result<()> {
    let created = scene == "69-new-stream-created";
    if value["archive_open"] != true
        || value["archive_name"] != if created { CREATED_STREAM } else { CREATED_ZIP }
        || value["snapshot_id"].as_str().is_none_or(str::is_empty)
        || value["document_dirty"] != false
        || !value["staged_path"].is_null()
        || !value["workspace_error"].is_null()
    {
        return Err(format!("{scene} has the wrong document, edits or error").into());
    }
    let review = &value["new_archive_review"];
    let detail = review["detail"].as_str().unwrap_or_default();
    let valid = match scene {
        "66-new-stream-default-level" => {
            review["question"] == case_of(value, "XZ Level")
                && review["actions"] == cased(value, &["Level 6", "Other Levels…"])
                && detail.contains("Level 6, the default, gives the smallest files.")
        }
        "67-new-stream-level" => {
            review["question"] == case_of(value, "XZ Level")
                && review["actions"] == cased(value, &["Level 0", "Level 1", "Other Levels…"])
                && detail.contains("Level 6, the default, gives the smallest files.")
        }
        "68-new-stream-review" => {
            let rows = review["details"].as_str().unwrap_or("");
            review["question"] == case_of(value, "Review New Compressed File")
                && review["actions"]
                    == cased(
                        value,
                        &["Choose Destination…", "Add More Inputs…", "Options…"],
                    )
                // A stream's one setting, its level, opens from Options….
                && review["options"] == cased(value, &["Compression…"])
                && detail.contains("1 entry")
                && detail.contains(STREAM_SETTINGS)
                // The input row is in the detail or, where the platform
                // scrolls it, in the details. A stream stores no time or
                // permissions, so the row names the file only.
                && (detail.contains("Agenda.txt") || rows.contains("Agenda.txt"))
                && !detail.contains("ZIP mode")
                && !rows.contains("ZIP mode")
        }
        "69-new-stream-created" => {
            review.is_null()
                && value["provider"] == "stream-rs"
                && value["format"] == "xz"
                && value["outline_rows"] == json!(["Agenda.txt"])
                && value["entry_codec"] == "lzma2"
                && value["entry_size_recorded"] == true
                && value["inspector_visible"] == true
                && value["inspector_tab"] == 1
                && value["format_details"] == json!(["Check: CRC-64 of each block"])
                && value["workspace_status"]
                    .as_str()
                    .is_some_and(|status| status.starts_with("Created Agenda.txt.xz · 1 entry"))
        }
        _ => false,
    };
    if !valid {
        return Err(format!("{scene} did not present the expected stream state").into());
    }
    Ok(())
}

/// The least height of the File tab preview on Windows, in points: its
/// summary line and four lines of text fit, where the 960 × 671 window left
/// about three, the last one clipped (#435).
const WINDOWS_MIN_PREVIEW_HEIGHT: u64 = 100;

/// The compact property row on Windows, in points: one line of Segoe UI, as
/// in the Details tab of a file's Properties dialog.
const WINDOWS_COMPACT_ROW_HEIGHT: u64 = 22;

/// The File tab's layout under a selected file's preview. Windows and Linux
/// always draw the inspector's tabs, so scenes 70, 75 and 78, which wait
/// for the layout, must record it there; macOS has the tabs only with the
/// inspector below the toolbar. On Windows the preview keeps at least
/// [`WINDOWS_MIN_PREVIEW_HEIGHT`] and the closed Filename and archive
/// metadata header stays in view, unless the preview is at its floor, the
/// rows are compact and they still do not fit, as with the sixteen rows of a
/// TAR member in scene 87.
fn validate_inspector_layout(value: &Value, scene: &str) -> Result<()> {
    let layout = &value["inspector_layout"];
    if layout.is_null() {
        let waits = matches!(
            scene,
            "70-rar-entry-details" | "75-rar-staged-edit" | "78-rar-saved-copy"
        );
        return if waits && value["os"] != "macos" {
            Err(format!("{scene} lacks the File tab's layout").into())
        } else {
            Ok(())
        };
    }
    let number = |key: &str| layout[key].as_u64();
    let (Some(preview), Some(floor), Some(row), Some(rows), Some(in_view)) = (
        number("preview_height"),
        number("preview_floor"),
        number("property_row_height"),
        number("property_rows"),
        layout["disclosure_in_view"].as_bool(),
    ) else {
        return Err(format!("{scene} has a malformed File tab layout: {layout}").into());
    };
    // Rounding to whole points can put the preview one point under its floor.
    if row == 0 || rows == 0 || preview + 1 < floor {
        return Err(format!("{scene} has an inconsistent File tab layout: {layout}").into());
    }
    if value["os"] == "windows" && preview < WINDOWS_MIN_PREVIEW_HEIGHT {
        return Err(format!(
            "{scene} leaves the File tab preview {preview} points, under \
             {WINDOWS_MIN_PREVIEW_HEIGHT}"
        )
        .into());
    }
    // The header may sit below the tab only where the layout has nothing
    // left to give, as the design reference describes for #435: the preview
    // at its floor, the rows at the compact Windows height, and still more
    // than the tab holds. The tab then scrolls.
    let exhausted = preview <= floor + 1
        && row <= WINDOWS_COMPACT_ROW_HEIGHT
        && layout["available_height"]
            .as_u64()
            .is_some_and(|available| preview + row * rows > available);
    if value["os"] == "windows" && !in_view && !exhausted {
        return Err(
            format!("{scene} puts the Filename and archive metadata header out of view").into(),
        );
    }
    Ok(())
}

/// Scenes 70 and 71: the RAR the official RAR made, opened through rars.
/// Scene 70 selects readings.csv and shows its RAR facts in the File tab
/// with the CRC-checked text preview; scene 71 clears the selection and
/// shows the archive's facts, the bundled implementation and why Save is
/// unavailable in the Info tab.
fn validate_rar_state(value: &Value, scene: &str) -> Result<()> {
    let entry = scene == "70-rar-entry-details";
    if entry {
        validate_inspector_layout(value, scene)?;
    }
    let valid_common = value["archive_open"] == true
        && value["archive_name"] == RAR_FIXTURE
        && value["snapshot_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
        && value["provider"] == "rars"
        && value["format"] == "rar"
        && value["entry_count"] == 7
        && value["inspector_visible"] == true
        && value["inspector_tab"] == u8::from(!entry)
        && value["document_dirty"] == false
        && value["workspace_error"].is_null()
        && value["format_details"]
            == json!([
                "Version: RAR 5",
                "Solid: Yes",
                "Recovery record: Yes",
                "Content encryption: No",
                "Header encryption: No",
                "Dictionary: 1 MiB"
            ]);
    let valid = valid_common
        && if entry {
            value["selected_entry_name"] == RAR_ENTRY
                && value["entry_codec"] == "rar5"
                && value["entry_crc32"] == "e9e84636"
                && value["preview_bytes"] == 1629
                && value["preview_crc32_verified"] == true
                && value["metadata_revision"].as_str().is_some_and(|revision| {
                    revision.len() == 64
                        && revision
                            .bytes()
                            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                })
                // The first file of the solid stream needs nothing before it.
                && value["entry_format_details"]
                    == json!([
                        "Method: Normal",
                        "Dictionary: 1 MiB",
                        "Solid: No",
                        "Host OS: Unix"
                    ])
        } else {
            value["selected_entry_name"].is_null()
                && value["preview_crc32_verified"] == false
                && value["entry_format_details"] == json!([])
                && value["implementation"] == "Native Rust, bundled"
                // Save edits this archive, so no operation is unavailable.
                && value["unavailable_reasons"] == json!([])
        };
    if valid {
        Ok(())
    } else {
        Err(format!("{scene} lacks the RAR archive's facts in the inspector: {value}").into())
    }
}

/// Scenes 72, 93 and 73: from the clean RAR of scenes 70 and 71, the
/// Station Log folder is planned as a RAR 4 archive at Normal. Solid RAR 4
/// warns that libarchive cannot open it, in the question and again in the
/// review. The review's Options… show its settings three to a page, and
/// the observer cancels them and then the review.
fn validate_new_rar_state(value: &Value, scene: &str) -> Result<()> {
    if value["archive_open"] != true
        || value["archive_name"] != RAR_FIXTURE
        || value["snapshot_id"].as_str().is_none_or(str::is_empty)
        || value["document_dirty"] != false
        || !value["staged_path"].is_null()
        || !value["workspace_error"].is_null()
    {
        return Err(format!("{scene} has the wrong document, edits or error").into());
    }
    let review = &value["new_archive_review"];
    let detail = review["detail"].as_str().unwrap_or_default();
    let rows = review["details"].as_str().unwrap_or_default();
    if scene == "93-new-rar-options" {
        let valid = review["question"] == case_of(value, "RAR Options")
            && review["kind"] == "question"
            && review["actions"] == cased(value, &["Compression…", "Password…", "More Options…"])
            && detail.contains(&format!("{RAR_SETTINGS}\nNo password."));
        if !valid {
            return Err(format!("{scene} did not present the RAR archive's settings").into());
        }
        return Ok(());
    }
    let valid = review["kind"] == "warning"
        && detail.contains(SOLID_RAR4_WARNING)
        && match scene {
            "72-new-rar-solid" => {
                review["question"] == case_of(value, "Solid Compression")
                    && review["actions"] == cased(value, &["Not Solid", "Solid"])
                    && detail.contains("A solid archive compresses the files together")
            }
            "73-new-rar-review" => {
                review["question"] == case_of(value, "Review New RAR Archive")
                    && review["actions"]
                        == cased(
                            value,
                            &["Choose Destination…", "Add More Inputs…", "Options…"],
                        )
                    // Every RAR setting stays behind Options….
                    && review["options"]
                        == cased(
                            value,
                            &["Compression…", "Password…", "Volumes…", "Recovery…"],
                        )
                    && detail.contains("3 entries")
                    && detail.contains(RAR_SETTINGS)
                    && detail.contains("No password.")
                    && detail.contains("Each entry keeps its modification time")
                    // The input rows are in the detail or, where the
                    // platform scrolls them, in the details.
                    && RAR_INPUT_FILES.iter().all(|(name, _)| {
                        let row = format!("{RAR_INPUT}/{name}");
                        detail.contains(&row) || rows.contains(&row)
                    })
                    && !detail.contains("ZIP mode")
                    && !rows.contains("ZIP mode")
            }
            _ => false,
        };
    if !valid {
        return Err(format!("{scene} did not present the expected RAR 4 warning").into());
    }
    Ok(())
}

/// Scenes 75 to 78: the RAR of scene 70 with one file deleted and another
/// renamed. Scene 76 asks the native review for Save As over an existing
/// RAR, the observer cancels it, and scene 77 still has both edits staged;
/// scene 78 opens the copy Save As wrote to a new name. Every scene shows
/// the expanded Outline and the renamed file's CRC-checked preview.
fn validate_rar_edit_state(value: &Value, scene: &str) -> Result<()> {
    validate_inspector_layout(value, scene)?;
    let saved = scene == "78-rar-saved-copy";
    let staged = u8::from(!saved);
    let marked = if saved {
        json!([])
    } else {
        json!([format!("{RAR_RENAMED} · renamed")])
    };
    let common = value["archive_open"] == true
        && value["archive_name"] == if saved { RAR_SAVED_COPY } else { RAR_FIXTURE }
        && value["snapshot_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
        && value["provider"] == "rars"
        && value["format"] == "rar"
        && value["entry_count"] == if saved { 6 } else { 7 }
        && value["outline_rows"] == json!(RAR_EDIT_ROWS)
        && value["marked_rows"] == marked
        && value["pending_deletions"] == staged
        && value["pending_renames"] == staged
        && value["document_dirty"] == !saved
        && value["selected_entry_name"] == RAR_RENAMED
        && value["preview_bytes"] == RAR_RENAMED_BYTES
        && value["preview_crc32_verified"] == true
        && value["inspector_visible"] == true
        && value["inspector_tab"] == 0
        && value["archive_comment"] == RAR_COMMENT
        && value["workspace_error"].is_null();
    let review = &value["save_review"];
    let valid = common
        && match scene {
            "75-rar-staged-edit" => review.is_null(),
            "76-rar-save-review" => {
                review["question"] == "Replace this file?"
                    && review["actions"] == json!(["Replace File"])
                    // Return keeps the existing file.
                    && review["default_button"] == "Cancel"
                    && review["kind"] == "warning"
                    && review["detail"].as_str().is_some_and(|detail| {
                        detail.contains(RAR_REVIEW_TARGET)
                            && detail
                                .contains("This save replaces the existing file at this location.")
                    })
                    && value["workspace_status"] == "Review the RAR metadata before saving."
            }
            "77-rar-save-canceled" => {
                review.is_null()
                    && value["workspace_status"] == "Save canceled. Your changes are still staged."
            }
            "78-rar-saved-copy" => {
                review.is_null()
                    && value["saved_status"]
                        == format!("Saved {RAR_SAVED_COPY} · 1 renamed or moved · 1 removed")
                            .as_str()
            }
            _ => false,
        };
    if valid {
        Ok(())
    } else {
        Err(format!("{scene} does not show the expected RAR edit: {value}").into())
    }
}

/// Scene 79: Files has the capture folder pinned and expanded, its listing
/// complete, with scene 78's saved copy still open. The rows in view hold
/// the four RAR archives, the XZ stream and a ZIP archive; no row names
/// the plain Agenda.txt, an image, a log or a JSON record.
fn validate_files_sidebar_state(value: &Value) -> Result<()> {
    let labels = |key: &str| -> Option<Vec<&str>> {
        value[key].as_array()?.iter().map(Value::as_str).collect()
    };
    let (Some(rows), Some(visible)) = (labels("files_rows"), labels("files_visible_rows")) else {
        return Err(
            format!("79-files-sidebar-archives does not record the Files rows: {value}").into(),
        );
    };
    let not_an_archive = |row: &&str| {
        let lower = row.to_ascii_lowercase();
        *row == AGENDA_INPUT
            || [".png", ".log", ".json"]
                .iter()
                .any(|extension| lower.ends_with(extension))
    };
    let place = &value["files_place"];
    let valid = value["archive_open"] == true
        && value["archive_name"] == RAR_SAVED_COPY
        && value["snapshot_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
        && value["document_dirty"] == false
        && value["workspace_error"].is_null()
        && value["files_error"].is_null()
        && place["label"]
            .as_str()
            .is_some_and(|label| !label.is_empty())
        && place["pinned"] == true
        && place["expanded"] == true
        && place["status"].is_null()
        && value["files_listing_complete"] == true
        && value["files_archive_count"] == rows.iter().filter(|row| !row.ends_with('/')).count()
        && rows.contains(&RAR_INPUT_ROW)
        && visible.iter().all(|row| rows.contains(row))
        && [
            RAR_FIXTURE,
            RAR_REVIEW_TARGET,
            RAR_SAVED_COPY,
            LOCKED_FIXTURE,
            CREATED_STREAM,
        ]
        .iter()
        .all(|name| visible.contains(name))
        && visible
            .iter()
            .any(|row| row.to_ascii_lowercase().ends_with(".zip"))
        && !rows.iter().any(not_an_archive);
    if valid {
        Ok(())
    } else {
        Err(
            format!("79-files-sidebar-archives does not show the expected Files rows: {value}")
                .into(),
        )
    }
}

/// Scene 80: the Field Notes RAR after a program, opened through rars in
/// place of scene 79's saved copy. With nothing selected, the Info tab says
/// that the archive is self-extracting and starts where the program ends,
/// and lists the archive's rows of scene 71. Save keeps the program, so no
/// operation is unavailable.
fn validate_sfx_info_state(value: &Value) -> Result<()> {
    let valid = value["archive_open"] == true
        && value["archive_name"] == SFX_FIXTURE
        && value["snapshot_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
        && value["provider"] == "rars"
        && value["format"] == "rar"
        && value["entry_count"] == 7
        && value["selection_count"] == 0
        && value["selected_entry_name"].is_null()
        && value["preview_crc32_verified"] == false
        && value["entry_format_details"] == json!([])
        && value["inspector_visible"] == true
        && value["inspector_tab"] == 1
        && value["document_dirty"] == false
        && value["workspace_error"].is_null()
        && value["format_details"]
            == json!([
                "Version: RAR 5",
                "Self-extracting: Yes",
                SFX_ARCHIVE_START,
                "Solid: Yes",
                "Recovery record: Yes",
                "Content encryption: No",
                "Header encryption: No",
                "Dictionary: 1 MiB"
            ])
        && value["implementation"] == "Native Rust, bundled"
        && value["unavailable_reasons"] == json!([]);
    if valid {
        Ok(())
    } else {
        Err(format!(
            "80-sfx-archive-info lacks the self-extracting RAR's facts in the Info tab: {value}"
        )
        .into())
    }
}

/// Scene 105: the open of `SEARCH_FIXTURE` is still running, held after a
/// report of its search for the archive, and the status line shows that
/// report: some bytes read of all it will read, which is more than 1 MiB,
/// and their share.
fn validate_search_status_state(value: &Value) -> Result<()> {
    let search = &value["open_progress"];
    let scanned = search["bytes"].as_u64().unwrap_or(0);
    let total = search["total_bytes"].as_u64().unwrap_or(0);
    let valid = value["archive_open"] == false
        && value["snapshot_id"].is_null()
        && value["opening_archive"] == SEARCH_FIXTURE
        && value["open_running"] == true
        && value["workspace_error"].is_null()
        && total > 1 << 20
        && total >= SEARCH_STUB_BYTES as u64
        && (1..total).contains(&scanned)
        && value["workspace_status"].as_str().is_some_and(|status| {
            status.strip_prefix(SEARCH_STATUS).is_some_and(|bytes| {
                bytes.contains(" of ")
                    && bytes.ends_with(&format!("MiB ({}%)", scanned * 100 / total))
            })
        });
    if valid {
        Ok(())
    } else {
        Err(format!(
            "105-archive-search-status lacks a running search for the archive in the status line: {value}"
        )
        .into())
    }
}

/// Scene 118: the open of `LONG_TAR_FIXTURE` is still running, held after a
/// report with bytes decoded. The status line shows the share of the file
/// that was read and the bytes decoded, which have no total and no share.
fn validate_decoded_status_state(value: &Value) -> Result<()> {
    let progress = &value["open_progress"];
    let read = progress["bytes"].as_u64().unwrap_or(0);
    let total = progress["total_bytes"].as_u64().unwrap_or(0);
    let decoded = progress["decoded_bytes"].as_u64().unwrap_or(0);
    let valid = value["archive_open"] == false
        && value["snapshot_id"].is_null()
        && value["opening_archive"] == LONG_TAR_FIXTURE
        && value["open_running"] == true
        && value["workspace_error"].is_null()
        && (1..total).contains(&read)
        && decoded != 0
        && value["workspace_status"].as_str().is_some_and(|status| {
            status
                .strip_prefix("Reading archive metadata… ")
                .and_then(|status| status.split_once(&format!(" ({}%) · ", read * 100 / total)))
                .is_some_and(|(bytes, decoded)| {
                    bytes.contains(" of ")
                        && decoded.ends_with(" decoded")
                        && !decoded.contains('%')
                        && !decoded.contains(" of ")
                })
        });
    if valid {
        Ok(())
    } else {
        Err(
            format!("118-decoded-open-status lacks a running open with its decoded bytes: {value}")
                .into(),
        )
    }
}

fn validate_list_preparation_state(value: &Value) -> Result<()> {
    let count = &value["list_preparation"];
    let prepared = count["prepared"].as_u64().unwrap_or(0);
    let total = u64::from(PREPARATION_ENTRIES);
    let percentage = prepared.saturating_mul(100) / total;
    let valid = value["archive_open"] == false
        && value["snapshot_id"].is_null()
        && value["opening_archive"] == PREPARATION_FIXTURE
        && value["open_running"] == true
        && value["workspace_error"].is_null()
        && count["total"] == PREPARATION_ENTRIES
        && (1..total).contains(&prepared)
        && count["first_visible_row"] == many_entries::many_entries_name(0)
        && value["workspace_status"]
            == format!("Preparing the list… {prepared} of {total} entries ({percentage}%)");
    if valid {
        Ok(())
    } else {
        Err(format!("106-list-preparation lacks a running open, a partial count, or its first visible entry: {value}").into())
    }
}

/// Scenes 87 and 88: the TAR `tar_fixture` wrote, opened in one step
/// through the gzip around it. Scene 87 selects readings.csv and shows its
/// TAR rows and the text preview, which no checksum covers; scene 88 clears
/// the selection and shows the format, the compression and its check.
fn validate_tar_state(value: &Value, scene: &str) -> Result<()> {
    let entry = scene == "87-compressed-tar-entry";
    if entry {
        validate_inspector_layout(value, scene)?;
    }
    let common = value["archive_open"] == true
        && value["archive_name"] == TAR_FIXTURE
        && value["snapshot_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
        && value["provider"] == "tar-rs"
        && value["format"] == "tar-pax"
        && value["entry_count"] == 4
        && value["entry_crc32"].is_null()
        && value["preview_crc32_verified"] == false
        && value["inspector_visible"] == true
        && value["document_dirty"] == false
        && value["workspace_error"].is_null()
        && value["format_details"]
            == json!([
                "TAR format: PAX",
                "Compression: gzip stream",
                "Check: CRC-32 and size of each gzip member",
                "Stored name: Field Notes.tar",
                "Decoded size: 6 KiB (6,144 bytes)",
                "End of archive: Two zero blocks"
            ])
        && value["implementation"] == "Native Rust, bundled"
        && value["unavailable_reasons"] == json!([]);
    let shown = if entry {
        value["selected_entry_name"] == TAR_ENTRY
            && value["selection_count"] == 1
            && value["entry_codec"] == "deflate"
            && value["preview_bytes"] == TAR_FILES[1].1.len()
            && value["inspector_tab"] == 0
            && value["entry_format_details"]
                == json!([
                    "Member type: File",
                    "Header: USTAR",
                    "Name stored in: Header",
                    "Mode: 0644",
                    "Owner: 0",
                    "Group: 0",
                    "Modified (exact): 2025-11-30 00:00:00.25 UTC",
                    "Extended attributes: user.origin (7 bytes)",
                    "Header offset: 3072"
                ])
    } else {
        value["selected_entry_name"].is_null()
            && value["selection_count"] == 0
            && value["preview_bytes"].is_null()
            && value["entry_format_details"] == json!([])
            && value["inspector_tab"] == 1
    };
    if common && shown {
        Ok(())
    } else {
        Err(format!("{scene} lacks the compressed TAR's facts in the inspector: {value}").into())
    }
}

/// Scenes 87 and 88's PAX TAR in gzip: two folders and two files with
/// USTAR headers, each file after PAX records for its time to a quarter of
/// a second and one extended attribute. Owners are 0 and unnamed. The gzip
/// header names `Field Notes.tar`.
fn tar_fixture() -> Result<Vec<u8>> {
    let header = |path: &str, kind: tar::EntryType, mode: u32, size: u64| -> Result<tar::Header> {
        let mut header = tar::Header::new_ustar();
        header.set_path(path)?;
        header.set_entry_type(kind);
        header.set_mode(mode);
        header.set_size(size);
        header.set_mtime(TAR_MTIME);
        header.set_uid(0);
        header.set_gid(0);
        header.set_cksum();
        Ok(header)
    };
    let mut builder = tar::Builder::new(Vec::new());
    for folder in ["Field Notes/", "Field Notes/Data/"] {
        builder.append(
            &header(folder, tar::EntryType::Directory, 0o755, 0)?,
            std::io::empty(),
        )?;
    }
    let time = format!("{TAR_MTIME}.25");
    for (path, bytes) in TAR_FILES {
        builder.append_pax_extensions([
            ("mtime", time.as_bytes()),
            ("SCHILY.xattr.user.origin", b"capture".as_slice()),
        ])?;
        builder.append(
            &header(path, tar::EntryType::Regular, 0o644, bytes.len() as u64)?,
            bytes,
        )?;
    }
    let archive = builder.into_inner()?;
    let mut encoder = flate2::GzBuilder::new()
        .filename("Field Notes.tar")
        .mtime(TAR_MTIME as u32)
        .write(Vec::new(), flate2::Compression::default());
    encoder.write_all(&archive)?;
    Ok(encoder.finish()?)
}

/// Scene 118's TAR in gzip: one CSV file for each season with lines of one
/// length and numbers that change from line to line.
fn long_tar_fixture() -> Result<Vec<u8>> {
    let encoder = flate2::GzBuilder::new()
        .filename("Station Readings.tar")
        .mtime(TAR_MTIME as u32)
        .write(Vec::new(), flate2::Compression::fast());
    let mut builder = tar::Builder::new(encoder);
    let mut state = 0x2026_1211_u32;
    for path in LONG_TAR_MEMBERS {
        let mut bytes = Vec::with_capacity(LONG_TAR_LINES * LONG_TAR_LINE_BYTES);
        for line in 0..LONG_TAR_LINES {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            writeln!(
                bytes,
                "{line:08},station-{:02},{:04},{:03}",
                state >> 28,
                (state >> 12) % 10_000,
                (state >> 4) % 1_000
            )?;
        }
        let mut header = tar::Header::new_ustar();
        header.set_path(path)?;
        header.set_entry_type(tar::EntryType::Regular);
        header.set_mode(0o644);
        header.set_size(bytes.len() as u64);
        header.set_mtime(TAR_MTIME);
        header.set_uid(0);
        header.set_gid(0);
        header.set_cksum();
        builder.append(&header, bytes.as_slice())?;
    }
    Ok(builder.into_inner()?.finish()?)
}

fn validate_save_review(value: &Value, expired: bool) -> Result<()> {
    if value["archive_open"] != true
        || value["archive_name"] != "workspace-demo.zip"
        || value["snapshot_id"].as_str().is_none_or(str::is_empty)
        || value["staged_rename"] != "Revised.txt"
    {
        return Err("Save review lost the original ZIP or staged rename".into());
    }
    let review = &value["save_review"];
    if expired {
        if !review.is_null()
            || (value["os"] != "windows" && value["viewport"]["focused"] != true)
            || value["workspace_status"]
                != "The archive was not saved. Your changes are still staged."
            || value["workspace_error"]
                != "The save review expired. Repeat the original save command."
        {
            return Err("the parent did not regain focus with the expected Save expiry".into());
        }
    } else if review["question"] != "Replace this file?"
        || review["actions"] != json!(["Replace File"])
        || !review["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains(SAVE_REVIEW_TARGET))
        || !value["workspace_error"].is_null()
    {
        return Err("the native Save review did not identify the replacement target".into());
    } else if review["default_button"] != "Cancel" {
        return Err("the Save review that replaces a file did not make Cancel the default".into());
    }
    Ok(())
}

fn agenda_review_has_metadata(review: &Value, entry: &str) -> bool {
    let zip_mode = format!("ZIP mode {AGENDA_ZIP_MODE:04o}");
    ["detail", "details"].iter().any(|key| {
        review[*key].as_str().is_some_and(|text| {
            text.lines().any(|line| {
                line.contains(entry)
                    && line.contains("1970-01-01 00:16:40 UTC only")
                    && line.contains(AGENDA_SOURCE_LABEL)
                    && line.contains(&zip_mode)
            })
        })
    })
}

fn validate_add_state(value: &Value, scene: &str) -> Result<()> {
    let staged = scene == "54-add-staged";
    let archive_name = if scene == "122-editor-add-review" {
        EDITOR_SOURCE
    } else {
        "workspace-demo.zip"
    };
    if value["archive_open"] != true
        || value["archive_name"] != archive_name
        || value["snapshot_id"].as_str().is_none_or(str::is_empty)
        || !value["outline_rows"].as_array().is_some_and(|rows| {
            rows.iter().any(|row| row == "README.txt")
                && rows.iter().all(Value::is_string)
                && rows.iter().filter(|row| *row == "Agenda.txt").count() == usize::from(staged)
        })
    {
        return Err("Add capture lost the visible, unedited archive outline".into());
    }
    let review = &value["add_review"];
    if matches!(
        scene,
        "48-add-review" | "53-add-picked-review" | "122-editor-add-review"
    ) {
        if review["question"] != "Add and Replace"
            || review["actions"] != json!(["Stage Changes"])
            || !review["detail"].as_str().is_some_and(|detail| {
                detail.contains("Archive root")
                    && detail.contains("1 added, 0 replaced")
                    && detail.contains("ZIP write limits · No Limits")
            })
            || !agenda_review_has_metadata(review, "Add · Agenda.txt")
        {
            return Err(
                "native Add review lacks the archive scope or the reviewed input metadata".into(),
            );
        }
    } else if !review.is_null()
        || (staged && value["disk_input_staged"] != true)
        || (scene == "52-add-picker" && value["native_picker_pending"] != true)
        || (scene == "49-add-cancelled" && value["workspace_status"] != "The archive is unchanged.")
    {
        return Err("the Add capture retained the review or missed the Cancel result".into());
    }
    Ok(())
}

/// Scene 45 opens the cut-off copy of the demo archive from the empty
/// window: the alert says it is incomplete, offers Scan for Entries first
/// and attaches the technical reason; the shell adds Cancel itself.
fn validate_open_failure_state(value: &Value) -> Result<()> {
    let scan = if value["os"] == "windows" {
        "Scan for entries"
    } else {
        "Scan for Entries"
    };
    let failure = &value["open_failure"];
    let actions = failure["actions"].as_array();
    if value["archive_open"] == false
        && value["archive_name"] == INCOMPLETE_FIXTURE
        && failure["question"] == format!("“{INCOMPLETE_FIXTURE}” is incomplete.").as_str()
        && failure["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains("download or copy did not finish"))
        && failure["details"] == true
        && actions.is_some_and(|actions| {
            actions.first().is_some_and(|first| first == scan)
                && !actions.iter().any(|action| action == "Cancel")
        })
        && value["workspace_status"] == failure["question"]
        // The alert shows the technical reason under Details; no error bar
        // repeats it behind the sheet (#504).
        && value["workspace_error"].is_null()
    {
        Ok(())
    } else {
        Err("the open-failure alert does not describe the cut-off download".into())
    }
}

/// Scene 82 opens the image with the demo archive appended from the empty
/// window: the alert says the file has an archive inside it, names the ZIP
/// by where it starts, keeps its interpretation ID for Details and offers
/// Open as ZIP first; nothing opens until it is chosen.
fn validate_open_as_state(value: &Value) -> Result<()> {
    let failure = &value["open_failure"];
    let actions = failure["actions"].as_array();
    let id = format!("the ZIP archive at byte {OPEN_AS_OFFSET_TEXT}");
    if value["archive_open"] == false
        && value["archive_name"] == OPEN_AS_FIXTURE
        && failure["question"] == format!("“{OPEN_AS_FIXTURE}” has an archive inside it.").as_str()
        && failure["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains(&id))
        && failure["details"] == true
        && actions.is_some_and(|actions| {
            actions.first().is_some_and(|first| first == "Open as ZIP")
                && !actions.iter().any(|action| action == "Cancel")
        })
        && value["workspace_status"] == failure["question"]
        // The alert asks; no error bar repeats it behind the sheet.
        && value["workspace_error"].is_null()
    {
        Ok(())
    } else {
        Err("the Open As alert does not offer the appended ZIP".into())
    }
}

/// Scene 169 opens a PDF from the empty window: the alert says that it is no
/// archive but that ArcForge can look inside, and offers that first (#1072).
/// The application for documents follows, if the platform lists one.
fn validate_pdf_alert_state(value: &Value) -> Result<()> {
    let failure = &value["open_failure"];
    let windows = value["os"] == "windows";
    let actions: Vec<&str> = failure["actions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let (contents, open) = if windows {
        ("Look inside", "Open in default app")
    } else {
        ("Look Inside", "Open in Default App")
    };
    if value["archive_open"] == false
        && value["archive_name"] == PDF_FIXTURE
        && failure["question"]
            == format!("“{PDF_FIXTURE}” is not an archive, but ArcForge can look inside.").as_str()
        && failure["detail"]
            .as_str()
            .is_some_and(|detail| detail.starts_with("This is a PDF document."))
        && failure["details"] == true
        && actions.len() == 2
        && actions[0] == contents
        && (actions[1] == open || actions[1].starts_with("Show in"))
        && value["workspace_status"] == failure["question"]
        && value["workspace_error"].is_null()
    {
        Ok(())
    } else {
        Err(format!("the alert for a PDF does not offer the files in it: {value}").into())
    }
}

/// Scene 86 opens the first volume of a set whose second volume is not
/// beside it, from the empty window: the alert names the missing volume and
/// offers Choose File… first, which opens the platform's open panel; nothing
/// opens until the volume is there.
fn validate_missing_volume_state(value: &Value) -> Result<()> {
    let failure = &value["open_failure"];
    let actions = failure["actions"].as_array();
    let choose = if value["os"] == "windows" {
        "Choose file…"
    } else {
        "Choose File…"
    };
    if value["archive_open"] == false
        && value["archive_name"] == MISSING_VOLUME_FIXTURE
        && failure["question"]
            == format!("“{MISSING_VOLUME_FIXTURE}” needs its volume 2, which is missing.").as_str()
        && failure["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains(&format!("“{MISSING_VOLUME_NAME}”")))
        && failure["details"] == true
        && actions.is_some_and(|actions| {
            actions.first().is_some_and(|first| first == choose)
                && !actions.iter().any(|action| action == "Cancel")
        })
        && value["workspace_status"] == failure["question"]
    {
        Ok(())
    } else {
        Err("the missing-volume alert does not name the volume or offer Choose File…".into())
    }
}

/// Scene 85: the six-volume solid set, opened from its last volume in place
/// of scene 80's archive. With nothing selected, the Info tab lists every
/// volume with its size, the one that was opened, and that the set is
/// solid; saving is unavailable because the set is read only.
fn validate_volume_set_info_state(value: &Value) -> Result<()> {
    let files: Vec<String> = (1..=VOLUME_SET_PARTS)
        .map(|part| format!("{part}. {VOLUME_SET_STEM}.part{part:02}.rar ("))
        .collect();
    let rows = value["format_details"].as_array();
    let row = |label: &str| {
        rows.and_then(|rows| {
            rows.iter()
                .filter_map(Value::as_str)
                .find_map(|row| row.strip_prefix(label))
        })
    };
    let valid = value["archive_open"] == true
        && value["archive_name"] == VOLUME_SET_FIXTURE
        && value["snapshot_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
        && value["provider"] == "rars"
        && value["format"] == "rar"
        && value["entry_count"] == 2
        && value["selection_count"] == 0
        && value["selected_entry_name"].is_null()
        && value["entry_format_details"] == json!([])
        && value["inspector_visible"] == true
        && value["inspector_tab"] == 1
        && value["document_dirty"] == false
        && value["workspace_error"].is_null()
        && row("Version: ") == Some("RAR 5")
        && row("Volume files: ").is_some_and(|listed| {
            listed.split("; ").count() == VOLUME_SET_PARTS
                && listed
                    .split("; ")
                    .zip(&files)
                    .all(|(listed, expected)| listed.starts_with(expected.as_str()))
        })
        && row("Opened from: ")
            == Some(format!("volume {VOLUME_SET_PARTS} ({VOLUME_SET_FIXTURE})").as_str())
        && row("Solid: ") == Some("Yes")
        && value["implementation"] == "Native Rust, bundled"
        // A volume set is read only, so saving is unavailable.
        && value["unavailable_reasons"]
            .as_array()
            .is_some_and(|reasons| !reasons.is_empty());
    if valid {
        Ok(())
    } else {
        Err(
            format!("85-volume-set-info lacks the volume set's rows in the Info tab: {value}")
                .into(),
        )
    }
}

/// Copy scene 85's six volumes and scene 86's two into `VOLUME_FOLDER`,
/// renamed, decode scene 91's set without its second volume, write scene
/// 92's damaged RAR, and return each file's name and SHA-256.
fn write_volume_fixtures(root: &Path, directory: &Path) -> Result<Value> {
    let folder = directory.join(VOLUME_FOLDER);
    fs::create_dir(&folder)?;
    let mut copies = Vec::new();
    for part in 1..=VOLUME_SET_PARTS {
        copies.push((
            format!("{VOLUME_SET_SOURCE}.part{part:02}.rar"),
            format!("{VOLUME_SET_STEM}.part{part:02}.rar"),
        ));
    }
    for part in [1, 3] {
        copies.push((
            format!("{MISSING_VOLUME_SOURCE}.part{part}.rar"),
            format!("Holiday.part{part}.rar"),
        ));
    }
    let mut hashes = serde_json::Map::new();
    for (source, name) in copies {
        let copy = folder.join(&name);
        fs::copy(root.join(source), &copy)?;
        hashes.insert(name, json!(file_sha256(&copy)?));
    }
    let set = decode_named_hex(include_str!(
        "../../tests/fixtures/rar-recovery-volumes.hex"
    ))?;
    for name in RECOVERY_SET_FILES {
        let (_, bytes) = set
            .iter()
            .find(|(file, _)| file == name)
            .ok_or_else(|| format!("{RECOVERY_SET_SOURCE} lacks {name}"))?;
        let file = folder.join(name);
        fs::write(&file, bytes)?;
        hashes.insert(name.to_owned(), json!(file_sha256(&file)?));
    }
    let mut damaged = fs::read(root.join(REPAIR_SOURCE))?;
    *damaged
        .get_mut(REPAIR_DAMAGED_OFFSET)
        .ok_or_else(|| format!("{REPAIR_SOURCE} is too short to damage"))? ^= REPAIR_DAMAGE_MASK;
    let file = folder.join(REPAIR_FIXTURE);
    fs::write(&file, damaged)?;
    hashes.insert(REPAIR_FIXTURE.to_owned(), json!(file_sha256(&file)?));
    Ok(Value::Object(hashes))
}

/// The files of a committed hex fixture that holds several: each file's
/// name on a line of its own, then its bytes in hex.
fn decode_named_hex(text: &str) -> Result<Vec<(String, Vec<u8>)>> {
    let mut files: Vec<(String, String)> = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.contains('.') {
            files.push((line.to_owned(), String::new()));
        } else if let Some((_, hex)) = files.last_mut() {
            hex.push_str(line);
        } else if !line.is_empty() {
            return Err("a named hex fixture must start with a file name".into());
        }
    }
    files
        .into_iter()
        .map(|(name, hex)| Ok((name, decode_hex(&hex)?)))
        .collect()
}

/// The volume fixtures keep their bytes, the missing volumes stay missing,
/// and the folder holds nothing else: no stage and no rebuilt volume. Once
/// scene 92 has repaired its RAR, `repaired` is the SHA-256 the copy must
/// have, that of the archive before it was damaged; the copy is the one
/// file the folder may gain.
fn verify_volume_fixtures(directory: &Path, hashes: &Value, repaired: Option<&str>) -> Result<()> {
    let folder = directory.join(VOLUME_FOLDER);
    let hashes = hashes
        .as_object()
        .ok_or("the volume fixtures have no recorded hashes")?;
    for (name, hash) in hashes {
        if file_sha256(&folder.join(name))? != hash.as_str().unwrap_or_default() {
            return Err(format!("the capture changed {VOLUME_FOLDER}/{name}").into());
        }
    }
    for missing in [MISSING_VOLUME_NAME, RECOVERY_SET_MISSING] {
        if folder.join(missing).try_exists()? {
            return Err(format!("{missing} appeared during the capture").into());
        }
    }
    let copy = folder.join(REPAIRED_COPY);
    match repaired {
        Some(_) if !copy.try_exists()? => {
            return Err(format!("the repair did not write {REPAIRED_COPY}").into());
        }
        Some(hash) if file_sha256(&copy)? != hash => {
            return Err(
                format!("{REPAIRED_COPY} differs from the archive before it was damaged").into(),
            );
        }
        None if copy.try_exists()? => {
            return Err(format!("{REPAIRED_COPY} appeared before scene 92").into());
        }
        _ => {}
    }
    reject_save_staging(&folder)?;
    let mut others = Vec::new();
    for entry in fs::read_dir(&folder)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if !hashes.contains_key(&name) && (repaired.is_none() || name != REPAIRED_COPY) {
            others.push(name);
        }
    }
    if !others.is_empty() {
        others.sort_unstable();
        return Err(format!("the capture left {others:?} in {VOLUME_FOLDER}").into());
    }
    Ok(())
}

/// Scene 74 opens rars's RAR whose headers are encrypted in place of the
/// clean RAR of scenes 70 to 73, and the platform's prompt asks for its
/// password. Scene 81 opens it with a wrong password; the archive's check
/// value refuses it and the prompt asks again. The observer cancels each
/// prompt. The wrong password itself appears nowhere in the record.
fn validate_password_state(value: &Value, scene: &str) -> Result<()> {
    let retry = scene == "81-wrong-password-retry";
    let heading = format!("Enter the password for “{LOCKED_FIXTURE}”.");
    let detail = if retry {
        "The password is not correct. Try again."
    } else {
        "Its list of files is encrypted. ArcForge keeps the password only while the archive is open."
    };
    let prompt = &value["password_prompt"];
    if value.to_string().contains(WRONG_PASSWORD) {
        return Err(format!("{scene} recorded the wrong password it opened with").into());
    }
    if value["archive_open"] == false
        && value["archive_name"] == LOCKED_FIXTURE
        && prompt["heading"] == heading.as_str()
        && prompt["detail"] == detail
        && prompt["retry"] == retry
        && prompt["field"] == "Password"
        && prompt["confirm"].is_null()
        && prompt["buttons"] == json!(["OK", "Cancel"])
        && value["workspace_status"] == heading.as_str()
        && value["workspace_error"].is_null()
        && value["open_failure"].is_null()
    {
        Ok(())
    } else {
        Err(format!("{scene} did not present the expected password prompt").into())
    }
}

fn validate_editor_staged_source(handoff: &Value, staged: &Value) -> Result<()> {
    // Approving an external edit revalidates the source and assigns it a new snapshot ID.
    let original = handoff["metadata_revision"]
        .as_str()
        .filter(|revision| !revision.is_empty());
    if original.is_some() && original == staged["source_metadata_revision"].as_str() {
        Ok(())
    } else {
        Err("the staged edits did not stay in the newly created editor ZIP".into())
    }
}

fn validate_editor_edits(value: &Value, scene: &str) -> Result<()> {
    let expected_deletions = usize::from(scene == "123-editor-edits");
    if value["archive_open"] == true
        && value["archive_name"] == EDITOR_SOURCE
        && value["snapshot_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
        && value["pending_renames"] == 1
        && value["pending_deletions"] == expected_deletions
        && value["source_changed"] == false
        && value["workspace_error"].is_null()
    {
        Ok(())
    } else {
        Err(format!("editor ZIP scene did not stage or undo the expected edits in {scene}").into())
    }
}

fn validate_editor_extraction(value: &Value, scene: &str) -> Result<()> {
    let record = &value["editor_extraction"];
    let valid = if scene == "125-editor-extract-review" {
        record["question"] == "Review Extraction Metadata"
            && record["actions"][0] == "Extract with Metadata"
            && record["default_button"] == "Extract with Metadata"
            && record["files_written"].is_null()
    } else {
        let permissions = if value["os"] == "windows" { 0 } else { 5 };
        record["question"] == "Extraction complete"
            && record["actions"] == json!([case_of(value, "Copy Destination")])
            && record["default_button"] == "Done"
            && record["files_written"] == 4
            && record["directories_created"] == 1
            && record["modification_times_restored"] == 5
            && record["permissions_restored"] == permissions
    };
    if valid
        && value["snapshot_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
        && record["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains(EDITOR_EXTRACTED))
    {
        Ok(())
    } else {
        Err(format!("invalid native editor extraction evidence for {scene}: {record}").into())
    }
}

fn validate_editor_update(value: &Value) -> Result<()> {
    let update = &value["editor_update"];
    if value["archive_open"] == true
        && value["snapshot_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
        && update["question"]
            == "Do you want to update “Guide.txt” in “workspace-editor-source.zip”?"
        && update["detail"]
            .as_str()
            .is_some_and(|detail| detail.ends_with("Not Now asks again after the next change."))
        && update["actions"] == json!(["Update", "Stop Watching", "Not Now"])
        && update["default_button"] == "Update"
        && update["kind"] == "question"
    {
        Ok(())
    } else {
        Err("the native editor prompt did not offer to stage the pending file".into())
    }
}

/// Scene 83 changes one of scene 10's copies of Handbook.txt, as another
/// app would, and quits: the alert asks whether to keep the changes, and
/// the unchanged copy is already gone. Scene 84 leaves a session folder
/// with a changed copy of scene 80's readings.csv, and the startup scan
/// offers it. Both alerts end with Cancel, which the observer chooses.
fn validate_temporary_alert_state(value: &Value, scene: &str) -> Result<()> {
    let alert = &value["temporary_alert"];
    let detail = alert["detail"].as_str().unwrap_or_default();
    let valid = if scene == "83-changed-copy-question" {
        value["archive_name"] == "workspace-demo.zip"
            && alert["file_name"] == "Handbook.txt"
            && alert["question"] == "Do you want to keep the changes made to “Handbook.txt”?"
            && detail.starts_with(
                "It was opened from “workspace-demo.zip” and changed in another app. ArcForge deletes its temporary copies when it quits.",
            )
            && detail.ends_with("Keep moves the file to a place you choose; the archive is not changed.")
            && alert["actions"] == json!(["Keep…", "Delete"])
            && alert["quitting"] == true
            && alert["held_copies"] == 0
            && alert["unchanged_copy_removed"] == true
            && alert["abandoned_session"].is_null()
    } else {
        value["archive_name"] == SFX_FIXTURE
            && alert["file_name"] == "readings.csv"
            && alert["question"]
                == "Do you want to recover 1 file from a session that ended unexpectedly?"
            && detail.contains(&format!("“readings.csv” from “{SFX_FIXTURE}”"))
            && detail.ends_with("Recover moves them to a folder you choose. Discard deletes them.")
            && alert["actions"] == json!(["Recover…", "Discard"])
            && alert["quitting"] == false
            // Scene 83's copy, unchanged again, which the window keeps.
            && alert["held_copies"] == 1
            && alert["abandoned_session"].as_str().is_some_and(|name| {
                name.strip_prefix("session-").is_some_and(|id| {
                    id.len() == 32 && id.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
                })
            })
    };
    if valid
        && value["archive_open"] == true
        && alert["kind"] == "warning"
        && alert["destructive"] == 1
        && alert["copies"] == 1
        && value["workspace_error"].is_null()
    {
        Ok(())
    } else {
        Err(format!("{scene} did not present the expected alert about temporary copies").into())
    }
}

/// Scene 46 tests the demo archive with one damaged file: the alert names
/// it, carries the error icon, offers to select it and ends with OK.
fn validate_test_failure_state(value: &Value) -> Result<()> {
    let select = if value["os"] == "windows" {
        "Select damaged entries"
    } else {
        "Select Damaged Entries"
    };
    let failure = &value["test_failure"];
    if value["archive_open"] == true
        && value["archive_name"] == DAMAGED_FIXTURE
        && failure["question"] == format!("“{DAMAGED_FIXTURE}” has a damaged entry.").as_str()
        && failure["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains("incomplete or wrong"))
        && failure["details"]
            .as_str()
            .is_some_and(|details| details.starts_with(&format!("{DAMAGED_ENTRY}: ")))
        && failure["actions"] == json!([select])
        && failure["kind"] == "error"
        && failure["dismiss"] == "OK"
        && value["workspace_status"]
            .as_str()
            .is_some_and(|status| status.contains("1 damaged entry"))
    {
        Ok(())
    } else {
        Err("the test alert does not report the damaged demo entry".into())
    }
}

/// Scenes 89 and 90: from scene 88's TAR, New Archive plans the Station Log
/// folder; the capture chooses RAR 5, Normal, Not Solid, 100 MB volumes and
/// Recovery… before any of those dialogs is shown. Scene 89 asks for a
/// recovery record. The observer cancels, which goes back to the review;
/// the capture chooses Recovery… and 3% again, and scene 90 asks for
/// recovery volumes. The observer cancels again and the capture ends New
/// Archive, so no RAR is written.
fn validate_new_rar_recovery_state(value: &Value, scene: &str) -> Result<()> {
    if value["archive_open"] != true
        || value["archive_name"] != TAR_FIXTURE
        || value["snapshot_id"].as_str().is_none_or(str::is_empty)
        || value["document_dirty"] != false
        || !value["staged_path"].is_null()
        || !value["workspace_error"].is_null()
    {
        return Err(format!("{scene} has the wrong document, edits or error").into());
    }
    let review = &value["new_archive_review"];
    let detail = review["detail"].as_str().unwrap_or_default();
    let valid = review["kind"] == "question"
        && review["details"].is_null()
        && match scene {
            "89-new-rar-recovery-record" => {
                review["question"] == case_of(value, "Recovery Record")
                    && review["actions"]
                        == cased(value, &["No Recovery Record", "3%", "Other Percentages…"])
                    && review["default_button"] == case_of(value, "No Recovery Record")
                    // "Repair archive" in Windows' sentence case.
                    && detail.to_lowercase().contains("archive > repair archive")
                    && detail.contains("Each volume of a set gets its own.")
            }
            "90-new-rar-recovery-volumes" => {
                review["question"] == case_of(value, "Recovery Volumes")
                    && review["actions"]
                        == cased(
                            value,
                            &[
                                "No Recovery Volumes",
                                "10% of the Volumes",
                                "Other Percentages…",
                            ],
                        )
                    && review["default_button"] == case_of(value, "No Recovery Volumes")
                    && detail.contains("Archive.part01.rev")
                    && detail.to_lowercase().contains("archive > rebuild volumes")
            }
            _ => false,
        };
    if !valid {
        return Err(format!("{scene} did not present the expected RAR recovery step").into());
    }
    Ok(())
}

/// Scene 91: from the empty window, the set in `VOLUME_FOLDER` whose second
/// volume is missing is checked against its two recovery volumes, as
/// Rebuild Volumes… in the alert about the missing volume does. The alert
/// names the missing volume and offers Rebuild, which writes it beside the
/// set, and Rebuild into Folder…; the observer cancels. Scene 92 opens the
/// damaged RAR beside it and repairs it with Archive > Repair Archive… into
/// the name the save panel suggests: the report says what was repaired and
/// offers to open the copy or show it, and the observer chooses OK.
fn validate_rar_recovery_state(value: &Value, scene: &str) -> Result<()> {
    let os = value["os"].as_str().unwrap_or_default();
    let alert = &value["recovery_alert"];
    let detail = alert["detail"].as_str().unwrap_or_default();
    let details = alert["details"].as_str().unwrap_or_default();
    let status = value["workspace_status"].as_str().unwrap_or_default();
    let valid = alert["kind"] == "question"
        && value["native_picker_pending"] == false
        && match scene {
            "91-rebuild-volumes-check" => {
                let into = if os == "windows" {
                    "Rebuild into folder…"
                } else {
                    "Rebuild into Folder…"
                };
                value["archive_open"] == false
                    && value["archive_name"] == RECOVERY_SET_FIXTURE
                    && alert["question"]
                        == format!("Rebuild the missing volume of “{RECOVERY_SET_FIXTURE}”?")
                            .as_str()
                    && detail.starts_with(&format!("Missing: “{RECOVERY_SET_MISSING}”."))
                    && detail.contains(&format!(
                        "Rebuild writes it into “{VOLUME_FOLDER}”, beside the set, and changes no file of the set."
                    ))
                    && !details.is_empty()
                    && alert["actions"] == json!(["Rebuild", into])
                    && alert["dismiss"] == "Cancel"
                    && alert["default_button"] == "Rebuild"
                    && value["recovery_written"] == json!([])
                    // The status is the check's summary, which the detail
                    // repeats.
                    && status.starts_with("Of 4 volumes, 1 missing;")
                    && detail.contains(status)
            }
            "92-repair-result" => {
                let (open, show) = match os {
                    "windows" => ("Open repaired archive", "Open file location"),
                    "macos" => ("Open Repaired Archive", "Show in Finder"),
                    _ => ("Open Repaired Archive", "Show in Folder"),
                };
                value["archive_open"] == true
                    && value["archive_name"] == REPAIR_FIXTURE
                    && alert["question"] == format!("Repaired “{REPAIR_FIXTURE}”.").as_str()
                    && detail.starts_with("Repaired damaged data")
                    && detail.contains(&format!(
                        "The copy is “{REPAIRED_COPY}” in “{VOLUME_FOLDER}”; “{REPAIR_FIXTURE}” was not changed."
                    ))
                    && details.ends_with(REPAIRED_COPY)
                    && alert["actions"] == json!([open, show])
                    && alert["dismiss"] == "OK"
                    && alert["default_button"] == "OK"
                    && value["recovery_written"] == json!([REPAIRED_COPY])
                    && status
                        == format!(
                            "Wrote the repaired copy “{REPAIRED_COPY}” · “{REPAIR_FIXTURE}” unchanged"
                        )
            }
            _ => false,
        };
    if !valid {
        return Err(
            format!("{scene} did not present the expected RAR recovery alert: {value}").into(),
        );
    }
    Ok(())
}

/// The bytes of a committed hex fixture; whitespace carries no meaning.
fn decode_hex(text: &str) -> Result<Vec<u8>> {
    let hex: String = text.split_whitespace().collect();
    if !hex.len().is_multiple_of(2) || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("a hex fixture must hold whole bytes".into());
    }
    Ok((0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16))
        .collect::<std::result::Result<_, _>>()?)
}

/// Write the folder scene 155 plans: [`LINK_INPUT_FILE`] and the symbolic
/// links of [`LINK_INPUT_LINKS`]. A link that cannot be made fails the run
/// here, rather than letting scene 155 capture a review without links.
fn write_link_input(directory: &Path) -> Result<()> {
    let folder = directory.join(LINK_INPUT);
    fs::create_dir(&folder)?;
    fs::write(folder.join(LINK_INPUT_FILE.0), LINK_INPUT_FILE.1)?;
    for (name, target, _) in LINK_INPUT_LINKS {
        let link = folder.join(name);
        make_link(target, &link).map_err(|error| {
            format!(
                "scene 155 needs symbolic links, and {} could not be made as a link to {target}: {error}{}",
                link.display(),
                if cfg!(windows) {
                    " (Windows lets an administrator, or Developer Mode, create them)"
                } else {
                    ""
                }
            )
        })?;
    }
    if !link_input_intact(directory)? {
        return Err(format!("{LINK_INPUT} does not hold the file and the links just made").into());
    }
    Ok(())
}

#[cfg(unix)]
fn make_link(target: &str, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(windows)]
fn make_link(target: &str, link: &Path) -> std::io::Result<()> {
    std::os::windows::fs::symlink_file(target, link)
}

/// Whether [`LINK_INPUT`] still holds its file with its bytes, and a
/// symbolic link for each of [`LINK_INPUT_LINKS`], the relative one to
/// the file.
fn link_input_intact(directory: &Path) -> Result<bool> {
    let folder = directory.join(LINK_INPUT);
    if fs::read(folder.join(LINK_INPUT_FILE.0))? != LINK_INPUT_FILE.1 {
        return Ok(false);
    }
    for (name, target, _) in LINK_INPUT_LINKS {
        let link = folder.join(name);
        if !fs::symlink_metadata(&link)?.file_type().is_symlink() {
            return Ok(false);
        }
        if target == LINK_INPUT_FILE.0 && fs::read_link(&link)? != Path::new(target) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The RAR scenes leave the RAR fixtures, the planned folder and the Save
/// review target as they were. Scene 73's review and scene 76's review are
/// canceled, so the only RAR they write is scene 78's saved copy.
fn verify_rar_inputs(
    directory: &Path,
    locked_hash: &str,
    target_hash: &str,
    saved: bool,
) -> Result<()> {
    let mut expected = vec![RAR_FIXTURE, LOCKED_FIXTURE, RAR_REVIEW_TARGET];
    if saved {
        expected.push(RAR_SAVED_COPY);
    }
    expected.sort_unstable();
    let mut archives = Vec::new();
    for entry in fs::read_dir(directory)? {
        let name = entry?.file_name();
        if name
            .as_encoded_bytes()
            .to_ascii_lowercase()
            .ends_with(b".rar")
        {
            archives.push(name);
        }
    }
    archives.sort_unstable();
    if archives != expected
        || file_sha256(&directory.join(RAR_FIXTURE))? != RAR_FIXTURE_SHA256
        || file_sha256(&directory.join(LOCKED_FIXTURE))? != locked_hash
        || file_sha256(&directory.join(RAR_REVIEW_TARGET))? != target_hash
    {
        return Err("the RAR scenes changed a fixture or wrote a RAR archive".into());
    }
    for (name, bytes) in RAR_INPUT_FILES {
        if fs::read(directory.join(RAR_INPUT).join(name))? != bytes {
            return Err("the RAR walkthrough changed its input folder".into());
        }
    }
    Ok(())
}

/// The program in front of scene 80's RAR, `SFX_STUB_BYTES` long: a DOS
/// header's "MZ" and its pointer to a "PE\0\0" signature, then zeros. Like
/// the core tests' stubs it only starts the way a Windows program does, so
/// the archive is found after it; it runs nothing and holds no RAR
/// signature.
fn sfx_stub() -> Vec<u8> {
    program_stub(SFX_STUB_BYTES)
}

/// The same start of a program, then zeros to `length` bytes: scene 105's
/// program is long enough to make the search for the archive report.
fn program_stub(length: usize) -> Vec<u8> {
    let mut stub = vec![0; length];
    stub[..2].copy_from_slice(b"MZ");
    stub[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
    stub[0x80..0x84].copy_from_slice(b"PE\0\0");
    stub
}

/// The self-extracting RAR `name` of scene 80 or 101 keeps the bytes
/// recorded before the run, and no save left its private stage beside it.
fn verify_program_fixture(directory: &Path, name: &str, hash: &str) -> Result<()> {
    if file_sha256(&directory.join(name))? != hash {
        return Err(format!("the capture changed {name}").into());
    }
    reject_save_staging(directory)
}

/// Scene 79's rows name what the capture folder holds: each folder row is
/// a folder there and each other row a file, and every visible folder and
/// every ZIP, RAR and XZ file in the folder has a row. A name starting with
/// a dot need not have one: Files hides it on macOS and Linux.
fn verify_files_sidebar_rows(directory: &Path, value: &Value) -> Result<()> {
    let rows = value["files_rows"]
        .as_array()
        .and_then(|rows| rows.iter().map(Value::as_str).collect::<Option<Vec<_>>>())
        .ok_or("scene 79 does not record the Files rows")?;
    for row in &rows {
        let (name, folder) = row
            .strip_suffix('/')
            .map_or((*row, false), |name| (name, true));
        let metadata = fs::metadata(directory.join(name)).map_err(|error| {
            format!("Files lists {row}, which the capture folder lacks: {error}")
        })?;
        if folder != metadata.is_dir() || (!folder && !metadata.is_file()) {
            return Err(format!("Files lists {row} as the wrong kind of item").into());
        }
    }
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str().filter(|name| !name.starts_with('.')) else {
            continue;
        };
        let kind = entry.file_type()?;
        let lower = name.to_ascii_lowercase();
        let missing = if kind.is_dir() {
            !rows.contains(&format!("{name}/").as_str())
        } else {
            kind.is_file()
                && [".zip", ".rar", ".xz", ".gz"]
                    .iter()
                    .any(|extension| lower.ends_with(extension))
                && !rows.contains(&name)
        };
        if missing {
            return Err(format!("Files does not list {name} from the capture folder").into());
        }
    }
    Ok(())
}

/// Invert one byte in the middle of `name`'s data, so its CRC no longer
/// matches. Returns the byte's offset.
fn damage_entry(bytes: &mut [u8], name: &[u8]) -> Result<usize> {
    let header = (0..bytes.len().saturating_sub(30))
        .find(|&offset| {
            bytes[offset..].starts_with(b"PK\x03\x04")
                && usize::from(u16::from_le_bytes([bytes[offset + 26], bytes[offset + 27]]))
                    == name.len()
                && bytes[offset + 30..].starts_with(name)
        })
        .ok_or("the demo fixture has no local header for the damaged entry")?;
    let field = |at: usize| u16::from_le_bytes([bytes[header + at], bytes[header + at + 1]]);
    let compressed = u32::from_le_bytes([
        bytes[header + 18],
        bytes[header + 19],
        bytes[header + 20],
        bytes[header + 21],
    ]) as usize;
    if compressed < 2 {
        return Err("the damaged entry has no data to change".into());
    }
    let data = header + 30 + usize::from(field(26)) + usize::from(field(28));
    let offset = data + compressed / 2;
    let byte = bytes
        .get_mut(offset)
        .ok_or("the damaged entry's data is outside the fixture")?;
    *byte ^= 0xff;
    Ok(offset)
}

fn validate_file_panel(value: &Value, scene: &str) -> Result<u32> {
    let opening = scene == "04-open-panel";
    let class = if opening {
        "NSOpenPanel"
    } else {
        "NSSavePanel"
    };
    let panel = &value["native_panel"];
    let window = panel["window_id"]
        .as_u64()
        .and_then(|id| u32::try_from(id).ok());
    let parent = panel["parent_window_id"]
        .as_u64()
        .and_then(|id| u32::try_from(id).ok());
    if !valid_source(value, scene)
        || value["os"] != "macos"
        || value["capture_kind"] != "native-panel-request"
        || value["archive_open"].as_bool() != Some(!opening)
        || value["native_picker_pending"] != true
        || value["native_shell_attached"] != true
        || value["native_window_id"].as_u64() != parent.map(u64::from)
        || value["rendered_frames_after_ready"] != 0
        || !value["pixel_dimensions"].is_null()
        || (opening && !value["snapshot_id"].is_null())
        || panel["class"] != class
        || window.is_none_or(|id| id == 0)
        || parent.is_none_or(|id| id == 0)
        || window == parent
    {
        return Err(
            format!("native {scene} readiness did not identify an actual owned {class}").into(),
        );
    }
    if scene == "14-listing-save-panel" {
        validate_listing_state(value, false)?;
    } else if scene == "26-filename-conversion-save-panel" {
        validate_filename_workflow(value, scene)?;
    } else if scene == "56-new-archive-format" {
        validate_new_archive_panel(value)?;
    } else if !opening {
        validate_edit_state(value, scene)?;
    }
    Ok(window.expect("nonzero window ID validated"))
}

fn verify_new_archive(
    root: &Path,
    target: &str,
    target_directory: &Path,
    directory: &Path,
    fixture: &Path,
    evidence: &mut Value,
) -> Result<()> {
    let created = directory.join(CREATED_ZIP);
    let cli_copy = directory.join("Meeting Pack-cli.zip");
    let updated = directory.join("workspace-demo-with-agenda.zip");
    let fixture_hash = file_sha256(fixture)?;
    let source = directory.join("Agenda.txt");
    crate::run(Command::new("cargo").current_dir(root).args([
        "build",
        "--locked",
        "--target",
        target,
        "-p",
        "arcforge-cli",
    ]))?;
    let cli = target_directory
        .join(target)
        .join("debug")
        .join(if cfg!(windows) { "afc.exe" } else { "afc" });
    let mut create = Command::new(&cli);
    create
        .current_dir(root)
        .args(["create", "--compression", "stored", "--size", "auto"]);
    let create_metadata = verify_agenda_plan(
        Command::new(&cli)
            .current_dir(root)
            .args(["create", "--dry-run", "--json", "--"])
            .arg(&cli_copy)
            .arg(&source),
        "create-plan",
    )?;
    let update_metadata = verify_agenda_plan(
        Command::new(&cli)
            .current_dir(root)
            .args(["update", "--dry-run", "--json", "--"])
            .arg(fixture)
            .arg(&source),
        "update-plan",
    )?;
    if cli_copy.try_exists()? {
        return Err("the CLI metadata dry run wrote its destination".into());
    }
    crate::run(create.arg("--").arg(&cli_copy).arg(&source))?;
    crate::run(
        Command::new(&cli)
            .current_dir(root)
            .args(["update", "--output"])
            .arg(&updated)
            .arg("--")
            .arg(fixture)
            .arg(&source),
    )?;
    if file_sha256(fixture)? != fixture_hash {
        return Err("the CLI metadata verification changed the source ZIP".into());
    }
    crate::run(Command::new(if cfg!(windows) { "python" } else { "python3" })
        .current_dir(root)
        .arg("-E")
        .arg("-c")
        .arg(r#"
import pathlib
import struct
import sys
import zipfile

def modification_times(extra):
    times = []
    while extra:
        tag, size = struct.unpack_from('<HH', extra)
        if size > len(extra) - 4:
            raise SystemExit('truncated ZIP extra field')
        if tag == 0x5455:
            times.append(extra[4:4 + size])
        extra = extra[4 + size:]
    return times

def central_dos_time(raw, archive, name):
    raw.seek(archive.start_dir)
    for info in archive.infolist():
        header = raw.read(46)
        assert header[:4] == b'PK\x01\x02', 'invalid central entry'
        if info.filename == name:
            return header[12:16]
        raw.seek(sum(struct.unpack_from('<HHH', header, 28)), 1)
    raise SystemExit('missing central entry')

payload = pathlib.Path(sys.argv[1]).read_bytes()
created, cli_copy, original, updated = sys.argv[2:6]
expected_mode = int(sys.argv[6])
expected_utc = struct.pack('<BI', 1, int(sys.argv[7]))
for path in (created, cli_copy, updated):
    with open(path, 'rb') as raw, zipfile.ZipFile(raw) as result:
        entry = result.getinfo('Agenda.txt')
        if path == updated:
            with zipfile.ZipFile(original) as before:
                assert sorted(result.namelist()) == sorted(before.namelist() + ['Agenda.txt'])
                assert result.comment == before.comment, 'Update changed the archive comment'
                for name in before.namelist():
                    assert result.read(name) == before.read(name), f'Update changed {name}'
        else:
            assert result.namelist() == ['Agenda.txt'], 'unexpected entries in the new ZIP'
            assert entry.compress_type == zipfile.ZIP_STORED, 'expected the selected Store method'
        assert result.testzip() is None and result.read(entry) == payload, 'the ZIP does not preserve and verify its input'
        assert entry.create_system == 3, 'expected a ZIP entry with Unix attributes'
        assert (entry.external_attr >> 16) & 0o7777 == expected_mode, 'stored mode differs from the review'
        raw.seek(entry.header_offset)
        header = raw.read(30)
        name_size, extra_size = struct.unpack_from('<HH', header, 26)
        raw.seek(name_size, 1)
        local_extra = raw.read(extra_size)
        central_time = central_dos_time(raw, result, entry.filename)
        assert header[10:14] == central_time == bytes(4), 'a UTC-only entry contains a DOS date'
        assert modification_times(local_extra) == [expected_utc], 'wrong local UTC timestamp'
        assert modification_times(entry.extra) == [expected_utc], 'wrong central UTC timestamp'
"#)
        .arg(&source).arg(&created).arg(&cli_copy).arg(fixture).arg(&updated)
        .arg(AGENDA_ZIP_MODE.to_string()).arg(AGENDA_UTC_SECONDS.to_string()))?;
    for path in [&created, &updated] {
        let listing = agenda_cli_json(
            Command::new(&cli)
                .current_dir(root)
                .args(["list", "--json", "--"])
                .arg(path),
            "list",
        )?;
        if !listing["data"]["entries"]
            .as_array()
            .is_some_and(|entries| {
                entries.iter().any(|entry| {
                    entry["name"]["display"] == "Agenda.txt"
                        && entry["modified"] == "1970-01-01 00:16:40 UTC"
                        && entry["modified_time"]
                            == json!({
                                "dos_seconds": null,
                                "utc_seconds": AGENDA_UTC_SECONDS,
                            })
                })
            })
        {
            return Err(
                "ArcForge did not reopen the UTC-only entry with its original timestamp".into(),
            );
        }
    }
    evidence["new_archive"] = json!({
        "file": CREATED_ZIP,
        "sha256": file_sha256(&created)?,
        "entry": "Agenda.txt",
        "compression": "stored",
        "cli_equivalent_verified_with": "Python zipfile",
        "destination_paths": "synthetic native picker callbacks",
        "create_dry_run_metadata": create_metadata,
        "utc_only_label_reopened": true,
    });
    evidence["update_input_metadata"] = json!({
        "dry_run_metadata": update_metadata,
        "header_and_retained_payloads_verified_with": "Python zipfile",
        "source_archive_unchanged": true,
        "utc_only_label_reopened": true,
    });
    Ok(())
}

/// The desktop's XZ stream must equal the CLI's for the same file and level,
/// byte for byte, test as verified, and decode with Python's lzma module to
/// the original input.
fn verify_new_stream(
    root: &Path,
    target: &str,
    target_directory: &Path,
    directory: &Path,
    evidence: &mut Value,
) -> Result<()> {
    let created = directory.join(CREATED_STREAM);
    let cli_copy = directory.join("Agenda-cli.txt.xz");
    let source = directory.join("Agenda.txt");
    // verify_new_archive built the same CLI.
    let cli = target_directory
        .join(target)
        .join("debug")
        .join(if cfg!(windows) { "afc.exe" } else { "afc" });
    crate::run(
        Command::new(&cli)
            .current_dir(root)
            .args(["create", "--format", "xz", "--level", "0", "--"])
            .arg(&cli_copy)
            .arg(&source),
    )?;
    let bytes = fs::read(&created)?;
    if bytes != fs::read(&cli_copy)? {
        return Err("the desktop and CLI XZ streams differ for the same file and level".into());
    }
    let tested = agenda_cli_json(
        Command::new(&cli)
            .current_dir(root)
            .args(["test", "--json", "--"])
            .arg(&created),
        "test",
    )?;
    if tested["data"]["report"]["outcome"] != "verified" {
        return Err("the desktop's XZ stream did not test as verified".into());
    }
    crate::run(
        Command::new(if cfg!(windows) { "python" } else { "python3" })
            .current_dir(root)
            .arg("-E")
            .arg("-c")
            .arg(
                r#"
import lzma
import pathlib
import sys

stream = pathlib.Path(sys.argv[1]).read_bytes()
payload = pathlib.Path(sys.argv[2]).read_bytes()
assert stream[:6] == b'\xfd7zXZ\x00', 'not an XZ stream'
assert stream[6:8] == b'\x00\x04', 'expected a CRC64 check'
assert lzma.decompress(stream, format=lzma.FORMAT_XZ) == payload, 'the stream does not decode to its input'
"#,
            )
            .arg(&created)
            .arg(&source),
    )?;
    if fs::read(&source)? != AGENDA_BYTES {
        return Err("the stream verification changed its input".into());
    }
    evidence["new_stream"] = json!({
        "file": CREATED_STREAM,
        "sha256": file_sha256(&created)?,
        "format": "xz",
        "level": 0,
        "cli_equivalent_identical": true,
        "tested_with": "afc test",
        "decoded_with": "Python lzma",
        "destination_path": "synthetic native picker callback",
    });
    Ok(())
}

/// Scene 78's RAR reopens with the source's entries less the deleted file
/// and with README.txt renamed, each with the same kind, size, CRC32 and
/// time. It tests as verified and keeps the archive comment, the RAR 5
/// format, solid mode and the recovery record.
fn verify_rar_saved_copy(
    root: &Path,
    target: &str,
    target_directory: &Path,
    directory: &Path,
    evidence: &mut Value,
) -> Result<()> {
    // verify_new_archive built the CLI.
    let cli = target_directory
        .join(target)
        .join("debug")
        .join(if cfg!(windows) { "afc.exe" } else { "afc" });
    let saved = directory.join(RAR_SAVED_COPY);
    let entries = |path: &Path| -> Result<Vec<Value>> {
        let listing = agenda_cli_json(
            Command::new(&cli)
                .current_dir(root)
                .args(["list", "--container", "--json", "--"])
                .arg(path),
            "container",
        )?;
        Ok(listing["data"]["entries"]
            .as_array()
            .ok_or("the CLI listing has no entries")?
            .iter()
            .map(|entry| {
                json!({
                    "path": entry["path"],
                    "kind": entry["kind"],
                    "size": entry["size"],
                    "checksums": entry["checksums"],
                    "modified": entry["modified"],
                })
            })
            .collect())
    };
    let expected = expected_rar_edit(entries(&directory.join(RAR_FIXTURE))?)?;
    if entries(&saved)? != expected {
        return Err(format!("{RAR_SAVED_COPY} does not hold the edited entries").into());
    }
    let tested = agenda_cli_json(
        Command::new(&cli)
            .current_dir(root)
            .args(["test", "--json", "--"])
            .arg(&saved),
        "test",
    )?;
    if tested["data"]["report"]["outcome"] != "verified" || tested["data"]["report"]["damaged"] != 0
    {
        return Err(format!("{RAR_SAVED_COPY} did not test as verified").into());
    }
    let info = agenda_cli_json(
        Command::new(&cli)
            .current_dir(root)
            .args(["info", "--json", "--"])
            .arg(&saved),
        "info",
    )?;
    let properties = &info["data"]["properties"];
    let details = properties["format_details"]
        .as_array()
        .map(|details| {
            details
                .iter()
                .map(|detail| {
                    format!(
                        "{}: {}",
                        detail["label"].as_str().unwrap_or_default(),
                        detail["value"].as_str().unwrap_or_default()
                    )
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if info["data"]["format"] != "rar"
        || properties["comment"]["text"] != RAR_COMMENT
        || !["Version: RAR 5", "Solid: Yes", "Recovery record: Yes"]
            .iter()
            .all(|row| details.iter().any(|detail| detail == row))
    {
        return Err(format!(
            "{RAR_SAVED_COPY} lost the comment, format, solid mode or recovery record"
        )
        .into());
    }
    evidence["rar_saved_copy"] = json!({
        "file": RAR_SAVED_COPY,
        "sha256": file_sha256(&saved)?,
        "source": RAR_FIXTURE,
        "removed_entry": RAR_REMOVED,
        "renamed_entry": {"from": RAR_RENAMED_FROM, "to": RAR_RENAMED},
        "entries": expected.len(),
        "reopened_with": "afc list --container, test and info",
    });
    Ok(())
}

/// The source RAR's entries as scenes 75 to 78 edit them: without the
/// deleted file, with README.txt renamed, the rest in their order.
fn expected_rar_edit(source: Vec<Value>) -> Result<Vec<Value>> {
    let count = source.len();
    let expected: Vec<Value> = source
        .into_iter()
        .filter(|entry| entry["path"] != RAR_REMOVED)
        .map(|mut entry| {
            if entry["path"] == RAR_RENAMED_FROM {
                entry["path"] = json!(RAR_RENAMED);
            }
            entry
        })
        .collect();
    if count != 7
        || expected.len() != 6
        || !expected.iter().any(|entry| entry["path"] == RAR_RENAMED)
    {
        return Err("the RAR fixture does not hold the entries the edit scenes change".into());
    }
    Ok(expected)
}

fn verify_agenda_plan(command: &mut Command, kind: &str) -> Result<Value> {
    let plan = agenda_cli_json(command, kind)?;
    #[cfg(unix)]
    let permissions = json!({"source": "posix_mode", "mode": AGENDA_SOURCE_MODE});
    #[cfg(windows)]
    let permissions = json!({"source": "read_only_attribute", "read_only": true});
    let item = &plan["data"]["plan"]["items"][0];
    let metadata = &item["metadata"];
    if !plan["data"]["blocked"].is_null()
        || item["path"] != "Agenda.txt"
        || item["action"] != "add"
        || metadata["permissions"] != permissions
        || metadata["disk_mode"] != AGENDA_ZIP_MODE
        || metadata["modification_time"]
            != json!({
                "action": "utc", "utc_seconds": AGENDA_UTC_SECONDS, "has_dos_date": false,
            })
    {
        return Err(format!(
            "CLI {kind} did not distinguish the source permissions, ZIP mode, and UTC evidence"
        )
        .into());
    }
    Ok(metadata.clone())
}

fn agenda_cli_json(command: &mut Command, kind: &str) -> Result<Value> {
    let output = command.output()?;
    if !output.status.success() {
        return Err(format!(
            "CLI {kind} exited with {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    let result: Value = serde_json::from_slice(&output.stdout)?;
    if result["kind"] != kind {
        return Err(format!("expected a CLI {kind} response").into());
    }
    Ok(result)
}

enum NativeEditorReplay {
    TextEdit(PathBuf),
    Notepad { script: PathBuf, guide_tag: String },
    Mousepad { script: PathBuf, guide_tag: String },
}

impl NativeEditorReplay {
    fn prepare(root: &Path, directory: &Path) -> Result<Option<Self>> {
        if cfg!(target_os = "macos")
            && std::env::var("ARCFORGE_CAPTURE_TEXTEDIT").as_deref() == Ok("1")
        {
            let helper = directory.join("replay-textedit");
            logged_command(
                Command::new("xcrun")
                    .arg("swiftc")
                    .arg(root.join("scripts/replay_macos_textedit_save.swift"))
                    .arg("-o")
                    .arg(&helper),
                directory,
                "textedit-helper-build",
                Duration::from_secs(60),
            )?;
            return Ok(Some(Self::TextEdit(helper)));
        }
        if cfg!(windows) && std::env::var("ARCFORGE_CAPTURE_NOTEPAD").as_deref() == Ok("1") {
            if std::env::var("GITHUB_ACTIONS").as_deref() != Ok("true")
                || std::env::var("RUNNER_ENVIRONMENT").as_deref() != Ok("github-hosted")
            {
                return Err("the Notepad replay needs a disposable GitHub-hosted desktop".into());
            }
            return Ok(Some(Self::Notepad {
                script: root.join("scripts/replay_windows_notepad_save.ps1"),
                guide_tag: unique_editor_guide_tag()?,
            }));
        }
        if cfg!(target_os = "linux")
            && std::env::var("ARCFORGE_CAPTURE_MOUSEPAD").as_deref() == Ok("1")
        {
            if std::env::var("ARCFORGE_CAPTURE_ISOLATED_X11").as_deref() != Ok("1") {
                return Err("the Mousepad replay needs the isolated X11 capture session".into());
            }
            return Ok(Some(Self::Mousepad {
                script: root.join("scripts/replay_linux_mousepad_save.py"),
                guide_tag: unique_editor_guide_tag()?,
            }));
        }
        Ok(None)
    }

    fn save(
        &self,
        directory: &Path,
        path: &Path,
        observed: &Value,
        workspace_pid: u32,
    ) -> Result<Value> {
        let suffix = std::str::from_utf8(COPY_EDIT)?;
        let (mut command, stem, original_id) = match self {
            Self::TextEdit(helper) => {
                let mut command = Command::new(helper);
                command.arg(path).arg(suffix).arg(workspace_pid.to_string());
                (command, "textedit-save", None)
            }
            Self::Notepad { script, guide_tag } => {
                let id = windows_file_identity(directory, path, "notepad-original-file")?;
                let mut command = Command::new("pwsh");
                command
                    .args(["-NoProfile", "-NonInteractive", "-File"])
                    .arg(script)
                    .arg("-Path")
                    .arg(path)
                    .arg("-Suffix")
                    .arg(suffix)
                    .arg("-GuideTag")
                    .arg(guide_tag)
                    .arg("-WorkspaceId")
                    .arg(workspace_pid.to_string());
                (command, "notepad-save", Some(id))
            }
            Self::Mousepad { script, guide_tag } => {
                let mut command = Command::new("/usr/bin/python3");
                command
                    .arg("-B")
                    .arg(script)
                    .arg(path)
                    .arg(suffix)
                    .arg(guide_tag)
                    .arg(workspace_pid.to_string());
                (command, "mousepad-save", None)
            }
        };
        logged_command(&mut command, directory, stem, Duration::from_secs(30))?;
        let mut report = read_json(&directory.join(format!("{stem}.stdout.log")))?;
        let matched = match self {
            Self::TextEdit(_) => {
                report["application"] == "com.apple.TextEdit"
                    && report["native_document_path_matched"] == true
                    && report["replacement_observed"] == true
            }
            Self::Notepad { .. } => {
                report["application"] == "Notepad"
                    && report["native_document_title_and_text_matched"] == true
                    && report["saved_copy_path_verified"] == true
            }
            Self::Mousepad { .. } => {
                report["application"] == "Mousepad"
                    && report["native_document_title_and_text_matched"] == true
                    && report["saved_copy_path_verified"] == true
                    && report["replacement_observed"].as_bool().is_some()
            }
        };
        let expected_size = observed["opened_copy_bytes"]
            .as_u64()
            .and_then(|size| size.checked_add(COPY_EDIT.len() as u64))
            .ok_or("the editor handoff did not report its copy size")?;
        let saved = fs::symlink_metadata(path)?;
        if !matched
            || report["status"] != "saved"
            || report["saved_bytes"] != expected_size
            || !saved.is_file()
            || saved.len() != expected_size
        {
            return Err(
                "the native editor did not save its expected bytes to the handed-off document"
                    .into(),
            );
        }
        if let Some(original_id) = original_id {
            report["replacement_observed"] =
                json!(windows_file_identity(directory, path, "notepad-saved-file")? != original_id);
        }
        report["modification_utc_seconds"] =
            json!(saved.modified()?.duration_since(UNIX_EPOCH)?.as_secs());
        Ok(report)
    }
}

fn unique_editor_guide_tag() -> Result<String> {
    let now = std::time::SystemTime::now().duration_since(UNIX_EPOCH)?;
    let seed = format!("{}:{}", std::process::id(), now.as_nanos());
    Ok(format!("{:x}", Sha256::digest(seed.as_bytes()))[..16].to_owned())
}

fn windows_file_identity(directory: &Path, path: &Path, stem: &str) -> Result<String> {
    // Python reports the Windows volume and file index even on the runner
    // whose Notepad saves into an existing file.
    let mut command = Command::new("python");
    command
        .arg("-B")
        .arg("-c")
        .arg(
            r#"
import os
import stat
import sys

item = os.stat(sys.argv[1], follow_symlinks=False)
if not stat.S_ISREG(item.st_mode) or not item.st_ino:
    sys.exit(1)
print(f"{item.st_dev}:{item.st_ino}")
"#,
        )
        .arg(path);
    logged_command(&mut command, directory, stem, Duration::from_secs(3))?;
    Ok(
        fs::read_to_string(directory.join(format!("{stem}.stdout.log")))?
            .trim()
            .to_owned(),
    )
}

fn editor_copy_path(temporary: &Path, observed: &Value) -> Result<PathBuf> {
    let copies = temporary_open_copies(temporary)?;
    let mut guide = copies
        .iter()
        .map(|directory| directory.join("entry/Documents/Guide.txt"))
        .filter(|path| {
            fs::symlink_metadata(path).is_ok_and(|metadata| {
                metadata.file_type().is_file()
                    && Some(metadata.len()) == observed["opened_copy_bytes"].as_u64()
            })
        });
    let path = guide.next().ok_or("no verified Guide.txt was handed off")?;
    if guide.next().is_some() {
        return Err("the editor handoff produced more than one matching Guide.txt".into());
    }
    Ok(path)
}

fn write_editor_save(temporary: &Path, observed: &Value, reader: Option<&Path>) -> Result<()> {
    let path = editor_copy_path(temporary, observed)?;
    if let Some(marker) = reader {
        let expected = fs::read(&path)?;
        let deadline = Instant::now() + Duration::from_secs(5);
        while fs::read(marker).as_deref().ok() != Some(expected.as_slice()) {
            if Instant::now() >= deadline {
                return Err("the Linux desktop handler did not read the unedited Guide.txt".into());
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }
    // This write happens in the driver process, outside the application.
    let mut editor = OpenOptions::new().append(true).open(&path)?;
    editor.write_all(COPY_EDIT)?;
    editor.sync_all()?;
    let modified = UNIX_EPOCH + Duration::from_secs(EDITOR_SAVE_UTC_SECONDS);
    editor.set_modified(modified)?;
    drop(editor);
    if fs::metadata(path)?.modified()? != modified {
        return Err("the external editor fixture did not retain its known save time".into());
    }
    Ok(())
}

fn verify_editor_save(root: &Path, directory: &Path, fixture: &Path) -> Result<Value> {
    let saved = directory.join(EDITOR_SAVED_COPY);
    let mut verify = Command::new(if cfg!(windows) { "python" } else { "python3" });
    verify
        .current_dir(root)
        .arg("-c")
        .arg(
            r#"
from pathlib import Path
import sys
import zipfile

with zipfile.ZipFile(sys.argv[1]) as source, zipfile.ZipFile(sys.argv[2]) as saved:
    target = 'Documents/Guide.txt'
    rename = {'README.txt': 'Index.txt'}
    names = source.namelist()
    expected = [rename.get(name, name) for name in names] + ['Agenda.txt']
    if sorted(saved.namelist()) != sorted(expected):
        raise SystemExit('the saved ZIP lacks the Add, Rename, or restored deletion')
    if saved.comment != source.comment or saved.testzip() is not None:
        raise SystemExit('the saved archive failed comment or CRC verification')
    if saved.read('Agenda.txt') != Path(sys.argv[4]).read_bytes():
        raise SystemExit('the saved ZIP changed the added file')
    for before in source.infolist():
        after = saved.getinfo(rename.get(before.filename, before.filename))
        suffix = sys.argv[3].encode() if before.filename == target else b""
        if saved.read(after) != source.read(before) + suffix:
            raise SystemExit(f'unexpected saved bytes for {before.filename}')
        if (after.create_system, after.external_attr, after.comment) != (
            before.create_system, before.external_attr, before.comment
        ):
            raise SystemExit(f'editor save changed attributes or comment for {before.filename}')
        if before.filename != target and (after.date_time, after.extra) != (
            before.date_time, before.extra
        ):
            raise SystemExit(f'editor save changed timestamps or extra fields for {before.filename}')
"#,
        )
        .arg(fixture)
        .arg(&saved)
        .arg(std::str::from_utf8(COPY_EDIT)?)
        .arg(directory.join("Agenda.txt"));
    crate::run(&mut verify)?;
    Ok(json!({
        "file": EDITOR_SAVED_COPY,
        "sha256": file_sha256(&saved)?,
        "updated_entry": "Documents/Guide.txt",
        "added_entry": "Agenda.txt",
        "renamed_entry": {"from": "README.txt", "to": "Index.txt"},
        "undo_restored_entry": "Documents/Old.txt",
        "retained_entry_metadata_verified": true,
        "archive_unchanged": true,
        "verified_independently_with": "Python zipfile",
    }))
}

fn editor_fixture_command(root: &Path) -> Command {
    let mut verify = Command::new(if cfg!(windows) { "python" } else { "python3" });
    verify
        .current_dir(root)
        .arg("-c")
        .arg(include_str!("gui_capture/verify_editor_extraction.py"));
    verify
}

fn verify_editor_extraction(root: &Path, directory: &Path, edited_utc: u64) -> Result<Value> {
    crate::run(
        editor_fixture_command(root)
            .arg("extracted")
            .arg(directory.join(EDITOR_SAVED_COPY))
            .arg(directory.join(EDITOR_EXTRACTED))
            .arg(EDITOR_INPUT_UTC_SECONDS.to_string())
            .arg(edited_utc.to_string())
            .arg(AGENDA_UTC_SECONDS.to_string()),
    )?;
    Ok(json!({
        "directory": EDITOR_EXTRACTED,
        "external_edit_utc_seconds": edited_utc,
        "verified_independently_with": "Python zipfile and filesystem",
        "source_and_saved_zip_unchanged": true,
    }))
}

fn verify_saved_copy(
    root: &Path,
    directory: &Path,
    fixture: &Path,
    evidence: &mut Value,
) -> Result<()> {
    let saved = directory.join("workspace-demo-edited.zip");
    let mut verify = Command::new(if cfg!(windows) { "python" } else { "python3" });
    verify
        .current_dir(root)
        .arg("-c")
        .arg(
            r#"
import sys
import zipfile

with zipfile.ZipFile(sys.argv[1]) as source, zipfile.ZipFile(sys.argv[2]) as saved:
    removed = 'Photos/Color-study.png'
    retained = [name for name in source.namelist() if name != removed]
    renamed = {'Documents/Guide.txt': 'Documents/Handbook.txt'}
    expected = [renamed.get(name, name) for name in retained]
    if len(source.namelist()) != len(expected) + 1 or saved.namelist() != expected:
        raise SystemExit('saved copy differs from the intended rename and deletion')
    if saved.comment != source.comment or saved.testzip() is not None:
        raise SystemExit('saved copy failed archive comment or CRC verification')
    for old, new in zip(retained, expected):
        before, after = source.getinfo(old), saved.getinfo(new)
        if saved.read(after) != source.read(before):
            raise SystemExit(f'saved copy modified the payload for {old}')
        if (after.date_time, after.create_system, after.external_attr, after.comment) != (
            before.date_time, before.create_system, before.external_attr, before.comment
        ):
            raise SystemExit(f'saved copy changed metadata for {old}')
        if old == new and after.extra != before.extra:
            raise SystemExit(f'saved copy changed extra fields for {old}')
"#,
        )
        .arg(fixture)
        .arg(&saved);
    crate::run(&mut verify)?;
    evidence["saved_copy"] = json!({
        "file": "workspace-demo-edited.zip",
        "sha256": file_sha256(&saved)?,
        "removed_entry": "Photos/Color-study.png",
        "renamed_entry": {"from": "Documents/Guide.txt", "to": "Documents/Handbook.txt"},
        "retained_entry_metadata_verified": true,
        "verified_independently_with": "Python zipfile",
    });
    Ok(())
}

fn runtime_provenance() -> Value {
    let environment: serde_json::Map<String, Value> = [
        "GITHUB_ACTIONS",
        "GITHUB_RUN_ID",
        "GITHUB_RUN_ATTEMPT",
        "GITHUB_SHA",
        "RUNNER_OS",
        "RUNNER_ARCH",
        "ImageOS",
        "ImageVersion",
        "ARCFORGE_CAPTURE_DISPLAY",
        "DISPLAY",
        "LIBGL_ALWAYS_SOFTWARE",
        "ARCFORGE_CAPTURE_GL_DRIVER",
        "ARCFORGE_CAPTURE_GL_SOURCE_COMMIT",
        "ARCFORGE_CAPTURE_GL_PACKAGE_SHA256",
        "ARCFORGE_CAPTURE_GL_LIBRARY_SHA256",
        "ARCFORGE_CAPTURE_GL_LIBRARY_PATH",
        "ARCFORGE_CAPTURE_GL_LICENSES",
    ]
    .into_iter()
    .filter_map(|key| {
        std::env::var(key)
            .ok()
            .map(|value| (key.into(), json!(value)))
    })
    .collect();
    let os_command = if cfg!(target_os = "macos") {
        ("sw_vers", Vec::<&str>::new())
    } else if cfg!(windows) {
        ("cmd.exe", vec!["/C", "ver"])
    } else {
        ("uname", vec!["-a"])
    };
    let os_version = Command::new(os_command.0)
        .args(os_command.1)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned());
    json!({
        "os": std::env::consts::OS,
        "architecture": std::env::consts::ARCH,
        "os_version": os_version,
        "environment": environment,
        "window": "actual native eframe window with shared platform::native_options",
        "renderer": expected_capture_renderer(),
    })
}

fn prepare_mac_helper(root: &Path, directory: &Path) -> Result<PathBuf> {
    if !cfg!(target_os = "macos") {
        return Err("OS window capture is implemented only for macOS; native client pixels are captured on every OS".into());
    }
    let binary = directory.join("capture-macos-window");
    let mut command = Command::new("xcrun");
    command
        .arg("swiftc")
        .arg(root.join("scripts/capture_macos_window.swift"))
        .arg("-o")
        .arg(&binary);
    logged_command(
        &mut command,
        directory,
        "mac-window-helper-build",
        Duration::from_secs(60),
    )?;
    Ok(binary)
}

fn configure_mac_display(helper: &Result<PathBuf>, directory: &Path) -> Value {
    if !cfg!(target_os = "macos") || std::env::var("GITHUB_ACTIONS").as_deref() != Ok("true") {
        return json!({"status": "not-requested", "reason": "desktop mode selection is limited to macOS CI"});
    }
    let binary = match helper {
        Ok(binary) => binary,
        Err(error) => return json!({"status": "unavailable", "reason": error.to_string()}),
    };
    let mut command = Command::new(binary);
    command.arg("--fit-desktop");
    let mut report = match logged_command(
        &mut command,
        directory,
        "mac-display",
        Duration::from_secs(10),
    )
    .and_then(|()| read_json(&directory.join("mac-display.stdout.log")))
    {
        Ok(report) => report,
        Err(error) => json!({"status": "unavailable", "reason": error.to_string()}),
    };
    // The setter process has exited. A new observer catches process-scoped
    // changes that revert before ArcForge can create its native window.
    let mut observer = Command::new(binary);
    observer.arg("--describe-desktop");
    let observed = match logged_command(
        &mut observer,
        directory,
        "mac-display-after-helper-exit",
        Duration::from_secs(10),
    )
    .and_then(|()| read_json(&directory.join("mac-display-after-helper-exit.stdout.log")))
    {
        Ok(observed) => observed,
        Err(error) => json!({"status": "unavailable", "reason": error.to_string()}),
    };
    record_display_after_helper_exit(&mut report, observed);
    report
}

fn record_display_after_helper_exit(report: &mut Value, observed: Value) {
    let claimed_ready = matches!(
        report["status"].as_str(),
        Some("changed" | "already-sufficient")
    );
    let expected_mode = report["after"]["mode_id"].as_u64();
    let expected_display = report["display_id"].as_u64();
    let persists = claimed_ready
        && observed["status"] == "observed"
        && expected_mode.is_some()
        && observed["mode"]["mode_id"].as_u64() == expected_mode
        && expected_display.is_some()
        && observed["display_id"].as_u64() == expected_display
        && observed["mode"]["width"]
            .as_u64()
            .is_some_and(|width| width >= 1440)
        && observed["mode"]["height"]
            .as_u64()
            .is_some_and(|height| height >= 900)
        && observed["bounds"][2]
            .as_f64()
            .is_some_and(|width| width >= 1440.0)
        && observed["bounds"][3]
            .as_f64()
            .is_some_and(|height| height >= 900.0);
    report["after_helper_exit"] = observed;
    report["persists_after_helper_exit"] = json!(persists);
    if claimed_ready && !persists {
        report["status"] = json!("unavailable");
        report["reason"] = json!(
            "larger desktop mode was not observed by a separate process after the configuration helper exited"
        );
    }
}

/// New Archive's alerts, which AppKit presents as sheets of the workspace
/// window: the ZIP, stream and RAR walkthroughs, scene 94's review of
/// Separate Outputs as compressed files (#379) and scene 155's review of a
/// folder with links (#867), whose names follow none of the walkthroughs'
/// patterns.
fn new_archive_sheet_scene(scene: &str) -> bool {
    alert_scene(scene)
        && (scene.contains("-new-archive-")
            || scene.contains("-new-stream-")
            || scene.contains("-new-rar-")
            || scene == "94-separate-streams-review"
            || scene == "155-created-links-review")
}

/// How the macOS helper captures the sheet a scene shows, if it shows one.
/// A window-ID screenshot of some sheets, the New Archive alerts among
/// them, returns the document window behind the sheet, so those are
/// captured as the screen region at the sheet's bounds (`--sheet-region`);
/// the other sheets by their window ID (`--sheet`).
fn mac_sheet_flag(scene: &str) -> Option<&'static str> {
    if matches!(
        scene,
        "48-add-review"
            | "50-save-review"
            | "64-write-limits"
            | "76-rar-save-review"
            | "98-appledouble-review"
            | "99-appledouble-report"
            | "100-macos-metadata-choice"
            | "119-archive-conversion-review"
            | choices::CHOICE_SCENE
            | choices::METADATA_QUESTION_SCENE
            | "122-editor-add-review"
            | "125-editor-extract-review"
            | "126-editor-extract-report"
            | "158-memory-extracted"
            | "163-extract-unread-report"
            | "168-extract-damaged-report"
            | "164-app-archive-change"
    ) || new_archive_sheet_scene(scene)
    {
        Some("--sheet-region")
    } else if matches!(
        scene,
        "04-open-panel"
            | "06-discard-prompt"
            | "42-dark-discard-prompt"
            | "45-open-failure-alert"
            | "82-open-as-alert"
            | "169-pdf-alert"
            | "86-missing-volume-alert"
            | "96-split-zip-missing"
            | "97-split-zip-damaged"
            | "107-memory-open-alert"
            | "108-memory-alert"
            | "129-memory-test-completed"
            | "156-memory-extract-cancel"
            | "157-memory-extract-alert"
            | "165-message-export-report"
            | "46-test-damaged-alert"
            | "91-rebuild-volumes-check"
            | "92-repair-result"
            | "74-encrypted-open-alert"
            | "81-wrong-password-retry"
            | "83-changed-copy-question"
            | "84-recovery-alert"
            | "110-editor-update"
            | "07-save-panel"
            | "14-listing-save-panel"
            | "19-filename-group-preview"
            | "24-filename-conversion-preview"
            | "26-filename-conversion-save-panel"
            | "28-filename-collision"
            | "56-new-archive-format"
    ) {
        Some("--sheet")
    } else {
        None
    }
}

fn capture_mac_window(
    helper: &Result<PathBuf>,
    directory: &Path,
    scene: &str,
    pid: u32,
    window_id: Option<u32>,
    sheet_in_region: Option<u32>,
) -> Value {
    let binary = match helper {
        Ok(binary) => binary,
        Err(error) => return json!({"status": "unavailable", "reason": error.to_string()}),
    };
    let stem = format!("{scene}-native-window");
    let png = directory.join(format!("{stem}.png"));
    let mut command = Command::new(binary);
    command.arg(pid.to_string()).arg(&png);
    if let Some(window_id) = window_id {
        command.arg(window_id.to_string());
        // Sheets are smaller than an ordinary window and attach to it.
        if let Some(sheet) = sheet_in_region {
            let flag = if matches!(
                scene,
                "35-extract-options"
                    | "36-extract-conflicts"
                    | "112-extract-progress"
                    | "127-extract-writing-progress"
            ) {
                "--with-sheet-window"
            } else {
                "--with-sheet"
            };
            command.arg(flag).arg(sheet.to_string());
        } else if let Some(flag) = mac_sheet_flag(scene) {
            command.arg(flag);
        }
    }
    let result = logged_command(&mut command, directory, &stem, Duration::from_secs(15))
        .and_then(|()| read_json(&directory.join(format!("{stem}.stdout.log"))));
    match result {
        Ok(mut report) if report["status"] == "captured" => {
            match native_png_dimensions(&png, alert_scene(scene))
                .and_then(|dimensions| Ok((dimensions, file_sha256(&png)?)))
            {
                Ok((dimensions, hash)) => {
                    report["png"] = json!(format!("{stem}.png"));
                    report["sha256"] = json!(hash);
                    report["pixel_dimensions"] = json!(dimensions);
                    report
                }
                Err(error) => json!({"status": "unavailable", "reason": error.to_string()}),
            }
        }
        Ok(report) => report,
        Err(error) => json!({"status": "unavailable", "reason": error.to_string()}),
    }
}

fn logged_command(
    command: &mut Command,
    directory: &Path,
    stem: &str,
    timeout: Duration,
) -> Result<()> {
    command
        .stdin(Stdio::null())
        .stdout(File::create(directory.join(format!("{stem}.stdout.log")))?)
        .stderr(File::create(directory.join(format!("{stem}.stderr.log")))?);
    let mut child = ChildGuard(command.spawn()?);
    let started = Instant::now();
    let status: ExitStatus = loop {
        if let Some(status) = child.0.try_wait()? {
            break status;
        }
        if started.elapsed() > timeout {
            return Err(format!("{stem} exceeded {} seconds", timeout.as_secs()).into());
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    if status.success() {
        Ok(())
    } else {
        Err(format!("{stem} failed with {status}").into())
    }
}

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

fn file_sha256(path: &Path) -> Result<String> {
    bounded_sha256(path, MAX_FILE_BYTES)
}

fn bounded_sha256(path: &Path, limit: u64) -> Result<String> {
    let mut file = File::open(path)?;
    if file.metadata()?.len() > limit {
        return Err(format!(
            "{} exceeds the {limit}-byte capture hashing limit",
            path.display()
        )
        .into());
    }
    let mut hash = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    let mut total = 0u64;
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        total += read as u64;
        if total > limit {
            return Err("file grew beyond its capture hashing limit".into());
        }
        hash.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hash.finalize()))
}

fn require_clean_source(source: &(Option<String>, bool)) -> Result<()> {
    if source.0.is_none() || source.1 {
        return Err("native capture requires a clean Git worktree at an actual commit; checkpoint the source before recording native evidence".into());
    }
    Ok(())
}

fn read_json(path: &Path) -> Result<Value> {
    let file = File::open(path)?;
    if file.metadata()?.len() > 1024 * 1024 {
        return Err("capture JSON exceeded 1 MiB".into());
    }
    Ok(serde_json::from_reader(file.take(1024 * 1024 + 1))?)
}

/// Captures in the dark appearance have a mean luma below this, out of
/// 255; light ones are far above it.
const DARK_LUMA_LIMIT: f64 = 100.0;

/// A decoded PNG with 8-bit RGBA pixels.
pub(super) struct Raster {
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) rgba: Vec<u8>,
}

impl Raster {
    pub(super) fn pixel(&self, x: usize, y: usize) -> [u8; 4] {
        let index = (y * self.width + x) * 4;
        self.rgba[index..index + 4]
            .try_into()
            .expect("four channels")
    }

    pub(super) fn luma(&self, x: usize, y: usize) -> f64 {
        let [r, g, b, _] = self.pixel(x, y);
        luma_of(r, g, b)
    }
}

/// Decode a PNG of at most 64 MiB into RGBA pixels.
pub(super) fn decode_png(path: &Path) -> Result<Raster> {
    let file = File::open(path)?;
    if file.metadata()?.len() > MAX_FILE_BYTES {
        return Err("native PNG exceeded 64 MiB".into());
    }
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info()?;
    let size = reader
        .output_buffer_size()
        .filter(|size| *size as u64 <= MAX_FILE_BYTES * 4)
        .ok_or("the PNG is too large to decode")?;
    let mut buffer = vec![0; size];
    let info = reader.next_frame(&mut buffer)?;
    let samples = info.color_type.samples();
    let mut rgba = Vec::with_capacity(info.width as usize * info.height as usize * 4);
    for pixel in buffer[..info.buffer_size()].chunks_exact(samples) {
        rgba.extend_from_slice(&match pixel {
            [gray] => [*gray, *gray, *gray, 255],
            [gray, alpha] => [*gray, *gray, *gray, *alpha],
            [r, g, b] => [*r, *g, *b, 255],
            [r, g, b, alpha] => [*r, *g, *b, *alpha],
            _ => return Err("the PNG has an unexpected pixel layout".into()),
        });
    }
    Ok(Raster {
        width: info.width as usize,
        height: info.height as usize,
        rgba,
    })
}

/// The mean luma of a PNG's opaque pixels, out of 255. Transparent pixels,
/// such as a window's rounded corners, are left out.
fn mean_luma(path: &Path) -> Result<f64> {
    let raster = decode_png(path)?;
    let (mut total, mut count) = (0.0, 0_u64);
    for [r, g, b, alpha] in raster.rgba.as_chunks::<4>().0 {
        if *alpha >= 128 {
            total += luma_of(*r, *g, *b);
            count += 1;
        }
    }
    if count == 0 {
        return Err("the PNG has no opaque pixels".into());
    }
    Ok(total / count as f64)
}

fn luma_of(r: u8, g: u8, b: u8) -> f64 {
    0.2126 * f64::from(r) + 0.7152 * f64::from(g) + 0.0722 * f64::from(b)
}

/// The mean luma of a capture that must show the dark appearance.
pub(super) fn dark_luma(path: &Path, what: &str) -> Result<f64> {
    let luma = mean_luma(path)?;
    if luma >= DARK_LUMA_LIMIT {
        return Err(format!("{what} is not dark: its mean luma is {luma:.0} of 255").into());
    }
    Ok(luma.round())
}

fn png_dimensions(path: &Path) -> Result<[u32; 2]> {
    png_dimensions_at_least(path, [320, 240])
}

/// Native alerts can be smaller than an ordinary workspace or file panel.
const ALERT_MINIMUM: [u32; 2] = [240, 100];

fn native_png_dimensions(path: &Path, alert: bool) -> Result<[u32; 2]> {
    if alert {
        png_dimensions_at_least(path, ALERT_MINIMUM)
    } else {
        png_dimensions(path)
    }
}

fn png_dimensions_at_least(path: &Path, minimum: [u32; 2]) -> Result<[u32; 2]> {
    let mut file = File::open(path)?;
    if file.metadata()?.len() > MAX_FILE_BYTES {
        return Err("native PNG exceeded 64 MiB".into());
    }
    let mut header = [0; 24];
    file.read_exact(&mut header)?;
    if &header[..8] != b"\x89PNG\r\n\x1a\n"
        || header[8..12] != 13u32.to_be_bytes()
        || &header[12..16] != b"IHDR"
    {
        return Err("native screenshot is not a PNG with an IHDR header".into());
    }
    let dimensions = [
        u32::from_be_bytes(header[16..20].try_into()?),
        u32::from_be_bytes(header[20..24].try_into()?),
    ];
    if dimensions[0] < minimum[0]
        || dimensions[1] < minimum[1]
        || u64::from(dimensions[0]) * u64::from(dimensions[1]) > 16 * 1024 * 1024
    {
        return Err("native screenshot has invalid or excessive dimensions".into());
    }
    Ok(dimensions)
}

fn write_json(path: &Path, value: &Value) -> Result<()> {
    let mut file = File::create(path)?;
    serde_json::to_writer_pretty(&mut file, value)?;
    file.write_all(b"\n")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_watchdog_leaves_time_for_the_full_gallery_on_a_slow_runner() {
        // The Intel observer took 414 s between its first and 108th
        // acknowledged frames. Account for all remaining frames as well.
        let projected = Duration::from_secs(414 * SCENES.len() as u64 / 107);
        assert!(PROCESS_DEADLINE >= projected + Duration::from_secs(60));
        assert_eq!(
            watchdog(Duration::from_secs(435), Duration::from_secs(2), 108),
            None
        );
        let stalled = watchdog(Duration::from_secs(435), NO_PROGRESS, 108).unwrap();
        assert!(stalled.contains(SCENES[108].0));
        assert!(stalled.contains("no progress"));
        let shutdown = watchdog(PROCESS_DEADLINE, Duration::ZERO, SCENES.len()).unwrap();
        assert!(shutdown.contains("process limit") && shutdown.contains("shutdown"));
    }

    #[test]
    fn conversion_review_requires_loss_disclosure_and_cancel_default() {
        let scene = "119-archive-conversion-review";
        let ready = json!({
            "os": "windows",
            "archive_open": true,
            "archive_name": "workspace-demo.zip",
            "snapshot_id": "conversion-fixture",
            "conversion_review": {
                "question": "Convert this archive?",
                "detail": "Workspace converted.tar · TAR Archive (PAX)\nOmit archive and entry comments.",
                "actions": ["Convert", "Review entries…"],
                "default_button": "Cancel",
            },
        });
        assert!(alert_scene(scene));
        assert!(validate_alert_state(&ready, scene).is_ok());
        let mut bad = ready.clone();
        bad["conversion_review"]["default_button"] = json!("Convert");
        assert!(validate_alert_state(&bad, scene).is_err());
        let mut bad = ready;
        bad["conversion_review"]["detail"] = json!("Workspace converted.tar · TAR Archive (PAX)");
        assert!(validate_alert_state(&bad, scene).is_err());
        assert_eq!(mac_sheet_flag(scene), Some("--sheet-region"));
        assert!(
            validate_sheet_buttons(&json!({"default_button":"Cancel","answer":"escape"}), scene)
                .is_ok()
        );
    }

    #[test]
    fn pane_motion_rejects_a_token_intermediate_frame_and_instant_jump() {
        let baseline = json!([230.0, 628.0, 422.0]);
        let report = json!({
            "reduce_motion": false,
            "inputs": PANE_MOTION_INPUTS,
            "frames": [
                {"stage": "open", "time_seconds": 1.00, "fractions": [1.0, 1.0], "widths_points": baseline},
                {"stage": "favorites-closing", "time_seconds": 1.01, "fractions": [0.0, 1.0]},
                {"stage": "inspector-closing", "time_seconds": 1.04, "fractions": [1.0, 0.5]},
                {"stage": "inspector-closing", "time_seconds": 1.05, "fractions": [1.0, 0.0]},
                {"stage": "inspector-opening", "time_seconds": 1.06, "fractions": [1.0, 0.5]},
                {"stage": "inspector-opening", "time_seconds": 1.07, "fractions": [1.0, 1.0]},
                {"stage": "restored", "time_seconds": 1.07, "fractions": [1.0, 1.0], "widths_points": baseline}
            ]
        });
        assert!(validate_pane_motion(&report, &baseline).is_err());
    }

    #[test]
    fn pane_motion_accepts_full_appkit_length_transitions() {
        let baseline = json!([230.0, 628.0, 422.0]);
        let mut frames = vec![
            json!({"stage": "open", "time_seconds": 0.0, "fractions": [1.0, 1.0], "widths_points": baseline}),
        ];
        for (index, (stage, pane, closing)) in [
            ("favorites-closing", 0, true),
            ("favorites-opening", 0, false),
            ("favorites-closing-again", 0, true),
            ("favorites-opening-again", 0, false),
            ("inspector-closing", 1, true),
            ("inspector-opening", 1, false),
        ]
        .into_iter()
        .enumerate()
        {
            let start = index as f64 * 0.30;
            for step in 0..=10 {
                let progress = f64::from(step) / 10.0;
                let mut fractions = [1.0, 1.0];
                fractions[pane] = if closing { 1.0 - progress } else { progress };
                frames.push(json!({
                    "stage": stage,
                    "time_seconds": start + progress * 0.25,
                    "fractions": fractions,
                }));
            }
        }
        frames.extend([
            json!({"stage": "favorites-reversing-close", "time_seconds": 1.20, "fractions": [0.6, 1.0]}),
            json!({"stage": "favorites-reversing-open", "time_seconds": 1.22, "fractions": [0.8, 1.0]}),
            json!({"stage": "favorites-reversing-open", "time_seconds": 1.24, "fractions": [1.0, 1.0]}),
        ]);
        frames.push(json!({
            "stage": "restored", "time_seconds": 1.76,
            "fractions": [1.0, 1.0], "widths_points": baseline
        }));
        let report = json!({
            "reduce_motion": false,
            "inputs": PANE_MOTION_INPUTS,
            "frames": frames
        });
        assert!(validate_pane_motion(&report, &baseline).is_ok());
        let mut missing_second_reopen = report;
        missing_second_reopen["frames"]
            .as_array_mut()
            .unwrap()
            .retain(|frame| frame["stage"] != "favorites-opening-again");
        assert!(validate_pane_motion(&missing_second_reopen, &baseline).is_err());
    }

    #[test]
    fn restored_workspace_requires_both_dimensions_and_the_original_selection() {
        let wide = json!({
            "process_id": 1,
            "snapshot_id": "demo",
            "selected_entry_id": 2,
            "ui_zoom": 1,
            "pane_widths_points": [220, 660, 400],
            "viewport": {"inner_rect_points": [0, 0, 1280, 832]},
        });
        let mut observed = wide.clone();
        let scene = "63-restored-workspace";
        assert!(validate_workspace_transition(scene, &observed, &wide).is_ok());
        observed["viewport"]["inner_rect_points"][3] = json!(800);
        assert!(validate_workspace_transition(scene, &observed, &wide).is_err());
        observed = wide.clone();
        observed["selected_entry_id"] = json!(3);
        assert!(validate_workspace_transition(scene, &observed, &wide).is_err());
    }

    #[test]
    fn restored_linux_workspace_exposes_its_selected_row_to_at_spi() {
        let observed = json!({
            "process_id": 327,
            "window_title": "workspace-demo.zip — ArcForge",
            "selected_entry_name": "Documents/Guide.txt",
        });
        let report = json!({
            "observer": "AT-SPI2",
            "process_id": 327,
            "window_title": "workspace-demo.zip — ArcForge",
            "lists": [{"role": "tree table", "name": "Archive contents"}],
            "selected_rows": [{
                "role": "table row",
                "name": "Guide.txt",
                "ancestors": ["tree table:Archive contents"],
                "states": ["focusable", "selected"],
            }],
        });
        assert!(validate_linux_archive_accessibility(&report, &observed).is_ok());
        let row = report["selected_rows"][0].clone();
        for (pointer, value) in [
            ("/process_id", json!(144)),
            ("/window_title", json!("ArcForge")),
            ("/lists/0/role", json!("list")),
            ("/selected_rows/0/name", json!("Notes.txt")),
            ("/selected_rows/0/states", json!(["selected"])),
            ("/selected_rows/0/states", json!(["focusable"])),
            ("/selected_rows/0/ancestors", json!(["tree:Files"])),
            ("/selected_rows", json!([row, row])),
        ] {
            let mut changed = report.clone();
            *changed.pointer_mut(pointer).unwrap() = value;
            assert!(validate_linux_archive_accessibility(&changed, &observed).is_err());
        }
    }

    #[test]
    fn filtered_workspace_requires_the_applied_query_and_only_the_matching_file() {
        let mut observed = scene();
        let name = "159-filtered-workspace";
        let entry = "Documents/Guide.txt";
        observed["scene"] = json!(name);
        observed["selected_entry_name"] = json!(entry);
        observed["preview_image_size"] = Value::Null;
        observed["preview_bytes"] = json!(168);
        observed["archive_query"] = json!("guide");
        observed["visible_files"] = json!([entry]);
        let validate = |state: &Value| validate_scene(state, name, Some(entry), [1280, 800]);
        validate(&observed).unwrap();
        for (field, invalid) in [
            ("archive_query", json!("")),
            ("visible_files", json!([])),
            ("visible_files", json!([entry, "README.txt"])),
            ("preview_bytes", json!(0)),
        ] {
            let mut changed = observed.clone();
            changed[field] = invalid;
            assert!(validate(&changed).is_err(), "{field}");
        }
    }

    #[test]
    fn restored_preview_rows_detect_a_pixel_change_and_a_shift_on_a_retina_frame() {
        let state = json!({
            "pixels_per_point": 2.0,
            "preview_rows_points": [1.0, 0.5, 4.0, 2.5],
        });
        let raster = || Raster {
            width: 10,
            height: 6,
            rgba: vec![255; 10 * 6 * 4],
        };
        let before = raster();
        let mut after = raster();
        // Pixels below the visible preview rows are outside this assertion.
        after.rgba[(10 * 5 + 2) * 4] = 128;
        assert_eq!(
            verify_restored_preview_rows(&state, &state, &before, &after).unwrap(),
            [2, 1, 8, 5]
        );
        after.rgba[(10 + 2) * 4] = 254;
        assert!(verify_restored_preview_rows(&state, &state, &before, &after).is_err());
        for bounds in [json!([1.0, 0.5, 6.0, 2.5]), json!([1.0, 1.0, 4.0, 1.0])] {
            let mut clipped = state.clone();
            clipped["preview_rows_points"] = bounds;
            assert!(verify_restored_preview_rows(&clipped, &clipped, &before, &before).is_err());
        }
        let mut shifted = state.clone();
        shifted["preview_rows_points"][1] = json!(1.0);
        assert!(verify_restored_preview_rows(&state, &shifted, &before, &before).is_err());
    }

    #[test]
    fn macos_toolbar_capture_accepts_measured_full_size_content_under_active_chrome() {
        let viewport = json!({
            "focused": true,
            "inner_rect_points": [160.0, 148.0, 900.0, 832.0],
            "outer_rect_points": [160.0, 96.0, 900.0, 884.0],
        });
        assert_eq!(
            validate_macos_toolbar_layout(&viewport, 900.0, None).unwrap(),
            52.0
        );
        assert!(validate_macos_toolbar_layout(&viewport, 1280.0, None).is_err());

        let mut full_size = viewport.clone();
        full_size["inner_rect_points"] = viewport["outer_rect_points"].clone();
        assert_eq!(
            validate_macos_toolbar_layout(&full_size, 900.0, Some(52.0)).unwrap(),
            52.0
        );
        assert!(validate_macos_toolbar_layout(&full_size, 900.0, None).is_err());

        let mut inactive = viewport;
        inactive["focused"] = json!(false);
        assert!(validate_macos_toolbar_layout(&inactive, 900.0, None).is_err());
    }

    #[test]
    fn replace_sheets_need_cancel_as_default_and_scene_76_is_answered_with_escape() {
        let sheet =
            |default: Value, answer: &str| json!({"default_button": default, "answer": answer});
        for (scene, answer) in [
            ("50-save-review", "expiry"),
            ("76-rar-save-review", "escape"),
        ] {
            assert!(validate_sheet_buttons(&sheet(json!("Cancel"), answer), scene).is_ok());
            // The macOS sheet of #434: Cancel first with no default button.
            assert!(validate_sheet_buttons(&sheet(Value::Null, answer), scene).is_err());
            assert!(validate_sheet_buttons(&sheet(json!("Replace File"), answer), scene).is_err());
            assert!(validate_sheet_buttons(&sheet(json!("Cancel"), "button 0"), scene).is_err());
        }
        // Other sheets record their default; none is required.
        assert!(
            validate_sheet_buttons(&sheet(json!("Stage Changes"), "button 1"), "48-add-review")
                .is_ok()
        );
        assert!(validate_sheet_buttons(&sheet(Value::Null, "button 1"), "64-write-limits").is_ok());
        assert!(validate_sheet_buttons(&json!({"answer": "button 1"}), "64-write-limits").is_ok());
        assert!(
            validate_sheet_buttons(&json!({"default_button": "OK"}), "46-test-damaged-alert")
                .is_err()
        );
        assert!(
            validate_sheet_buttons(
                &json!({"default_button": 1, "answer": "button 0"}),
                "46-test-damaged-alert"
            )
            .is_err()
        );
    }

    #[test]
    fn extraction_report_sheet_defaults_to_done() {
        let scene = "99-appledouble-report";
        let sheet =
            |default: &str, answer: &str| json!({"default_button": default, "answer": answer});
        assert!(validate_sheet_buttons(&sheet("Done", "button 0"), scene).is_ok());
        assert!(validate_sheet_buttons(&sheet("Copy Destination", "button 0"), scene).is_err());
        assert!(validate_sheet_buttons(&sheet("Done", "button 1"), scene).is_err());

        for scene in ["163-extract-unread-report", "168-extract-damaged-report"] {
            assert!(SCENES.contains(&(scene, None)));
            assert!(alert_scene(scene));
            assert_eq!(mac_sheet_flag(scene), Some("--sheet-region"));
            assert!(validate_sheet_buttons(&sheet("Done", "button 0"), scene).is_ok());
            assert!(validate_sheet_buttons(&sheet("Copy Destination", "button 0"), scene).is_err());
        }

        // Return and Escape both leave the archive of an app as it is.
        let scene = "164-app-archive-change";
        assert!(SCENES.contains(&(scene, None)));
        assert!(alert_scene(scene));
        assert_eq!(mac_sheet_flag(scene), Some("--sheet-region"));
        assert!(validate_sheet_buttons(&sheet("Cancel", "escape"), scene).is_ok());
        assert!(validate_sheet_buttons(&sheet("Save", "escape"), scene).is_err());
        assert!(validate_sheet_buttons(&sheet("Cancel", "button 0"), scene).is_err());

        let scene = "165-message-export-report";
        assert!(SCENES.contains(&(scene, None)));
        assert!(alert_scene(scene));
        assert_eq!(mac_sheet_flag(scene), Some("--sheet"));
        assert!(validate_sheet_buttons(&sheet("OK", "button 0"), scene).is_ok());
        assert!(validate_sheet_buttons(&sheet("Done", "button 0"), scene).is_err());
    }

    #[test]
    fn save_review_requires_an_unchanged_staged_rename_and_focus_after_expiry() {
        let mut scene = json!({
            "archive_open": true,
            "archive_name": "workspace-demo.zip",
            "snapshot_id": "fixture",
            "staged_rename": "Revised.txt",
            "save_review": {
                "question": "Replace this file?",
                "actions": ["Replace File"],
                "detail": "Destination\nsave-review-target.zip",
                "default_button": "Cancel",
            },
        });
        assert!(validate_save_review(&scene, false).is_ok());
        assert!(validate_save_review(&scene, true).is_err());
        // Return must not replace the existing file.
        for default in [json!("Replace File"), Value::Null] {
            let mut replaces = scene.clone();
            replaces["save_review"]["default_button"] = default;
            assert!(validate_save_review(&replaces, false).is_err());
        }

        scene["save_review"] = Value::Null;
        scene["workspace_status"] =
            json!("The archive was not saved. Your changes are still staged.");
        scene["workspace_error"] =
            json!("The save review expired. Repeat the original save command.");
        scene["viewport"] = json!({"focused": true});
        assert!(validate_save_review(&scene, true).is_ok());
        scene["viewport"]["focused"] = json!(false);
        assert!(validate_save_review(&scene, true).is_err());
    }

    #[test]
    fn a_native_picker_needs_a_live_request_and_staging_needs_the_new_row() {
        let mut outline = json!({
            "archive_open": true,
            "archive_name": "workspace-demo.zip",
            "snapshot_id": "fixture",
            "outline_rows": ["Documents/", "README.txt"],
            "native_picker_pending": true,
        });
        assert!(validate_add_state(&outline, "52-add-picker").is_ok());
        outline["native_picker_pending"] = json!(false);
        assert!(validate_add_state(&outline, "52-add-picker").is_err());
        assert!(validate_add_state(&outline, "54-add-staged").is_err());
        outline["outline_rows"] = json!(["Agenda.txt", "Documents/", "README.txt"]);
        assert!(validate_add_state(&outline, "54-add-staged").is_err());
        outline["disk_input_staged"] = json!(true);
        assert!(validate_add_state(&outline, "54-add-staged").is_ok());
        outline["outline_rows"] = json!(["Agenda.txt", "Agenda.txt", "README.txt"]);
        assert!(validate_add_state(&outline, "54-add-staged").is_err());
    }

    #[test]
    fn write_limits_capture_requires_every_profile_and_the_native_actions() {
        let mut scene = json!({
            "archive_open": true,
            "zip_write_limits": {
                "question": "ZIP Write Limits",
                "detail": "Active · No Limits · no entry, size, read or time limit. The disk keeps its free-space reserve, and Stop ends the write.\n\nStandard · 1 GiB per entry, 4 GiB total, 8 GiB read, 5 minutes, up to 100,000 entries.\n\nLarge Archives · 16 GiB per entry, 64 GiB total, 160 GiB read, 30 minutes, any number of entries.\n\nApplies to New Archive, Add and Replace, and Save.",
                "details": null,
                "actions": ["Use Standard", "Use Large Archives"],
            },
        });
        assert!(validate_write_limits_state(&scene).is_ok());
        scene["zip_write_limits"]["actions"] = json!(["Use Large Archives"]);
        assert!(validate_write_limits_state(&scene).is_err());

        // Windows writes the title and buttons in sentence case, and only
        // Windows does.
        scene["os"] = json!("windows");
        scene["zip_write_limits"]["actions"] = json!(["Use Standard", "Use Large Archives"]);
        assert!(validate_write_limits_state(&scene).is_err());
        scene["zip_write_limits"]["question"] = json!("ZIP write limits");
        scene["zip_write_limits"]["actions"] = json!(["Use standard", "Use large archives"]);
        assert!(validate_write_limits_state(&scene).is_ok());
        for os in ["macos", "linux"] {
            scene["os"] = json!(os);
            assert!(validate_write_limits_state(&scene).is_err());
        }

        scene["os"] = json!("linux");
        scene["zip_write_limits"]["question"] = json!("ZIP Write Limits");
        scene["zip_write_limits"]["actions"] = json!(["Use Standard", "Use Large Archives"]);
        scene["zip_write_limits"]["detail"] = json!("Active · No Limits");
        assert!(validate_write_limits_state(&scene).is_err());
    }

    #[test]
    fn mac_metadata_capture_requires_the_system_choices_with_its_default_first() {
        let detail = |active: &str, other: &[&str]| {
            let mut detail = format!(
                "An archive made on a Mac can hold the metadata of its files and folders in ._ files (AppleDouble), beside each item or in a __MACOSX folder.\n\nActive · {active} · neither applied nor written."
            );
            for name in other {
                detail.push_str(&format!("\n\n{name} · effect."));
            }
            detail.push_str("\n\nApplies to Extract. A ._ file that holds more than metadata is always an ordinary file.");
            detail
        };
        let mut scene = json!({
            "os": "macos",
            "archive_open": true,
            "archive_name": TAR_FIXTURE,
            "snapshot_id": "tar-snapshot",
            "mac_metadata": {
                "question": "macOS Metadata in Archives",
                "detail": detail("Apply to Files", &["Ask", "Keep as ._ Files", "Leave Out"]),
                "details": null,
                "actions": ["Apply to Files", "Ask", "Keep as ._ Files", "Leave Out"],
                "default_button": "Apply to Files",
            },
        });
        assert!(alert_scene("100-macos-metadata-choice"));
        assert_eq!(expected_theme("100-macos-metadata-choice"), "light");
        assert!(validate_alert_state(&scene, "100-macos-metadata-choice").is_ok());
        assert_eq!(
            mac_sheet_flag("100-macos-metadata-choice"),
            Some("--sheet-region")
        );
        // Cancel, AppKit's second button, keeps the choice.
        let sheet = |answer: &str| json!({"default_button": "Apply to Files", "answer": answer});
        assert!(validate_sheet_buttons(&sheet("button 1"), "100-macos-metadata-choice").is_ok());
        assert!(validate_sheet_buttons(&sheet("button 0"), "100-macos-metadata-choice").is_err());
        for (pointer, invalid) in [
            ("/archive_open", json!(false)),
            ("/archive_name", json!("workspace-demo.zip")),
            ("/snapshot_id", Value::Null),
            ("/snapshot_id", json!("")),
            ("/mac_metadata/question", json!("Archive Metadata")),
            ("/mac_metadata/default_button", json!("Leave Out")),
            (
                "/mac_metadata/actions",
                json!(["Keep as ._ Files", "Leave Out"]),
            ),
            (
                "/mac_metadata/detail",
                json!(detail("Leave Out", &["Apply to Files"])),
            ),
        ] {
            let mut changed = scene.clone();
            *changed.pointer_mut(pointer).unwrap() = invalid;
            assert!(validate_mac_metadata_state(&changed).is_err(), "{pointer}");
        }

        // Windows and Linux cannot apply the metadata: three choices, Leave
        // Out first; Windows writes them in sentence case.
        scene["os"] = json!("linux");
        assert!(validate_mac_metadata_state(&scene).is_err());
        scene["mac_metadata"] = json!({
            "question": "macOS Metadata in Archives",
            "detail": detail("Leave Out", &["Ask", "Keep as ._ Files"]),
            "actions": ["Leave Out", "Ask", "Keep as ._ Files"],
            "default_button": "Leave Out",
        });
        assert!(validate_mac_metadata_state(&scene).is_ok());
        scene["os"] = json!("windows");
        assert!(validate_mac_metadata_state(&scene).is_err());
        scene["mac_metadata"] = json!({
            "question": "macOS metadata in archives",
            "detail": detail("Leave out", &["Ask", "Keep as ._ files"]),
            "actions": ["Leave out", "Ask", "Keep as ._ files"],
            "default_button": "Leave out",
        });
        assert!(validate_mac_metadata_state(&scene).is_ok());
    }

    /// Every New Archive alert is an AppKit sheet whose window-ID
    /// screenshot shows the document window behind it, so the macOS helper
    /// captures each as the screen region at the sheet's bounds. Scene 94
    /// was captured by window ID and refused as a window, not a sheet,
    /// because its name follows none of the walkthroughs' patterns (#379).
    #[test]
    fn every_new_archive_alert_is_captured_as_a_sheet_region_on_macos() {
        let new_archive_alerts = [
            "55-new-archive-review",
            "57-new-archive-method",
            "58-new-archive-destination",
            "59-new-archive-error",
            "66-new-stream-default-level",
            "67-new-stream-level",
            "68-new-stream-review",
            "94-separate-streams-review",
            "155-created-links-review",
            "72-new-rar-solid",
            "93-new-rar-options",
            "73-new-rar-review",
            "89-new-rar-recovery-record",
            "90-new-rar-recovery-volumes",
        ];
        for scene in new_archive_alerts {
            assert!(
                SCENES.iter().any(|(name, _)| *name == scene),
                "{scene} is not a scene"
            );
            assert!(alert_scene(scene), "{scene}");
            assert_eq!(mac_sheet_flag(scene), Some("--sheet-region"), "{scene}");
        }
        // Every other alert scene of New Archive's walkthroughs is listed.
        for (scene, _) in SCENES {
            if new_archive_sheet_scene(scene) {
                assert!(new_archive_alerts.contains(scene), "{scene}");
            }
        }
        // The save panel is a sheet captured by its window ID, and the
        // created documents are no sheets.
        assert_eq!(mac_sheet_flag("56-new-archive-format"), Some("--sheet"));
        assert_eq!(mac_sheet_flag("69-new-stream-created"), None);
        assert_eq!(mac_sheet_flag("70-rar-entry-details"), None);
        // The review is answered with Cancel, AppKit's second button, so
        // nothing is written.
        let sheet =
            |answer: &str| json!({"default_button": "Use Eligible Items…", "answer": answer});
        assert!(validate_sheet_buttons(&sheet("button 1"), "94-separate-streams-review").is_ok());
        assert!(validate_sheet_buttons(&sheet("button 0"), "94-separate-streams-review").is_err());
        let sheet =
            |answer: &str| json!({"default_button": "Choose Destination…", "answer": answer});
        assert!(validate_sheet_buttons(&sheet("button 1"), "155-created-links-review").is_ok());
        assert!(validate_sheet_buttons(&sheet("button 0"), "155-created-links-review").is_err());
    }

    /// Scene 155 comes right after scene 94, from the same clean stream,
    /// and before scene 70 opens its RAR in place of it.
    #[test]
    fn the_links_review_follows_the_separate_outputs_review() {
        let position = |scene: &str| SCENES.iter().position(|(name, _)| *name == scene);
        let links = position("155-created-links-review").unwrap();
        assert_eq!(position("94-separate-streams-review"), Some(links - 1));
        assert_eq!(position("70-rar-entry-details"), Some(links + 1));
        assert!(alert_scene("155-created-links-review"));
        assert!(!"155-created-links-review".contains("-new-archive-"));
    }

    #[test]
    fn created_links_scene_needs_both_links_their_targets_and_the_warning() {
        let [
            (relative, _, relative_target),
            (absolute, _, absolute_target),
        ] = LINK_INPUT_LINKS;
        let warning = format!(
            "\"{LINK_INPUT}/{absolute}\" is a link to the absolute path \"{absolute_target}\". It is stored as it is, as tar stores it, so the archive shows a path of this computer. ArcForge's extraction does not create it as a link; other tools may, and it then points to that path on their system."
        );
        let mut review = json!({
            "archive_open": true,
            "archive_name": CREATED_STREAM,
            "snapshot_id": "stream",
            "document_dirty": false,
            "staged_path": null,
            "workspace_error": null,
            "new_archive_review": {
                "question": "Review New ZIP Archive",
                "kind": "warning",
                "detail": format!(
                    "4 entries · 32 bytes · Deflate level 6 · ZIP64 when needed\nNo password.\nZIP write limits · No limits\n\n{warning}"
                ),
                "details": format!(
                    "{LINK_INPUT}/\n{LINK_INPUT}/{absolute} · Link to {absolute_target} · absolute target · ZIP mode 0777\n{LINK_INPUT}/{relative} · Link to {relative_target} · ZIP mode 0777\n{LINK_INPUT}/readme.txt · ZIP mode 0644"
                ),
                "actions": ["Choose Destination…", "Add More Inputs…", "Options…"],
                "options": ["Compression…", "Password…", "One ZIP per Input…", "ZIP Write Limits…"],
            },
        });
        let scene = "155-created-links-review";
        assert!(validate_alert_state(&review, scene).is_ok());
        let without_warning = "4 entries · Deflate level 6 · ZIP64 when needed\nNo password.";
        let mut rows_in_detail = review.clone();
        rows_in_detail["new_archive_review"]["detail"] = json!(format!(
            "{}\n\n{}",
            review["new_archive_review"]["detail"].as_str().unwrap(),
            review["new_archive_review"]["details"].as_str().unwrap()
        ));
        rows_in_detail["new_archive_review"]["details"] = json!(null);
        assert!(validate_alert_state(&rows_in_detail, scene).is_ok());
        for (pointer, invalid) in [
            // The warning about the absolute link is in the review.
            ("/new_archive_review/detail", json!(without_warning)),
            // A folder whose links could not be made shows no link rows.
            (
                "/new_archive_review/details",
                json!(format!(
                    "{LINK_INPUT}/\n{LINK_INPUT}/readme.txt · ZIP mode 0644"
                )),
            ),
            // The relative link has no warning, and the absolute one is marked.
            (
                "/new_archive_review/details",
                json!(format!(
                    "{LINK_INPUT}/{absolute} · Link to {absolute_target}\n{LINK_INPUT}/{relative} · Link to {relative_target} · absolute target\n{LINK_INPUT}/readme.txt"
                )),
            ),
            ("/new_archive_review/kind", json!("question")),
            (
                "/new_archive_review/question",
                json!("Review New TAR Archive"),
            ),
            (
                "/new_archive_review/actions",
                json!(["Use Eligible Items…", "Add More Inputs…", "Options…"]),
            ),
            ("/archive_name", json!("Field Notes.rar")),
            ("/document_dirty", json!(true)),
            ("/workspace_error", json!("failed")),
        ] {
            let mut changed = review.clone();
            *changed.pointer_mut(pointer).unwrap() = invalid;
            assert!(validate_alert_state(&changed, scene).is_err(), "{pointer}");
        }
        // Windows writes the title and buttons in sentence case.
        review["os"] = json!("windows");
        assert!(validate_alert_state(&review, scene).is_err());
        review["new_archive_review"]["question"] = json!("Review new ZIP archive");
        review["new_archive_review"]["actions"] =
            json!(["Choose destination…", "Add more inputs…", "Options…"]);
        review["new_archive_review"]["options"] = json!([
            "Compression…",
            "Password…",
            "One ZIP per input…",
            "ZIP write limits…"
        ]);
        assert!(validate_alert_state(&review, scene).is_ok());
    }

    /// The harness writes the folder with its links, and scene 155's check
    /// notices a link that is no longer one.
    #[test]
    #[cfg(unix)]
    fn the_links_folder_is_written_with_its_links_and_checked() {
        let folder =
            std::env::temp_dir().join(format!("arcforge-link-input-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir(&folder).unwrap();
        let directory = folder.as_path();
        write_link_input(directory).unwrap();
        assert!(link_input_intact(directory).unwrap());
        let input = directory.join(LINK_INPUT);
        assert_eq!(
            fs::read_link(input.join("hosts")).unwrap(),
            Path::new("/etc/hosts")
        );
        // A second run in the same folder fails instead of reusing it.
        assert!(write_link_input(directory).is_err());
        fs::remove_file(input.join("latest")).unwrap();
        fs::write(input.join("latest"), LINK_INPUT_FILE.1).unwrap();
        assert!(!link_input_intact(directory).unwrap());
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn separate_streams_scene_needs_the_skipped_folder_and_the_gzip_output() {
        let mut review = json!({
            "archive_open": true,
            "archive_name": CREATED_STREAM,
            "snapshot_id": "stream",
            "document_dirty": false,
            "staged_path": null,
            "workspace_error": null,
            "new_archive_review": {
                "question": "Review New Compressed Files",
                "kind": "warning",
                "detail": format!(
                    "1 entry · 26 bytes · {SEPARATE_STREAM_SETTINGS}\n1 item will be skipped.\n\nEach gzip file is verified and saved separately. If the operation stops, the files already saved stay in the destination folder.\n\nA selected folder is skipped: each gzip file holds one file. Choose ZIP Archives in Options…, Format… to include folders."
                ),
                "details": "Skipped input\n    Station Log/ · Skip · is a folder, and a compressed file holds one file\nAgenda.txt.gz\n    Agenda.txt",
                "actions": ["Use Eligible Items…", "Add More Inputs…", "Options…"],
                "options": ["Format…", "Compression…", "Combine in One ZIP…"],
            },
        });
        assert!(alert_scene("94-separate-streams-review"));
        assert!(validate_alert_state(&review, "94-separate-streams-review").is_ok());
        for (pointer, invalid) in [
            // The folder is listed as skipped and the review says why.
            (
                "/new_archive_review/details",
                json!("Agenda.txt.gz\n    Agenda.txt"),
            ),
            (
                "/new_archive_review/detail",
                json!(format!(
                    "1 entry · {SEPARATE_STREAM_SETTINGS}\n1 item will be skipped."
                )),
            ),
            // One ZIP per output is another review.
            (
                "/new_archive_review/question",
                json!("Review New ZIP Archives"),
            ),
            // Three actions at most besides Cancel (#502), and the type
            // of each output first behind Options….
            (
                "/new_archive_review/actions",
                json!([
                    "Use Eligible Items…",
                    "Choose Destination…",
                    "Add More Inputs…",
                    "Options…"
                ]),
            ),
            (
                "/new_archive_review/options",
                json!(["Compression…", "Combine in One ZIP…"]),
            ),
            ("/archive_name", json!("Meeting Pack.zip")),
            ("/document_dirty", json!(true)),
        ] {
            let mut changed = review.clone();
            *changed.pointer_mut(pointer).unwrap() = invalid;
            assert!(
                validate_alert_state(&changed, "94-separate-streams-review").is_err(),
                "{pointer}"
            );
        }
        // Windows writes the title and buttons in sentence case.
        review["os"] = json!("windows");
        assert!(validate_alert_state(&review, "94-separate-streams-review").is_err());
        review["new_archive_review"]["question"] = json!("Review new compressed files");
        review["new_archive_review"]["actions"] =
            json!(["Use eligible items…", "Add more inputs…", "Options…"]);
        review["new_archive_review"]["options"] =
            json!(["Format…", "Compression…", "Combine in one ZIP…"]);
        assert!(validate_alert_state(&review, "94-separate-streams-review").is_ok());
    }

    #[test]
    fn new_stream_scenes_need_the_xz_choices_and_the_verified_stream() {
        let mut review = json!({
            "archive_open": true,
            "archive_name": "Meeting Pack.zip",
            "snapshot_id": "created ZIP",
            "document_dirty": false,
            "staged_path": null,
            "workspace_error": null,
            "new_archive_review": {
                "question": "Review New Compressed File",
                "detail": format!("1 entry · 26 bytes · {STREAM_SETTINGS}\nEncryption is unavailable."),
                "details": "Agenda.txt",
                "actions": ["Choose Destination…", "Add More Inputs…", "Options…"],
                "options": ["Compression…"],
            },
        });
        assert!(validate_new_stream_state(&review, "68-new-stream-review").is_ok());
        review["new_archive_review"]["details"] = json!("Agenda.txt · ZIP mode 0644");
        assert!(validate_new_stream_state(&review, "68-new-stream-review").is_err());
        review["new_archive_review"]["details"] = json!("Agenda.txt");
        // A stream has no per-input layout, and the review offers three
        // actions at most (#502).
        review["new_archive_review"]["options"] = json!(["Compression…", "One ZIP per Input…"]);
        assert!(validate_new_stream_state(&review, "68-new-stream-review").is_err());
        review["new_archive_review"]["options"] = json!(["Compression…"]);
        review["new_archive_review"]["actions"] = json!([
            "Choose Destination…",
            "Compression Options…",
            "Add More Inputs…",
            "Options…"
        ]);
        assert!(validate_new_stream_state(&review, "68-new-stream-review").is_err());
        review["new_archive_review"]["actions"] =
            json!(["Choose Destination…", "Add More Inputs…", "Options…"]);
        review["new_archive_review"]["detail"] =
            json!("1 entry · XZ level 6 · One file, without a ZIP");
        assert!(validate_new_stream_state(&review, "68-new-stream-review").is_err());
        review["new_archive_review"]["detail"] = json!(format!("1 entry · {STREAM_SETTINGS}"));
        review["document_dirty"] = json!(true);
        assert!(validate_new_stream_state(&review, "68-new-stream-review").is_err());

        let mut created = json!({
            "archive_open": true,
            "archive_name": CREATED_STREAM,
            "snapshot_id": "stream",
            "document_dirty": false,
            "staged_path": null,
            "workspace_error": null,
            "provider": "stream-rs",
            "format": "xz",
            "outline_rows": ["Agenda.txt"],
            "entry_codec": "lzma2",
            "entry_size_recorded": true,
            "inspector_visible": true,
            "inspector_tab": 1,
            "format_details": ["Check: CRC-64 of each block"],
            "workspace_status": "Created Agenda.txt.xz · 1 entry · 84 bytes",
        });
        assert!(validate_new_stream_state(&created, "69-new-stream-created").is_ok());
        created["format_details"] = json!([]);
        assert!(validate_new_stream_state(&created, "69-new-stream-created").is_err());
        created["format_details"] = json!(["Check: CRC-64 of each block"]);
        created["archive_name"] = json!(CREATED_ZIP);
        assert!(validate_new_stream_state(&created, "69-new-stream-created").is_err());
    }

    #[test]
    fn new_archive_error_needs_the_occupied_name_and_the_original_staged_path() {
        let error = "destination already exists: /capture/Occupied.zip";
        let mut scene = json!({
            "os": "macos",
            "archive_open": true,
            "archive_name": "workspace-demo.zip",
            "snapshot_id": "prior ZIP",
            "document_dirty": true,
            "staged_path": "Revised.txt",
            "workspace_error": error,
            "new_archive_review": {
                "question": "Review New ZIP Archive",
                "detail": format!("1 entry · Store · ZIP64 when needed\nNo password.\n{error}"),
                "details": format!("Agenda.txt · 1970-01-01 00:16:40 UTC only · {AGENDA_SOURCE_LABEL} · ZIP mode {AGENDA_ZIP_MODE:04o}"),
                "actions": ["Choose Destination…", "Add More Inputs…", "Options…"],
                "options": ["Compression…", "Password…", "One ZIP per Input…", "ZIP Write Limits…"],
            },
        });
        assert!(validate_new_archive_state(&scene, "59-new-archive-error").is_ok());
        // Password must be available behind Options….
        scene["new_archive_review"]["options"] =
            json!(["Compression…", "One ZIP per Input…", "ZIP Write Limits…"]);
        assert!(validate_new_archive_state(&scene, "59-new-archive-error").is_err());
        scene["new_archive_review"]["options"] = json!([
            "Compression…",
            "Password…",
            "One ZIP per Input…",
            "ZIP Write Limits…"
        ]);
        scene["staged_path"] = json!("Other.txt");
        assert!(validate_new_archive_state(&scene, "59-new-archive-error").is_err());
        scene["staged_path"] = json!("Revised.txt");
        scene["workspace_error"] = json!("destination already exists: /capture/Other.zip");
        assert!(validate_new_archive_state(&scene, "59-new-archive-error").is_err());
    }

    /// Scene 56 is New Archive's save panel: the readiness record lists the
    /// Format control's types with ZIP selected, and on macOS the sheet's
    /// own pop-up must show the same (#502).
    #[test]
    fn the_new_archive_save_panel_offers_every_type_with_zip_selected() {
        let streams = [
            ("gzip", "gz"),
            ("XZ", "xz"),
            ("Zstandard", "zst"),
            ("bzip2", "bz2"),
            ("lzip", "lz"),
            ("Brotli", "br"),
            ("zlib", "zz"),
        ];
        let mut types: Vec<(String, String)> = [
            ("ZIP archive", "zip"),
            ("7z archive", "7z"),
            ("RAR archive", "rar"),
            ("CAB archive", "cab"),
            ("WIM image", "wim"),
            ("TAR archive", "tar"),
        ]
        .map(|(name, extension)| (name.to_owned(), extension.to_owned()))
        .into();
        types.extend(streams.iter().map(|(name, extension)| {
            (
                format!("TAR archive with {name}"),
                format!("tar.{extension}"),
            )
        }));
        types.extend(
            streams
                .iter()
                .map(|(name, extension)| (format!("{name} file"), (*extension).to_owned())),
        );
        let formats: Vec<_> = types
            .iter()
            .map(|(name, extension)| json!({"name": name, "extension": extension}))
            .collect();
        let items: Vec<_> = types
            .iter()
            .map(|(name, extension)| format!("{name} (.{extension})"))
            .collect();
        let mut panel = json!({
            "os": "macos",
            "archive_open": true,
            "archive_name": "workspace-demo.zip",
            "snapshot_id": "prior ZIP",
            "document_dirty": true,
            "staged_path": "Revised.txt",
            "workspace_error": null,
            "native_picker_pending": true,
            "native_picker_title": "Create Archive",
            "new_archive_panel": {"name": "Agenda.txt.zip", "formats": formats, "selected": 0},
            "native_panel": {"formats": items, "selected_format": "ZIP archive (.zip)"},
        });
        assert!(validate_new_archive_panel(&panel).is_ok());
        for (pointer, wrong) in [
            ("/native_picker_title", json!("Save ZIP As")),
            ("/new_archive_panel/name", json!("Untitled.zip")),
            ("/new_archive_panel/selected", json!(1)),
            ("/new_archive_panel/formats", json!([])),
            ("/native_panel/selected_format", json!("XZ file (.xz)")),
            ("/native_panel/formats", json!(["ZIP archive (.zip)"])),
            ("/document_dirty", json!(false)),
            ("/workspace_error", json!("failed")),
        ] {
            let mut invalid = panel.clone();
            *invalid.pointer_mut(pointer).unwrap() = wrong;
            assert!(validate_new_archive_panel(&invalid).is_err(), "{pointer}");
        }
        // Only the Mac and Linux panels lack the self-extracting 7z.
        let mut offering = panel.clone();
        offering["new_archive_panel"]["formats"]
            .as_array_mut()
            .unwrap()
            .insert(
                2,
                json!({"name": "Self-extracting 7z archive", "extension": "exe"}),
            );
        assert!(validate_new_archive_panel(&offering).is_err());
        // Windows writes the panel's title in sentence case; the observer
        // checks the dialog itself there. Its panel offers the
        // self-extracting 7z after 7z (#120).
        panel["os"] = json!("windows");
        panel["staged_path"] = json!("Agenda.txt");
        panel["native_picker_title"] = json!("Create archive");
        assert!(validate_new_archive_panel(&panel).is_err());
        offering["os"] = json!("windows");
        offering["staged_path"] = json!("Agenda.txt");
        assert!(validate_new_archive_panel(&offering).is_err());
        offering["native_picker_title"] = json!("Create archive");
        assert!(validate_new_archive_panel(&offering).is_ok());
        let formats = offering["new_archive_panel"]["formats"]
            .as_array_mut()
            .unwrap();
        let sfx = formats.remove(2);
        formats.push(sfx);
        assert!(validate_new_archive_panel(&offering).is_err());
    }

    /// Scenes 57, 66 and 67: Compression Options offers the ZIP's methods
    /// only, and a level question shows at most three buttons besides
    /// Cancel, the default level first (#502).
    #[test]
    fn method_and_level_questions_have_at_most_three_buttons() {
        let method = json!({
            "os": "linux",
            "archive_open": true,
            "archive_name": "workspace-demo.zip",
            "snapshot_id": "prior ZIP",
            "document_dirty": true,
            "staged_path": "Agenda.txt",
            "workspace_error": null,
            "new_archive_review": {
                "question": "Compression Method",
                "actions": ["Deflate…", "Store"],
            },
        });
        assert!(validate_new_archive_state(&method, "57-new-archive-method").is_ok());
        let mut windows = method.clone();
        windows["os"] = json!("windows");
        windows["new_archive_review"]["question"] = json!("Compression method");
        assert!(validate_new_archive_state(&windows, "57-new-archive-method").is_ok());
        let mut old = method.clone();
        old["new_archive_review"]["actions"] = json!([
            "Deflate…",
            "Store",
            "RAR Archive…",
            "7z Archive…",
            "TAR Archive…",
            "Single-File Formats…"
        ]);
        assert!(validate_new_archive_state(&old, "57-new-archive-method").is_err());

        let detail = "Level 0 is fastest. Level 6, the default, gives the smallest files.";
        let mut level = json!({
            "os": "windows",
            "archive_open": true,
            "archive_name": CREATED_ZIP,
            "snapshot_id": "created ZIP",
            "document_dirty": false,
            "staged_path": null,
            "workspace_error": null,
            "new_archive_review": {
                "question": "XZ level",
                "detail": detail,
                "actions": ["Level 6", "Other levels…"],
            },
        });
        assert!(validate_new_stream_state(&level, "66-new-stream-default-level").is_ok());
        assert!(validate_new_stream_state(&level, "67-new-stream-level").is_err());
        level["new_archive_review"]["actions"] = json!(["Level 0", "Level 1", "Other levels…"]);
        assert!(validate_new_stream_state(&level, "67-new-stream-level").is_ok());
        level["os"] = json!("macos");
        assert!(validate_new_stream_state(&level, "67-new-stream-level").is_err());
    }

    #[test]
    fn windows_case_lowers_title_words_but_keeps_names() {
        for (title, windows) in [
            ("Review New ZIP Archive", "Review new ZIP archive"),
            ("Choose Destination…", "Choose destination…"),
            ("10% of the Volumes", "10% of the volumes"),
            ("Brotli Level", "Brotli level"),
            ("RAR 5…", "RAR 5…"),
            ("ZIP Write Limits…", "ZIP write limits…"),
            ("ZIP Write Limits", "ZIP write limits"),
            ("Use Large Archives", "Use large archives"),
            ("Remove Limits", "Remove limits"),
            ("RAR Options", "RAR options"),
        ] {
            assert_eq!(os_case("windows", title), windows);
            assert_eq!(os_case("linux", title), title);
            assert_eq!(os_case("macos", title), title);
        }
    }

    #[test]
    fn add_review_requires_the_original_outline_and_the_native_cancel_result() {
        let mut outline = json!({
            "archive_open": true,
            "archive_name": "workspace-demo.zip",
            "snapshot_id": "fixture",
            "outline_rows": ["Documents/", "README.txt"],
        });
        assert!(validate_add_state(&outline, "47-before-add").is_ok());
        assert!(validate_add_state(&outline, "49-add-cancelled").is_err());

        outline["workspace_status"] = json!("The archive is unchanged.");
        assert!(validate_add_state(&outline, "49-add-cancelled").is_ok());

        outline["add_review"] = json!({
            "question": "Add and Replace",
            "detail": "Archive folder · Archive root\n1 added, 0 replaced\nZIP write limits · No Limits",
            "details": format!("Add · Agenda.txt · 1970-01-01 00:16:40 UTC only · {AGENDA_SOURCE_LABEL} · ZIP mode {AGENDA_ZIP_MODE:04o}"),
            "actions": ["Stage Changes"],
        });
        assert!(validate_add_state(&outline, "48-add-review").is_ok());
        assert!(validate_add_state(&outline, "49-add-cancelled").is_err());

        outline["add_review"]["detail"] =
            json!("Archive folder · Archive root\n1 added, 0 replaced");
        assert!(validate_add_state(&outline, "48-add-review").is_err());
        outline["add_review"]["detail"] = json!(
            "Archive folder · Archive root\n1 added, 0 replaced\nZIP write limits · No Limits"
        );

        let reviewed = outline["add_review"]["details"].clone();
        outline["add_review"]["details"] = json!(format!(
            "Add · Agenda.txt · 1970-01-01 00:16:40 UTC only · ZIP mode {AGENDA_ZIP_MODE:04o}"
        ));
        assert!(validate_add_state(&outline, "48-add-review").is_err());
        outline["add_review"]["details"] = reviewed;

        outline["outline_rows"] = json!(["Agenda.txt"]);
        assert!(validate_add_state(&outline, "48-add-review").is_err());
    }

    #[test]
    fn the_open_with_submenu_is_the_desktops_list_with_the_keyboard_on_top() {
        let submenu = |items: &[&str], listing: &str, applications: u64, focused: Option<&str>| {
            json!({
                "archive_open": true, "workspace_error": null,
                "open_with_submenu": {
                    "presentation": "drawn", "title": "Open With", "items": items,
                    "listing": listing, "applications": applications, "focused": focused,
                },
            })
        };
        let other = "Other Application…";
        let found = ["Text Editor (default)", "-", "Vim", "-", other];
        validate_open_with_state(&submenu(&found, "found", 2, Some("Text Editor (default)")))
            .unwrap();
        validate_open_with_state(&submenu(&[other], "found", 0, Some(other))).unwrap();
        validate_open_with_state(&submenu(&["No Applications Found"], "found", 0, None)).unwrap();
        validate_open_with_state(&submenu(&["No desktop portal"], "unavailable", 0, None)).unwrap();
        // An invented application, a list still being looked up, the
        // keyboard elsewhere, a stray separator and the wrong title fail.
        assert!(validate_open_with_state(&submenu(&found, "found", 1, Some("Vim"))).is_err());
        assert!(
            validate_open_with_state(&submenu(&["Looking for Applications…"], "found", 0, None))
                .is_err()
        );
        assert!(validate_open_with_state(&submenu(&found, "found", 2, Some(other))).is_err());
        assert!(
            validate_open_with_state(&submenu(&["-", other], "found", 0, Some(other))).is_err()
        );
        let mut retitled = submenu(&found, "found", 2, Some("Text Editor (default)"));
        retitled["open_with_submenu"]["title"] = json!("Open with");
        assert!(validate_open_with_state(&retitled).is_err());
    }

    fn scene() -> Value {
        json!({
            "schema_version": 2, "scene": "02-image-preview", "archive_open": true,
            "selected_entry_name": "Photos/Color-study.png",
            "capture_kind": "native-client-area", "native_window_chrome": false,
            "renderer": expected_capture_renderer(), "preview_crc32_verified": true,
            "rendered_frames_after_ready": 2, "os": std::env::consts::OS,
            "architecture": std::env::consts::ARCH, "pixel_dimensions": [1280, 800],
            "pixels_per_point": 1.0, "snapshot_id": "opened-real-fixture", "theme": "light",
            "metadata_revision": "ab".repeat(32), "preview_image_size": [960, 640],
            "native_shell_attached": cfg!(target_os = "macos"),
            "native_window_id": if cfg!(target_os = "macos") { Some(12) } else { None },
        })
    }

    fn write_png(name: &str, color: png::ColorType, pixels: &[u8], size: [u32; 2]) -> PathBuf {
        let path = std::env::temp_dir().join(format!("arcforge-{name}-{}.png", std::process::id()));
        let mut encoder = png::Encoder::new(File::create(&path).unwrap(), size[0], size[1]);
        encoder.set_color(color);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(pixels)
            .unwrap();
        path
    }

    #[test]
    fn dark_captures_are_told_apart_by_their_mean_luma() {
        // A dark menu with a little light text, and its light counterpart.
        let mut dark = [43_u8, 43, 43].repeat(100);
        dark[..30].fill(240);
        let dark = write_png("dark", png::ColorType::Rgb, &dark, [10, 10]);
        let light = write_png("light", png::ColorType::Rgb, &[238; 300], [10, 10]);
        assert_eq!(dark_luma(&dark, "dark").unwrap(), 63.0);
        let error = dark_luma(&light, "the light menu").unwrap_err().to_string();
        assert!(error.contains("the light menu is not dark"), "{error}");
        // Transparent corners of a window capture do not darken it.
        let mut corners = [250_u8, 250, 250, 255].repeat(100);
        corners[..80].fill(0);
        let corners = write_png("corners", png::ColorType::Rgba, &corners, [10, 10]);
        assert_eq!(mean_luma(&corners).unwrap().round(), 250.0);
        for path in [dark, light, corners] {
            fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn the_dark_row_menu_scene_requires_the_selected_readme_and_its_menu() {
        let mut menu = scene();
        menu["scene"] = json!("43-dark-row-menu");
        menu["theme"] = json!("dark");
        menu["archive_open"] = json!(true);
        menu["snapshot_id"] = json!("demo");
        menu["workspace_error"] = json!(null);
        menu["selected_paths"] = json!(["Documents/README.txt"]);
        menu["menu_anchor_path"] = json!("Documents/README.txt");
        menu["menu_target_path"] = json!(null);
        menu["dark_row_context_menu"] = json!({"presentation": "drawn", "items": []});
        let valid =
            |value: &Value| validate_scene(value, "43-dark-row-menu", None, [1280, 800]).is_ok();
        assert!(valid(&menu));
        for (key, value) in [
            ("theme", json!("light")),
            ("selected_paths", json!(["Documents/Guide.txt"])),
            ("menu_target_path", json!("Documents/Guide.txt")),
            ("dark_row_context_menu", json!(null)),
        ] {
            let mut invalid = menu.clone();
            invalid[key] = value;
            assert!(!valid(&invalid), "{key}");
        }
        assert!(native_menu::menu_scene("43-dark-row-menu").is_some());
    }

    #[test]
    fn a_short_alert_png_passes_only_with_the_alert_minimum() {
        let path = std::env::temp_dir().join(format!("arcforge-alert-{}.png", std::process::id()));
        // A PNG signature and IHDR header matching the 260 by 222 AppKit sheet.
        let mut header = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        header.extend(260u32.to_be_bytes());
        header.extend(222u32.to_be_bytes());
        fs::write(&path, &header).unwrap();
        assert!(native_png_dimensions(&path, alert_scene("60-new-archive-created")).is_err());
        assert_eq!(
            native_png_dimensions(&path, alert_scene("57-new-archive-method")).unwrap(),
            [260, 222]
        );
        fs::remove_file(&path).unwrap();
    }

    #[test]
    fn rejects_wrong_platform_unchecked_preview_or_missing_real_image() {
        let valid = scene();
        let validate = |value: &Value| {
            validate_scene(
                value,
                "02-image-preview",
                Some("Photos/Color-study.png"),
                [1280, 800],
            )
        };
        assert!(validate(&valid).is_ok());
        for (key, value) in [
            ("os", json!("made-up-os")),
            ("preview_crc32_verified", json!(false)),
            ("preview_image_size", json!(null)),
            ("rendered_frames_after_ready", json!(0)),
            ("native_window_chrome", json!(true)),
            ("pixel_dimensions", json!([100, 100])),
        ] {
            let mut invalid = valid.clone();
            invalid[key] = value;
            assert!(validate(&invalid).is_err(), "{key}");
        }
    }

    #[test]
    fn file_open_capture_requires_a_handoff_and_the_complete_copy() {
        let mut observed = scene();
        observed["scene"] = json!("10-open-in-default-app");
        observed["selected_entry_name"] = json!("Documents/Handbook.txt");
        observed["preview_bytes"] = json!(200);
        let validate = |value: &Value| {
            validate_scene(
                value,
                "10-open-in-default-app",
                Some("Documents/Handbook.txt"),
                [1280, 800],
            )
        };
        assert!(validate(&observed).is_err());
        observed["system_open_succeeded"] = json!(true);
        observed["opened_copy_bytes"] = json!(199);
        assert!(validate(&observed).is_err());
        observed["opened_copy_bytes"] = json!(200);
        assert!(validate(&observed).is_ok());
    }

    #[test]
    fn listing_capture_requires_real_scope_and_successful_export_evidence() {
        let mut observed = scene();
        observed["scene"] = json!("15-listing-exported");
        observed["listing_scope"] = json!("archive");
        observed["listing_format"] = json!("csv");
        observed["listing_record_count"] = json!(13);
        observed["native_picker_pending"] = json!(false);
        observed["listing_destination_source"] = json!("capture-controller");
        observed["listing_exported_bytes"] = json!(1200);
        assert!(validate_scene(&observed, "15-listing-exported", None, [1280, 800]).is_ok());
        for (key, value) in [
            ("listing_scope", json!("selection")),
            ("listing_format", json!("text")),
            ("listing_record_count", json!(12)),
            ("listing_exported_bytes", json!(null)),
            ("listing_exported_bytes", json!(0)),
            ("native_picker_pending", json!(true)),
            ("listing_destination_source", json!("native-save-panel")),
        ] {
            let mut invalid = observed.clone();
            invalid[key] = value;
            assert!(
                validate_scene(&invalid, "15-listing-exported", None, [1280, 800]).is_err(),
                "{key}"
            );
        }
    }

    #[test]
    fn cp850_capture_requires_the_selected_codec_original_name_and_verified_payload() {
        let mut observed = scene();
        observed["scene"] = json!("16-cp850-fallback");
        observed["selected_entry_id"] = json!(0);
        observed["selected_entry_name"] = json!("Søren.txt");
        observed["raw_name_hex"] = json!("539b72656e2e747874");
        observed["filename_encoding"] = json!("cp850");
        observed["filename_encoding_label"] = json!("CP850");
        observed["preview_bytes"] = json!(b"Legacy filename fixture.\n".len());
        let validate = |value: &Value| {
            validate_scene(value, "16-cp850-fallback", Some("Søren.txt"), [1280, 800])
        };
        assert!(validate(&observed).is_ok());
        for (key, value) in [
            ("selected_entry_id", json!(1)),
            ("selected_entry_name", json!("S¢ren.txt")),
            ("raw_name_hex", json!("536f72656e2e747874")),
            ("filename_encoding", json!("cp437")),
            ("filename_encoding_label", json!(null)),
            ("preview_bytes", json!(0)),
            ("preview_crc32_verified", json!(false)),
        ] {
            let mut invalid = observed.clone();
            invalid[key] = value;
            assert!(validate(&invalid).is_err(), "{key}");
        }
    }

    #[test]
    fn native_evidence_requires_a_clean_committed_source() {
        assert!(require_clean_source(&(Some("a".repeat(40)), false)).is_ok());
        assert!(require_clean_source(&(Some("a".repeat(40)), true)).is_err());
        assert!(require_clean_source(&(None, false)).is_err());
    }

    #[test]
    fn filename_capture_requires_conflict_then_explicit_original_name_selection() {
        for (name, selected) in [
            ("17-filename-conflict", false),
            ("18-filename-selected", true),
        ] {
            let mut observed = scene();
            observed["scene"] = json!(name);
            observed["selected_entry_id"] = json!(0);
            observed["selected_entry_name"] = json!(if selected {
                "Local name.txt"
            } else {
                "legacy.txt"
            });
            observed["filename_state"] = json!(if selected { "resolved" } else { "conflict" });
            observed["filename_candidate_count"] = json!(2);
            observed["filename_selected_candidate"] = json!(if selected {
                Some("local-unicode:0")
            } else {
                None
            });
            observed["filename_control_visible"] = json!(true);
            observed["pending_renames"] = json!(0);
            observed["pending_deletions"] = json!(0);
            let validate = |value: &Value| validate_scene(value, name, None, [1280, 800]);
            assert!(validate(&observed).is_ok());
            for (key, value) in [
                ("archive_open", json!(false)),
                ("selected_entry_id", json!(1)),
                ("snapshot_id", json!(null)),
                ("metadata_revision", json!("not-a-revision")),
                ("filename_state", json!("provisional")),
                ("filename_candidate_count", json!(1)),
                ("filename_selected_candidate", json!("central-unicode:0")),
                ("filename_control_visible", json!(false)),
                ("pending_renames", json!(1)),
            ] {
                let mut invalid = observed.clone();
                invalid[key] = value;
                assert!(validate(&invalid).is_err(), "{name}: {key}");
            }
            if selected {
                observed["selected_entry_name"] = json!("legacy.txt");
                assert!(
                    validate(&observed).is_err(),
                    "raw recovery is not a recorded-name selection"
                );
            }
        }
    }

    #[test]
    fn filename_selection_cannot_replace_the_snapshot_revision_or_entry() {
        let before = json!({
            "snapshot_id": "original-open", "metadata_revision": "ab".repeat(32),
            "selected_entry_id": 0,
        });
        assert!(validate_filename_transition(&before, &before).is_ok());
        for (field, changed) in [
            ("snapshot_id", json!("another-open")),
            ("metadata_revision", json!("cd".repeat(32))),
            ("selected_entry_id", json!(1)),
        ] {
            let mut after = before.clone();
            after[field] = changed;
            assert!(
                validate_filename_transition(&before, &after).is_err(),
                "{field}"
            );
            after[field] = json!(null);
            assert!(
                validate_filename_transition(&after, &after).is_err(),
                "missing {field}"
            );
        }
    }

    #[test]
    fn filename_workflow_evidence_rejects_scope_loss_and_unobserved_conversion_undo() {
        let observed = json!({
            "archive_open": true, "snapshot_id": "same-open-document", "metadata_revision": "ab".repeat(32),
            "filename_paths": [[0,"Group/Søren.txt","resolved","47726f75702f539b72656e2e747874",0],
                [1,"Group/café.txt","resolved","47726f75702f636166c3a92e747874",2048],
                [2,"Other/S¢ren.txt","provisional","4f746865722f539b72656e2e747874",0],
                [3,"plain.txt","resolved","706c61696e2e747874",0]],
            "document_dirty": true, "pending_conversions": 1, "filename_review_open": false,
            "filename_remembered": true, "conversion_undo_redo_verified": true,
            "filename_selected_folders": ["Group/"], "filename_selected_ids": [],
        });
        validate_filename_workflow(&observed, "25-filename-conversion-staged").unwrap();
        for (field, value) in [
            ("conversion_undo_redo_verified", json!(false)),
            ("filename_selected_ids", json!([0, 1])),
            ("filename_selected_folders", json!([])),
            ("document_dirty", json!(false)),
            ("pending_conversions", json!(2)),
            ("filename_remembered", json!(false)),
        ] {
            let mut invalid = observed.clone();
            invalid[field] = value;
            assert!(
                validate_filename_workflow(&invalid, "25-filename-conversion-staged").is_err(),
                "{field}"
            );
        }
        let mut changed_outside = observed;
        changed_outside["filename_paths"][2][1] = json!("Other/Søren.txt");
        assert!(
            validate_filename_workflow(&changed_outside, "25-filename-conversion-staged").is_err()
        );
    }

    #[test]
    fn display_mode_must_survive_the_configuration_helper_process() {
        let configured = json!({
            "status": "changed", "display_id": 1,
            "after": {"mode_id": 9, "width": 1600, "height": 1200},
            "after_bounds": [0, 0, 1600, 1200],
        });
        let observed = json!({
            "status": "observed", "display_id": 1,
            "mode": {"mode_id": 9, "width": 1600, "height": 1200},
            "bounds": [0, 0, 1600, 1200],
        });
        let mut retained = configured.clone();
        record_display_after_helper_exit(&mut retained, observed.clone());
        assert_eq!(retained["status"], "changed");
        assert_eq!(retained["persists_after_helper_exit"], true);
        assert_eq!(retained["after_helper_exit"], observed);

        let mut reverted = observed.clone();
        reverted["mode"] = json!({"mode_id": 3, "width": 1024, "height": 768});
        reverted["bounds"] = json!([0, 0, 1024, 768]);
        let mut stale_bounds = observed;
        stale_bounds["bounds"] = json!([0, 0, 1024, 768]);
        for observation in [reverted, stale_bounds, json!({"status": "unavailable"})] {
            let mut report = configured.clone();
            record_display_after_helper_exit(&mut report, observation.clone());
            assert_eq!(report["status"], "unavailable");
            assert_eq!(report["persists_after_helper_exit"], false);
            assert_eq!(report["after_helper_exit"], observation);
        }
    }

    #[test]
    fn move_captures_require_the_held_drag_and_then_the_staged_move() {
        let mut dragging = scene();
        dragging["scene"] = json!("32-move-drag");
        dragging["archive_open"] = json!(true);
        dragging["archive_name"] = json!("workspace-demo.zip");
        dragging["snapshot_id"] = json!("demo");
        dragging["workspace_error"] = json!(null);
        dragging["dragged_rows"] = json!(1);
        dragging["drop_target"] = json!("Documents");
        dragging["drop_target_expanded"] = json!(true);
        dragging["drop_group"] = json!([
            "Documents/",
            "Documents/Guide.txt",
            "Documents/Notes/",
            "Documents/Release-notes.md"
        ]);
        dragging["moved_entry"] = json!(null);
        dragging["pending_renames"] = json!(0);
        dragging["document_dirty"] = json!(false);
        let mut moved = dragging.clone();
        moved["scene"] = json!("33-moved-entries");
        moved["dragged_rows"] = json!(0);
        moved["drop_target"] = json!(null);
        moved["drop_target_expanded"] = json!(false);
        moved["drop_group"] = json!([]);
        moved["moved_entry"] = json!("Documents/README.txt");
        moved["pending_renames"] = json!(1);
        moved["document_dirty"] = json!(true);
        for (observed, name) in [(&dragging, "32-move-drag"), (&moved, "33-moved-entries")] {
            assert!(
                validate_scene(observed, name, None, [1280, 800]).is_ok(),
                "{name}"
            );
        }
        // Each scene's state is not accepted for the other one.
        assert!(validate_scene(&moved, "32-move-drag", None, [1280, 800]).is_err());
        assert!(validate_scene(&dragging, "33-moved-entries", None, [1280, 800]).is_err());
        for (key, value) in [
            ("dragged_rows", json!(2)),
            ("drop_target", json!("Photos")),
            ("drop_target_expanded", json!(false)),
            ("drop_group", json!(["Documents/"])),
            ("workspace_error", json!("refused")),
            ("archive_name", json!("other.zip")),
        ] {
            let mut invalid = dragging.clone();
            invalid[key] = value;
            assert!(
                validate_scene(&invalid, "32-move-drag", None, [1280, 800]).is_err(),
                "{key}"
            );
        }
        for (key, value) in [
            ("moved_entry", json!("README.txt")),
            ("pending_renames", json!(0)),
            ("document_dirty", json!(false)),
        ] {
            let mut invalid = moved.clone();
            invalid[key] = value;
            assert!(
                validate_scene(&invalid, "33-moved-entries", None, [1280, 800]).is_err(),
                "{key}"
            );
        }
    }

    #[test]
    fn new_folder_capture_requires_the_named_folder_inside_documents() {
        let mut created = scene();
        created["scene"] = json!("34-new-folder");
        created["archive_open"] = json!(true);
        created["archive_name"] = json!("workspace-demo.zip");
        created["snapshot_id"] = json!("demo");
        created["workspace_error"] = json!(null);
        let name = default_folder_name(std::env::consts::OS);
        created["new_folder"] = json!(format!("Documents/{name}/"));
        created["rename_editor_text"] = json!(name);
        created["new_folders"] = json!(1);
        created["pending_renames"] = json!(1);
        created["document_dirty"] = json!(true);
        assert!(validate_scene(&created, "34-new-folder", None, [1280, 800]).is_ok());
        assert!(validate_scene(&created, "33-moved-entries", None, [1280, 800]).is_err());
        for (key, value) in [
            ("new_folder", json!(format!("{name}/"))),
            ("rename_editor_text", json!("Reports")),
            ("new_folders", json!(0)),
            ("pending_renames", json!(0)),
            ("document_dirty", json!(false)),
            ("workspace_error", json!("refused")),
        ] {
            let mut invalid = created.clone();
            invalid[key] = value;
            assert!(
                validate_scene(&invalid, "34-new-folder", None, [1280, 800]).is_err(),
                "{key}"
            );
        }
    }

    #[test]
    fn scanned_info_capture_requires_the_implementation_and_saving_reason() {
        let mut info = scene();
        info["scene"] = json!("65-scanned-archive-info");
        info["archive_open"] = json!(true);
        info["archive_name"] = json!("Download.zip");
        info["snapshot_id"] = json!("scan");
        info["provider"] = json!("zip-scan");
        info["format"] = json!("zip-recovered");
        info["entry_count"] = json!(3);
        info["inspector_tab"] = json!(1);
        info["inspector_visible"] = json!(true);
        info["implementation"] = json!("Native Rust, bundled");
        info["unavailable_reasons"] =
            json!(["ArcForge does not support saving for ZIP (recovered entries)."]);
        info["document_dirty"] = json!(false);
        info["workspace_status"] =
            json!("3 entries recovered from local headers · Read-only · “Download.zip”");
        info["workspace_error"] = json!(null);
        info["damage_warning"] = json!("The archive's directory is missing or damaged.");
        assert!(validate_scene(&info, "65-scanned-archive-info", None, [1280, 800]).is_ok());
        let mut missing = info.clone();
        missing.as_object_mut().unwrap().remove("workspace_error");
        assert!(validate_scene(&missing, "65-scanned-archive-info", None, [1280, 800]).is_err());
        for (key, value) in [
            ("provider", json!("zip-rs")),
            ("inspector_tab", json!(0)),
            ("implementation", json!(null)),
            ("unavailable_reasons", json!([])),
            ("damage_warning", json!(null)),
            ("damage_warning", json!("The scan succeeded.")),
            ("workspace_error", json!("refused")),
            (
                "workspace_error",
                json!("3 entries recovered from local headers"),
            ),
            (
                "workspace_status",
                json!("3 entries recovered from local headers"),
            ),
            ("workspace_status", json!("Read-only")),
            ("workspace_status", json!(null)),
            ("entry_count", json!(14)),
        ] {
            let mut invalid = info.clone();
            invalid[key] = value;
            assert!(
                validate_scene(&invalid, "65-scanned-archive-info", None, [1280, 800]).is_err(),
                "{key}"
            );
        }
    }

    #[test]
    fn rar_scenes_require_the_entry_facts_then_the_archive_info() {
        let mut entry = scene();
        entry["scene"] = json!("70-rar-entry-details");
        entry["archive_name"] = json!(RAR_FIXTURE);
        entry["snapshot_id"] = json!("rar");
        entry["provider"] = json!("rars");
        entry["format"] = json!("rar");
        entry["entry_count"] = json!(7);
        entry["selected_entry_name"] = json!(RAR_ENTRY);
        entry["entry_codec"] = json!("rar5");
        entry["entry_crc32"] = json!("e9e84636");
        entry["preview_bytes"] = json!(1629);
        entry["inspector_tab"] = json!(0);
        entry["inspector_visible"] = json!(true);
        entry["inspector_layout"] = json!({
            "preview_height": 126,
            "preview_floor": 109,
            "property_row_height": 22,
            "property_rows": 11,
            "disclosure_in_view": true,
        });
        entry["entry_format_details"] = json!([
            "Method: Normal",
            "Dictionary: 1 MiB",
            "Solid: No",
            "Host OS: Unix"
        ]);
        entry["format_details"] = json!([
            "Version: RAR 5",
            "Solid: Yes",
            "Recovery record: Yes",
            "Content encryption: No",
            "Header encryption: No",
            "Dictionary: 1 MiB"
        ]);
        entry["implementation"] = json!("Native Rust, bundled");
        entry["unavailable_reasons"] = json!([]);
        entry["document_dirty"] = json!(false);
        entry["workspace_error"] = json!(null);
        assert!(validate_scene(&entry, "70-rar-entry-details", None, [1280, 800]).is_ok());
        for (key, value) in [
            ("provider", json!("zip-rs")),
            ("selected_entry_name", json!("Field Notes/README.txt")),
            ("entry_crc32", json!("00000000")),
            ("preview_crc32_verified", json!(false)),
            ("inspector_tab", json!(1)),
            ("entry_format_details", json!([])),
            ("format_details", json!(["Version: RAR 4"])),
            ("document_dirty", json!(true)),
            ("workspace_error", json!("refused")),
        ] {
            let mut invalid = entry.clone();
            invalid[key] = value;
            assert!(
                validate_scene(&invalid, "70-rar-entry-details", None, [1280, 800]).is_err(),
                "{key}"
            );
        }

        let mut info = entry.clone();
        info["scene"] = json!("71-rar-archive-info");
        info["inspector_tab"] = json!(1);
        info["preview_crc32_verified"] = json!(false);
        info["entry_format_details"] = json!([]);
        for key in [
            "selected_entry_name",
            "entry_codec",
            "entry_crc32",
            "preview_bytes",
        ] {
            info[key] = json!(null);
        }
        assert!(validate_scene(&info, "71-rar-archive-info", None, [1280, 800]).is_ok());
        assert!(validate_scene(&info, "70-rar-entry-details", None, [1280, 800]).is_err());
        for (key, value) in [
            ("selected_entry_name", json!(RAR_ENTRY)),
            ("inspector_tab", json!(0)),
            ("implementation", json!(null)),
            (
                "unavailable_reasons",
                json!(["ArcForge does not support saving for RAR."]),
            ),
            ("format_details", json!([])),
        ] {
            let mut invalid = info.clone();
            invalid[key] = value;
            assert!(
                validate_scene(&invalid, "71-rar-archive-info", None, [1280, 800]).is_err(),
                "{key}"
            );
        }
    }

    #[test]
    fn new_rar_scenes_require_the_solid_rar4_warning_and_the_open_rar() {
        let warning = format!(
            "{SOLID_RAR4_WARNING} No released libarchive reads them; a fix is proposed in libarchive pull request 3936."
        );
        let mut solid = json!({
            "archive_open": true,
            "archive_name": RAR_FIXTURE,
            "snapshot_id": "rar",
            "document_dirty": false,
            "staged_path": null,
            "workspace_error": null,
            "new_archive_review": {
                "question": "Solid Compression",
                "detail": format!("A solid archive compresses the files together, so similar files take less space.\n\n{warning}"),
                "details": null,
                "actions": ["Not Solid", "Solid"],
                "kind": "warning",
            },
        });
        assert!(alert_scene("72-new-rar-solid"));
        assert!(validate_alert_state(&solid, "72-new-rar-solid").is_ok());
        for (pointer, value) in [
            ("/new_archive_review/kind", json!("question")),
            ("/new_archive_review/actions", json!(["Solid", "Not Solid"])),
            (
                "/new_archive_review/detail",
                json!("A solid archive compresses the files together."),
            ),
            ("/archive_name", json!(CREATED_STREAM)),
            ("/document_dirty", json!(true)),
        ] {
            let mut invalid = solid.clone();
            *invalid.pointer_mut(pointer).unwrap() = value;
            assert!(
                validate_alert_state(&invalid, "72-new-rar-solid").is_err(),
                "{pointer}"
            );
        }

        // Scene 93: the review's options, three to a page (#502).
        let mut options = solid.clone();
        let page = &mut options["new_archive_review"];
        page["question"] = json!("RAR Options");
        page["detail"] = json!(format!(
            "{RAR_SETTINGS}\nNo password.\n\nThe review shows the new settings before anything is written."
        ));
        page["actions"] = json!(["Compression…", "Password…", "More Options…"]);
        page["kind"] = json!("question");
        assert!(alert_scene("93-new-rar-options"));
        assert!(validate_alert_state(&options, "93-new-rar-options").is_ok());
        for (pointer, value) in [
            (
                "/new_archive_review/actions",
                json!(["Compression…", "Password…", "Volumes…", "Recovery…"]),
            ),
            ("/new_archive_review/detail", json!("No password.")),
            (
                "/new_archive_review/question",
                json!("Review New RAR Archive"),
            ),
            ("/archive_name", json!(CREATED_STREAM)),
        ] {
            let mut invalid = options.clone();
            *invalid.pointer_mut(pointer).unwrap() = value;
            assert!(
                validate_alert_state(&invalid, "93-new-rar-options").is_err(),
                "{pointer}"
            );
        }

        let review = &mut solid["new_archive_review"];
        review["question"] = json!("Review New RAR Archive");
        review["detail"] = json!(format!(
            "3 entries · 87 B · {RAR_SETTINGS}\nNo password.\n\nEach entry keeps its modification time and Unix permissions.\n\n{warning}"
        ));
        review["details"] = json!("Station Log/\nStation Log/notes.txt\nStation Log/readings.csv");
        review["actions"] = json!(["Choose Destination…", "Add More Inputs…", "Options…"]);
        review["options"] = json!(["Compression…", "Password…", "Volumes…", "Recovery…"]);
        assert!(alert_scene("73-new-rar-review"));
        assert!(validate_alert_state(&solid, "73-new-rar-review").is_ok());
        for (pointer, value) in [
            // A RAR review offers a password behind Options… and says
            // there is none.
            (
                "/new_archive_review/options",
                json!(["Compression…", "Volumes…", "Recovery…"]),
            ),
            // At most three actions besides Cancel (#502).
            (
                "/new_archive_review/actions",
                json!([
                    "Choose Destination…",
                    "Compression Options…",
                    "Password…",
                    "Volumes…",
                    "Recovery…",
                    "Add More Inputs…"
                ]),
            ),
            (
                "/new_archive_review/detail",
                json!(format!(
                    "3 entries · 87 B · {RAR_SETTINGS}\nEncryption is unavailable.\n\nEach entry keeps its modification time and Unix permissions.\n\n{warning}"
                )),
            ),
            (
                "/new_archive_review/options",
                json!(["Compression…", "One ZIP per Input…", "ZIP Write Limits…"]),
            ),
            (
                "/new_archive_review/detail",
                json!(format!(
                    "3 entries · RAR 4 · Normal · RAR archive\n{warning}"
                )),
            ),
            ("/new_archive_review/details", json!("Station Log/")),
            ("/new_archive_review/kind", json!("question")),
            ("/staged_path", json!("Revised.txt")),
        ] {
            let mut invalid = solid.clone();
            *invalid.pointer_mut(pointer).unwrap() = value;
            assert!(
                validate_alert_state(&invalid, "73-new-rar-review").is_err(),
                "{pointer}"
            );
        }
    }

    #[test]
    fn the_password_scenes_ask_for_the_encrypted_rar_and_ask_again_after_a_wrong_password() {
        let mut asked = scene();
        asked["scene"] = json!("74-encrypted-open-alert");
        asked["archive_open"] = json!(false);
        asked["archive_name"] = json!(LOCKED_FIXTURE);
        asked["password_prompt"] = json!({
            "heading": "Enter the password for “locked.rar”.",
            "detail": "Its list of files is encrypted. ArcForge keeps the password only while the archive is open.",
            "retry": false,
            "field": "Password",
            "confirm": null,
            "buttons": ["OK", "Cancel"],
        });
        asked["workspace_status"] = json!("Enter the password for “locked.rar”.");
        asked["workspace_error"] = json!(null);
        let mut retry = asked.clone();
        retry["scene"] = json!("81-wrong-password-retry");
        retry["password_prompt"]["detail"] = json!("The password is not correct. Try again.");
        retry["password_prompt"]["retry"] = json!(true);
        for (scene, value) in [
            ("74-encrypted-open-alert", &asked),
            ("81-wrong-password-retry", &retry),
        ] {
            assert!(alert_scene(scene) && password_scene(scene));
            assert_eq!(expected_theme(scene), "light");
            assert!(validate_alert_state(value, scene).is_ok(), "{scene}");
            for (pointer, invalid_value) in [
                ("/archive_open", json!(true)),
                ("/archive_name", json!(RAR_FIXTURE)),
                (
                    "/password_prompt/heading",
                    json!("Enter the password for “Field Notes.rar”."),
                ),
                ("/password_prompt/confirm", json!("Verify")),
                ("/password_prompt/buttons", json!(["OK"])),
                ("/password_prompt/field", json!("Passphrase")),
                ("/workspace_status", json!("“locked.rar” is encrypted.")),
                ("/workspace_error", json!("needs its password")),
            ] {
                let mut invalid = value.clone();
                *invalid.pointer_mut(pointer).unwrap() = invalid_value;
                assert!(
                    validate_alert_state(&invalid, scene).is_err(),
                    "{scene}: {pointer}"
                );
            }
            // The record never holds the wrong password, in any field.
            let mut leaked = value.clone();
            leaked["native_alert"] = json!({"observation": format!("typed {WRONG_PASSWORD}")});
            assert!(validate_alert_state(&leaked, scene).is_err(), "{scene}");
        }
        // Each scene's detail and retry mark belong to that scene only.
        assert!(validate_alert_state(&retry, "74-encrypted-open-alert").is_err());
        assert!(validate_alert_state(&asked, "81-wrong-password-retry").is_err());
        // A failure alert in place of the prompt is refused.
        let mut failure = asked.clone();
        failure["open_failure"] = json!({"question": "“locked.rar” is encrypted."});
        assert!(validate_alert_state(&failure, "74-encrypted-open-alert").is_err());
    }

    #[test]
    fn editor_capture_writes_the_handed_off_archive_path_only_once() {
        let temp =
            std::env::temp_dir().join(format!("arcforge-editor-capture-{}", std::process::id()));
        let owner = temp.join("arcforge-1/session-dummy/copy-dummy");
        let file = owner.join("entry/Documents/Guide.txt");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, b"Guide").unwrap();
        let sibling = owner.join("Guide.txt");
        fs::write(&sibling, b"Guide").unwrap();
        let observed = json!({"opened_copy_bytes": 5});
        write_editor_save(&temp, &observed, None).unwrap();
        assert_eq!(
            fs::read(&file).unwrap(),
            [b"Guide".as_slice(), COPY_EDIT].concat()
        );
        assert_eq!(fs::read(&sibling).unwrap(), b"Guide");
        assert_eq!(
            fs::metadata(&file).unwrap().modified().unwrap(),
            UNIX_EPOCH + Duration::from_secs(EDITOR_SAVE_UTC_SECONDS)
        );
        assert!(write_editor_save(&temp, &observed, None).is_err());
        fs::remove_dir_all(&temp).unwrap();
    }

    #[test]
    fn editor_staging_accepts_revalidation_of_the_same_source() {
        let handoff = json!({"snapshot_id": "opened", "metadata_revision": "original"});
        let mut staged =
            json!({"snapshot_id": "revalidated", "source_metadata_revision": "original"});
        validate_editor_staged_source(&handoff, &staged).unwrap();

        staged["source_metadata_revision"] = json!("another-archive");
        assert!(validate_editor_staged_source(&handoff, &staged).is_err());
        assert!(validate_editor_staged_source(&handoff, &json!({})).is_err());
        assert!(validate_editor_staged_source(&json!({}), &json!({})).is_err());
    }

    #[test]
    fn editor_acceptance_begins_with_a_created_archive_before_handoff() {
        let names: Vec<_> = SCENES.iter().map(|(name, _)| *name).collect();
        let handoff = names
            .iter()
            .position(|name| *name == "109-editor-handoff")
            .unwrap();
        assert_eq!(
            &names[handoff - 1..=handoff + 5],
            [
                "121-editor-created",
                "109-editor-handoff",
                "110-editor-update",
                "122-editor-add-review",
                "123-editor-edits",
                "124-editor-undo",
                "111-editor-saved-copy"
            ]
        );
    }

    #[test]
    fn editor_extraction_requires_the_native_metadata_review_and_complete_report() {
        let review_scene = "125-editor-extract-review";
        let report_scene = "126-editor-extract-report";
        let names: Vec<_> = SCENES.iter().map(|(name, _)| *name).collect();
        let position = names.iter().position(|name| *name == review_scene).unwrap();
        assert_eq!(
            &names[position - 1..=position + 2],
            [
                "111-editor-saved-copy",
                review_scene,
                report_scene,
                "115-nested-open-progress"
            ]
        );
        assert!(alert_scene(review_scene) && alert_scene(report_scene));
        assert_eq!(mac_sheet_flag(review_scene), Some("--sheet-region"));
        assert_eq!(mac_sheet_flag(report_scene), Some("--sheet-region"));
        assert!(
            validate_sheet_buttons(
                &json!({"default_button": "Extract with Metadata", "answer": "button 0"}),
                review_scene
            )
            .is_ok()
        );
        assert!(
            validate_sheet_buttons(
                &json!({"default_button": "Cancel", "answer": "button 0"}),
                review_scene
            )
            .is_err()
        );
        for os in ["macos", "windows", "linux"] {
            let review = json!({
                "os": os,
                "snapshot_id": "saved-editor",
                "editor_extraction": {
                    "question": "Review Extraction Metadata",
                    "detail": "Destination\nworkspace-editor-saved-extracted",
                    "actions": ["Extract with Metadata"],
                    "default_button": "Extract with Metadata",
                }
            });
            let report = json!({
                "os": os,
                "snapshot_id": "saved-editor",
                "editor_extraction": {
                    "question": "Extraction complete",
                    "detail": "workspace-editor-saved-extracted",
                    "actions": [os_case(os, "Copy Destination")],
                    "default_button": "Done",
                    "files_written": 4,
                    "directories_created": 1,
                    "modification_times_restored": 5,
                    "permissions_restored": if os == "windows" { 0 } else { 5 },
                }
            });
            assert!(validate_alert_state(&review, review_scene).is_ok(), "{os}");
            assert!(validate_alert_state(&report, report_scene).is_ok(), "{os}");
            assert!(validate_alert_state(&report, review_scene).is_err());
            assert!(validate_alert_state(&review, report_scene).is_err());
            for (field, invalid) in [
                ("files_written", json!(8)),
                ("directories_created", json!(0)),
                ("modification_times_restored", json!(0)),
                ("permissions_restored", json!(90)),
                ("detail", json!("an unrelated destination")),
                ("default_button", json!("Copy Destination")),
            ] {
                let mut changed = report.clone();
                changed["editor_extraction"][field] = invalid;
                assert!(
                    validate_alert_state(&changed, report_scene).is_err(),
                    "{field}"
                );
            }
        }
    }

    #[test]
    fn editor_capture_requires_the_real_update_choice_and_preserves_scene_order() {
        let scene = "110-editor-update";
        let names: Vec<_> = SCENES.iter().map(|(name, _)| *name).collect();
        let position = names.iter().position(|name| *name == scene).unwrap();
        assert_eq!(
            &names[position - 1..=position + 1],
            ["109-editor-handoff", scene, "122-editor-add-review"]
        );
        assert!(alert_scene(scene));
        assert_eq!(mac_sheet_flag(scene), Some("--sheet"));
        let ready = json!({
            "archive_open": true,
            "snapshot_id": "original",
            "editor_update": {
                "question": "Do you want to update “Guide.txt” in “workspace-editor-source.zip”?",
                "detail": "Not Now asks again after the next change.",
                "actions": ["Update", "Stop Watching", "Not Now"],
                "default_button": "Update",
                "kind": "question",
            }
        });
        validate_alert_state(&ready, scene).unwrap();
        let mut wrong = ready;
        wrong["editor_update"]["question"] = json!("Keep the changes to “Guide.txt”?");
        assert!(validate_alert_state(&wrong, scene).is_err());
        assert!(
            validate_sheet_buttons(
                &json!({"default_button": "Update", "answer": "button 0"}),
                scene
            )
            .is_ok()
        );
        assert!(
            validate_sheet_buttons(
                &json!({"default_button": "Update", "answer": "button 1"}),
                scene
            )
            .is_err()
        );
    }

    fn temporary_alert_scenes() -> [(&'static str, Value); 2] {
        let mut question = scene();
        question["scene"] = json!("83-changed-copy-question");
        question["archive_name"] = json!("workspace-demo.zip");
        question["temporary_alert"] = json!({
            "file_name": "Handbook.txt",
            "question": "Do you want to keep the changes made to “Handbook.txt”?",
            "detail": "It was opened from “workspace-demo.zip” and changed in another app. ArcForge deletes its temporary copies when it quits. Keep moves the file to a place you choose; the archive is not changed.",
            "actions": ["Keep…", "Delete"],
            "kind": "warning",
            "destructive": 1,
            "copies": 1,
            "quitting": true,
            "held_copies": 0,
            "unchanged_copy_removed": true,
            "abandoned_session": null,
        });
        question["workspace_error"] = json!(null);
        let mut recovery = scene();
        recovery["scene"] = json!("84-recovery-alert");
        recovery["archive_name"] = json!(SFX_FIXTURE);
        recovery["temporary_alert"] = json!({
            "file_name": "readings.csv",
            "question": "Do you want to recover 1 file from a session that ended unexpectedly?",
            "detail": format!("ArcForge ended before it could remove these temporary copies, which were changed in another app or are the only copy left:\n\n“readings.csv” from “{SFX_FIXTURE}”\n\nRecover moves them to a folder you choose. Discard deletes them."),
            "actions": ["Recover…", "Discard"],
            "kind": "warning",
            "destructive": 1,
            "copies": 1,
            "quitting": false,
            "held_copies": 1,
            "unchanged_copy_removed": false,
            "abandoned_session": format!("session-{}", "0123456789abcdef".repeat(2)),
        });
        recovery["workspace_error"] = json!(null);
        [
            ("83-changed-copy-question", question),
            ("84-recovery-alert", recovery),
        ]
    }

    #[test]
    fn the_temporary_copy_scenes_ask_about_a_changed_copy_and_offer_an_ended_session() {
        let scenes = temporary_alert_scenes();
        for (scene, value) in &scenes {
            assert!(alert_scene(scene) && temporary_scene(scene) && !password_scene(scene));
            assert!(SCENES.iter().any(|(name, _)| name == scene));
            assert_eq!(expected_theme(scene), "light");
            assert!(validate_alert_state(value, scene).is_ok(), "{scene}");
            for (pointer, invalid_value) in [
                ("/archive_open", json!(false)),
                ("/archive_name", json!("locked.rar")),
                (
                    "/temporary_alert/question",
                    json!("Do you want to keep it?"),
                ),
                ("/temporary_alert/actions", json!(["Keep…"])),
                ("/temporary_alert/kind", json!("question")),
                ("/temporary_alert/destructive", json!(null)),
                ("/temporary_alert/copies", json!(2)),
                ("/temporary_alert/quitting", json!(scene.starts_with("84"))),
                ("/temporary_alert/held_copies", json!(2)),
                ("/workspace_error", json!("could not ask")),
            ] {
                let mut invalid = value.clone();
                *invalid.pointer_mut(pointer).unwrap() = invalid_value;
                assert!(
                    validate_alert_state(&invalid, scene).is_err(),
                    "{scene}: {pointer}"
                );
            }
        }
        let [(_, question), (_, recovery)] = scenes;
        // Each scene's alert belongs to that scene only.
        assert!(validate_alert_state(&recovery, "83-changed-copy-question").is_err());
        assert!(validate_alert_state(&question, "84-recovery-alert").is_err());
        let mut kept = question.clone();
        kept["temporary_alert"]["unchanged_copy_removed"] = json!(false);
        assert!(validate_alert_state(&kept, "83-changed-copy-question").is_err());
        let mut unnamed = recovery.clone();
        unnamed["temporary_alert"]["abandoned_session"] = json!("session-../../home");
        assert!(validate_alert_state(&unnamed, "84-recovery-alert").is_err());
    }

    #[test]
    fn the_copy_folders_are_found_in_every_session_of_the_recovery_root() {
        let temporary =
            std::env::temp_dir().join(format!("arcforge-copy-folders-{}", std::process::id()));
        let _ = fs::remove_dir_all(&temporary);
        let root = temporary.join(if cfg!(windows) {
            "arcforge-sessions"
        } else {
            "arcforge-501"
        });
        let ours = root.join("session-aa");
        let ended = root.join("session-bb");
        let first = ours.join("copy-1");
        let second = ours.join("copy-2");
        for copy in [&first, &second] {
            let file = copy.join(TEMPORARY_HANDBOOK);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, b"Handbook\n").unwrap();
        }
        // Not copies: the neighbor, an unrelated prefix, a session's
        // records and private folders, and a spool beside the root.
        fs::create_dir_all(
            temporary
                .join(NEIGHBOR_TEMP_DIRECTORY)
                .join("session-cc/copy-1"),
        )
        .unwrap();
        fs::create_dir_all(temporary.join("arcforge-other/session-dd/copy-1")).unwrap();
        fs::create_dir_all(ours.join("work-1")).unwrap();
        fs::write(ours.join("session.json"), b"{}").unwrap();
        fs::create_dir_all(temporary.join("arcforge-spool-0123")).unwrap();
        assert_eq!(
            temporary_open_copies(&temporary).unwrap(),
            [first.clone(), second.clone()]
        );
        let opened = [first.clone(), second.clone()];

        // Scene 83: only the changed copy is left while the alert is open.
        fs::remove_dir_all(&first).unwrap();
        let handbook = second.join(TEMPORARY_HANDBOOK);
        fs::write(&handbook, [&b"Handbook\n"[..], COPY_EDIT].concat()).unwrap();
        let observed = json!({});
        assert!(
            verify_temporary_scene(&temporary, &opened, "83-changed-copy-question", &observed)
                .is_ok()
        );
        fs::write(&handbook, b"Handbook\n").unwrap();
        assert!(
            verify_temporary_scene(&temporary, &opened, "83-changed-copy-question", &observed)
                .is_err(),
            "the copy asked about is changed"
        );

        // Scene 84: the ended session holds its changed copy.
        let recovered = ended.join("copy-1").join(RECOVERED_COPY);
        fs::create_dir_all(recovered.parent().unwrap()).unwrap();
        fs::write(&recovered, [&b"time,depth\n"[..], COPY_EDIT].concat()).unwrap();
        let observed = json!({"temporary_alert": {"abandoned_session": "session-bb"}});
        assert!(
            verify_temporary_scene(&temporary, &opened, "84-recovery-alert", &observed).is_ok()
        );
        let wrong = json!({"temporary_alert": {"abandoned_session": "session-aa"}});
        assert!(verify_temporary_scene(&temporary, &opened, "84-recovery-alert", &wrong).is_err());
        fs::write(&handbook, [&b"Handbook\n"[..], COPY_EDIT].concat()).unwrap();
        assert!(
            verify_temporary_scene(&temporary, &opened, "84-recovery-alert", &observed).is_err(),
            "scene 83's edit was undone"
        );
        fs::remove_dir_all(&temporary).unwrap();
    }

    #[test]
    fn the_rar_fixture_decodes_to_the_archive_rar_made() {
        let bytes = decode_hex(include_str!("../../tests/fixtures/rar-field-notes.hex")).unwrap();
        assert!(bytes.starts_with(b"Rar!\x1a\x07\x01\x00"));
        let directory =
            std::env::temp_dir().join(format!("arcforge-rar-inputs-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(directory.join(RAR_INPUT)).unwrap();
        fs::write(directory.join(RAR_FIXTURE), &bytes).unwrap();
        assert_eq!(
            file_sha256(&directory.join(RAR_FIXTURE)).unwrap(),
            RAR_FIXTURE_SHA256
        );
        fs::write(directory.join(LOCKED_FIXTURE), b"locked").unwrap();
        let locked = file_sha256(&directory.join(LOCKED_FIXTURE)).unwrap();
        fs::write(directory.join(RAR_REVIEW_TARGET), b"older").unwrap();
        let target = file_sha256(&directory.join(RAR_REVIEW_TARGET)).unwrap();
        for (name, data) in RAR_INPUT_FILES {
            fs::write(directory.join(RAR_INPUT).join(name), data).unwrap();
        }
        verify_rar_inputs(&directory, &locked, &target, false).unwrap();
        // Scene 78's copy is expected only once it is saved.
        assert!(verify_rar_inputs(&directory, &locked, &target, true).is_err());
        fs::write(directory.join(RAR_SAVED_COPY), b"saved").unwrap();
        assert!(verify_rar_inputs(&directory, &locked, &target, false).is_err());
        verify_rar_inputs(&directory, &locked, &target, true).unwrap();
        fs::remove_file(directory.join(RAR_SAVED_COPY)).unwrap();
        // A published RAR, a replaced target or a changed input fails the
        // scene.
        fs::write(directory.join("Station Log.RAR"), b"output").unwrap();
        assert!(verify_rar_inputs(&directory, &locked, &target, false).is_err());
        fs::remove_file(directory.join("Station Log.RAR")).unwrap();
        fs::write(directory.join(RAR_REVIEW_TARGET), b"replaced").unwrap();
        assert!(verify_rar_inputs(&directory, &locked, &target, false).is_err());
        fs::write(directory.join(RAR_REVIEW_TARGET), b"older").unwrap();
        fs::write(directory.join(RAR_INPUT).join("notes.txt"), b"changed").unwrap();
        assert!(verify_rar_inputs(&directory, &locked, &target, false).is_err());
        fs::remove_dir_all(&directory).unwrap();

        assert!(decode_hex("0").is_err());
        assert!(decode_hex("zz").is_err());
        assert_eq!(decode_hex("52 61\n72").unwrap(), b"Rar");
    }

    #[test]
    fn windows_file_tab_keeps_a_useful_preview_and_the_metadata_header_in_view() {
        let fitted = json!({
            "preview_height": 126,
            "preview_floor": 109,
            "property_row_height": 22,
            "property_rows": 11,
            "disclosure_in_view": true,
        });
        let state = |os: &str, layout: &Value| json!({"os": os, "inspector_layout": layout});
        for os in ["windows", "linux", "macos"] {
            for scene in [
                "70-rar-entry-details",
                "75-rar-staged-edit",
                "78-rar-saved-copy",
            ] {
                assert!(validate_inspector_layout(&state(os, &fitted), scene).is_ok());
            }
        }
        // The 960 × 671 Windows window before #435: about two lines of
        // preview above 28-point rows, and the header below the tab.
        let cramped = json!({
            "preview_height": 88,
            "preview_floor": 88,
            "property_row_height": 28,
            "property_rows": 11,
            "disclosure_in_view": false,
        });
        assert!(
            validate_inspector_layout(&state("windows", &cramped), "70-rar-entry-details").is_err()
        );
        let mut short = fitted.clone();
        short["preview_height"] = json!(99);
        short["preview_floor"] = json!(88);
        assert!(
            validate_inspector_layout(&state("windows", &short), "75-rar-staged-edit").is_err()
        );
        let mut hidden = fitted.clone();
        hidden["disclosure_in_view"] = json!(false);
        assert!(
            validate_inspector_layout(&state("windows", &hidden), "78-rar-saved-copy").is_err()
        );
        // A TAR member's sixteen compact rows under a preview at its floor
        // do not fit the 960 × 640 window, so the tab scrolls to the header.
        let overflowing = json!({
            "available_height": 403,
            "preview_height": 111,
            "preview_floor": 111,
            "property_row_height": 22,
            "property_rows": 16,
            "disclosure_in_view": false,
        });
        assert!(
            validate_inspector_layout(&state("windows", &overflowing), "87-compressed-tar-entry")
                .is_ok()
        );
        // The same rows that would fit leave no excuse for a hidden header,
        // and neither does a preview above its floor.
        let mut fitting = overflowing.clone();
        fitting["property_rows"] = json!(11);
        assert!(
            validate_inspector_layout(&state("windows", &fitting), "87-compressed-tar-entry")
                .is_err()
        );
        let mut tall_preview = overflowing.clone();
        tall_preview["preview_height"] = json!(160);
        assert!(
            validate_inspector_layout(&state("windows", &tall_preview), "87-compressed-tar-entry")
                .is_err()
        );
        // Other platforms keep their reviewed layout and record it as is.
        for os in ["linux", "macos"] {
            assert!(
                validate_inspector_layout(&state(os, &cramped), "70-rar-entry-details").is_ok()
            );
        }
        // Windows and Linux always have the tabs, so the layout is required
        // where the scene waits for it; macOS has them only below the toolbar.
        for os in ["windows", "linux"] {
            assert!(
                validate_inspector_layout(&state(os, &Value::Null), "75-rar-staged-edit").is_err()
            );
            assert!(
                validate_inspector_layout(&state(os, &Value::Null), "77-rar-save-canceled").is_ok()
            );
        }
        assert!(
            validate_inspector_layout(&state("macos", &Value::Null), "70-rar-entry-details")
                .is_ok()
        );
        for (key, value) in [
            ("preview_height", json!(-1)),
            ("preview_floor", json!(200)),
            ("property_row_height", json!(0)),
            ("property_rows", json!(0)),
            ("disclosure_in_view", json!("yes")),
        ] {
            let mut invalid = fitted.clone();
            invalid[key] = value;
            assert!(
                validate_inspector_layout(&state("linux", &invalid), "75-rar-staged-edit").is_err(),
                "{key}"
            );
        }
    }

    #[test]
    fn rar_edit_scenes_require_the_staged_edits_the_review_and_the_saved_copy() {
        let mut staged = scene();
        staged["scene"] = json!("75-rar-staged-edit");
        staged["archive_name"] = json!(RAR_FIXTURE);
        staged["snapshot_id"] = json!("rar");
        staged["provider"] = json!("rars");
        staged["format"] = json!("rar");
        staged["entry_count"] = json!(7);
        staged["outline_rows"] = json!(RAR_EDIT_ROWS);
        staged["marked_rows"] = json!(["Field Notes/About.txt · renamed"]);
        staged["pending_deletions"] = json!(1);
        staged["pending_renames"] = json!(1);
        staged["document_dirty"] = json!(true);
        staged["selected_entry_name"] = json!(RAR_RENAMED);
        staged["preview_bytes"] = json!(368);
        staged["inspector_visible"] = json!(true);
        staged["inspector_tab"] = json!(0);
        staged["inspector_layout"] = json!({
            "preview_height": 126,
            "preview_floor": 109,
            "property_row_height": 22,
            "property_rows": 11,
            "disclosure_in_view": true,
        });
        staged["archive_comment"] = json!(RAR_COMMENT);
        staged["saved_status"] = json!(null);
        staged["workspace_status"] = json!("Previewed About.txt");
        staged["workspace_error"] = json!(null);
        assert!(validate_scene(&staged, "75-rar-staged-edit", None, [1280, 800]).is_ok());
        for (key, value) in [
            ("archive_name", json!(RAR_SAVED_COPY)),
            ("provider", json!("zip-rs")),
            (
                "outline_rows",
                json!([
                    "Field Notes",
                    "Field Notes/",
                    "Field Notes/About.txt",
                    "Field Notes/Data",
                    "Field Notes/Data/",
                    "Field Notes/Data/readings.csv",
                    "Field Notes/Journal",
                    "Field Notes/Journal/",
                    "Field Notes/Journal/2026-11-29.txt"
                ]),
            ),
            ("marked_rows", json!([])),
            ("pending_deletions", json!(0)),
            ("pending_renames", json!(2)),
            ("document_dirty", json!(false)),
            ("selected_entry_name", json!(RAR_RENAMED_FROM)),
            ("preview_crc32_verified", json!(false)),
            ("inspector_tab", json!(1)),
            ("archive_comment", json!(null)),
            ("workspace_error", json!("refused")),
            ("save_review", json!({"question": "Replace this file?"})),
        ] {
            let mut invalid = staged.clone();
            invalid[key] = value;
            assert!(
                validate_scene(&invalid, "75-rar-staged-edit", None, [1280, 800]).is_err(),
                "{key}"
            );
        }

        let mut review = staged.clone();
        review["scene"] = json!("76-rar-save-review");
        review["workspace_status"] = json!("Review the RAR metadata before saving.");
        review["save_review"] = json!({
            "question": "Replace this file?",
            "detail": format!("Destination\n/capture/{RAR_REVIEW_TARGET}\n\nThis save replaces the existing file at this location."),
            "details": null,
            "actions": ["Replace File"],
            "kind": "warning",
            "default_button": "Cancel",
        });
        assert!(alert_scene("76-rar-save-review"));
        assert_eq!(expected_theme("76-rar-save-review"), "light");
        assert!(validate_alert_state(&review, "76-rar-save-review").is_ok());
        for (pointer, value) in [
            ("/save_review/question", json!("Save this RAR copy?")),
            ("/save_review/actions", json!(["Save Copy"])),
            ("/save_review/kind", json!("question")),
            ("/save_review/default_button", json!("Replace File")),
            (
                "/save_review/detail",
                json!(format!("Destination\n/capture/{RAR_SAVED_COPY}")),
            ),
            (
                "/workspace_status",
                json!("Review the ZIP metadata before saving."),
            ),
            ("/pending_renames", json!(0)),
        ] {
            let mut invalid = review.clone();
            *invalid.pointer_mut(pointer).unwrap() = value;
            assert!(
                validate_alert_state(&invalid, "76-rar-save-review").is_err(),
                "{pointer}"
            );
        }

        let mut canceled = staged.clone();
        canceled["scene"] = json!("77-rar-save-canceled");
        canceled["workspace_status"] = json!("Save canceled. Your changes are still staged.");
        assert!(!alert_scene("77-rar-save-canceled"));
        assert!(validate_scene(&canceled, "77-rar-save-canceled", None, [1280, 800]).is_ok());
        for (key, value) in [
            (
                "workspace_status",
                json!("The archive was not saved. Your changes are still staged."),
            ),
            ("save_review", review["save_review"].clone()),
            ("document_dirty", json!(false)),
            (
                "workspace_error",
                json!("The save review expired. Repeat the original save command."),
            ),
        ] {
            let mut invalid = canceled.clone();
            invalid[key] = value;
            assert!(
                validate_scene(&invalid, "77-rar-save-canceled", None, [1280, 800]).is_err(),
                "{key}"
            );
        }

        let mut copy = staged.clone();
        copy["scene"] = json!("78-rar-saved-copy");
        copy["archive_name"] = json!(RAR_SAVED_COPY);
        copy["entry_count"] = json!(6);
        copy["marked_rows"] = json!([]);
        copy["pending_deletions"] = json!(0);
        copy["pending_renames"] = json!(0);
        copy["document_dirty"] = json!(false);
        copy["saved_status"] =
            json!("Saved Field Notes edited.rar · 1 renamed or moved · 1 removed");
        assert!(validate_scene(&copy, "78-rar-saved-copy", None, [1280, 800]).is_ok());
        assert!(validate_scene(&copy, "75-rar-staged-edit", None, [1280, 800]).is_err());
        for (key, value) in [
            ("archive_name", json!(RAR_FIXTURE)),
            ("entry_count", json!(7)),
            ("marked_rows", json!(["Field Notes/About.txt · renamed"])),
            ("document_dirty", json!(true)),
            (
                "saved_status",
                json!("Saved Field Notes edited.rar · 1 removed"),
            ),
            ("saved_status", json!(null)),
            ("archive_comment", json!("")),
        ] {
            let mut invalid = copy.clone();
            invalid[key] = value;
            assert!(
                validate_scene(&invalid, "78-rar-saved-copy", None, [1280, 800]).is_err(),
                "{key}"
            );
        }
    }

    /// The rows under the pinned capture folder, as Files sorts them:
    /// folders first, then names by their bytes.
    const FILES_ROWS: [&str; 13] = [
        "Station Log/",
        "client/",
        "open-copy-temp/",
        "Agenda.txt.xz",
        "Damaged.zip",
        "Download.zip",
        "Field Notes copy.rar",
        "Field Notes edited.rar",
        "Field Notes.rar",
        "Meeting Pack.zip",
        "locked.rar",
        "workspace-demo-edited.zip",
        "workspace-demo.zip",
    ];

    fn files_sidebar_scene() -> Value {
        let mut files = scene();
        files["scene"] = json!("79-files-sidebar-archives");
        for key in ["selected_entry_name", "preview_crc32_verified"] {
            files.as_object_mut().unwrap().remove(key);
        }
        files["archive_name"] = json!(RAR_SAVED_COPY);
        files["snapshot_id"] = json!("saved-copy");
        files["document_dirty"] = json!(false);
        files["files_place"] = json!({
            "label": "aarch64-apple-darwin",
            "pinned": true,
            "expanded": true,
            "selected": true,
            "status": null,
            "row_visible": false,
        });
        files["files_rows"] = json!(FILES_ROWS);
        files["files_visible_rows"] = json!(FILES_ROWS[2..12]);
        files["files_archive_count"] = json!(10);
        files["files_listing_complete"] = json!(true);
        files["files_error"] = json!(null);
        files["workspace_status"] = json!("Previewed About.txt");
        files["workspace_error"] = json!(null);
        files
    }

    #[test]
    fn files_sidebar_scene_requires_the_rar_and_xz_rows_and_no_plain_files() {
        let files = files_sidebar_scene();
        assert!(!alert_scene("79-files-sidebar-archives"));
        assert_eq!(expected_theme("79-files-sidebar-archives"), "light");
        assert!(validate_scene(&files, "79-files-sidebar-archives", None, [1280, 800]).is_ok());
        // Another scene's checks do not accept the record.
        assert!(validate_scene(&files, "78-rar-saved-copy", None, [1280, 800]).is_err());

        // Each RAR, the XZ stream and every ZIP must be in view.
        for hidden in [
            RAR_FIXTURE,
            RAR_REVIEW_TARGET,
            RAR_SAVED_COPY,
            LOCKED_FIXTURE,
            CREATED_STREAM,
        ] {
            let mut invalid = files.clone();
            invalid["files_visible_rows"] = json!(
                FILES_ROWS[2..12]
                    .iter()
                    .filter(|row| **row != hidden)
                    .collect::<Vec<_>>()
            );
            assert!(
                validate_scene(&invalid, "79-files-sidebar-archives", None, [1280, 800]).is_err(),
                "{hidden}"
            );
        }
        let mut invalid = files.clone();
        invalid["files_visible_rows"] = json!(
            FILES_ROWS[2..12]
                .iter()
                .filter(|row| !row.ends_with(".zip"))
                .collect::<Vec<_>>()
        );
        assert!(validate_scene(&invalid, "79-files-sidebar-archives", None, [1280, 800]).is_err());

        // A plain file, an image, a log or a record must not be listed,
        // in view or not.
        for listed in [
            AGENDA_INPUT,
            "79-files-sidebar-archives-native-window.png",
            "app.stderr.log",
            "capture-run.json",
        ] {
            let mut rows = FILES_ROWS.to_vec();
            rows.push(listed);
            let mut invalid = files.clone();
            invalid["files_rows"] = json!(rows);
            invalid["files_archive_count"] = json!(11);
            assert!(
                validate_scene(&invalid, "79-files-sidebar-archives", None, [1280, 800]).is_err(),
                "{listed}"
            );
        }

        for (pointer, value) in [
            ("/archive_name", json!(RAR_FIXTURE)),
            ("/archive_open", json!(false)),
            ("/document_dirty", json!(true)),
            ("/workspace_error", json!("refused")),
            (
                "/files_error",
                json!("Temporary and recovery locations are not added to Files."),
            ),
            ("/files_place/pinned", json!(false)),
            ("/files_place/expanded", json!(false)),
            ("/files_place/status", json!("Checking…")),
            ("/files_place/label", json!("")),
            ("/files_listing_complete", json!(false)),
            ("/files_archive_count", json!(9)),
            ("/files_archive_count", json!(null)),
            // A row in view that the folder's rows lack.
            (
                "/files_visible_rows",
                json!([
                    "Agenda.txt.xz",
                    "Damaged.zip",
                    "Field Notes copy.rar",
                    "Field Notes edited.rar",
                    "Field Notes.rar",
                    "locked.rar",
                    "Other.zip"
                ]),
            ),
            // The Station Log folder is missing.
            ("/files_rows", json!(FILES_ROWS[1..])),
            ("/files_rows", json!(null)),
        ] {
            let mut invalid = files.clone();
            *invalid.pointer_mut(pointer).unwrap() = value;
            assert!(
                validate_scene(&invalid, "79-files-sidebar-archives", None, [1280, 800]).is_err(),
                "{pointer}"
            );
        }
    }

    #[test]
    fn files_sidebar_rows_must_name_what_the_capture_folder_holds() {
        let directory =
            std::env::temp_dir().join(format!("arcforge-files-rows-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        for folder in ["Station Log", "client", "open-copy-temp"] {
            fs::create_dir_all(directory.join(folder)).unwrap();
        }
        for name in FILES_ROWS.iter().filter(|row| !row.ends_with('/')) {
            fs::write(directory.join(name), b"archive").unwrap();
        }
        for name in [
            AGENDA_INPUT,
            "capture-run.json",
            "app.stderr.log",
            ".arcforge-hidden.zip",
        ] {
            fs::write(directory.join(name), b"not listed").unwrap();
        }
        let files = files_sidebar_scene();
        verify_files_sidebar_rows(&directory, &files).unwrap();

        // A row the folder lacks, or a folder listed as a file.
        let mut invalid = files.clone();
        invalid["files_rows"] = json!([FILES_ROWS.as_slice(), &["Missing.rar"]].concat());
        assert!(verify_files_sidebar_rows(&directory, &invalid).is_err());
        let mut invalid = files.clone();
        invalid["files_rows"] = json!(
            FILES_ROWS
                .iter()
                .map(|row| row.trim_end_matches('/'))
                .collect::<Vec<_>>()
        );
        assert!(verify_files_sidebar_rows(&directory, &invalid).is_err());
        // A RAR, an XZ stream, a ZIP or a folder in the folder without a
        // row.
        for name in ["Other.RAR", "notes.txt.xz", "more.zip", "extract-into"] {
            let path = directory.join(name);
            if name.contains('.') {
                fs::write(&path, b"archive").unwrap();
            } else {
                fs::create_dir(&path).unwrap();
            }
            assert!(
                verify_files_sidebar_rows(&directory, &files).is_err(),
                "{name}"
            );
            if name.contains('.') {
                fs::remove_file(&path).unwrap();
            } else {
                fs::remove_dir(&path).unwrap();
            }
        }
        verify_files_sidebar_rows(&directory, &files).unwrap();
        fs::remove_dir_all(&directory).unwrap();
    }

    fn sfx_info_scene() -> Value {
        let mut info = scene();
        info["scene"] = json!("80-sfx-archive-info");
        info["archive_name"] = json!(SFX_FIXTURE);
        info["snapshot_id"] = json!("sfx");
        info["provider"] = json!("rars");
        info["format"] = json!("rar");
        info["entry_count"] = json!(7);
        info["selection_count"] = json!(0);
        for key in [
            "selected_entry_name",
            "entry_codec",
            "entry_crc32",
            "preview_bytes",
        ] {
            info[key] = json!(null);
        }
        info["preview_crc32_verified"] = json!(false);
        info["entry_format_details"] = json!([]);
        info["inspector_tab"] = json!(1);
        info["inspector_visible"] = json!(true);
        info["format_details"] = json!([
            "Version: RAR 5",
            "Self-extracting: Yes",
            "Archive starts at: byte 4,096",
            "Solid: Yes",
            "Recovery record: Yes",
            "Content encryption: No",
            "Header encryption: No",
            "Dictionary: 1 MiB"
        ]);
        info["implementation"] = json!("Native Rust, bundled");
        info["unavailable_reasons"] = json!([]);
        info["document_dirty"] = json!(false);
        info["workspace_status"] = json!("Opened Field Notes SFX.exe");
        info["workspace_error"] = json!(null);
        info
    }

    fn tar_scene(entry: bool) -> Value {
        let mut value = scene();
        value["scene"] = json!(if entry {
            "87-compressed-tar-entry"
        } else {
            "88-compressed-tar-info"
        });
        value["archive_open"] = json!(true);
        value["archive_name"] = json!(TAR_FIXTURE);
        value["snapshot_id"] = json!("tar");
        value["provider"] = json!("tar-rs");
        value["format"] = json!("tar-pax");
        value["entry_count"] = json!(4);
        value["entry_crc32"] = json!(null);
        value["preview_crc32_verified"] = json!(false);
        value["inspector_visible"] = json!(true);
        value["inspector_layout"] = json!(null);
        value["document_dirty"] = json!(false);
        value["workspace_error"] = json!(null);
        value["format_details"] = json!([
            "TAR format: PAX",
            "Compression: gzip stream",
            "Check: CRC-32 and size of each gzip member",
            "Stored name: Field Notes.tar",
            "Decoded size: 6 KiB (6,144 bytes)",
            "End of archive: Two zero blocks"
        ]);
        value["implementation"] = json!("Native Rust, bundled");
        value["unavailable_reasons"] = json!([]);
        if entry {
            value["selected_entry_name"] = json!(TAR_ENTRY);
            value["selection_count"] = json!(1);
            value["entry_codec"] = json!("deflate");
            value["preview_bytes"] = json!(31);
            value["inspector_tab"] = json!(0);
            value["entry_format_details"] = json!([
                "Member type: File",
                "Header: USTAR",
                "Name stored in: Header",
                "Mode: 0644",
                "Owner: 0",
                "Group: 0",
                "Modified (exact): 2025-11-30 00:00:00.25 UTC",
                "Extended attributes: user.origin (7 bytes)",
                "Header offset: 3072"
            ]);
        } else {
            value["selected_entry_name"] = json!(null);
            value["selection_count"] = json!(0);
            value["entry_codec"] = json!(null);
            value["preview_bytes"] = json!(null);
            value["inspector_tab"] = json!(1);
            value["entry_format_details"] = json!([]);
        }
        value
    }

    #[test]
    fn tar_scenes_require_the_compressed_tar_rows() {
        for entry in [true, false] {
            let value = tar_scene(entry);
            let scene = value["scene"].as_str().unwrap().to_owned();
            assert!(!alert_scene(&scene));
            assert_eq!(expected_theme(&scene), "light");
            assert!(
                validate_scene(&value, &scene, None, [1280, 800]).is_ok(),
                "{scene}"
            );
            let other = if entry {
                "88-compressed-tar-info"
            } else {
                "87-compressed-tar-entry"
            };
            assert!(
                validate_scene(&value, other, None, [1280, 800]).is_err(),
                "{scene}"
            );
            for (key, wrong) in [
                ("archive_name", json!(RAR_FIXTURE)),
                ("snapshot_id", json!("")),
                ("provider", json!("stream-rs")),
                ("format", json!("gzip")),
                ("entry_count", json!(3)),
                ("entry_crc32", json!("00000000")),
                ("preview_crc32_verified", json!(true)),
                ("format_details", json!(["TAR format: GNU"])),
                ("unavailable_reasons", json!(["Save: not offered"])),
                ("document_dirty", json!(true)),
                ("workspace_error", json!("failed")),
                ("selection_count", json!(2)),
                ("inspector_tab", json!(2)),
            ] {
                let mut invalid = value.clone();
                invalid[key] = wrong;
                assert!(
                    validate_scene(&invalid, &scene, None, [1280, 800]).is_err(),
                    "{scene} accepted a wrong {key}"
                );
            }
        }
    }

    #[test]
    fn the_tar_fixture_is_a_pax_tar_in_gzip_that_another_writer_made() {
        let bytes = tar_fixture().unwrap();
        assert_eq!(
            bytes,
            tar_fixture().unwrap(),
            "the fixture is the same every run"
        );
        assert_eq!(&bytes[..2], b"\x1f\x8b");
        let mut decoded = Vec::new();
        flate2::read::GzDecoder::new(bytes.as_slice())
            .read_to_end(&mut decoded)
            .unwrap();
        // Two folders, two files after their PAX records, and the end.
        assert_eq!(decoded.len(), 6144);
        assert_eq!(decoded[1024 + 156], b'x');
        assert_eq!(&decoded[257..263], b"ustar\0");
        let mut archive = tar::Archive::new(decoded.as_slice());
        let mut names = Vec::new();
        for entry in archive.entries().unwrap() {
            let mut entry = entry.unwrap();
            let name = entry.path().unwrap().to_string_lossy().into_owned();
            let mut data = Vec::new();
            entry.read_to_end(&mut data).unwrap();
            if let Some((_, bytes)) = TAR_FILES.iter().find(|(path, _)| *path == name) {
                assert_eq!(data, *bytes, "{name}");
            }
            names.push(name);
        }
        assert_eq!(
            names,
            [
                "Field Notes/",
                "Field Notes/Data/",
                TAR_FILES[0].0,
                TAR_ENTRY
            ]
        );
    }

    #[test]
    fn sfx_scene_requires_the_self_extracting_rows_in_the_info_tab() {
        let info = sfx_info_scene();
        assert!(!alert_scene("80-sfx-archive-info"));
        assert_eq!(expected_theme("80-sfx-archive-info"), "light");
        assert!(validate_scene(&info, "80-sfx-archive-info", None, [1280, 800]).is_ok());
        // Scene 71's checks do not accept it: another file, two more rows.
        assert!(validate_scene(&info, "71-rar-archive-info", None, [1280, 800]).is_err());

        let details = |rows: &[&str]| json!(rows);
        for (key, value) in [
            ("archive_open", json!(false)),
            ("archive_name", json!(RAR_FIXTURE)),
            ("snapshot_id", json!("")),
            ("snapshot_id", json!(null)),
            ("provider", json!("zip-rs")),
            ("format", json!("zip")),
            ("entry_count", json!(6)),
            ("selection_count", json!(1)),
            ("selection_count", json!(null)),
            ("selected_entry_name", json!(RAR_ENTRY)),
            ("preview_crc32_verified", json!(true)),
            ("entry_format_details", json!(["Method: Normal"])),
            ("inspector_visible", json!(false)),
            ("inspector_tab", json!(0)),
            ("document_dirty", json!(true)),
            ("workspace_error", json!("refused")),
            // The rows of a RAR at the start of its file.
            (
                "format_details",
                details(&[
                    "Version: RAR 5",
                    "Solid: Yes",
                    "Recovery record: Yes",
                    "Content encryption: No",
                    "Header encryption: No",
                    "Dictionary: 1 MiB",
                ]),
            ),
            (
                "format_details",
                details(&[
                    "Version: RAR 5",
                    "Self-extracting: No",
                    "Archive starts at: byte 4,096",
                    "Solid: Yes",
                    "Recovery record: Yes",
                    "Content encryption: No",
                    "Header encryption: No",
                    "Dictionary: 1 MiB",
                ]),
            ),
            // Self-extracting, but not starting where the program ends.
            (
                "format_details",
                details(&[
                    "Version: RAR 5",
                    "Self-extracting: Yes",
                    "Archive starts at: byte 4,097",
                    "Solid: Yes",
                    "Recovery record: Yes",
                    "Content encryption: No",
                    "Header encryption: No",
                    "Dictionary: 1 MiB",
                ]),
            ),
            (
                "format_details",
                details(&[
                    "Version: RAR 5",
                    "Self-extracting: Yes",
                    "Solid: Yes",
                    "Recovery record: Yes",
                    "Content encryption: No",
                    "Header encryption: No",
                    "Dictionary: 1 MiB",
                ]),
            ),
            ("implementation", json!(null)),
            (
                "unavailable_reasons",
                json!(["ArcForge does not support saving for RAR."]),
            ),
        ] {
            let mut invalid = info.clone();
            invalid[key] = value.clone();
            assert!(
                validate_scene(&invalid, "80-sfx-archive-info", None, [1280, 800]).is_err(),
                "{key}: {value}"
            );
        }
    }

    #[test]
    fn the_sfx_fixture_is_a_program_with_the_field_notes_rar_after_it() {
        let stub = sfx_stub();
        assert_eq!(stub.len(), SFX_STUB_BYTES);
        assert!(stub.starts_with(b"MZ"));
        assert_eq!(&stub[0x80..0x84], b"PE\0\0");
        assert!(
            !stub
                .windows(4)
                .any(|window| window == b"Rar!" || window == b"RE~^"),
            "the stub must hold no RAR signature"
        );
        // The Info row the validator expects names the stub's length.
        let start = SFX_ARCHIVE_START
            .strip_prefix("Archive starts at: byte ")
            .unwrap()
            .replace(',', "");
        assert_eq!(start.parse::<usize>().unwrap(), SFX_STUB_BYTES);
        // The first RAR signature in the file is where the archive starts.
        let archive = decode_hex(include_str!("../../tests/fixtures/rar-field-notes.hex")).unwrap();
        let sfx = [stub, archive.clone()].concat();
        assert_eq!(
            sfx.windows(7)
                .position(|window| window == b"Rar!\x1a\x07\x01"),
            Some(SFX_STUB_BYTES)
        );
        assert_eq!(&sfx[SFX_STUB_BYTES..], archive.as_slice());
    }

    #[test]
    fn compound_documents_need_the_right_source_selection_and_preview_state() {
        for (name, archive, format, path, preview, missing) in [
            (
                "132-compound-stream",
                "Notebook.cfb",
                "ole-cfb",
                "First/plain",
                Some("first\n"),
                None,
            ),
            (
                "133-installer-file",
                "Field Notes.msi",
                "msi",
                "Files/Field Notes/Docs/Guide.txt",
                Some("The second file.\n"),
                None,
            ),
            (
                "134-installer-media",
                "Separate media.msi",
                "msi",
                "Files/Field Notes/Docs/Guide.txt",
                None,
                Some("notes.cab"),
            ),
            (
                "135-resource-bitmap",
                "Gallery.dll",
                "pe",
                "Converted/BITMAP/103/1033.bmp",
                None,
                None,
            ),
            (
                "136-nsis-file",
                "Paper Setup.exe",
                "nsis",
                "Read me.txt",
                Some("These are original test files.\n"),
                None,
            ),
            (
                "137-inno-file",
                "Journal Setup.exe",
                "inno",
                "Notes.txt",
                Some("Original test material.\n"),
                None,
            ),
            (
                "138-apple-archive-file",
                "Swatches.aar",
                "aar",
                "Documents/Notes.txt",
                Some("Blue color\n"),
                None,
            ),
            (
                "139-apple-package-file",
                "Swatches.pkg",
                "pkg",
                "Example/Documents/Notes.txt",
                Some("Blue color\n"),
                None,
            ),
            (
                "140-uefi-section",
                "Records.fv",
                "uefi",
                "Files/001/Sections/001/Decoded/001/Data.bin",
                Some("One record.\n"),
                None,
            ),
            (
                "141-hex-address-range",
                "Addresses.hex",
                "ihex",
                "Data/0xFFFFFE00.bin",
                Some("offset two\n"),
                None,
            ),
            (
                "142-gpt-partition",
                "Field disk.img",
                "gpt",
                "Partition 2 - Files.img",
                None,
                None,
            ),
            (
                "143-qcow-inside",
                "Station.qcow2",
                "fat",
                "Documents/Field notes.txt",
                Some("Blue notes.\n"),
                None,
            ),
            (
                "144-dmg-inside",
                "Field Notes.dmg",
                "fat",
                "Documents/Field notes.txt",
                Some("Blue notes.\n"),
                None,
            ),
            (
                "145-exfat-file",
                "Cards.exfat",
                "exfat",
                "Cards/Card.txt",
                Some("A blue card.\n"),
                None,
            ),
            (
                "146-ntfs-file",
                "Field notes.ntfs",
                "ntfs",
                "Field notes.txt",
                Some("Blue notes.\n"),
                None,
            ),
            (
                "147-ext4-file",
                "Archive.ext4",
                "ext4",
                "Cards/Field notes.txt",
                Some("Blue notes.\n"),
                None,
            ),
            (
                "148-squash-file",
                "Samples.sqfs",
                "squashfs",
                "Notes/Blue.txt",
                Some("Blue notes.\n"),
                None,
            ),
            (
                "149-cram-file",
                "Guides.cramfs",
                "cramfs",
                "Guide.txt",
                Some("Read the field notes.\n"),
                None,
            ),
            (
                "150-wim-image",
                "Workstations.wim",
                "wim",
                "Image 2 - Drafts/Draft.txt",
                None,
                None,
            ),
            (
                "160-apfs-snapshots",
                "Field Kit.dmg",
                "apfs-snapshots",
                "com.apple.TimeMachine.2026-12-23-160933.local.img",
                None,
                None,
            ),
            (
                "161-mac-binhex",
                "Resume.hqx",
                "binhex",
                "R\u{e9}sum\u{e9} 1.txt",
                None,
                None,
            ),
        ] {
            assert!(SCENES.contains(&(name, None)), "{name} is missing");
            let mut observed = scene();
            observed["scene"] = json!(name);
            observed["archive_name"] = json!(archive);
            observed["selected_entry_name"] = json!(path);
            observed["selection_count"] = json!(1);
            observed["document_dirty"] = json!(false);
            observed["native_picker_pending"] = json!(false);
            observed["compound"] =
                json!({"format":format,"inspector_tab":0,"preview":preview,"missing":missing});
            observed["enclosing_entries"] = json!([]);
            if matches!(
                format,
                "fat" | "exfat" | "ntfs" | "ext4" | "squashfs" | "cramfs"
            ) {
                observed["selected_size"] = json!(preview.unwrap().len());
            }
            if let Some(fmt) = match name {
                "143-qcow-inside" => Some("qcow2"),
                "144-dmg-inside" => Some("dmg"),
                _ => None,
            } {
                assert!(validate_scene(&observed, name, None, [1280, 800]).is_err());
                observed["enclosing_entries"] =
                    json!([[fmt, "Logical disk.img"], ["mbr", "Partition 1.img"]]);
                let mut other = observed.clone();
                other["enclosing_entries"][1][1] = json!("Partition 2.img");
                assert!(validate_scene(&other, name, None, [1280, 800]).is_err());
            }
            let snapshots = name == "160-apfs-snapshots";
            if snapshots {
                observed["enclosing_entries"] = json!([["dmg", "Logical disk.img"]]);
            }
            let information = snapshots
                || matches!(
                    name,
                    "142-gpt-partition" | "150-wim-image" | "161-mac-binhex"
                );
            if information {
                assert!(validate_scene(&observed, name, None, [1280, 800]).is_err());
                observed["compound"]["inspector_tab"] = json!(1);
                observed["selected_size"] = json!(match format {
                    "gpt" => 32_768,
                    "wim" => 1_560,
                    "binhex" => 406,
                    _ => 16_777_216,
                });
                let mut stale = observed.clone();
                stale["selected_size"] = json!(4096);
                assert!(validate_scene(&stale, name, None, [1280, 800]).is_err());
            }
            if name == "135-resource-bitmap" {
                assert!(validate_scene(&observed, name, None, [1280, 800]).is_err());
                observed["preview_image_size"] = json!([8, 16]);
                assert!(validate_scene(&observed, name, None, [1280, 800]).is_err());
                observed["preview_image_size"] = json!([16, 16]);
            }
            validate_scene(&observed, name, None, [1280, 800]).unwrap();
            for bad in [Value::Null, json!([["qcow2", "Logical disk.img"]])] {
                let mut changed = observed.clone();
                changed["enclosing_entries"] = bad;
                assert!(
                    validate_scene(&changed, name, None, [1280, 800]).is_err(),
                    "{name} accepted missing or unexpected enclosing entries"
                );
            }
            if observed["selected_size"].is_number() {
                for bad in [Value::Null, json!(1)] {
                    let mut changed = observed.clone();
                    changed["selected_size"] = bad;
                    assert!(
                        validate_scene(&changed, name, None, [1280, 800]).is_err(),
                        "{name} accepted a missing or incorrect byte count"
                    );
                }
            }
            for (key, bad) in [
                ("/snapshot_id", Value::Null),
                ("/archive_name", json!("Other.msi")),
                ("/native_picker_pending", json!(true)),
                ("/selection_count", json!(0)),
                ("/selected_entry_name", json!("other.txt")),
                (
                    "/compound/inspector_tab",
                    json!(if information { 0 } else { 1 }),
                ),
                ("/compound/format", json!("zip")),
                ("/compound/preview", json!("stale")),
                ("/compound/missing", json!("other.cab")),
                ("/document_dirty", json!(true)),
            ] {
                let mut changed = observed.clone();
                *changed.pointer_mut(key).unwrap() = bad;
                assert!(
                    validate_scene(&changed, name, None, [1280, 800]).is_err(),
                    "{name} let {key} through"
                );
            }
        }
    }

    #[test]
    fn list_preparation_requires_a_partial_count_from_a_running_open() {
        let name = "106-list-preparation";
        let names: Vec<_> = SCENES.iter().map(|(name, _)| *name).collect();
        let position = names.iter().position(|scene| *scene == name).unwrap();
        assert_eq!(names[position - 1], "104-appledouble-orphan");
        let mut status = scene();
        status["scene"] = json!(name);
        status["archive_open"] = json!(false);
        status["snapshot_id"] = json!(null);
        status["opening_archive"] = json!(PREPARATION_FIXTURE);
        status["open_running"] = json!(true);
        status["workspace_error"] = json!(null);
        status["workspace_status"] = json!("Preparing the list… 1024 of 40000 entries (2%)");
        status["list_preparation"] = json!({
            "prepared":1024, "total":PREPARATION_ENTRIES,
            "first_visible_row": many_entries::many_entries_name(0),
        });
        assert!(validate_scene(&status, name, None, [1280, 800]).is_ok());
        for (pointer, value) in [
            ("/archive_open", json!(true)),
            ("/snapshot_id", json!("opened")),
            ("/open_running", json!(false)),
            ("/workspace_error", json!("Could not open the file")),
            ("/workspace_status", json!("Preparing the list…")),
            ("/list_preparation/prepared", json!(0)),
            ("/list_preparation/prepared", json!(PREPARATION_ENTRIES)),
            ("/list_preparation/total", json!(null)),
            ("/list_preparation/first_visible_row", json!("")),
        ] {
            let mut invalid = status.clone();
            *invalid.pointer_mut(pointer).unwrap() = value;
            assert!(validate_scene(&invalid, name, None, [1280, 800]).is_err());
        }
    }

    #[test]
    fn the_decoded_status_scene_requires_bytes_decoded_without_a_share() {
        let name = "118-decoded-open-status";
        let names: Vec<_> = SCENES.iter().map(|(name, _)| *name).collect();
        let position = names.iter().position(|scene| *scene == name).unwrap();
        assert_eq!(names[position - 1], "106-list-preparation");
        let mut status = search_status_scene();
        status["scene"] = json!(name);
        status["opening_archive"] = json!(LONG_TAR_FIXTURE);
        status["open_progress"] = json!({
            "bytes": 1_048_576,
            "total_bytes": 10_485_760,
            "decoded_bytes": 5_242_880,
        });
        status["workspace_status"] =
            json!("Reading archive metadata… 1.0 MiB of 10.0 MiB (10%) · 5.0 MiB decoded");
        assert!(validate_scene(&status, name, None, [1280, 800]).is_ok());
        for (pointer, value) in [
            ("/archive_open", json!(true)),
            ("/opening_archive", json!(TAR_FIXTURE)),
            ("/open_running", json!(false)),
            ("/workspace_error", json!("Could not open the file")),
            ("/open_progress/decoded_bytes", json!(0)),
            ("/open_progress/bytes", json!(10_485_760)),
            (
                "/workspace_status",
                json!("Reading archive metadata… 1.0 MiB of 10.0 MiB (10%)"),
            ),
            (
                "/workspace_status",
                json!(
                    "Reading archive metadata… 1.0 MiB of 10.0 MiB (10%) · 5.0 MiB (50%) decoded"
                ),
            ),
        ] {
            let mut invalid = status.clone();
            *invalid.pointer_mut(pointer).unwrap() = value.clone();
            assert!(
                validate_scene(&invalid, name, None, [1280, 800]).is_err(),
                "{pointer}: {value}"
            );
        }
    }

    #[test]
    fn the_long_tar_decodes_to_several_times_its_size() {
        let bytes = long_tar_fixture().unwrap();
        let mut decoded = Vec::new();
        flate2::read::GzDecoder::new(bytes.as_slice())
            .read_to_end(&mut decoded)
            .unwrap();
        assert!(decoded.len() > 2 * bytes.len(), "{}", bytes.len());
        let names: Vec<_> = tar::Archive::new(decoded.as_slice())
            .entries()
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                assert_eq!(entry.size(), (LONG_TAR_LINES * LONG_TAR_LINE_BYTES) as u64);
                entry.path().unwrap().to_string_lossy().into_owned()
            })
            .collect();
        assert_eq!(names, LONG_TAR_MEMBERS);
    }

    fn search_status_scene() -> Value {
        let mut status = scene();
        status["scene"] = json!("105-archive-search-status");
        status["archive_open"] = json!(false);
        status["snapshot_id"] = json!(null);
        status["opening_archive"] = json!(SEARCH_FIXTURE);
        status["open_running"] = json!(true);
        status["workspace_error"] = json!(null);
        status["workspace_status"] = json!("Looking for the archive… 64.0 KiB of 3.0 MiB (2%)");
        status["open_progress"] = json!({
            "bytes": 65_536,
            "total_bytes": 3_160_000,
            "decoded_bytes": 0,
        });
        status
    }

    #[test]
    fn the_search_status_scene_shows_a_running_search_before_scene_80() {
        let names: Vec<&str> = SCENES.iter().map(|(name, _)| *name).collect();
        let files = names
            .iter()
            .position(|name| *name == "79-files-sidebar-archives")
            .unwrap();
        assert_eq!(
            names[files + 1..files + 3],
            ["105-archive-search-status", "80-sfx-archive-info"]
        );
        assert!(!alert_scene("105-archive-search-status"));
        assert_eq!(expected_theme("105-archive-search-status"), "light");
        let status = search_status_scene();
        assert!(validate_scene(&status, "105-archive-search-status", None, [1280, 800]).is_ok());
        assert!(validate_scene(&status, "80-sfx-archive-info", None, [1280, 800]).is_err());
        for (pointer, value) in [
            ("/archive_open", json!(true)),
            ("/snapshot_id", json!("opened")),
            ("/opening_archive", json!(SFX_FIXTURE)),
            ("/open_running", json!(false)),
            ("/workspace_error", json!("Could not open the file")),
            (
                "/workspace_status",
                json!("Reading archive metadata… 64.0 KiB of 3.0 MiB (2%)"),
            ),
            (
                "/workspace_status",
                json!("Looking for the archive… 64.0 KiB"),
            ),
            (
                "/workspace_status",
                json!("Looking for the archive… 64.0 KiB of 3.0 MiB"),
            ),
            (
                "/workspace_status",
                json!("Looking for the archive… 64.0 KiB of 3.0 MiB (3%)"),
            ),
            ("/open_progress/bytes", json!(0)),
            ("/open_progress/bytes", json!(3_160_000)),
            ("/open_progress/total_bytes", json!(1 << 20)),
            ("/open_progress/total_bytes", json!(null)),
        ] {
            let mut invalid = status.clone();
            *invalid.pointer_mut(pointer).unwrap() = value.clone();
            assert!(
                validate_scene(&invalid, "105-archive-search-status", None, [1280, 800]).is_err(),
                "{pointer}: {value}"
            );
        }
    }

    #[test]
    fn the_search_fixture_has_a_long_program_before_the_field_notes_rar() {
        let stub = program_stub(SEARCH_STUB_BYTES);
        assert_eq!(stub.len(), SEARCH_STUB_BYTES);
        assert_eq!(stub[..SFX_STUB_BYTES], sfx_stub()[..]);
        // Longer than the 1 MiB from which the search reports.
        const { assert!(SEARCH_STUB_BYTES > 1 << 20) };
        assert!(
            !stub
                .windows(4)
                .any(|window| window == b"Rar!" || window == b"RE~^"),
            "the stub must hold no RAR signature"
        );
        let archive = decode_hex(include_str!("../../tests/fixtures/rar-field-notes.hex")).unwrap();
        let file = [stub, archive].concat();
        assert_eq!(
            file.windows(7)
                .position(|window| window == b"Rar!\x1a\x07\x01"),
            Some(SEARCH_STUB_BYTES)
        );
    }

    #[test]
    fn the_sfx_fixture_must_keep_its_bytes_and_leave_no_stage() {
        let directory =
            std::env::temp_dir().join(format!("arcforge-sfx-fixture-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join(SFX_FIXTURE);
        let mut bytes = [sfx_stub(), b"Rar!\x1a\x07\x01\x00".to_vec()].concat();
        fs::write(&path, &bytes).unwrap();
        let hash = file_sha256(&path).unwrap();
        verify_program_fixture(&directory, SFX_FIXTURE, &hash).unwrap();

        // A changed byte.
        bytes[SFX_STUB_BYTES] ^= 0xff;
        fs::write(&path, &bytes).unwrap();
        assert!(verify_program_fixture(&directory, SFX_FIXTURE, &hash).is_err());
        bytes[SFX_STUB_BYTES] ^= 0xff;
        fs::write(&path, &bytes).unwrap();
        verify_program_fixture(&directory, SFX_FIXTURE, &hash).unwrap();
        // A stage left beside it.
        let stage = directory.join(".arcforge-save-left");
        fs::create_dir(&stage).unwrap();
        assert!(verify_program_fixture(&directory, SFX_FIXTURE, &hash).is_err());
        fs::remove_dir(&stage).unwrap();
        // The file is gone.
        fs::remove_file(&path).unwrap();
        assert!(verify_program_fixture(&directory, SFX_FIXTURE, &hash).is_err());
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn the_saved_rar_must_hold_the_source_entries_as_edited() {
        let entry = |path: &str, kind: &str, size: u64, crc: Option<&str>| {
            json!({
                "path": path,
                "kind": kind,
                "size": size,
                "checksums": crc.map_or_else(Vec::new, |crc| vec![json!({"algorithm": "crc32", "value": crc})]),
                "modified": {"dos_seconds": null, "utc_seconds": 1_795_950_000},
            })
        };
        let source = vec![
            entry(
                "Field Notes/Data/readings.csv",
                "file",
                1629,
                Some("e9e84636"),
            ),
            entry(RAR_REMOVED, "file", 147, Some("63f48b36")),
            entry(
                "Field Notes/Journal/2026-11-29.txt",
                "file",
                153,
                Some("45562e83"),
            ),
            entry(RAR_RENAMED_FROM, "file", 368, Some("9f77fa25")),
            entry("Field Notes/Data", "directory", 0, None),
            entry("Field Notes/Journal", "directory", 0, None),
            entry("Field Notes", "directory", 0, None),
        ];
        let expected = expected_rar_edit(source.clone()).unwrap();
        assert_eq!(
            expected
                .iter()
                .map(|entry| entry["path"].as_str().unwrap())
                .collect::<Vec<_>>(),
            [
                "Field Notes/Data/readings.csv",
                "Field Notes/Journal/2026-11-29.txt",
                RAR_RENAMED,
                "Field Notes/Data",
                "Field Notes/Journal",
                "Field Notes",
            ]
        );
        // The renamed file keeps its size, CRC32 and time.
        assert_eq!(expected[2]["checksums"], source[3]["checksums"]);
        assert_eq!(expected[2]["modified"], source[3]["modified"]);
        // A source without the edited files is not the fixture.
        assert!(expected_rar_edit(source[..3].to_vec()).is_err());
        let mut renamed = source.clone();
        renamed[3]["path"] = json!("Field Notes/Other.txt");
        assert!(expected_rar_edit(renamed).is_err());
    }

    #[test]
    fn copies_capture_requires_the_selected_marked_copy_in_documents() {
        let mut copies = scene();
        copies["scene"] = json!("37-staged-copies");
        copies["archive_open"] = json!(true);
        copies["archive_name"] = json!("workspace-demo.zip");
        copies["snapshot_id"] = json!("demo");
        copies["workspace_error"] = json!(null);
        let copy = format!("Documents/{}", first_copy_name(std::env::consts::OS));
        for key in ["staged_copies", "selected_staged", "marked_rows"] {
            copies[key] = json!([copy]);
        }
        copies["document_dirty"] = json!(true);
        assert!(validate_scene(&copies, "37-staged-copies", None, [1280, 800]).is_ok());
        assert!(validate_scene(&copies, "34-new-folder", None, [1280, 800]).is_err());
        for (key, value) in [
            ("staged_copies", json!(["Documents/README.txt"])),
            ("selected_staged", json!([])),
            ("marked_rows", json!([])),
            ("document_dirty", json!(false)),
            ("workspace_error", json!("refused")),
        ] {
            let mut invalid = copies.clone();
            invalid[key] = value;
            assert!(
                validate_scene(&invalid, "37-staged-copies", None, [1280, 800]).is_err(),
                "{key}"
            );
        }
    }

    #[test]
    fn the_unselected_row_menu_keeps_the_selection_only_on_macos() {
        let base = json!({
            "archive_open": true,
            "workspace_error": null,
            "unselected_row_context_menu": {"presentation": "native", "items": []},
            "menu_anchor_path": "Documents/README.txt",
        });
        let mut macos = base.clone();
        macos["selected_paths"] = json!(["Documents/README copy.txt"]);
        macos["menu_target_path"] = json!("Documents/README.txt");
        validate_unselected_row_menu_state(&macos, "macos").unwrap();
        assert!(validate_unselected_row_menu_state(&macos, "windows").is_err());
        let mut elsewhere = base.clone();
        elsewhere["selected_paths"] = json!(["Documents/README.txt"]);
        elsewhere["menu_target_path"] = json!(null);
        validate_unselected_row_menu_state(&elsewhere, "linux").unwrap();
        validate_unselected_row_menu_state(&elsewhere, "windows").unwrap();
        assert!(validate_unselected_row_menu_state(&elsewhere, "macos").is_err());
        let mut folder = elsewhere.clone();
        folder["menu_anchor_path"] = json!("Documents/");
        assert!(validate_unselected_row_menu_state(&folder, "linux").is_err());
        let mut two = elsewhere.clone();
        two["selected_paths"] = json!(["Documents/README.txt", "Documents/README copy.txt"]);
        assert!(validate_unselected_row_menu_state(&two, "linux").is_err());
    }

    #[test]
    fn the_empty_area_menu_scene_requires_a_cleared_selection_and_its_menu() {
        let mut menu = scene();
        menu["scene"] = json!("39-background-context-menu");
        menu["archive_open"] = json!(true);
        menu["snapshot_id"] = json!("demo");
        menu["selection_count"] = json!(0);
        menu["workspace_error"] = json!(null);
        menu["background_context_menu"] = json!({"presentation": "drawn", "items": ["New Folder"]});
        let valid = |value: &Value| {
            validate_scene(value, "39-background-context-menu", None, [1280, 800]).is_ok()
        };
        assert!(valid(&menu));
        for (key, value) in [
            ("selection_count", json!(1)),
            ("archive_open", json!(false)),
            ("background_context_menu", json!(null)),
            ("workspace_error", json!("failed")),
        ] {
            let mut invalid = menu.clone();
            invalid[key] = value;
            assert!(!valid(&invalid), "{key}");
        }
    }

    #[test]
    fn staged_changes_capture_requires_exactly_the_marked_changed_rows() {
        let os = std::env::consts::OS;
        let mut changes = scene();
        changes["scene"] = json!("38-staged-changes");
        changes["archive_open"] = json!(true);
        changes["archive_name"] = json!("workspace-demo.zip");
        changes["snapshot_id"] = json!("demo");
        changes["workspace_error"] = json!(null);
        changes["showing_changes"] = json!(true);
        changes["document_dirty"] = json!(true);
        changes["change_rows"] = json!([
            {"path": "Documents/", "mark": "", "text": ""},
            {"path": format!("Documents/{}", first_copy_name(os)), "mark": "added", "text": "Copy of Documents/README.txt, written when you save"},
            {"path": "Documents/README.txt", "mark": "moved", "text": "Moved from the top level"},
            {"path": format!("Documents/{}/", default_folder_name(os)), "mark": "added", "text": "New folder, written when you save"},
        ]);
        assert!(validate_scene(&changes, "38-staged-changes", None, [1280, 800]).is_ok());
        assert!(validate_scene(&changes, "37-staged-copies", None, [1280, 800]).is_err());
        let mut unfiltered = changes.clone();
        unfiltered["change_rows"]
            .as_array_mut()
            .unwrap()
            .push(json!({"path": "Data/", "mark": "", "text": ""}));
        let mut unmarked = changes.clone();
        unmarked["change_rows"][2]["mark"] = json!("");
        let mut wrong_origin = changes.clone();
        wrong_origin["change_rows"][2]["text"] = json!("Renamed from README.txt");
        let mut off = changes.clone();
        off["showing_changes"] = json!(false);
        for (name, invalid) in [
            ("unfiltered", unfiltered),
            ("unmarked", unmarked),
            ("wrong origin", wrong_origin),
            ("off", off),
        ] {
            assert!(
                validate_scene(&invalid, "38-staged-changes", None, [1280, 800]).is_err(),
                "{name}"
            );
        }

        // Scene 41 is the same list in the dark appearance with the moved
        // README previewed.
        let mut dark = changes.clone();
        dark["scene"] = json!("41-dark-staged-changes");
        dark["theme"] = json!("dark");
        dark["selected_path"] = json!("Documents/README.txt");
        dark["preview_shown"] = json!(true);
        dark["discard_prompt"] = json!(false);
        assert!(validate_scene(&dark, "41-dark-staged-changes", None, [1280, 800]).is_ok());
        for (key, value) in [
            ("theme", json!("light")),
            ("preview_shown", json!(false)),
            ("selected_path", json!("Documents/Guide.txt")),
        ] {
            let mut invalid = dark.clone();
            invalid[key] = value;
            assert!(
                validate_scene(&invalid, "41-dark-staged-changes", None, [1280, 800]).is_err(),
                "{key}"
            );
        }
        // Every other scene is light.
        let mut dark_list = changes.clone();
        dark_list["theme"] = json!("dark");
        assert!(validate_scene(&dark_list, "38-staged-changes", None, [1280, 800]).is_err());

        // Scene 42 asks about those changes.
        let mut asking = dark.clone();
        asking["scene"] = json!("42-dark-discard-prompt");
        asking["discard_prompt"] = json!(true);
        assert!(validate_alert_state(&asking, "42-dark-discard-prompt").is_ok());
        asking["discard_prompt"] = json!(false);
        assert!(validate_alert_state(&asking, "42-dark-discard-prompt").is_err());
        assert!(alert_scene("42-dark-discard-prompt") && alert_scene("06-discard-prompt"));
        assert_eq!(expected_theme("42-dark-discard-prompt"), "dark");
        assert_eq!(expected_theme("06-discard-prompt"), "light");
    }

    #[test]
    fn the_open_failure_alert_must_describe_the_cut_off_download() {
        let mut failed = scene();
        failed["scene"] = json!("45-open-failure-alert");
        failed["archive_open"] = json!(false);
        failed["archive_name"] = json!(INCOMPLETE_FIXTURE);
        let scan = if failed["os"] == "windows" {
            "Scan for entries"
        } else {
            "Scan for Entries"
        };
        failed["open_failure"] = json!({
            "question": "“Download.zip” is incomplete.",
            "detail": "The end of this ZIP archive is missing, which usually means its download or copy did not finish.",
            "actions": [scan, "Show in Finder"],
            "details": true,
        });
        failed["workspace_status"] = json!("“Download.zip” is incomplete.");
        failed["workspace_error"] = json!(null);
        assert!(alert_scene("45-open-failure-alert"));
        assert_eq!(expected_theme("45-open-failure-alert"), "light");
        assert!(validate_alert_state(&failed, "45-open-failure-alert").is_ok());
        for (pointer, value) in [
            ("/archive_open", json!(true)),
            (
                "/open_failure/question",
                json!("An error occurred opening (null)."),
            ),
            ("/open_failure/actions", json!(["Show in Finder", scan])),
            ("/open_failure/actions", json!([scan, "Cancel"])),
            ("/open_failure/details", json!(false)),
            // The error bar repeating the alert behind the sheet (#504).
            (
                "/workspace_error",
                json!("The end of this ZIP archive is missing. Technical detail: no end record"),
            ),
        ] {
            let mut invalid = failed.clone();
            *invalid.pointer_mut(pointer).unwrap() = value;
            assert!(
                validate_alert_state(&invalid, "45-open-failure-alert").is_err(),
                "{pointer}"
            );
        }
    }

    #[test]
    fn the_alert_for_a_pdf_must_offer_the_files_in_it() {
        let mut asked = scene();
        asked["scene"] = json!("169-pdf-alert");
        asked["archive_open"] = json!(false);
        asked["archive_name"] = json!(PDF_FIXTURE);
        let (contents, open) = if asked["os"] == "windows" {
            ("Look inside", "Open in default app")
        } else {
            ("Look Inside", "Open in Default App")
        };
        asked["open_failure"] = json!({
            "question": "“Report.pdf” is not an archive, but ArcForge can look inside.",
            "detail": "This is a PDF document. It can have files in it, such as attachments, images and scripts, and ArcForge can list and extract them. To read its pages, open it in the application for this kind of file.",
            "actions": [contents, open],
            "details": true,
        });
        asked["workspace_status"] =
            json!("“Report.pdf” is not an archive, but ArcForge can look inside.");
        asked["workspace_error"] = json!(null);
        assert!(alert_scene("169-pdf-alert"));
        assert_eq!(expected_theme("169-pdf-alert"), "light");
        assert!(validate_alert_state(&asked, "169-pdf-alert").is_ok());
        let mut no_app = asked.clone();
        no_app["open_failure"]["actions"] = json!([contents, "Show in Files"]);
        assert!(validate_alert_state(&no_app, "169-pdf-alert").is_ok());
        for (pointer, value) in [
            ("/archive_open", json!(true)),
            (
                "/open_failure/detail",
                json!("Open it in another application."),
            ),
            ("/open_failure/actions", json!([open, contents])),
            ("/open_failure/actions", json!([contents, "Cancel"])),
            ("/workspace_error", json!("This is a PDF document.")),
        ] {
            let mut invalid = asked.clone();
            *invalid.pointer_mut(pointer).unwrap() = value;
            assert!(
                validate_alert_state(&invalid, "169-pdf-alert").is_err(),
                "{pointer}"
            );
        }
    }

    #[test]
    fn the_open_as_alert_must_offer_the_appended_zip_first() {
        let mut asked = scene();
        asked["scene"] = json!("82-open-as-alert");
        asked["archive_open"] = json!(false);
        asked["archive_name"] = json!(OPEN_AS_FIXTURE);
        asked["open_failure"] = json!({
            "question": "“Cover.png” has an archive inside it.",
            "detail": "It can be read as the ZIP archive at byte 1,024. ArcForge does not choose, because the file does not start with an archive it would open by default. Open it as the one you expect.",
            "actions": ["Open as ZIP", "Show in Finder"],
            "details": true,
        });
        asked["workspace_status"] = json!("“Cover.png” has an archive inside it.");
        asked["workspace_error"] = json!(null);
        assert!(alert_scene("82-open-as-alert"));
        assert_eq!(expected_theme("82-open-as-alert"), "light");
        assert!(validate_alert_state(&asked, "82-open-as-alert").is_ok());
        for (pointer, value) in [
            ("/archive_open", json!(true)),
            ("/open_failure/detail", json!("It can be read as ZIP.")),
            (
                "/open_failure/actions",
                json!(["Show in Finder", "Open as ZIP"]),
            ),
            ("/open_failure/actions", json!(["Open as ZIP", "Cancel"])),
            ("/workspace_status", json!("Reading archive metadata…")),
            (
                "/workspace_error",
                json!("It can be read as the ZIP archive at byte 1,024."),
            ),
        ] {
            let mut invalid = asked.clone();
            *invalid.pointer_mut(pointer).unwrap() = value;
            assert!(
                validate_alert_state(&invalid, "82-open-as-alert").is_err(),
                "{pointer}"
            );
        }
    }

    #[test]
    fn the_missing_volume_alert_must_name_the_volume_and_offer_choose_file() {
        let mut asked = scene();
        asked["scene"] = json!("86-missing-volume-alert");
        asked["archive_open"] = json!(false);
        asked["archive_name"] = json!(MISSING_VOLUME_FIXTURE);
        let choose = if asked["os"] == "windows" {
            "Choose file…"
        } else {
            "Choose File…"
        };
        asked["open_failure"] = json!({
            "question": "“Holiday.part1.rar” needs its volume 2, which is missing.",
            "detail": "“Holiday.part2.rar” is not in “/capture/Volume sets”. Put it beside the archive, or choose it. The archive was not changed.",
            "actions": [choose, "Show in Finder"],
            "details": true,
        });
        asked["workspace_status"] =
            json!("“Holiday.part1.rar” needs its volume 2, which is missing.");
        assert!(alert_scene("86-missing-volume-alert"));
        assert_eq!(expected_theme("86-missing-volume-alert"), "light");
        assert!(validate_alert_state(&asked, "86-missing-volume-alert").is_ok());
        for (pointer, value) in [
            ("/archive_open", json!(true)),
            ("/open_failure/detail", json!("A volume is missing.")),
            ("/open_failure/actions", json!(["Show in Finder", choose])),
            ("/open_failure/actions", json!([choose, "Cancel"])),
            ("/workspace_status", json!("Reading archive metadata…")),
        ] {
            let mut invalid = asked.clone();
            *invalid.pointer_mut(pointer).unwrap() = value;
            assert!(
                validate_alert_state(&invalid, "86-missing-volume-alert").is_err(),
                "{pointer}"
            );
        }
    }

    #[test]
    fn the_volume_set_scene_requires_every_volume_in_the_info_tab() {
        let mut info = scene();
        info["scene"] = json!("85-volume-set-info");
        info["archive_name"] = json!(VOLUME_SET_FIXTURE);
        info["snapshot_id"] = json!("volumes");
        info["provider"] = json!("rars");
        info["format"] = json!("rar");
        info["entry_count"] = json!(2);
        info["selection_count"] = json!(0);
        for key in [
            "selected_entry_name",
            "entry_codec",
            "entry_crc32",
            "preview_bytes",
        ] {
            info[key] = json!(null);
        }
        info["preview_crc32_verified"] = json!(false);
        info["entry_format_details"] = json!([]);
        info["inspector_tab"] = json!(1);
        info["inspector_visible"] = json!(true);
        info["format_details"] = json!([
            "Version: RAR 5",
            "Volume names: Numbered parts (.part1.rar)",
            "Volume files: 1. Survey.part01.rar (2 KiB); 2. Survey.part02.rar (2 KiB); 3. Survey.part03.rar (2 KiB); 4. Survey.part04.rar (2 KiB); 5. Survey.part05.rar (2 KiB); 6. Survey.part06.rar (910 bytes)",
            "Size of all volumes: 10.9 KiB (11,150 bytes)",
            "Opened from: volume 6 (Survey.part06.rar)",
            "Solid: Yes",
            "Recovery record: No",
            "Content encryption: No",
            "Header encryption: No",
            "Dictionary: 1 MiB"
        ]);
        info["implementation"] = json!("Native Rust, bundled");
        info["unavailable_reasons"] =
            json!(["ArcForge cannot save this RAR archive, so editing is turned off for it."]);
        info["document_dirty"] = json!(false);
        info["workspace_status"] = json!("Opened Survey.part06.rar");
        info["workspace_error"] = json!(null);
        assert!(!alert_scene("85-volume-set-info"));
        assert_eq!(expected_theme("85-volume-set-info"), "light");
        assert!(validate_scene(&info, "85-volume-set-info", None, [1280, 800]).is_ok());
        for (key, value) in [
            ("archive_name", json!("Survey.part01.rar")),
            ("entry_count", json!(1)),
            (
                "format_details",
                json!([
                    "Version: RAR 5",
                    "Opened from: volume 6 (Survey.part06.rar)"
                ]),
            ),
            ("unavailable_reasons", json!([])),
            ("inspector_tab", json!(0)),
        ] {
            let mut invalid = info.clone();
            invalid[key] = value.clone();
            assert!(
                validate_scene(&invalid, "85-volume-set-info", None, [1280, 800]).is_err(),
                "{key}: {value}"
            );
        }
    }

    #[test]
    fn the_test_alert_must_report_the_damaged_entry_with_the_error_icon() {
        let mut tested = scene();
        tested["scene"] = json!("46-test-damaged-alert");
        tested["archive_open"] = json!(true);
        tested["archive_name"] = json!(DAMAGED_FIXTURE);
        let select = if tested["os"] == "windows" {
            "Select damaged entries"
        } else {
            "Select Damaged Entries"
        };
        tested["test_failure"] = json!({
            "question": "“Damaged.zip” has a damaged entry.",
            "detail": "9 other entries are intact. A file extracted from a damaged entry is incomplete or wrong.",
            "actions": [select],
            "details": "Documents/Guide.txt: the CRC32 does not match",
            "kind": "error",
            "dismiss": "OK",
        });
        tested["workspace_status"] = json!("Tested “Damaged.zip”: 1 damaged entry · 9 intact");
        assert!(alert_scene("46-test-damaged-alert"));
        assert!(validate_alert_state(&tested, "46-test-damaged-alert").is_ok());
        for (pointer, value) in [
            ("/test_failure/kind", json!("warning")),
            ("/test_failure/dismiss", json!("Cancel")),
            ("/test_failure/actions", json!([])),
            ("/test_failure/details", json!("README.txt: damaged")),
            (
                "/workspace_status",
                json!("Tested “Damaged.zip”: all 10 entries are intact."),
            ),
        ] {
            let mut invalid = tested.clone();
            *invalid.pointer_mut(pointer).unwrap() = value;
            assert!(
                validate_alert_state(&invalid, "46-test-damaged-alert").is_err(),
                "{pointer}"
            );
        }
    }

    #[test]
    fn the_recovery_scenes_follow_the_tar_and_are_alerts() {
        let names: Vec<&str> = SCENES.iter().map(|(name, _)| *name).collect();
        let tar = names
            .iter()
            .position(|name| *name == "88-compressed-tar-info")
            .unwrap();
        // The macOS metadata choice is asked in front of the TAR first.
        assert_eq!(names[tar + 1], "100-macos-metadata-choice");
        assert_eq!(
            names[tar + 2..tar + 6],
            [
                "89-new-rar-recovery-record",
                "90-new-rar-recovery-volumes",
                "91-rebuild-volumes-check",
                "92-repair-result"
            ]
        );
        for scene in &names[tar + 1..tar + 6] {
            assert!(alert_scene(scene), "{scene}");
            assert!(!password_scene(scene) && !temporary_scene(scene), "{scene}");
            assert_eq!(expected_theme(scene), "light");
        }
        assert!(rar_recovery_scene("91-rebuild-volumes-check"));
        assert!(rar_recovery_scene("92-repair-result"));
        assert!(!rar_recovery_scene("89-new-rar-recovery-record"));
    }

    #[test]
    fn the_recovery_steps_require_the_record_and_volume_choices_over_the_tar() {
        let mut record = json!({
            "archive_open": true,
            "archive_name": TAR_FIXTURE,
            "snapshot_id": "tar",
            "document_dirty": false,
            "staged_path": null,
            "workspace_error": null,
            "new_archive_review": {
                "question": "Recovery Record",
                "detail": "A recovery record repairs damage of up to about its size with Archive > Repair Archive, as RAR repairs it. 3%, RAR's default, suits most archives; more protects against more damage and makes the archive that much larger. Each volume of a set gets its own.",
                "details": null,
                "actions": ["No Recovery Record", "3%", "Other Percentages…"],
                "default_button": "No Recovery Record",
                "kind": "question",
            },
        });
        assert!(validate_alert_state(&record, "89-new-rar-recovery-record").is_ok());
        // Windows writes the same step in sentence case (#502).
        let mut windows = record.clone();
        windows["os"] = json!("windows");
        assert!(validate_alert_state(&windows, "89-new-rar-recovery-record").is_err());
        windows["new_archive_review"]["question"] = json!("Recovery record");
        windows["new_archive_review"]["actions"] =
            json!(["No recovery record", "3%", "Other percentages…"]);
        windows["new_archive_review"]["default_button"] = json!("No recovery record");
        assert!(validate_alert_state(&windows, "89-new-rar-recovery-record").is_ok());
        // Scene 89's step is not scene 90's, nor the solid question.
        assert!(validate_alert_state(&record, "90-new-rar-recovery-volumes").is_err());
        assert!(validate_alert_state(&record, "72-new-rar-solid").is_err());
        let mut volumes = record.clone();
        volumes["new_archive_review"] = json!({
            "question": "Recovery Volumes",
            "detail": "Recovery volumes are files named Archive.part01.rev and on, written beside the set. Each one rebuilds one missing or damaged volume with Archive > Rebuild Volumes, as RAR rebuilds them, so 10% of 20 volumes rebuilds any 2.",
            "details": null,
            "actions": [
                "No Recovery Volumes",
                "10% of the Volumes",
                "Other Percentages…"
            ],
            "default_button": "No Recovery Volumes",
            "kind": "question",
        });
        assert!(validate_alert_state(&volumes, "90-new-rar-recovery-volumes").is_ok());
        for (scene, value) in [
            ("89-new-rar-recovery-record", &mut record),
            ("90-new-rar-recovery-volumes", &mut volumes),
        ] {
            for (pointer, wrong) in [
                ("/archive_name", json!(RAR_FIXTURE)),
                ("/snapshot_id", json!("")),
                ("/document_dirty", json!(true)),
                ("/staged_path", json!("Revised.txt")),
                ("/workspace_error", json!("failed")),
                ("/new_archive_review/kind", json!("warning")),
                ("/new_archive_review/details", json!("Station Log/")),
                ("/new_archive_review/actions", json!(["No Recovery Record"])),
                ("/new_archive_review/default_button", json!("3%")),
                ("/new_archive_review/detail", json!("Recovery.")),
            ] {
                let mut invalid = value.clone();
                *invalid.pointer_mut(pointer).unwrap() = wrong;
                assert!(
                    validate_alert_state(&invalid, scene).is_err(),
                    "{scene} {pointer}"
                );
            }
        }
    }

    fn recovery_alert_scenes() -> [(&'static str, Value); 2] {
        let mut check = scene();
        let os = check["os"].as_str().unwrap().to_owned();
        check["scene"] = json!("91-rebuild-volumes-check");
        check["archive_open"] = json!(false);
        check["native_picker_pending"] = json!(false);
        check["archive_name"] = json!(RECOVERY_SET_FIXTURE);
        let summary =
            "Of 4 volumes, 1 missing; 2 of 2 recovery volumes usable, ArcForge can rebuild them.";
        check["recovery_alert"] = json!({
            "question": "Rebuild the missing volume of “rev5.part1.rar”?",
            "detail": format!("Missing: “rev5.part2.rar”. {summary} Rebuild writes it into “Volume sets”, beside the set, and changes no file of the set."),
            "actions": ["Rebuild", if os == "windows" { "Rebuild into folder…" } else { "Rebuild into Folder…" }],
            "details": "rev5.part1.rar: intact\nrev5.part2.rar: missing\nrev5.part3.rar: intact\nrev5.part4.rar: intact",
            "kind": "question",
            "dismiss": "Cancel",
            "default_button": "Rebuild",
        });
        check["recovery_written"] = json!([]);
        check["workspace_status"] = json!(summary);
        let mut repair = scene();
        repair["scene"] = json!("92-repair-result");
        repair["archive_open"] = json!(true);
        repair["native_picker_pending"] = json!(false);
        repair["archive_name"] = json!(REPAIR_FIXTURE);
        let (open, show) = match os.as_str() {
            "windows" => ("Open repaired archive", "Open file location"),
            "macos" => ("Open Repaired Archive", "Show in Finder"),
            _ => ("Open Repaired Archive", "Show in Folder"),
        };
        repair["recovery_alert"] = json!({
            "question": "Repaired “Notes.rar”.",
            "detail": "Repaired damaged data; the repaired copy checks out against its recovery record. The copy is “Notes repaired.rar” in “Volume sets”; “Notes.rar” was not changed.",
            "actions": [open, show],
            "details": "/capture/Volume sets/Notes repaired.rar",
            "kind": "question",
            "dismiss": "OK",
            "default_button": "OK",
        });
        repair["recovery_written"] = json!([REPAIRED_COPY]);
        repair["workspace_status"] =
            json!("Wrote the repaired copy “Notes repaired.rar” · “Notes.rar” unchanged");
        [
            ("91-rebuild-volumes-check", check),
            ("92-repair-result", repair),
        ]
    }

    #[test]
    fn the_check_names_the_missing_volume_and_the_repair_its_copy() {
        let scenes = recovery_alert_scenes();
        for (scene, value) in &scenes {
            assert!(validate_alert_state(value, scene).is_ok(), "{scene}");
            let other = if *scene == "92-repair-result" {
                "91-rebuild-volumes-check"
            } else {
                "92-repair-result"
            };
            assert!(validate_alert_state(value, other).is_err(), "{scene}");
            for (pointer, wrong) in [
                ("/archive_name", json!("Holiday.part1.rar")),
                ("/native_picker_pending", json!(true)),
                ("/recovery_alert/kind", json!("error")),
                (
                    "/recovery_alert/question",
                    json!("The volumes could not be checked."),
                ),
                ("/recovery_alert/detail", json!("Nothing was written.")),
                ("/recovery_alert/details", json!(null)),
                ("/recovery_alert/actions", json!(["Rebuild"])),
                ("/recovery_alert/default_button", json!("Cancel")),
                (
                    "/recovery_written",
                    json!(["rev5.part2.rar", REPAIRED_COPY]),
                ),
                ("/workspace_status", json!("Reading archive metadata…")),
            ] {
                let mut invalid = value.clone();
                *invalid.pointer_mut(pointer).unwrap() = wrong;
                assert!(
                    validate_alert_state(&invalid, scene).is_err(),
                    "{scene} {pointer}"
                );
            }
        }
        // The check is answered with Cancel and leaves the window empty;
        // the repair opened its RAR and ends with OK.
        let [(_, check), (_, repair)] = scenes;
        let mut opened = check.clone();
        opened["archive_open"] = json!(true);
        assert!(validate_alert_state(&opened, "91-rebuild-volumes-check").is_err());
        let mut canceled = repair.clone();
        canceled["recovery_alert"]["dismiss"] = json!("Cancel");
        assert!(validate_alert_state(&canceled, "92-repair-result").is_err());
        for (scene, answer, wrong) in [
            ("89-new-rar-recovery-record", "button 1", "button 2"),
            ("90-new-rar-recovery-volumes", "button 1", "button 0"),
            ("91-rebuild-volumes-check", "button 1", "button 0"),
            ("92-repair-result", "button 0", "button 1"),
        ] {
            let sheet = |answer: &str| json!({"default_button": null, "answer": answer});
            assert!(
                validate_sheet_buttons(&sheet(answer), scene).is_ok(),
                "{scene}"
            );
            assert!(
                validate_sheet_buttons(&sheet(wrong), scene).is_err(),
                "{scene}"
            );
        }
    }

    #[test]
    fn the_recovery_fixtures_keep_their_bytes_and_gain_only_the_repaired_copy() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let set = decode_named_hex(include_str!(
            "../../tests/fixtures/rar-recovery-volumes.hex"
        ))
        .unwrap();
        assert_eq!(set.len(), 12);
        for name in RECOVERY_SET_FILES.iter().chain([&RECOVERY_SET_MISSING]) {
            let (_, bytes) = set.iter().find(|(file, _)| file == name).unwrap();
            // RAR 5 volumes, and recovery volumes with their own signature.
            let signature: &[u8] = if name.ends_with(".rev") {
                b"Rar!\x1aRev"
            } else {
                b"Rar!\x1a\x07\x01\x00"
            };
            assert!(bytes.starts_with(signature), "{name}");
        }
        assert!(decode_named_hex("5261").is_err());
        assert_eq!(
            decode_named_hex("a.rar\n52 61\n72\nb.rev\n00\n").unwrap(),
            [
                ("a.rar".to_owned(), b"Rar".to_vec()),
                ("b.rev".to_owned(), vec![0])
            ]
        );

        let directory =
            std::env::temp_dir().join(format!("arcforge-recovery-fixtures-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();
        let hashes = write_volume_fixtures(&root, &directory).unwrap();
        let folder = directory.join(VOLUME_FOLDER);
        let original = fs::read(root.join(REPAIR_SOURCE)).unwrap();
        let damaged = fs::read(folder.join(REPAIR_FIXTURE)).unwrap();
        assert_eq!(damaged.len(), original.len());
        let changed: Vec<usize> = (0..original.len())
            .filter(|&index| original[index] != damaged[index])
            .collect();
        assert_eq!(changed, [REPAIR_DAMAGED_OFFSET]);
        assert!(!folder.join(RECOVERY_SET_MISSING).exists());
        let source_hash = file_sha256(&root.join(REPAIR_SOURCE)).unwrap();
        verify_volume_fixtures(&directory, &hashes, None).unwrap();
        // Before scene 92 the copy is expected nowhere; after it, with the
        // bytes of the archive before it was damaged.
        assert!(verify_volume_fixtures(&directory, &hashes, Some(&source_hash)).is_err());
        let copy = folder.join(REPAIRED_COPY);
        fs::write(&copy, &damaged).unwrap();
        assert!(verify_volume_fixtures(&directory, &hashes, Some(&source_hash)).is_err());
        fs::write(&copy, &original).unwrap();
        assert!(verify_volume_fixtures(&directory, &hashes, None).is_err());
        verify_volume_fixtures(&directory, &hashes, Some(&source_hash)).unwrap();
        // A rebuilt volume, a stray file, a stage or a changed fixture fails
        // the scene.
        for stray in [
            RECOVERY_SET_MISSING,
            "rev5.part5.rev",
            ".arcforge-rebuild-left",
        ] {
            fs::write(folder.join(stray), b"left").unwrap();
            assert!(
                verify_volume_fixtures(&directory, &hashes, Some(&source_hash)).is_err(),
                "{stray}"
            );
            fs::remove_file(folder.join(stray)).unwrap();
        }
        let stage = folder.join(".arcforge-save-left");
        fs::create_dir(&stage).unwrap();
        assert!(verify_volume_fixtures(&directory, &hashes, Some(&source_hash)).is_err());
        fs::remove_dir(&stage).unwrap();
        fs::write(folder.join(REPAIR_FIXTURE), &original).unwrap();
        assert!(verify_volume_fixtures(&directory, &hashes, Some(&source_hash)).is_err());
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn the_damaged_fixture_changes_one_byte_of_the_named_entry() {
        let mut zip = Vec::new();
        for (name, data) in [
            (&b"a.txt"[..], &b"alpha"[..]),
            (b"Documents/Guide.txt", b"guide text"),
        ] {
            zip.extend_from_slice(b"PK\x03\x04");
            zip.extend_from_slice(&[0; 14]);
            zip.extend_from_slice(&(data.len() as u32).to_le_bytes());
            zip.extend_from_slice(&(data.len() as u32).to_le_bytes());
            zip.extend_from_slice(&(name.len() as u16).to_le_bytes());
            zip.extend_from_slice(&0u16.to_le_bytes());
            zip.extend_from_slice(name);
            zip.extend_from_slice(data);
        }
        let original = zip.clone();
        let offset = damage_entry(&mut zip, DAMAGED_ENTRY.as_bytes()).unwrap();
        let differing: Vec<_> = (0..zip.len())
            .filter(|&at| zip[at] != original[at])
            .collect();
        assert_eq!(differing, [offset]);
        assert_eq!(original[offset], b"guide text"[5]);
        assert!(damage_entry(&mut zip, b"missing.txt").is_err());
    }

    #[test]
    fn extraction_captures_require_the_sheet_for_projects_and_nothing_written() {
        let mut options = scene();
        options["scene"] = json!("35-extract-options");
        options["archive_open"] = json!(true);
        options["archive_name"] = json!("workspace-demo.zip");
        options["snapshot_id"] = json!("demo");
        options["workspace_error"] = json!(null);
        options["selected_folders"] = json!(["Documents/"]);
        options["extraction_placement"] = json!("existing_directory");
        options["extraction_destination"] = json!("Projects");
        options["extraction_top_level"] = json!("Documents");
        options["extraction_files"] = json!("stop");
        options["extraction_folders"] = json!("merge");
        options["extraction_state"] = json!("editing");
        options["extraction_conflicts"] = json!([]);
        options["extraction_chosen"] = json!([]);
        options["extraction_nothing_written"] = json!(true);
        assert!(validate_scene(&options, "35-extract-options", None, [1280, 800]).is_ok());
        assert!(validate_scene(&options, "36-extract-conflicts", None, [1280, 800]).is_err());
        let mut listed = options.clone();
        listed["scene"] = json!("36-extract-conflicts");
        listed["extraction_state"] = json!("conflicts");
        listed["extraction_conflicts"] =
            json!(["Documents/README.txt", "Documents/Release-notes.md"]);
        listed["extraction_chosen"] = json!(["Documents/README.txt=keep-both"]);
        assert!(validate_scene(&listed, "36-extract-conflicts", None, [1280, 800]).is_ok());
        for (key, value) in [
            ("extraction_placement", json!("new_directory")),
            ("extraction_destination", json!("Documents")),
            ("extraction_files", json!("replace")),
            ("extraction_conflicts", json!(["Documents/README.txt"])),
            ("extraction_chosen", json!([])),
            ("extraction_nothing_written", json!(false)),
            ("selected_folders", json!([])),
            ("workspace_error", json!("refused")),
        ] {
            let mut invalid = listed.clone();
            invalid[key] = value;
            assert!(
                validate_scene(&invalid, "36-extract-conflicts", None, [1280, 800]).is_err(),
                "{key}"
            );
        }
    }

    #[test]
    fn macos_extraction_capture_requires_the_owned_composite() {
        let report = json!({
            "capture_presentation": "workspace-with-sheet",
            "capture_api": "/usr/sbin/screencapture -x -o -l",
            "capture_region": null,
            "window_id": 9,
            "visible_sheet_id": 10,
            "window_capture_id": 10,
            "window_bounds": {"Width": 1280, "Height": 800},
            "pixel_dimensions": [2560, 1600],
        });
        assert!(validate_macos_extraction_capture(&report, Some(9), Some(10)).is_ok());
        assert!(validate_macos_extraction_capture(&report, Some(9), Some(11)).is_err());
        let mut region = report.clone();
        region["capture_api"] = json!("/usr/sbin/screencapture -x -R");
        assert!(validate_macos_extraction_capture(&region, Some(9), Some(10)).is_err());
        let mut clipped = report;
        clipped["pixel_dimensions"] = json!([516, 382]);
        assert!(validate_macos_extraction_capture(&clipped, Some(9), Some(10)).is_err());
    }

    #[test]
    fn the_macos_extract_sheet_has_to_show_the_workspace_folder_name() {
        let mut options = json!({
            "native_extraction_form": { "folder_name": "workspace-demo" },
            "extraction_folder_name": "workspace-demo",
        });
        assert!(validate_macos_extraction_form(&options).is_ok());
        options["native_extraction_form"]["folder_name"] = json!("workspace-demo-extracted");
        assert!(validate_macos_extraction_form(&options).is_err());
        options["native_extraction_form"] = json!({ "window_id": 10 });
        options["extraction_folder_name"] = json!(null);
        assert!(validate_macos_extraction_form(&options).is_err());
    }

    #[test]
    fn macos_extraction_conflicts_require_the_same_form_and_a_native_confirmation() {
        let options = json!({
            "native_window_id": 9,
            "snapshot_id": "demo",
            "native_extraction_form": { "window_id": 10, "parent_window_id": 9 },
        });
        let mut conflicts = json!({ "native_window_id": 9, "snapshot_id": "demo" });
        assert!(validate_macos_extraction_replay(&options, &conflicts).is_err());
        conflicts["native_extraction_replay"] = json!({
            "options_window_id": 10, "confirmation_window_id": 11,
        });
        assert!(validate_macos_extraction_replay(&options, &conflicts).is_ok());
        let mut stale = conflicts.clone();
        stale["native_extraction_replay"]["options_window_id"] = json!(12);
        assert!(validate_macos_extraction_replay(&options, &stale).is_err());
        conflicts["native_extraction_replay"]["confirmation_window_id"] = json!(9);
        assert!(validate_macos_extraction_replay(&options, &conflicts).is_err());
    }

    #[test]
    fn progress_cancellation_matches_the_running_archive_and_extraction_stage() {
        let before = json!({
            "archive_open": true,
            "archive_name": "workspace-demo.zip",
            "snapshot_id": "archive",
            "extraction_progress_serial": 3,
            "extraction_progress_canceled": false,
            "extraction_nothing_written": true,
            "workspace_status": "Checking filenames and destination",
        });
        let mut after = before.clone();
        after["extraction_progress_canceled"] = json!(true);
        after["workspace_status"] = json!("Extraction canceled.");
        assert!(validate_extraction_progress_transition(&before, &after).is_ok());
        after["extraction_progress_serial"] = json!(4);
        assert!(validate_extraction_progress_transition(&before, &after).is_err());
        after["extraction_progress_serial"] = json!(3);
        after["extraction_nothing_written"] = json!(false);
        assert!(validate_extraction_progress_transition(&before, &after).is_err());
    }

    #[test]
    fn background_capture_requires_written_bytes_the_same_job_and_an_available_window() {
        let mut before = json!({
            "archive_open": true,
            "archive_name": "workspace-demo.zip",
            "snapshot_id": "archive",
            "extraction_progress_serial": 3,
            "extraction_job": 7,
            "extraction_bytes_written": 100,
            "extraction_progress_canceled": false,
            "extraction_nothing_written": false,
        });
        let after = json!({
            "archive_open": true,
            "archive_name": "workspace-demo.zip",
            "snapshot_id": "archive",
            "extraction_job": 7,
            "operations_button": "2 Operations…",
            "operations": [
                "Extract “workspace-demo.zip” · Extracting 50% · 100 B of 200 B",
                "Test “workspace-demo.zip” · Running…",
            ],
            "worker_idle": true,
            "archive_can_open": true,
            "workspace_status": "Testing “workspace-demo.zip”…",
        });
        assert!(validate_background_extraction_transition(&before, &after).is_ok());
        for (field, invalid) in [
            ("extraction_job", json!(8)),
            ("snapshot_id", json!("another archive")),
            ("archive_can_open", json!(false)),
        ] {
            let mut changed = after.clone();
            changed[field] = invalid;
            assert!(validate_background_extraction_transition(&before, &changed).is_err());
        }
        before["extraction_bytes_written"] = json!(0);
        assert!(validate_background_extraction_transition(&before, &after).is_err());
    }

    #[test]
    fn empty_capture_rejects_a_retained_document_selection_or_picker() {
        let mut empty = scene();
        empty["scene"] = json!("03-empty-window");
        empty["archive_open"] = json!(false);
        empty["native_picker_pending"] = json!(false);
        empty.as_object_mut().unwrap().remove("snapshot_id");
        empty.as_object_mut().unwrap().remove("selected_entry_name");
        assert!(validate_scene(&empty, "03-empty-window", None, [1280, 800]).is_ok());
        for (key, value) in [
            ("archive_open", json!(true)),
            ("native_picker_pending", json!(true)),
            ("snapshot_id", json!("a-retained-document")),
            ("selected_entry_name", json!("Documents/Guide.txt")),
        ] {
            let mut invalid = empty.clone();
            invalid[key] = value;
            assert!(validate_scene(&invalid, "03-empty-window", None, [1280, 800]).is_err());
        }
    }

    #[test]
    fn fresh_start_requires_a_window_that_never_opened_an_archive() {
        let mut fresh = scene();
        fresh["scene"] = json!("00-fresh-start");
        fresh["archive_open"] = json!(false);
        fresh["native_picker_pending"] = json!(false);
        fresh["inspector_visible"] = json!(true);
        fresh.as_object_mut().unwrap().remove("snapshot_id");
        fresh.as_object_mut().unwrap().remove("selected_entry_name");
        let macos = cfg!(target_os = "macos");
        fresh["fresh_start"] = json!({
            "recent_archives": 0,
            "startup_actions_enabled": true,
            "startup_actions": if macos { "appkit" } else { "drawn" },
            "native_startup_actions_in_view": if macos { 2 } else { 0 },
            "files_places": 3,
        });
        assert!(validate_scene(&fresh, "00-fresh-start", None, [1280, 800]).is_ok());
        for (key, value) in [
            ("archive_open", json!(true)),
            ("snapshot_id", json!("a-document")),
            ("inspector_visible", json!(false)),
        ] {
            let mut invalid = fresh.clone();
            invalid[key] = value;
            assert!(validate_scene(&invalid, "00-fresh-start", None, [1280, 800]).is_err());
        }
        for (key, value) in [
            ("recent_archives", json!(1)),
            ("startup_actions_enabled", json!(false)),
            (
                "startup_actions",
                json!(if macos { "drawn" } else { "appkit" }),
            ),
            ("native_startup_actions_in_view", json!(1)),
            ("files_places", json!(0)),
        ] {
            let mut invalid = fresh.clone();
            invalid["fresh_start"][key] = value;
            assert!(
                validate_scene(&invalid, "00-fresh-start", None, [1280, 800]).is_err(),
                "{key}"
            );
        }
        // The after-close record lacks what only a fresh window shows.
        let mut closed = fresh.clone();
        closed.as_object_mut().unwrap().remove("fresh_start");
        assert!(validate_scene(&closed, "00-fresh-start", None, [1280, 800]).is_err());
    }

    #[test]
    fn a_client_frame_cannot_establish_a_native_file_panel() {
        assert!(validate_file_panel(&scene(), "04-open-panel").is_err());
        assert!(validate_file_panel(&scene(), "14-listing-save-panel").is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn native_listing_save_panel_requires_prepared_export_and_an_owned_save_sheet() {
        let ready = json!({
            "schema_version": 2, "scene": "14-listing-save-panel",
            "os": "macos", "architecture": std::env::consts::ARCH,
            "capture_kind": "native-panel-request", "archive_open": true,
            "native_picker_pending": true, "rendered_frames_after_ready": 0,
            "native_shell_attached": true, "native_window_id": 12,
            "native_panel": {"class": "NSSavePanel", "window_id": 14, "parent_window_id": 12},
            "snapshot_id": "saved-copy-snapshot", "listing_scope": "archive",
            "listing_format": "csv", "listing_record_count": 13,
            "listing_destination_source": "native-save-panel", "listing_exported_bytes": null,
        });
        assert_eq!(
            validate_file_panel(&ready, "14-listing-save-panel").unwrap(),
            14
        );
        for (key, value) in [
            ("listing_scope", json!("selection")),
            ("listing_format", json!("text")),
            ("listing_record_count", json!(0)),
            ("listing_exported_bytes", json!(1200)),
            ("listing_destination_source", json!("capture-controller")),
            ("native_picker_pending", json!(false)),
            ("native_window_id", json!(13)),
            ("pixel_dimensions", json!([1280, 800])),
        ] {
            let mut invalid = ready.clone();
            invalid[key] = value;
            assert!(
                validate_file_panel(&invalid, "14-listing-save-panel").is_err(),
                "{key}"
            );
        }
        let mut wrong_kind = ready;
        wrong_kind["native_panel"]["class"] = json!("NSOpenPanel");
        assert!(validate_file_panel(&wrong_kind, "14-listing-save-panel").is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn native_open_readiness_requires_distinct_real_window_identities() {
        let ready = json!({
            "schema_version": 2, "scene": "04-open-panel",
            "os": "macos", "architecture": std::env::consts::ARCH,
            "capture_kind": "native-panel-request", "archive_open": false,
            "native_picker_pending": true, "rendered_frames_after_ready": 0,
            "native_shell_attached": true, "native_window_id": 12,
            "native_panel": {"class": "NSOpenPanel", "window_id": 14, "parent_window_id": 12},
        });
        assert_eq!(validate_file_panel(&ready, "04-open-panel").unwrap(), 14);
        for value in [json!(0), json!(12), json!(u64::MAX), json!(null)] {
            let mut invalid = ready.clone();
            invalid["native_panel"]["window_id"] = value;
            assert!(validate_file_panel(&invalid, "04-open-panel").is_err());
        }
        for (key, value) in [
            ("native_window_id", json!(13)),
            ("native_shell_attached", json!(false)),
        ] {
            let mut invalid = ready.clone();
            invalid[key] = value;
            assert!(validate_file_panel(&invalid, "04-open-panel").is_err());
        }
        let mut wrong_parent = ready.clone();
        wrong_parent["native_panel"]["parent_window_id"] = json!(13);
        assert!(validate_file_panel(&wrong_parent, "04-open-panel").is_err());
        let mut reconstructed = ready;
        reconstructed["pixel_dimensions"] = json!([1280, 800]);
        assert!(validate_file_panel(&reconstructed, "04-open-panel").is_err());
    }
}
