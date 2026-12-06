//! Inspection reads every part of a member and keeps each part's bytes
//! where they are, damaged members included (#554).

use super::*;
use crate::archive::apple_double::build;

fn finder(type_and_creator: &[u8], flags: u16) -> [u8; 32] {
    let mut info = [0; 32];
    info[..type_and_creator.len()].copy_from_slice(type_and_creator);
    info[8..10].copy_from_slice(&flags.to_be_bytes());
    info
}

/// A binary property list of an array of strings, as macOS writes tags.
fn string_array(items: &[&str]) -> Vec<u8> {
    let mut data = b"bplist00".to_vec();
    let mut offsets = Vec::new();
    offsets.push(data.len());
    data.push(0xa0 | items.len() as u8);
    for index in 0..items.len() {
        data.push(index as u8 + 1);
    }
    for item in items {
        offsets.push(data.len());
        data.push(0x50 | item.len() as u8);
        data.extend_from_slice(item.as_bytes());
    }
    let table = data.len();
    for offset in &offsets {
        data.push(*offset as u8);
    }
    data.extend_from_slice(&[0; 6]);
    data.push(1);
    data.push(1);
    data.extend_from_slice(&(offsets.len() as u64).to_be_bytes());
    data.extend_from_slice(&0_u64.to_be_bytes());
    data.extend_from_slice(&(table as u64).to_be_bytes());
    data
}

#[test]
fn every_part_is_read_with_its_bytes() {
    let tags = string_array(&["Red\n6", "Work"]);
    let member = build(
        finder(b"TEXTttxt", 0x000c | 0x4000),
        &[
            ("com.example.text", b"hello\0"),
            ("com.apple.metadata:_kMDItemUserTags", &tags),
            ("com.apple.quarantine", b"0083;65a0b0c0;Safari;"),
            ("com.example.binary", &[0, 1, 2, 0xff]),
        ],
        b"fork bytes",
    );
    let inspection = inspect_apple_double(&member, Some(false));
    assert!(inspection.apple_double);
    assert_eq!(inspection.not_metadata, None);
    assert!(inspection.problems.is_empty(), "{:?}", inspection.problems);
    assert_eq!(inspection.records.len(), 2);
    assert_eq!(inspection.records[1].label, "resource fork");

    let info = inspection.finder_info.as_ref().unwrap();
    assert!(!info.folder && !info.empty);
    let field = |name: &str| {
        info.fields
            .iter()
            .find(|field| field.name == name)
            .unwrap_or_else(|| panic!("{name}"))
    };
    assert_eq!(field("Type").value, "“TEXT”");
    assert_eq!(field("Type").raw, "54455854");
    assert_eq!(field("Creator").value, "“ttxt”");
    assert_eq!(field("Label").value, "Red");
    assert_eq!(field("Flags").value, "0x400c: hidden");
    assert_eq!(info.span.of(&member), &finder(b"TEXTttxt", 0x400c)[..]);

    let names: Vec<&str> = inspection
        .attributes
        .iter()
        .map(|attribute| attribute.name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "com.example.text",
            "com.apple.metadata:_kMDItemUserTags",
            "com.apple.quarantine",
            "com.example.binary"
        ]
    );
    let text = &inspection.attributes[0];
    assert_eq!(
        text.value,
        ValueView::Text {
            text: "hello".into(),
            nul_terminated: true
        }
    );
    assert_eq!(text.span.of(&member), b"hello\0");
    let tags_view = &inspection.attributes[1];
    assert_eq!(tags_view.meaning.as_deref(), Some("Tags: Red (Red), Work"));
    assert_eq!(
        tags_view.value,
        ValueView::Plist {
            root: PlistValue::Array(vec![
                PlistValue::String("Red\n6".into()),
                PlistValue::String("Work".into()),
            ])
        }
    );
    assert_eq!(tags_view.span.of(&member), tags.as_slice());
    let quarantine = &inspection.attributes[2];
    assert_eq!(
        quarantine.not_applied,
        Some("the download mark comes only from the archive file")
    );
    assert_eq!(
        quarantine.meaning.as_deref(),
        Some("Quarantine flags 0083, set 2024-01-12 03:23:44 UTC by Safari")
    );
    assert_eq!(
        inspection.attributes[3].value,
        ValueView::Binary { problem: None }
    );
    assert_eq!(inspection.resource_fork.unwrap().of(&member), b"fork bytes");
}

#[test]
fn a_folder_has_its_own_finder_layout() {
    let mut info = [0; 32];
    info[0..8].copy_from_slice(&[0, 10, 0, 20, 1, 0, 2, 0]);
    info[8..10].copy_from_slice(&0x0400_u16.to_be_bytes());
    let member = build(info, &[], b"");
    let inspection = inspect_apple_double(&member, Some(true));
    let info = inspection.finder_info.unwrap();
    assert!(info.folder);
    assert_eq!(info.fields[0].name, "Window");
    assert_eq!(
        info.fields[0].value,
        "top 10, left 20, bottom 256, right 512"
    );
    assert!(
        info.fields
            .iter()
            .any(|field| field.name == "Flags" && field.value == "0x0400: custom icon")
    );
}

/// A member extraction refuses is still read as far as it goes, and says
/// what it could not read and why it is not metadata.
#[test]
fn damaged_members_are_read_as_far_as_they_go() {
    let member = build(finder(b"TEXTttxt", 0), &[("com.example.a", b"value")], b"");
    // A data fork record: inspectable, never metadata.
    let mut with_data = member.clone();
    with_data[26..30].copy_from_slice(&1_u32.to_be_bytes());
    let inspection = inspect_apple_double(&with_data, None);
    assert_eq!(
        inspection.not_metadata.as_deref(),
        Some("it holds a data fork")
    );
    assert_eq!(inspection.records[0].label, "data fork");

    // A cut member: the record table names more than there is.
    let cut = &member[..40];
    let inspection = inspect_apple_double(cut, None);
    assert!(!inspection.problems.is_empty());
    assert!(inspection.not_metadata.is_some());

    // An attribute whose value lies outside the member.
    let mut outside = member.clone();
    let entry = outside
        .windows(b"com.example.a".len())
        .position(|window| window == b"com.example.a")
        .unwrap()
        - ATTR_ENTRY_BYTES;
    outside[entry..entry + 4].copy_from_slice(&u32::MAX.to_be_bytes());
    let inspection = inspect_apple_double(&outside, None);
    assert!(inspection.attributes.is_empty());
    assert_eq!(
        inspection.problems,
        ["The value of com.example.a lies outside the member."]
    );

    assert!(!inspect_apple_double(b"plain text", None).apple_double);
    for (data, _) in format::more_than_metadata() {
        // Never panics, whatever the member holds.
        let _ = inspect_apple_double(&data, None);
    }
}

#[test]
fn property_lists_are_bounded() {
    // An array that holds itself is refused, not followed for ever.
    let mut data = b"bplist00".to_vec();
    data.extend_from_slice(&[0xa1, 0]);
    let table = data.len();
    data.push(8);
    data.extend_from_slice(&[0; 6]);
    data.extend_from_slice(&[1, 1]);
    data.extend_from_slice(&1_u64.to_be_bytes());
    data.extend_from_slice(&0_u64.to_be_bytes());
    data.extend_from_slice(&(table as u64).to_be_bytes());
    assert_eq!(read_plist(&data), Err("it nests too deeply".into()));
    assert!(read_plist(b"bplist00").is_err());
    // A truncated list is binary with the reason.
    let tags = string_array(&["a"]);
    let member = build([0; 32], &[("t", &tags[..tags.len() - 1])], b"");
    let inspection = inspect_apple_double(&member, None);
    assert!(matches!(
        inspection.attributes[0].value,
        ValueView::Binary { problem: Some(_) }
    ));
}

#[test]
fn dates_read_as_utc() {
    assert_eq!(utc_time(0).unwrap(), "1970-01-01 00:00:00 UTC");
    assert_eq!(plist_date(0.0), "2001-01-01 00:00:00 UTC");
    assert_eq!(utc_time(951_782_400).unwrap(), "2000-02-29 00:00:00 UTC");
    assert_eq!(utc_time(i64::MAX), None);
}

/// Export Value… writes the value's exact bytes, replaces a file the save
/// panel asked about, and leaves nothing behind when it cannot write.
#[test]
fn a_value_is_written_whole_or_not_at_all() {
    struct Folder(std::path::PathBuf);
    impl Folder {
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let folder = Folder(std::env::temp_dir().join(format!(
        "arcforge-appledouble-export-{}",
        std::process::id()
    )));
    fs::create_dir(folder.path()).unwrap();
    let destination = folder.path().join("value.bin");
    write_value(&destination, b"first").unwrap();
    write_value(&destination, &[0, 1, 2, 0xff]).unwrap();
    assert_eq!(fs::read(&destination).unwrap(), [0, 1, 2, 0xff]);
    let names = |path: &Path| {
        let mut names: Vec<_> = fs::read_dir(path)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        names
    };
    assert_eq!(names(folder.path()), ["value.bin"]);
    // A folder in the way: the export fails and the folder stays as it was.
    let blocked = folder.path().join("blocked");
    fs::create_dir(&blocked).unwrap();
    fs::write(blocked.join("kept"), b"kept").unwrap();
    assert!(write_value(&blocked, b"value").is_err());
    assert_eq!(fs::read(blocked.join("kept")).unwrap(), b"kept");
    assert_eq!(names(folder.path()), ["blocked", "value.bin"]);
    assert!(write_value(&folder.path().join("missing/value.bin"), b"value").is_err());
}
