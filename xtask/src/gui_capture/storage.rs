//! Fixtures and readiness checks for split ZIP, AppleDouble and read-only views.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Read};
use std::path::Path;

use serde_json::{Value, json};

use super::{decode_hex, file_sha256};
use crate::Result;

const SPLIT_FIXTURE: &str = "tests/fixtures/split-zip-sets.hex";
const APPLE_DOUBLE_FIXTURE: &str = "tests/fixtures/bsdtar-3.5.3-macos-appledouble.hex";
const DITTO_FIXTURE: &str = "tests/fixtures/ditto-macos-appledouble-sequestered.zip.hex";
pub(super) const STORAGE_FOLDER: &str = "Storage scene fixtures";
const COMPLETE: &str = "Complete split ZIP";
const MISSING: &str = "Missing ZIP volume";
const DAMAGED: &str = "Damaged split ZIP";
const FIRST: &str = "Field.z01";
const MIDDLE: &str = "Field.z02";
const LAST: &str = "Field.zip";
const TAR: &str = "Notes from macOS.tar.gz";
const EXTRACTION_FOLDER: &str = "Extracted Notes";
const FINDER_ZIP: &str = "Notes from Finder.zip";
/// The archive of scene 162.
const NEW_NAMES: &str = "New names.zip";
/// A VPK without its second numbered file, and what of it can be extracted.
const UNREAD: &str = "Missing VPK file";
const UNREAD_FILES: [(&str, &[u8]); 2] = [
    (
        "Field kit_dir.vpk",
        include_bytes!("../../../research/game-archives/fixtures/v1_dir.vpk"),
    ),
    (
        "Field kit_000.vpk",
        include_bytes!("../../../research/game-archives/fixtures/v1_000.vpk"),
    ),
];
const UNREAD_OUTPUT: &str = "Field kit_dir-extracted";
/// An ARJ archive of three files in a folder of its own. The data of the
/// second has a wrong byte, and the archive ends in the header of the third.
const GUESSED: (&str, &str) = ("Legacy names", "Postcards.zip");
const GUESSED_OUTPUT: &str = "Postcards-extracted";
const DAMAGED_ARCHIVE: (&str, &str) = ("Damaged archive", "Field notes.arj");
const DAMAGED_ARCHIVE_SOURCE: &[u8] = include_bytes!("../../../tests/fixtures/arj/method1.arj");
const DAMAGED_ARCHIVE_BYTE: usize = 2_000;
const DAMAGED_ARCHIVE_END: usize = 3_030;
const DAMAGED_ARCHIVE_OUTPUT: &str = "Field notes-extracted";
/// A small archive that belongs to no app, in a folder of its own.
const APP_ARCHIVE: (&str, &str, &[u8]) = (
    "Archive of an app",
    "app.asar",
    include_bytes!("../../../tests/fixtures/asar/app.asar"),
);
/// An Outlook file with a damaged picture in the message `0003 Page`, and
/// the folder for its messages.
const MAIL: &str = "Field mail.pst";
const MAIL_OUTPUT: &str = "Exported mail";
/// How the bytes of the picture start in the file.
const PICTURE: [u8; 12] = [
    0x5a, 0x4b, 0x3f, 0x9b, 0x98, 0xd1, 0x8d, 0xcf, 0x45, 0x33, 0x3b, 0x7e,
];
/// The AppleDouble file the harness adds to the ditto ZIP: a copy of
/// `__MACOSX/Notes/._a.txt` for an item the archive does not hold.
const ORPHAN: &str = "__MACOSX/Notes/._lonely.txt";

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
        let finder = directory.join(FINDER_ZIP);
        fs::write(&finder, finder_zip()?)?;
        inputs.insert(FINDER_ZIP.to_owned(), file_sha256(&finder)?);
        // Do not supply notes.cab. The third scene exercises selection
        // without granting the program access to external media.
        for (name, bytes) in [
            (
                "Notebook.cfb",
                include_bytes!("../../../tests/fixtures/compound/storage-v3.cfb").as_slice(),
            ),
            (
                "Field Notes.msi",
                include_bytes!("../../../tests/fixtures/compound/embedded.msi").as_slice(),
            ),
            (
                "Separate media.msi",
                include_bytes!("../../../tests/fixtures/compound/external.msi").as_slice(),
            ),
            (
                "Gallery.dll",
                include_bytes!("../../../tests/fixtures/object-views/bitmap.bin").as_slice(),
            ),
            (
                "Paper Setup.exe",
                include_bytes!("../../../tests/fixtures/nsis/solid-lzma.bin").as_slice(),
            ),
            (
                "Journal Setup.exe",
                include_bytes!("../../../tests/fixtures/inno/solid-zip.bin").as_slice(),
            ),
            (
                "Swatches.aar",
                include_bytes!("../../../tests/fixtures/apple-archive/linked.aar").as_slice(),
            ),
            (
                "Swatches.pkg",
                include_bytes!("../../../tests/fixtures/apple-archive/example.pkg").as_slice(),
            ),
            (
                "Records.fv",
                include_bytes!("../../../tests/fixtures/firmware/nested.fv").as_slice(),
            ),
            (
                "Addresses.hex",
                include_bytes!("../../../tests/fixtures/firmware/sparse.ihex").as_slice(),
            ),
            (
                "Field disk.img",
                include_bytes!("../../../tests/fixtures/disk/gpt-4096.img").as_slice(),
            ),
            (
                "Field Notes.dmg",
                include_bytes!("../../../tests/fixtures/disk/udzo.dmg").as_slice(),
            ),
            (
                "Field Kit.dmg",
                include_bytes!("../../../tests/fixtures/disk/apfs-snapshots.dmg").as_slice(),
            ),
            (
                NEW_NAMES,
                include_bytes!("../../../tests/fixtures/extraction-names.zip").as_slice(),
            ),
            (
                "Resume.hqx",
                include_bytes!("../../../tests/fixtures/mac-files/binhex.hqx").as_slice(),
            ),
            (
                "Samples.sqfs",
                include_bytes!("../../../tests/fixtures/disk/fragment.sqfs").as_slice(),
            ),
            (
                "Guides.cramfs",
                include_bytes!("../../../tests/fixtures/disk/big.cramfs").as_slice(),
            ),
        ] {
            let path = directory.join(name);
            fs::write(&path, bytes)?;
            inputs.insert(name.into(), file_sha256(&path)?);
        }
        // A delta WIM references two files in a base WIM. Leave that base out.
        let delta = include_str!("../../../tests/fixtures/everyday-corpus.txt")
            .lines()
            .find_map(|line| line.strip_prefix("delta.wim "))
            .ok_or("missing delta WIM fixture")?;
        let packed = decode_hex(delta)?;
        let mut bytes = Vec::new();
        flate2::read::ZlibDecoder::new(packed.as_slice()).read_to_end(&mut bytes)?;
        let path = directory.join("Update.wim");
        fs::write(&path, bytes)?;
        inputs.insert("Update.wim".into(), file_sha256(&path)?);
        // Only the repository transport uses gzip. The desktop receives
        // the original volume or disk image, with its own extension.
        for (name, packed, length) in [
            (
                "Station.qcow2",
                include_bytes!("../../../tests/fixtures/disk/qcow2-v3.img.gz").as_slice(),
                589_824,
            ),
            (
                "Cards.exfat",
                include_bytes!("../../../tests/fixtures/disk/exfat.img.gz").as_slice(),
                8_388_608,
            ),
            (
                "Field notes.ntfs",
                include_bytes!("../../../tests/fixtures/disk/ntfs.img.gz").as_slice(),
                8_388_608,
            ),
            (
                "Archive.ext4",
                include_bytes!("../../../tests/fixtures/disk/ext4-1024.img.gz").as_slice(),
                8_388_608,
            ),
            (
                "Workstations.wim",
                include_bytes!("../../../tests/fixtures/wim/dism-lzx.wim.gz").as_slice(),
                14_040,
            ),
        ] {
            let path = directory.join(name);
            let mut reader = flate2::read::GzDecoder::new(packed).take(length + 1);
            let mut file = fs::File::create_new(&path)?;
            if std::io::copy(&mut reader, &mut file)? != length {
                return Err(format!("wrong size for disk fixture {name}").into());
            }
            drop(file);
            inputs.insert(name.into(), file_sha256(&path)?);
        }
        fs::create_dir(directory.join(EXTRACTION_FOLDER))?;
        fs::create_dir(directory.join(UNREAD))?;
        for (name, bytes) in UNREAD_FILES {
            let relative = format!("{UNREAD}/{name}");
            let path = directory.join(&relative);
            fs::write(&path, bytes)?;
            inputs.insert(relative, file_sha256(&path)?);
        }
        let (folder, name) = GUESSED;
        let path = directory.join(folder).join(name);
        fs::create_dir(directory.join(folder))?;
        let mut bytes = decode_hex(include_str!("../../../tests/fixtures/python-cp850.hex"))?;
        // Mark the first entry as made on DOS. With a Unix origin, a Unix
        // host restores the name bytes instead of guessing the encoding.
        let central = bytes
            .windows(4)
            .position(|w| w == b"PK\x01\x02")
            .ok_or("no central directory in the legacy ZIP")?;
        bytes[central + 5] = 0;
        fs::write(&path, bytes)?;
        inputs.insert(format!("{folder}/{name}"), file_sha256(&path)?);
        let (folder, name) = DAMAGED_ARCHIVE;
        let path = directory.join(folder).join(name);
        fs::create_dir(directory.join(folder))?;
        fs::write(&path, damaged_archive())?;
        inputs.insert(format!("{folder}/{name}"), file_sha256(&path)?);
        let (folder, name, bytes) = APP_ARCHIVE;
        let path = directory.join(folder).join(name);
        fs::create_dir(directory.join(folder))?;
        fs::write(&path, bytes)?;
        inputs.insert(format!("{folder}/{name}"), file_sha256(&path)?);
        fs::write(directory.join(MAIL), damaged_mail()?)?;
        inputs.insert(MAIL.into(), file_sha256(&directory.join(MAIL))?);
        fs::create_dir(directory.join(MAIL_OUTPUT))?;
        Ok(Self { inputs })
    }

    pub(super) fn evidence(&self) -> Value {
        json!({
            "folder": STORAGE_FOLDER,
            "split_zip_source": SPLIT_FIXTURE,
            "appledouble_source": APPLE_DOUBLE_FIXTURE,
            "finder_zip_source": DITTO_FIXTURE,
            "compound_sources": "tests/fixtures/compound",
            "read_only_sources": {"Gallery.dll":"tests/fixtures/object-views/bitmap.bin","Paper Setup.exe":"tests/fixtures/nsis/solid-lzma.bin","Journal Setup.exe":"tests/fixtures/inno/solid-zip.bin","Swatches.aar":"tests/fixtures/apple-archive/linked.aar","Swatches.pkg":"tests/fixtures/apple-archive/example.pkg","Records.fv":"tests/fixtures/firmware/nested.fv","Addresses.hex":"tests/fixtures/firmware/sparse.ihex"},
            "disk_sources": {
                "Field disk.img": "tests/fixtures/disk/gpt-4096.img",
                "Station.qcow2": "tests/fixtures/disk/qcow2-v3.img.gz",
                "Field Notes.dmg": "tests/fixtures/disk/udzo.dmg",
                "Field Kit.dmg": "tests/fixtures/disk/apfs-snapshots.dmg",
                "Resume.hqx": "tests/fixtures/mac-files/binhex.hqx",
                "Cards.exfat": "tests/fixtures/disk/exfat.img.gz",
                "Field notes.ntfs": "tests/fixtures/disk/ntfs.img.gz",
                "Archive.ext4": "tests/fixtures/disk/ext4-1024.img.gz",
                "Samples.sqfs": "tests/fixtures/disk/fragment.sqfs",
                "Guides.cramfs": "tests/fixtures/disk/big.cramfs",
            },
            "new_names_source": "tests/fixtures/extraction-names.zip",
            "missing_vpk_file_source": "research/game-archives/fixtures/v1_dir.vpk",
            "guessed_name_source": "tests/fixtures/python-cp850.hex with DOS origin for entry 1",
            "damaged_archive_source": "tests/fixtures/arj/method1.arj",
            "app_archive_source": "tests/fixtures/asar/app.asar",
            "wim_source": "tests/fixtures/wim/dism-lzx.wim.gz",
            "finder_zip_orphan": ORPHAN,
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

/// The ZIP `ditto -c -k --sequesterRsrc` wrote on macOS, as Finder's
/// Compress does, with every entry copied as it is stored and the orphan
/// added last. Nothing is decompressed or compressed again.
fn finder_zip() -> Result<Vec<u8>> {
    let source = decode_hex(include_str!(
        "../../../tests/fixtures/ditto-macos-appledouble-sequestered.zip.hex"
    ))?;
    let mut archive = zip::ZipArchive::new(Cursor::new(source))?;
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..archive.len() {
        writer.raw_copy_file(archive.by_index_raw(index)?)?;
    }
    writer.raw_copy_file_rename(
        archive.get_raw_by_raw_name(b"__MACOSX/Notes/._a.txt")?,
        ORPHAN,
    )?;
    Ok(writer.finish()?.into_inner())
}

/// The two files of the VPK's first numbered file are written, and nothing
/// stands in for the two of the missing one.
pub(super) fn verify_unread_output(directory: &Path) -> Result<Value> {
    let folder = directory.join(UNREAD);
    require_names(
        &folder,
        &[UNREAD_FILES[1].0, UNREAD_OUTPUT, UNREAD_FILES[0].0],
    )?;
    let output = folder.join(UNREAD_OUTPUT);
    require_names(&output, &["sound", "text"])?;
    let mut written = BTreeMap::new();
    for (parent, name) in [("sound", "tone.wav"), ("text", "readme.txt")] {
        require_names(&output.join(parent), &[name])?;
        let file = output.join(parent).join(name);
        if fs::metadata(&file)?.len() != 444 {
            return Err(format!("{parent}/{name} was not extracted whole").into());
        }
        written.insert(format!("{parent}/{name}"), file_sha256(&file)?);
    }
    Ok(json!(written))
}

/// Scene 191 must finish writing both files before it offers another encoding.
pub(super) fn verify_guessed_output(directory: &Path) -> Result<Value> {
    let (folder, name) = GUESSED;
    let folder = directory.join(folder);
    require_names(&folder, &[GUESSED_OUTPUT, name])?;
    let output = folder.join(GUESSED_OUTPUT);
    // macOS may return the declared name in decomposed form. Look it up
    // directly and count the entries independently.
    if fs::read_dir(&output)?.count() != 2
        || fs::read(output.join("S¢ren.txt"))? != b"Legacy filename fixture.\n"
        || fs::read(output.join("café.txt"))? != b"Declared UTF-8 filename.\n"
    {
        return Err("the guessed name or the declared UTF-8 name lost its file".into());
    }
    Ok(json!(["S¢ren.txt", "café.txt"]))
}

pub(super) fn validate_guessed_report(value: &Value) -> Result<()> {
    let report = &value["unread_report"];
    let os = value["os"].as_str().unwrap_or_default();
    let copy = super::os_case(os, "Copy Destination");
    let choose = super::os_case(os, "Choose Encoding…");
    if value["archive_open"] == true
        && value["archive_name"] == GUESSED.1
        && value["snapshot_id"].as_str().is_some_and(|id| !id.is_empty())
        && report["question"] == "Extraction complete"
        && report["kind"] == "information"
        && report["actions"] == json!([copy, choose])
        && report["default_button"] == "Done"
        && report["files_written"] == 2
        && report["unread"] == 0
        && report["detail"].as_str().is_some_and(|detail| {
            detail.contains(GUESSED_OUTPUT)
                && detail.contains("The archive does not specify the encoding for 1 filename. ArcForge used CP437 (DOS).")
        })
    {
        Ok(())
    } else {
        Err(format!("the extraction report lacks the filename choice: {value}").into())
    }
}

fn damaged_archive() -> Vec<u8> {
    let mut bytes = DAMAGED_ARCHIVE_SOURCE[..DAMAGED_ARCHIVE_END].to_vec();
    bytes[DAMAGED_ARCHIVE_BYTE] ^= 1;
    bytes
}

/// The good file of the damaged ARJ is written, and nothing is left of the
/// damaged one.
pub(super) fn verify_damaged_output(directory: &Path) -> Result<Value> {
    let (folder, name) = DAMAGED_ARCHIVE;
    let folder = directory.join(folder);
    require_names(&folder, &[DAMAGED_ARCHIVE_OUTPUT, name])?;
    let output = folder.join(DAMAGED_ARCHIVE_OUTPUT);
    require_names(&output, &["text.txt"])?;
    let file = output.join("text.txt");
    if fs::metadata(&file)?.len() != 5_631 {
        return Err("text.txt was not extracted whole".into());
    }
    Ok(json!({"text.txt": file_sha256(&file)?}))
}

/// Scene 168: the report warns, names the damaged file and says that the
/// archive ends too early.
pub(super) fn validate_damaged_report(value: &Value) -> Result<()> {
    let report = &value["unread_report"];
    let copy = super::os_case(value["os"].as_str().unwrap_or_default(), "Copy Destination");
    if value["archive_open"] == true
        && value["archive_name"] == DAMAGED_ARCHIVE.1
        && value["snapshot_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
        && report["question"] == "Some files were not extracted"
        && report["kind"] == "warning"
        && report["actions"] == json!([copy])
        && report["default_button"] == "Done"
        && report["files_written"] == 1
        && report["unread"] == 1
        && report["detail"].as_str().is_some_and(|detail| {
            detail.contains(DAMAGED_ARCHIVE_OUTPUT)
                && detail.contains("1 of 2 planned entries completed")
                && detail.contains("1 file could not be read and was left out")
                && detail.contains("“noise.bin” is damaged and was left out: ")
                && detail.contains("The archive is damaged: ")
        })
        && value["workspace_status"]
            .as_str()
            .is_some_and(|status| status.contains("1 file could not be read"))
    {
        Ok(())
    } else {
        Err(format!("the report does not say what is damaged: {value}").into())
    }
}

/// Scene 163: the report warns, counts the files without data and names
/// the numbered file that is missing.
pub(super) fn validate_unread_report(value: &Value) -> Result<()> {
    let report = &value["unread_report"];
    let copy = super::os_case(value["os"].as_str().unwrap_or_default(), "Copy Destination");
    if value["archive_open"] == true
        && value["archive_name"] == UNREAD_FILES[0].0
        && value["snapshot_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
        && report["question"] == "Some files were not extracted"
        && report["kind"] == "warning"
        && report["actions"] == json!([copy])
        && report["default_button"] == "Done"
        && report["files_written"] == 2
        && report["unread"] == 2
        && report["detail"].as_str().is_some_and(|detail| {
            detail.contains(UNREAD_OUTPUT)
                && detail.contains("2 of 4 planned entries completed")
                && detail.contains("2 files could not be read and were left out")
                && detail.contains("“Field kit_001.vpk”, which is missing")
        })
        && value["workspace_status"]
            .as_str()
            .is_some_and(|status| status.ends_with("2 files could not be read"))
    {
        Ok(())
    } else {
        Err(format!("the report does not say which files are missing: {value}").into())
    }
}

/// The archive of an app has the bytes it was opened with, and no stage or
/// copy is beside it. Returns its SHA-256.
pub(super) fn verify_app_archive(directory: &Path) -> Result<String> {
    let (folder, name, bytes) = APP_ARCHIVE;
    let folder = directory.join(folder);
    require_names(&folder, &[name])?;
    let path = folder.join(name);
    if fs::read(&path)? != bytes {
        return Err(format!("{name} was saved without an answer or after Cancel").into());
    }
    file_sha256(&path)
}

/// Scene 164: the alert has the text of #1039, and Return chooses Cancel.
pub(super) fn validate_change_alert(value: &Value) -> Result<()> {
    let alert = &value["change_alert"];
    let save_as = super::os_case(value["os"].as_str().unwrap_or_default(), "Save As…");
    if value["archive_open"] == true
        && value["archive_name"] == APP_ARCHIVE.1
        && value["snapshot_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
        && alert["staged_deletion"] == "main.js"
        && alert["question"] == "The app might not open after this change"
        && alert["detail"]
            == "“app.asar” belongs to an app. The app or the system can compare it with a stored checksum or signature, and ArcForge cannot update those. Keep a copy of the original file, so that you can put it back."
        && alert["kind"] == "warning"
        && alert["actions"] == json!(["Save", save_as])
        && alert["default_button"] == "Cancel"
    {
        Ok(())
    } else {
        Err(format!("the save did not ask about the archive of an app: {value}").into())
    }
}

/// The synthetic Outlook file with one byte of an attachment inverted.
fn damaged_mail() -> Result<Vec<u8>> {
    let mut bytes = include_bytes!("../../../tests/fixtures/outlook/export.pst").to_vec();
    let mut places = (0..bytes.len()).filter(|&at| bytes[at..].starts_with(&PICTURE));
    let (Some(place), None) = (places.next(), places.next()) else {
        return Err("the Outlook fixture does not have the picture once".into());
    };
    bytes[place] = !bytes[place];
    Ok(bytes)
}

/// What scene 165 wrote: every message, and only the damaged one says that
/// it lacks something.
pub(super) fn verify_messages(directory: &Path) -> Result<Value> {
    let inbox = directory.join(MAIL_OUTPUT).join("Inbox");
    require_names(&directory.join(MAIL_OUTPUT), &["Inbox"])?;
    let mut files = Vec::new();
    for folder in [inbox.clone(), inbox.join("Secured")] {
        for entry in fs::read_dir(&folder)? {
            let entry = entry?;
            if entry.file_type()?.is_file() {
                files.push(entry.path());
            }
        }
    }
    files.sort();
    let mut written = BTreeMap::new();
    let mut lacking = 0;
    for file in files {
        let text = fs::read(&file)?;
        let has = |part: &str| {
            text.windows(part.len())
                .any(|bytes| bytes == part.as_bytes())
        };
        if !has("X-ArcForge-Note: Rebuilt from an Outlook file.") {
            return Err(format!("{} does not say that it was rebuilt", file.display()).into());
        }
        let missing = has("Not in this file.txt");
        if missing != file.ends_with("0003 Page.eml") {
            return Err(format!("{} names the wrong damage", file.display()).into());
        }
        lacking += usize::from(missing);
        let name = file
            .strip_prefix(&inbox)?
            .to_string_lossy()
            .replace('\\', "/");
        written.insert(name, file_sha256(&file)?);
    }
    if written.len() != 10 || lacking != 1 {
        return Err(format!("not all messages were exported: {written:?}").into());
    }
    Ok(json!(written))
}

/// Scene 165: the alert warns, and names the message and the picture.
pub(super) fn validate_message_export(value: &Value) -> Result<()> {
    let report = &value["message_export"];
    if value["archive_open"] == true
        && value["archive_name"] == MAIL
        && value["snapshot_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
        && report["question"]
            == "10 of 10 messages were exported, without what ArcForge could not read."
        && report["kind"] == "warning"
        && report["actions"] == json!([])
        && report["default_button"] == "OK"
        && report["files_written"] == 10
        && report["detail"].as_str().is_some_and(|detail| {
            detail.contains("The Outlook file is damaged.")
                && detail.contains("Inbox/0003 Page.eml: image2.png: ")
                && detail.contains("wrong checksum")
        })
        && value["workspace_status"].as_str().is_some_and(|status| {
            status.starts_with("Exported 10 messages")
                && status.ends_with("Activity lists what could not be read")
        })
    {
        Ok(())
    } else {
        Err(format!("the alert does not say what the messages lack: {value}").into())
    }
}

pub(super) fn require_names(directory: &Path, names: &[&str]) -> Result<()> {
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

/// A size as Info's size rows give it: `64 KiB (65,536 bytes)`, or
/// `910 bytes` below one KiB.
fn info_size(text: &str) -> bool {
    let digits =
        |text: &str| !text.is_empty() && text.chars().all(|c| c.is_ascii_digit() || c == ',');
    match text.split_once(" (") {
        Some((short, bytes)) => {
            short.split_once(' ').is_some_and(|(value, unit)| {
                !value.is_empty()
                    && value.chars().all(|c| c.is_ascii_digit() || c == '.')
                    && ["KiB", "MiB", "GiB"].contains(&unit)
            }) && bytes.strip_suffix(" bytes)").is_some_and(digits)
        }
        None => text.strip_suffix(" bytes").is_some_and(digits),
    }
}

pub(super) fn validate_compound(value: &Value, scene: &str) -> Result<()> {
    let guide = "Files/Field Notes/Docs/Guide.txt";
    let (archive, format, path, preview, missing) = match scene {
        "132-compound-stream" => (
            "Notebook.cfb",
            "ole-cfb",
            "First/plain",
            Some("first\n"),
            None,
        ),
        "133-installer-file" => (
            "Field Notes.msi",
            "msi",
            guide,
            Some("The second file.\n"),
            None,
        ),
        "134-installer-media" => ("Separate media.msi", "msi", guide, None, Some("notes.cab")),
        "135-resource-bitmap" => (
            "Gallery.dll",
            "pe",
            "Converted/BITMAP/103/1033.bmp",
            None,
            None,
        ),
        "136-nsis-file" => (
            "Paper Setup.exe",
            "nsis",
            "Read me.txt",
            Some("These are original test files.\n"),
            None,
        ),
        "137-inno-file" => (
            "Journal Setup.exe",
            "inno",
            "Notes.txt",
            Some("Original test material.\n"),
            None,
        ),
        "138-apple-archive-file" => (
            "Swatches.aar",
            "aar",
            "Documents/Notes.txt",
            Some("Blue color\n"),
            None,
        ),
        "139-apple-package-file" => (
            "Swatches.pkg",
            "pkg",
            "Example/Documents/Notes.txt",
            Some("Blue color\n"),
            None,
        ),
        "140-uefi-section" => (
            "Records.fv",
            "uefi",
            "Files/001/Sections/001/Decoded/001/Data.bin",
            Some("One record.\n"),
            None,
        ),
        "141-hex-address-range" => (
            "Addresses.hex",
            "ihex",
            "Data/0xFFFFFE00.bin",
            Some("offset two\n"),
            None,
        ),
        "142-gpt-partition" => (
            "Field disk.img",
            "gpt",
            "Partition 2 - Files.img",
            None,
            None,
        ),
        "143-qcow-inside" => (
            "Station.qcow2",
            "fat",
            "Documents/Field notes.txt",
            Some("Blue notes.\n"),
            None,
        ),
        "144-dmg-inside" => (
            "Field Notes.dmg",
            "fat",
            "Documents/Field notes.txt",
            Some("Blue notes.\n"),
            None,
        ),
        "145-exfat-file" => (
            "Cards.exfat",
            "exfat",
            "Cards/Card.txt",
            Some("A blue card.\n"),
            None,
        ),
        "146-ntfs-file" => (
            "Field notes.ntfs",
            "ntfs",
            "Field notes.txt",
            Some("Blue notes.\n"),
            None,
        ),
        "147-ext4-file" => (
            "Archive.ext4",
            "ext4",
            "Cards/Field notes.txt",
            Some("Blue notes.\n"),
            None,
        ),
        "148-squash-file" => (
            "Samples.sqfs",
            "squashfs",
            "Notes/Blue.txt",
            Some("Blue notes.\n"),
            None,
        ),
        "149-cram-file" => (
            "Guides.cramfs",
            "cramfs",
            "Guide.txt",
            Some("Read the field notes.\n"),
            None,
        ),
        "150-wim-image" => (
            "Workstations.wim",
            "wim",
            "Image 2 - Drafts/Draft.txt",
            None,
            None,
        ),
        "160-apfs-snapshots" => (
            "Field Kit.dmg",
            "apfs-snapshots",
            "com.apple.TimeMachine.2026-12-23-160933.local.img",
            None,
            None,
        ),
        "161-mac-binhex" => ("Resume.hqx", "binhex", "R\u{e9}sum\u{e9} 1.txt", None, None),
        _ => return Err(format!("unknown compound scene {scene}").into()),
    };
    let tab = u8::from(matches!(
        scene,
        "142-gpt-partition" | "150-wim-image" | "160-apfs-snapshots" | "161-mac-binhex"
    ));
    let parents = match scene {
        "143-qcow-inside" => json!([["qcow2", "Logical disk.img"], ["mbr", "Partition 1.img"]]),
        "144-dmg-inside" => json!([["dmg", "Logical disk.img"], ["mbr", "Partition 1.img"]]),
        "160-apfs-snapshots" => json!([["dmg", "Logical disk.img"]]),
        _ => json!([]),
    };
    // Each disk scene selects a complete, known text file except for the
    // GPT scene, which selects the partition itself on the Info tab. The WIM
    // scene shows its images there, the APFS scene a snapshot, and the BinHex
    // scene the file in the envelope.
    let size_matches = match format {
        "gpt" => value["selected_size"] == 32_768,
        "wim" => value["selected_size"] == 1_560,
        "apfs-snapshots" => value["selected_size"] == 16_777_216,
        "binhex" => value["selected_size"] == 406,
        "fat" | "exfat" | "ntfs" | "ext4" | "squashfs" | "cramfs" => {
            preview.is_some_and(|text| value["selected_size"] == text.len())
        }
        _ => true,
    };
    if size_matches
        && value["enclosing_entries"] == parents
        && value["archive_open"] == true
        && value["archive_name"] == archive
        && value["snapshot_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
        && value["selected_entry_name"] == path
        && value["selection_count"] == 1
        && value["native_picker_pending"] == false
        && value["document_dirty"] == false
        && value["compound"]
            == json!({"format":format,"inspector_tab":tab,"preview":preview,"missing":missing})
        && (scene != "135-resource-bitmap" || value["preview_image_size"] == json!([16, 16]))
    {
        Ok(())
    } else {
        Err(format!("{scene} did not show the expected file, preview and media state").into())
    }
}

/// The names that the folder of scene 162 cannot use on `os`, each with the
/// name that the extraction gives.
fn new_names(os: &str) -> Vec<[&'static str; 2]> {
    let mut names = vec![["Field guide/Map.txt", "Map (1).txt"]];
    if os == "windows" {
        names.push(["Field guide/What's new?.txt", "What's new_.txt"]);
    }
    if os != "linux" {
        names.push(["photos", "Photos"]);
        names.push(["Readme.txt", "Readme (1).txt"]);
    }
    names
}

/// Scene 162: Activity shows the extraction, and its report has each changed
/// name with the original.
pub(super) fn validate_new_names(value: &Value, os: &str) -> Result<()> {
    let expected = new_names(os);
    let count = match expected.len() {
        1 => "1 new name".to_owned(),
        count => format!("{count} new names"),
    };
    let view = &value["new_names"];
    let report: Vec<&str> = view["report"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let mut listed: Vec<&str> = report
        .iter()
        .filter_map(|line| line.strip_prefix("New name: "))
        .collect();
    let mut lines: Vec<String> = expected
        .iter()
        .map(|[path, name]| format!("{path} → {name}"))
        .collect();
    listed.sort_unstable();
    lines.sort_unstable();
    let native = os == "linux"
        || value["form_window_id"]
            .as_u64()
            .is_some_and(|id| id != 0 && Some(id) != value["native_window_id"].as_u64());
    if native
        && value["archive_open"] == true
        && value["archive_name"] == NEW_NAMES
        && value["snapshot_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
        && view["window_title"] == "Activity"
        && view["row"][0] == "Extract"
        && view["row"][1] == NEW_NAMES
        && view["row"][2]
            .as_str()
            .is_some_and(|result| result.split(" · ").any(|part| part == count))
        && listed == lines
    {
        Ok(())
    } else {
        Err(format!("Activity does not list the names that changed: {view}").into())
    }
}

/// Scene 162: every file of the archive is in the new folder, under the name
/// that the report has. The folder is removed then: GitHub refuses an artifact
/// with a `?` in a name, as macOS and Linux keep it.
pub(super) fn verify_new_names(directory: &Path, observed: &Value) -> Result<Value> {
    let folder = observed["new_names"]["folder"]
        .as_str()
        .filter(|name| !name.is_empty() && !name.contains(['/', '\\']))
        .ok_or("the extraction of new names has no folder")?;
    let output = directory.join(folder);
    let os = observed["os"].as_str().unwrap_or_default();
    let [marked, readme, photos] = match os {
        "windows" => ["What's new_.txt", "Readme (1).txt", "Photos"],
        "macos" => ["What's new?.txt", "Readme (1).txt", "Photos"],
        _ => ["What's new?.txt", "Readme.txt", "photos"],
    };
    let mut top = vec!["Field guide", "Photos", "README.txt", readme];
    if photos != "Photos" {
        top.push(photos);
    }
    top.sort_unstable();
    require_names(&output, &top)?;
    require_names(
        &output.join("Field guide"),
        &["Map (1).txt", "Map.txt", marked],
    )?;
    let mut written = BTreeMap::new();
    for (parent, name, text) in [
        ("Field guide", "Map.txt", "The old map.\n"),
        ("Field guide", "Map (1).txt", "The new map.\n"),
        ("Field guide", marked, "Two maps.\n"),
        ("Photos", "One.txt", "One\n"),
        (photos, "Two.txt", "Two\n"),
        ("", "README.txt", "Read me.\n"),
        ("", readme, "Read me too.\n"),
    ] {
        let file = output.join(parent).join(name);
        if fs::read(&file)? != text.as_bytes() {
            return Err(format!("{parent}/{name} has the content of another file").into());
        }
        written.insert(format!("{parent}/{name}"), file_sha256(&file)?);
    }
    fs::remove_dir_all(&output)?;
    Ok(json!(written))
}

/// Scene 95: the compact Info card lists the volumes and their exact sizes,
/// then names the reason saving is unavailable once.
pub(super) fn validate_split_zip_info(value: &Value) -> Result<()> {
    let width = &value["pane_widths_points"][2];
    if !width
        .as_f64()
        .is_some_and(|width| (299.0..=301.0).contains(&width))
    {
        return Err(
            format!("split ZIP capture requires a 300-point Inspector, measured {width}").into(),
        );
    }
    let state = &value["split_zip"];
    let rows = state["rows"].as_array();
    let row = |label: &str| rows?.iter().find(|row| row[0] == label)?[1].as_str();
    let reasons = state["unavailable_reasons"].as_array();
    if value["snapshot_id"]
        .as_str()
        .is_some_and(|id| !id.is_empty())
        && state["format"] == "zip"
        && state["entries"] == 28
        && state["inspector_tab"] == 1
        && row("Opened from") == Some("volume 1 (Field.z01)")
        && row("Size of all volumes").is_some_and(info_size)
        && row("Volume files").is_some_and(|text| {
            let lines: Vec<&str> = text.split('\n').collect();
            lines.len() == 3
                && ["Field.z01", "Field.z02", "Field.zip"]
                    .iter()
                    .enumerate()
                    .all(|(index, name)| {
                        lines[index]
                            .strip_prefix(&format!("{}. {name}, ", index + 1))
                            .is_some_and(info_size)
                    })
        })
        && reasons.is_some_and(|reasons| {
            reasons
                .iter()
                .filter(|reason| {
                    reason
                        .as_str()
                        .is_some_and(|text| text.contains("split into 3 volumes"))
                })
                .count()
                == 1
        })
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
    let default_choice = if value["os"] == "macos" {
        "Apply to Files"
    } else {
        "Leave Out"
    };
    let active_choice = format!(
        "macOS metadata in ._ files: {}.",
        super::case_of(value, default_choice)
    );
    if review["question"] == "Review Extraction Metadata"
        && review["actions"]
            .get(0)
            .is_some_and(|action| action == "Extract with Metadata")
        && review["detail"].as_str().is_some_and(|detail| {
            detail.contains(EXTRACTION_FOLDER)
                && detail.contains(apple_double_summary(value))
                && detail.contains(&active_choice)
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
    let copy_label = if value["os"] == "windows" {
        "Copy destination"
    } else {
        "Copy Destination"
    };
    if report["question"] == "Extraction complete"
        && report["actions"] == json!([copy_label])
        && report["default_button"] == "Done"
        && report["detail"].as_str().is_some_and(|detail| {
            let Some(summary) = report["summary"].as_str() else {
                return false;
            };
            detail.contains(EXTRACTION_FOLDER) && detail.contains(summary)
        })
        && report["files_written"] == 3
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

/// Scenes 101 to 104: the item and its macOS Metadata section, the item at
/// the inspector's narrowest width in the dark appearance, its AppleDouble
/// file, and one that describes nothing (#554). Each heading and summary
/// must be in view; the metadata is the ditto fixture's.
pub(super) fn validate_metadata_view(value: &Value, scene: &str) -> Result<()> {
    const A: [&str; 2] = ["com.apple.provenance", "com.example.note"];
    const D: [&str; 3] = [
        "com.apple.metadata:_kMDItemUserTags",
        "com.apple.metadata:kMDItemWhereFroms",
        "com.apple.provenance",
    ];
    let section = super::case_of(value, "macOS Metadata");
    let (entry, member, kind, heading, target, attributes, summary) = match scene {
        "101-macos-metadata-item" => (
            "Notes/a.txt",
            "__MACOSX/Notes/._a.txt",
            "Plain text",
            section.as_str(),
            "entry",
            &A[..],
            "Finder info · 2 attributes",
        ),
        "102-macos-metadata-narrow-dark" => (
            "Notes/Sub/d.txt",
            "__MACOSX/Notes/Sub/._d.txt",
            "Plain text",
            section.as_str(),
            "entry",
            &D[..],
            "3 attributes",
        ),
        "103-appledouble-file" => (
            "__MACOSX/Notes/._a.txt",
            "__MACOSX/Notes/._a.txt",
            "AppleDouble file",
            "Metadata for “a.txt”",
            "entry",
            &A[..],
            "Finder info · 2 attributes",
        ),
        "104-appledouble-orphan" => (
            ORPHAN,
            ORPHAN,
            "AppleDouble file",
            "Metadata for “lonely.txt”",
            "missing",
            &A[..],
            "Finder info · 2 attributes",
        ),
        _ => return Err(format!("{scene} is not a macOS metadata scene").into()),
    };
    let view = &value["macos_metadata_view"];
    let orphan = target == "missing";
    let narrow = scene == "102-macos-metadata-narrow-dark";
    let width = view["inspector_width"].as_u64().unwrap_or_default();
    if value["archive_open"] == true
        && value["archive_name"] == FINDER_ZIP
        && value["snapshot_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
        && value["selected_entry_name"] == entry
        && value["selection_count"] == 1
        && value["document_dirty"] == false
        && view["kind"] == kind
        && view["member"] == member
        && view["target"] == target
        && view["content"] == "metadata"
        && view["attributes"] == json!(attributes)
        && view["heading"] == heading
        && view["heading_in_view"] == true
        && view["summary"] == summary
        && view["summary_in_view"] == true
        && view["no_matching_item_in_view"] == if orphan { json!(true) } else { Value::Null }
        && view["inspector_tab"] == 0
        // The inspector's narrowest width is 280 points.
        && (width > 0 && (!narrow || width <= 281))
    {
        Ok(())
    } else {
        Err(format!("{scene} does not show the expected macOS metadata: {value}").into())
    }
}

fn apple_double_summary(value: &Value) -> &'static str {
    if value["os"] == "macos" {
        "4 applied as macOS metadata · 1 left out (the folder it describes existed before and keeps its own metadata)"
    } else {
        "5 left out (Leave Out is chosen for macOS metadata)"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apple_double_capture_requires_the_platform_default_and_all_outputs() {
        for (os, choice, outcomes) in [
            (
                "macos",
                "Apply to Files",
                "4 applied as macOS metadata · 1 left out (the folder it describes existed before and keeps its own metadata)",
            ),
            (
                "windows",
                "Leave out",
                "5 left out (Leave Out is chosen for macOS metadata)",
            ),
            (
                "linux",
                "Leave Out",
                "5 left out (Leave Out is chosen for macOS metadata)",
            ),
        ] {
            let mut ready = json!({"os": os});
            let summary = format!("AppleDouble members (._ files): {outcomes}");
            ready["appledouble_review"] = json!({
                "question": "Review Extraction Metadata",
                "actions": ["Extract with Metadata"],
                "detail": format!("Destination\n{EXTRACTION_FOLDER}\n\n{summary}\nmacOS metadata in ._ files: {choice}."),
            });
            ready["appledouble_report"] = json!({
                "files_written": 3,
                "modification_times_restored": 4,
                "permissions_restored": if os == "windows" { 0 } else { 4 },
                "members": 5,
                "question": "Extraction complete",
                "actions": [if os == "windows" { "Copy destination" } else { "Copy Destination" }],
                "default_button": "Done",
                "detail": format!("{EXTRACTION_FOLDER}\n{summary}"),
                "summary": summary,
            });
            validate_apple_double_review(&ready).unwrap();
            validate_apple_double_report(&ready).unwrap();
            let mut other_choice = ready.clone();
            other_choice["appledouble_review"]["detail"] = json!(format!(
                "Destination\n{EXTRACTION_FOLDER}\n\n{summary}\nmacOS metadata in ._ files: Keep as ._ Files."
            ));
            assert!(validate_apple_double_review(&other_choice).is_err());
            let mut fewer = ready.clone();
            fewer["appledouble_report"]["members"] = json!(4);
            assert!(validate_apple_double_report(&fewer).is_err());
            ready["appledouble_report"]["modification_times_restored"] = json!(0);
            assert!(validate_apple_double_report(&ready).is_err());
        }
    }

    #[test]
    fn finder_zip_copies_every_ditto_entry_and_adds_the_orphan_last() {
        let bytes = finder_zip().unwrap();
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let names: Vec<String> = (0..archive.len())
            .map(|index| {
                archive
                    .by_index_raw(index)
                    .unwrap()
                    .name()
                    .unwrap()
                    .into_owned()
            })
            .collect();
        assert_eq!(names.len(), 14);
        assert_eq!(names.last().map(String::as_str), Some(ORPHAN));
        assert!(names.iter().any(|name| name == "__MACOSX/Notes/._a.txt"));
        let raw = |archive: &mut zip::ZipArchive<Cursor<Vec<u8>>>, name: &str| {
            let mut file = archive.get_raw_by_raw_name(name.as_bytes()).unwrap();
            let crc = file.crc32();
            let mut stored = Vec::new();
            file.read_to_end(&mut stored).unwrap();
            (crc, stored)
        };
        assert_eq!(
            raw(&mut archive, ORPHAN),
            raw(&mut archive, "__MACOSX/Notes/._a.txt")
        );
    }

    #[test]
    fn metadata_scenes_require_the_section_in_view_and_the_fixture_values() {
        let ready = |scene: &str, os: &str| {
            let (entry, member, kind, heading, target, attributes, summary) = match scene {
                "101-macos-metadata-item" => (
                    "Notes/a.txt",
                    "__MACOSX/Notes/._a.txt",
                    "Plain text",
                    if os == "windows" {
                        "macOS metadata"
                    } else {
                        "macOS Metadata"
                    },
                    "entry",
                    json!(["com.apple.provenance", "com.example.note"]),
                    "Finder info · 2 attributes",
                ),
                "102-macos-metadata-narrow-dark" => (
                    "Notes/Sub/d.txt",
                    "__MACOSX/Notes/Sub/._d.txt",
                    "Plain text",
                    if os == "windows" {
                        "macOS metadata"
                    } else {
                        "macOS Metadata"
                    },
                    "entry",
                    json!([
                        "com.apple.metadata:_kMDItemUserTags",
                        "com.apple.metadata:kMDItemWhereFroms",
                        "com.apple.provenance"
                    ]),
                    "3 attributes",
                ),
                "103-appledouble-file" => (
                    "__MACOSX/Notes/._a.txt",
                    "__MACOSX/Notes/._a.txt",
                    "AppleDouble file",
                    "Metadata for “a.txt”",
                    "entry",
                    json!(["com.apple.provenance", "com.example.note"]),
                    "Finder info · 2 attributes",
                ),
                _ => (
                    ORPHAN,
                    ORPHAN,
                    "AppleDouble file",
                    "Metadata for “lonely.txt”",
                    "missing",
                    json!(["com.apple.provenance", "com.example.note"]),
                    "Finder info · 2 attributes",
                ),
            };
            json!({
                "os": os,
                "archive_open": true,
                "archive_name": FINDER_ZIP,
                "snapshot_id": "finder",
                "selected_entry_name": entry,
                "selection_count": 1,
                "document_dirty": false,
                "macos_metadata_view": {
                    "kind": kind,
                    "member": member,
                    "target": target,
                    "content": "metadata",
                    "attributes": attributes,
                    "heading": heading,
                    "heading_in_view": true,
                    "summary": summary,
                    "summary_in_view": true,
                    "no_matching_item_in_view": if target == "missing" { json!(true) } else { Value::Null },
                    "inspector_tab": 0,
                    "inspector_width": if scene.contains("narrow") { 280 } else { 422 },
                },
            })
        };
        for os in ["macos", "windows", "linux"] {
            for scene in [
                "101-macos-metadata-item",
                "102-macos-metadata-narrow-dark",
                "103-appledouble-file",
                "104-appledouble-orphan",
            ] {
                let value = ready(scene, os);
                validate_metadata_view(&value, scene).unwrap();
                for (field, wrong) in [
                    ("heading_in_view", json!(false)),
                    ("summary_in_view", json!(false)),
                    ("target", json!("ambiguous")),
                    ("attributes", json!(["com.example.note"])),
                    ("kind", json!("Plain text file")),
                ] {
                    let mut changed = value.clone();
                    changed["macos_metadata_view"][field] = wrong;
                    assert!(
                        validate_metadata_view(&changed, scene).is_err(),
                        "{scene} {field}"
                    );
                }
            }
        }
        let mut wide = ready("102-macos-metadata-narrow-dark", "macos");
        wide["macos_metadata_view"]["inspector_width"] = json!(422);
        assert!(validate_metadata_view(&wide, "102-macos-metadata-narrow-dark").is_err());
        let mut orphan = ready("104-appledouble-orphan", "linux");
        orphan["macos_metadata_view"]["no_matching_item_in_view"] = Value::Null;
        assert!(validate_metadata_view(&orphan, "104-appledouble-orphan").is_err());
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
    fn split_zip_info_requires_one_line_and_one_size_form_per_file_and_one_reason() {
        let reason = "This ZIP archive is split into 3 volumes. ArcForge reads a split archive but does not change it; extract its files to work with them.";
        let ready = |files: &str, reasons: Value| {
            json!({
                "snapshot_id": "set",
                "pane_widths_points": [180.0, 480.0, 300.0],
                "split_zip": {
                    "format": "zip",
                    "entries": 28,
                    "inspector_tab": 1,
                    "rows": [
                        ["Volume files", files],
                        ["Size of all volumes", "129 KiB (132,094 bytes)"],
                        ["Opened from", "volume 1 (Field.z01)"],
                    ],
                    "unavailable_reasons": reasons,
                },
            })
        };
        let lines = "1. Field.z01, 64 KiB (65,536 bytes)\n2. Field.z02, 64.0 KiB (65,512 bytes)\n3. Field.zip, 910 bytes";
        assert!(validate_split_zip_info(&ready(lines, json!([reason]))).is_ok());
        let mut wide = ready(lines, json!([reason]));
        wide["pane_widths_points"][2] = json!(422.40625);
        assert!(validate_split_zip_info(&wide).is_err());
        let mut without_measurement = ready(lines, json!([reason]));
        without_measurement
            .as_object_mut()
            .unwrap()
            .remove("pane_widths_points");
        assert!(validate_split_zip_info(&without_measurement).is_err());
        // The sizes in two forms, as the first build listed them.
        let mixed = "1. Field.z01 (64 KiB)\n2. Field.z02 (65512 bytes)\n3. Field.zip (910 bytes)";
        assert!(validate_split_zip_info(&ready(mixed, json!([reason]))).is_err());
        // All the files on one line.
        let joined = lines.replace('\n', "; ");
        assert!(validate_split_zip_info(&ready(&joined, json!([reason]))).is_err());
        assert!(validate_split_zip_info(&ready(lines, json!([reason, reason]))).is_err());
        assert!(validate_split_zip_info(&ready(lines, json!([]))).is_err());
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

    /// The alert must have its text and Cancel for Return, and a save that
    /// happened all the same must be seen.
    #[test]
    fn the_change_alert_must_leave_the_archive_as_it_was() {
        let good = json!({
            "os": "windows",
            "archive_open": true,
            "archive_name": "app.asar",
            "snapshot_id": "asar",
            "change_alert": {
                "staged_deletion": "main.js",
                "question": "The app might not open after this change",
                "detail": "“app.asar” belongs to an app. The app or the system can compare it with a stored checksum or signature, and ArcForge cannot update those. Keep a copy of the original file, so that you can put it back.",
                "kind": "warning",
                "actions": ["Save", "Save as…"],
                "default_button": "Cancel",
            },
        });
        validate_change_alert(&good).unwrap();
        for (key, value) in [
            ("question", json!("Save these archive changes?")),
            ("detail", json!("“app.asar” belongs to an app.")),
            ("kind", json!("question")),
            ("actions", json!(["Save"])),
            ("default_button", json!("Save")),
        ] {
            let mut wrong = good.clone();
            wrong["change_alert"][key] = value;
            assert!(validate_change_alert(&wrong).is_err(), "{key}");
        }

        let directory =
            std::env::temp_dir().join(format!("arcforge-change-alert-{}", std::process::id()));
        let (folder, name, bytes) = APP_ARCHIVE;
        let folder = directory.join(folder);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(name), bytes).unwrap();
        verify_app_archive(&directory).unwrap();
        fs::write(folder.join(".arcforge-save-1"), bytes).unwrap();
        assert!(verify_app_archive(&directory).is_err());
        fs::remove_file(folder.join(".arcforge-save-1")).unwrap();
        fs::write(folder.join(name), &bytes[1..]).unwrap();
        assert!(verify_app_archive(&directory).is_err());
        fs::remove_dir_all(directory).unwrap();
    }

    /// The alert must warn and name the message and the picture, and the
    /// file must say it too.
    #[test]
    fn the_message_report_must_name_the_damaged_picture() {
        let good = json!({
            "os": "windows",
            "archive_open": true,
            "archive_name": "Field mail.pst",
            "snapshot_id": "pst",
            "workspace_status": "Exported 10 messages · 30 KB · Rebuilt from the Outlook file, not as received · Activity lists what could not be read",
            "message_export": {
                "question": "10 of 10 messages were exported, without what ArcForge could not read.",
                "kind": "warning",
                "actions": [],
                "default_button": "OK",
                "files_written": 10,
                "detail": "The Outlook file is damaged. Not in the new files:\nInbox/0003 Page.eml: image2.png: This part of the store is damaged: the block 0x88 has a wrong checksum.",
            },
        });
        validate_message_export(&good).unwrap();
        for (key, value) in [
            ("question", json!("The message was exported.")),
            ("kind", json!("information")),
            ("files_written", json!(9)),
            ("detail", json!("The Outlook file is damaged.")),
        ] {
            let mut wrong = good.clone();
            wrong["message_export"][key] = value;
            assert!(validate_message_export(&wrong).is_err(), "{key}");
        }

        let whole = include_bytes!("../../../tests/fixtures/outlook/export.pst");
        let damaged = damaged_mail().unwrap();
        let changed = whole.iter().zip(&damaged).filter(|(old, new)| old != new);
        assert_eq!(changed.count(), 1);

        let directory =
            std::env::temp_dir().join(format!("arcforge-message-report-{}", std::process::id()));
        let inbox = directory.join(MAIL_OUTPUT).join("Inbox");
        fs::create_dir_all(inbox.join("Secured")).unwrap();
        let note = "X-ArcForge-Note: Rebuilt from an Outlook file.\r\n";
        for name in ["1", "2", "0003 Page", "4", "5", "6"] {
            fs::write(inbox.join(format!("{name}.eml")), note).unwrap();
        }
        for name in ["1", "2", "3", "4"] {
            fs::write(inbox.join("Secured").join(format!("{name}.eml")), note).unwrap();
        }
        assert!(verify_messages(&directory).is_err());
        let page = inbox.join("0003 Page.eml");
        fs::write(&page, format!("{note} filename=\"Not in this file.txt\"")).unwrap();
        let written = verify_messages(&directory).unwrap();
        assert_eq!(written.as_object().unwrap().len(), 10);
        fs::remove_file(inbox.join("6.eml")).unwrap();
        assert!(verify_messages(&directory).is_err());
        fs::remove_dir_all(directory).unwrap();
    }

    /// Activity must list each name that this system changes, and the files
    /// must be there under those names.
    #[test]
    fn activity_must_list_the_names_that_changed() {
        for (os, count) in [("linux", 1), ("macos", 3), ("windows", 4)] {
            let names = new_names(os);
            assert_eq!(names.len(), count);
            let plural = if count == 1 { "" } else { "s" };
            let mut report: Vec<String> = names
                .iter()
                .map(|[path, name]| format!("New name: {path} → {name}"))
                .collect();
            report.insert(0, "7 of 7 planned entries completed".into());
            let good = json!({
                "archive_open": true,
                "archive_name": NEW_NAMES,
                "snapshot_id": "names",
                "native_window_id": 7,
                "form_window_id": 9,
                "new_names": {
                    "window_title": "Activity",
                    "row": ["Extract", NEW_NAMES, format!("Extracted 7 files · {count} new name{plural}")],
                    "report": report,
                    "folder": "New names",
                },
            });
            validate_new_names(&good, os).unwrap();
            for (key, value) in [
                ("window_title", json!("Settings")),
                ("row", json!(["Extract", NEW_NAMES, "Extracted 7 files"])),
                ("report", json!(["7 of 7 planned entries completed"])),
            ] {
                let mut wrong = good.clone();
                wrong["new_names"][key] = value;
                assert!(validate_new_names(&wrong, os).is_err(), "{os}: {key}");
            }
            let mut wrong = good.clone();
            wrong["form_window_id"] = Value::Null;
            assert_eq!(validate_new_names(&wrong, os).is_ok(), os == "linux");
        }

        // The names of macOS and Windows would be one folder on some disks,
        // and those of Linux are two. The test writes what every disk holds.
        let directory =
            std::env::temp_dir().join(format!("arcforge-new-names-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        let output = directory.join("New names");
        for (path, text) in [
            ("Field guide/Map.txt", "The old map.\n"),
            ("Field guide/Map (1).txt", "The new map.\n"),
            ("Field guide/What's new_.txt", "Two maps.\n"),
            ("Photos/One.txt", "One\n"),
            ("Photos/Two.txt", "Two\n"),
            ("README.txt", "Read me.\n"),
            ("Readme (1).txt", "Read me too.\n"),
        ] {
            let file = output.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        let observed = json!({"os": "windows", "new_names": {"folder": "New names"}});
        let map = output.join("Field guide/Map.txt");
        fs::write(&map, "The new map.\n").unwrap();
        assert!(verify_new_names(&directory, &observed).is_err());
        fs::write(&map, "The old map.\n").unwrap();
        let more = output.join("Field guide/More.txt");
        fs::write(&more, "").unwrap();
        assert!(verify_new_names(&directory, &observed).is_err());
        fs::remove_file(more).unwrap();
        let written = verify_new_names(&directory, &observed).unwrap();
        assert_eq!(written.as_object().unwrap().len(), 7);
        assert!(!output.exists());
        fs::remove_dir_all(directory).unwrap();
    }

    /// The report must warn and name the file that is not there, and what
    /// it leaves out must not be on disk.
    #[test]
    fn the_unread_report_must_name_the_missing_file() {
        let good = json!({
            "os": "macos",
            "archive_open": true,
            "archive_name": "Field kit_dir.vpk",
            "snapshot_id": "vpk",
            "workspace_status": "Extracted 2 files · 888 B · 2 files could not be read",
            "unread_report": {
                "question": "Some files were not extracted",
                "kind": "warning",
                "actions": ["Copy Destination"],
                "default_button": "Done",
                "files_written": 2,
                "unread": 2,
                "detail": "Missing VPK file/Field kit_dir-extracted\n2 of 4 planned entries completed\n2 files could not be read and were left out\n“data/big.bin” is in “Field kit_001.vpk”, which is missing.",
            },
        });
        validate_unread_report(&good).unwrap();
        for (key, value) in [
            ("question", json!("Extraction complete")),
            ("kind", json!("information")),
            ("unread", json!(0)),
            ("detail", json!("Field kit_dir")),
        ] {
            let mut wrong = good.clone();
            wrong["unread_report"][key] = value;
            assert!(validate_unread_report(&wrong).is_err(), "{key}");
        }
        // The files without data are not among the completed ones.
        let all = good.to_string().replace("2 of 4", "2 of 2");
        assert!(validate_unread_report(&serde_json::from_str(&all).unwrap()).is_err());

        let directory =
            std::env::temp_dir().join(format!("arcforge-unread-report-{}", std::process::id()));
        let folder = directory.join(UNREAD);
        let output = folder.join(UNREAD_OUTPUT);
        for parent in ["sound", "text"] {
            fs::create_dir_all(output.join(parent)).unwrap();
        }
        for (name, bytes) in UNREAD_FILES {
            fs::write(folder.join(name), bytes).unwrap();
        }
        fs::write(output.join("sound/tone.wav"), [0; 444]).unwrap();
        fs::write(output.join("text/readme.txt"), [0; 10]).unwrap();
        assert!(verify_unread_output(&directory).is_err());
        fs::write(output.join("text/readme.txt"), [0; 444]).unwrap();
        verify_unread_output(&directory).unwrap();
        fs::create_dir(output.join("data")).unwrap();
        assert!(verify_unread_output(&directory).is_err());
        fs::remove_dir_all(directory).unwrap();
    }

    /// The report must name the damaged file and the end of the archive, and
    /// the damaged file must not be on disk.
    #[test]
    fn the_damaged_report_must_name_the_file_and_the_early_end() {
        let good = json!({
            "os": "windows",
            "archive_open": true,
            "archive_name": "Field notes.arj",
            "snapshot_id": "arj",
            "workspace_status": "Extracted 1 file · 5.5 KiB · 1 file could not be read",
            "unread_report": {
                "question": "Some files were not extracted",
                "kind": "warning",
                "actions": ["Copy destination"],
                "default_button": "Done",
                "files_written": 1,
                "unread": 1,
                "detail": "Damaged archive/Field notes-extracted\n1 of 2 planned entries completed\n1 file could not be read and was left out\n“noise.bin” is damaged and was left out: wrong CRC.\nThe archive is damaged: it ends in a header.",
            },
        });
        validate_damaged_report(&good).unwrap();
        for (key, value) in [
            ("question", json!("Some files may be missing")),
            ("kind", json!("information")),
            ("files_written", json!(2)),
            ("detail", json!("Field notes-extracted")),
        ] {
            let mut wrong = good.clone();
            wrong["unread_report"][key] = value;
            assert!(validate_damaged_report(&wrong).is_err(), "{key}");
        }
        let all = good.to_string().replace("1 of 2", "2 of 2");
        assert!(validate_damaged_report(&serde_json::from_str(&all).unwrap()).is_err());

        let directory =
            std::env::temp_dir().join(format!("arcforge-damaged-report-{}", std::process::id()));
        let folder = directory.join(DAMAGED_ARCHIVE.0);
        let output = folder.join(DAMAGED_ARCHIVE_OUTPUT);
        fs::create_dir_all(&output).unwrap();
        fs::write(folder.join(DAMAGED_ARCHIVE.1), damaged_archive()).unwrap();
        fs::write(output.join("text.txt"), [0; 5_631]).unwrap();
        verify_damaged_output(&directory).unwrap();
        fs::write(output.join("noise.bin"), [0; 2_056]).unwrap();
        assert!(verify_damaged_output(&directory).is_err());
        fs::remove_dir_all(directory).unwrap();
    }
}
