//! Archives that three versions of `@electron/asar` wrote, and archives built
//! here for what those programs do not write: damaged and hostile lists. The
//! crate `arcforge-asar` has more tests of the format itself.

use std::path::{Path, PathBuf};

use sha2::{Digest as _, Sha256};

use crate::archive::members::test_support::{
    Folder, cancel_inside, change_bytes, detail, entry, extract_refusal, names, open_with, opened,
    read, refused, test,
};
use crate::archive::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, EntryKind, EntryLink,
    ExtractionLimits, ExtractionSelection, ExtractionStatus, FilenamePolicy, TestOutcome,
    extract_archive,
};

mod rewrite;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/asar")
        .join(name)
}

fn open(path: &Path) -> ArchiveSnapshot {
    open_with(path, &ArchiveLimits::default()).unwrap()
}

/// An archive with this list and this data.
fn asar(list: &str, data: &[u8]) -> Vec<u8> {
    let json = list.len() as u32;
    let padded = json.next_multiple_of(4);
    let mut bytes = Vec::new();
    for length in [4, padded + 8, padded + 4, json] {
        bytes.extend(length.to_le_bytes());
    }
    bytes.extend(list.bytes());
    bytes.resize(16 + padded as usize, 0);
    bytes.extend(data);
    bytes
}

/// An archive with these entries at its top.
fn top(entries: &str, data: &[u8]) -> Vec<u8> {
    asar(&format!(r#"{{"files":{{{entries}}}}}"#), data)
}

fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// The `integrity` of a file with blocks of `block` bytes.
fn integrity(data: &[u8], block: usize) -> String {
    let blocks: Vec<String> = if data.is_empty() {
        vec![format!("\"{}\"", sha(data))]
    } else {
        data.chunks(block)
            .map(|block| format!("\"{}\"", sha(block)))
            .collect()
    };
    format!(
        r#"{{"algorithm":"SHA256","hash":"{}","blockSize":{block},"blocks":[{}]}}"#,
        sha(data),
        blocks.join(",")
    )
}

fn target(snapshot: &ArchiveSnapshot, name: &str) -> String {
    match &entry(snapshot, name).link {
        Some(EntryLink::Symbolic {
            target: Some(target),
            ..
        }) => target.clone(),
        other => panic!("{name} is a link: {other:?}"),
    }
}

fn message(error: &ArchiveError) -> String {
    error.to_string()
}

/// Every file has the contents that `@electron/asar` read, and every link and
/// folder is there.
#[test]
fn archives_of_the_asar_program_have_the_files_that_it_reads() {
    let manifest = std::fs::read_to_string(fixture("manifest.txt")).unwrap();
    for name in ["app.asar", "v3.2.asar", "v3.0.asar", "unpacked.asar"] {
        let snapshot = open(&fixture(name));
        assert_eq!(snapshot.capabilities.format.id, "asar");
        assert_eq!(snapshot.warnings, Vec::<String>::new(), "{name}");
        let mut listed = 0;
        for line in manifest.lines() {
            let fields: Vec<&str> = line.split(' ').collect();
            if fields[1] != name {
                continue;
            }
            match fields[0] {
                "entry" => {
                    let path = line.splitn(5, ' ').nth(4).unwrap();
                    let found = entry(&snapshot, path);
                    let bytes = read(&snapshot, found.id).unwrap();
                    assert_eq!(found.size.to_string(), fields[2], "{name} {path}");
                    assert_eq!(sha(&bytes), fields[3], "{name} {path}");
                }
                "folder" => {
                    let path = line.splitn(3, ' ').nth(2).unwrap();
                    let found = entry(&snapshot, &format!("{path}/"));
                    assert_eq!(found.kind, EntryKind::Directory);
                }
                "link" => {
                    let path = line.splitn(3, ' ').nth(2).unwrap();
                    assert_eq!(entry(&snapshot, path).kind, EntryKind::Symlink);
                }
                _ => continue,
            }
            listed += 1;
        }
        assert_eq!(listed, snapshot.entries.len(), "{name}");
        // Version 3.0 wrote no checksums, so there is nothing to compare.
        let report = test(&snapshot);
        let outcome = if name == "v3.0.asar" {
            TestOutcome::Unverified
        } else {
            TestOutcome::Verified
        };
        assert_eq!(report.outcome, outcome, "{name}: {report:?}");
    }
}

/// The list has where a link leads to from the top of the archive. A system
/// needs it from the folder that the link is in.
#[test]
fn links_lead_where_electron_looks() {
    let snapshot = open(&fixture("app.asar"));
    assert_eq!(target(&snapshot, "lib/greeting.js"), "greet.js");
    assert_eq!(target(&snapshot, "lib/deep/er/up.js"), "../../greet.js");
    assert_eq!(target(&snapshot, "shortcut"), "lib/deep");
    let id = entry(&snapshot, "lib/deep/er/up.js").id;
    assert_eq!(
        detail(&snapshot, Some(id), "Link in the archive").as_deref(),
        Some("lib/greet.js")
    );
}

/// Version 3.0 lists the files of the folder that a link leads to once more.
#[test]
fn entries_below_a_link_are_left_out_and_counted() {
    let snapshot = open(&fixture("v3.0.asar"));
    let link = entry(&snapshot, "shortcut");
    assert_eq!(link.kind, EntryKind::Symlink);
    assert!(link.warnings[0].contains("entries below this link (1)"));
    assert!(!names(&snapshot).contains(&"shortcut/er/".to_owned()));
    let bytes = top(
        r#""l":{"files":{"a":{"files":{"b":{"size":1,"offset":"0"}}}},"link":"x"},"x":{"size":1,"offset":"0"}"#,
        b"x",
    );
    let (_folder, snapshot) = opened(&bytes);
    assert_eq!(names(&snapshot), ["l", "x"]);
    // The data of a file below a link is not that of no file.
    let bytes = top(
        r#""l":{"files":{"a":{"size":1,"offset":"0"}},"link":"x"},"x":{"size":1,"offset":"1"}"#,
        b"ax",
    );
    let (_folder, snapshot) = opened(&bytes);
    assert_eq!(snapshot.warnings, Vec::<String>::new());
}

#[test]
fn programs_and_shared_data_are_shown() {
    let snapshot = open(&fixture("app.asar"));
    let program = entry(&snapshot, "bin/run.sh");
    assert_eq!(program.posix_permissions, Some(0o755));
    assert_eq!(entry(&snapshot, "main.js").posix_permissions, None);
    let copies = ["lib/greet.js", "lib/copy-of-greet.js"].map(|name| {
        let found = entry(&snapshot, name);
        read(&snapshot, found.id).unwrap()
    });
    assert_eq!(copies[0], copies[1]);
    assert_eq!(
        detail(&snapshot, None, "Files with shared data").as_deref(),
        Some("2")
    );
}

/// A folder with the archive `unpacked.asar` and the files beside it.
fn unpacked() -> (Folder, PathBuf) {
    let folder = Folder::new();
    let bytes = std::fs::read(fixture("unpacked.asar")).unwrap();
    let path = folder.write("app.asar", &bytes);
    let beside = path.with_file_name("app.asar.unpacked").join("native");
    std::fs::create_dir_all(&beside).unwrap();
    for name in ["addon.node", "data.bin"] {
        let from = fixture("unpacked.asar.unpacked/native").join(name);
        std::fs::write(beside.join(name), std::fs::read(from).unwrap()).unwrap();
    }
    (folder, path)
}

/// The files beside the archive are no volumes of it. An extraction must not
/// write over them, and nothing moves or deletes them with the archive.
#[test]
fn files_beside_the_archive_are_read_and_are_no_part_of_it() {
    let (_folder, path) = unpacked();
    let snapshot = open(&path);
    assert_eq!(snapshot.warnings, Vec::<String>::new());
    assert_eq!(snapshot.session.volume_files(), Vec::<PathBuf>::new());
    assert!(snapshot.session.has_shared_inputs());
    assert_eq!(
        detail(&snapshot, None, "Files beside the archive").as_deref(),
        Some("2, in “app.asar.unpacked”")
    );
    assert_eq!(test(&snapshot).outcome, TestOutcome::Verified);
    let whole = open(&fixture("app.asar"));
    assert!(!whole.session.has_shared_inputs());
}

#[test]
fn a_missing_file_beside_the_archive_is_named_and_the_others_are_read() {
    let (_folder, path) = unpacked();
    let beside = path.with_file_name("app.asar.unpacked");
    std::fs::remove_file(beside.join("native/addon.node")).unwrap();
    let snapshot = open(&path);
    assert!(
        snapshot.warnings[0].contains("1 file belongs to the folder “app.asar.unpacked”"),
        "{:?}",
        snapshot.warnings
    );
    let missing = entry(&snapshot, "native/addon.node");
    assert!(missing.warnings[0].contains("it is not there"));
    let error = read(&snapshot, missing.id).unwrap_err();
    assert!(matches!(error, ArchiveError::Unsupported(_)), "{error:?}");
    assert!(read(&snapshot, entry(&snapshot, "native/data.bin").id).is_ok());
    assert!(read(&snapshot, entry(&snapshot, "main.js").id).is_ok());

    std::fs::remove_dir_all(&beside).unwrap();
    let snapshot = open(&path);
    assert!(snapshot.warnings[0].contains("2 files belong to the folder"));
    assert!(read(&snapshot, entry(&snapshot, "main.js").id).is_ok());
}

/// Signing an app changes its programs after the list was written.
#[test]
fn a_file_beside_the_archive_with_another_size_is_read_and_not_compared() {
    let (_folder, path) = unpacked();
    let file = path.with_file_name("app.asar.unpacked/native/addon.node");
    std::fs::write(&file, b"signed later").unwrap();
    let snapshot = open(&path);
    let found = entry(&snapshot, "native/addon.node");
    assert_eq!(found.size, 12);
    assert!(
        found.warnings[0].contains("has 12 bytes and the list says 790"),
        "{:?}",
        found.warnings
    );
    assert_eq!(read(&snapshot, found.id).unwrap(), b"signed later");
    assert_eq!(test(&snapshot).outcome, TestOutcome::Unverified);
}

#[test]
fn a_file_beside_the_archive_with_other_contents_is_an_error() {
    let (_folder, path) = unpacked();
    let file = path.with_file_name("app.asar.unpacked/native/data.bin");
    let mut bytes = std::fs::read(&file).unwrap();
    bytes[100] ^= 1;
    std::fs::write(&file, bytes).unwrap();
    let snapshot = open(&path);
    let error = read(&snapshot, entry(&snapshot, "native/data.bin").id).unwrap_err();
    assert!(message(&error).contains("SHA-256"), "{error:?}");
    assert_eq!(test(&snapshot).outcome, TestOutcome::Damaged);
}

/// No link is followed on the way to a file, so a name in the list cannot
/// read a file somewhere else.
#[cfg(unix)]
#[test]
fn a_file_beside_the_archive_is_not_read_through_a_link() {
    use std::os::unix::fs::symlink;

    let (folder, path) = unpacked();
    let beside = path.with_file_name("app.asar.unpacked");
    let secret = folder.write("secret", &[7; 512]);
    let refused = |what: &str| {
        let snapshot = open(&path);
        let found = entry(&snapshot, "native/data.bin");
        let error = read(&snapshot, found.id).unwrap_err();
        assert!(
            matches!(&error, ArchiveError::Unsupported(text) if text.contains("not in the archive")),
            "{what}: {error:?}"
        );
    };
    std::fs::remove_file(beside.join("native/data.bin")).unwrap();
    symlink(&secret, beside.join("native/data.bin")).unwrap();
    refused("a link in place of the file");

    std::fs::remove_file(beside.join("native/data.bin")).unwrap();
    std::fs::hard_link(&secret, beside.join("native/data.bin")).unwrap();
    refused("another name of a file outside");

    let elsewhere = folder.write("other", b"").with_file_name("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    std::fs::write(elsewhere.join("data.bin"), [7; 512]).unwrap();
    std::fs::remove_dir_all(beside.join("native")).unwrap();
    symlink(&elsewhere, beside.join("native")).unwrap();
    refused("a link in place of a folder");

    std::fs::remove_file(beside.join("native")).unwrap();
    std::fs::remove_dir(&beside).unwrap();
    std::fs::create_dir(elsewhere.join("native")).unwrap();
    std::fs::write(elsewhere.join("native/data.bin"), [7; 512]).unwrap();
    symlink(&elsewhere, &beside).unwrap();
    refused("a link in place of the whole folder");
}

/// The names of the list would lead out of the folder beside the archive.
#[test]
fn a_hostile_name_does_not_leave_the_folder_beside_the_archive() {
    let folder = Folder::new();
    folder.write("secret", b"secret");
    let file = r#"{"size":6,"unpacked":true}"#;
    let list = format!(
        r#""..":{{"files":{{"secret":{file}}}}},"../secret":{file},"..\\secret":{file},"/etc/hosts":{file},"":{file},"a\u0000b":{file}"#
    );
    let path = folder.write("app.asar", &top(&list, b""));
    std::fs::create_dir(path.with_file_name("app.asar.unpacked")).unwrap();
    let snapshot = open(&path);
    let files = snapshot
        .entries
        .iter()
        .filter(|entry| entry.kind == EntryKind::File);
    let mut count = 0;
    for file in files {
        let error = read(&snapshot, file.id).unwrap_err();
        assert!(matches!(error, ArchiveError::Unsupported(_)), "{error:?}");
        count += 1;
    }
    assert_eq!(count, 6);
}

#[test]
fn names_and_links_that_lead_out_of_the_destination_are_not_extracted() {
    let file = r#"{"size":1,"offset":"0"}"#;
    for name in ["..", "../x", "/x", "a/../../x"] {
        let (_folder, snapshot) = opened(&top(&format!(r#""{name}":{file}"#), b"x"));
        let error = extract_refusal(&snapshot);
        assert!(
            matches!(error, ArchiveError::UnsafeEntryPath { .. }),
            "{name}: {error:?}"
        );
    }
    let (_folder, snapshot) = opened(&top(r#""l":{"link":"../../etc/passwd"}"#, b""));
    assert_eq!(target(&snapshot, "l"), "../../etc/passwd");
}

/// JSON allows one name twice. JavaScript and Electron take the last.
#[test]
fn the_last_of_two_entries_with_one_name_is_shown() {
    let bytes = top(
        r#""a":{"size":1,"offset":"0"},"b":{"size":1,"offset":"0"},"a":{"size":1,"offset":"1"},"b":{"size":1,"offset":"2"},"b":{"size":1,"offset":"1"},"c":{"size":1,"offset":"0"}"#,
        b"xyz",
    );
    let (_folder, snapshot) = opened(&bytes);
    assert_eq!(names(&snapshot), ["a", "b", "c"]);
    assert_eq!(read(&snapshot, 0).unwrap(), b"y");
    assert_eq!(read(&snapshot, 1).unwrap(), b"y");
    assert_eq!(
        snapshot.warnings,
        [
            "The list has a name more than once in the same folder. Programs use only the last of these entries, so ArcForge shows only that one."
        ]
    );
    let [a, b, c] = [0, 1, 2].map(|index: usize| &snapshot.entries[index].warnings);
    assert_eq!(
        *a,
        [
            "The list has another entry with this name before this one. No program uses it, so it is not shown."
        ]
    );
    assert_eq!(
        *b,
        [
            "The list has 2 more entries with this name before this one. No program uses them, so they are not shown."
        ]
    );
    assert!(c.is_empty(), "{c:?}");
    assert_eq!(test(&snapshot).outcome, TestOutcome::Unverified);
}

/// JavaScript writes half of a surrogate pair into the list for some names
/// of Windows. What cannot be shown is replaced, and the rest works.
#[test]
fn a_name_that_is_not_unicode_is_shown_and_can_be_extracted() {
    let bytes = top(
        r#""x\ud800y":{"files":{"a":{"size":1,"offset":"0"}}},"b":{"size":1,"offset":"0"}"#,
        b"b",
    );
    let (folder, snapshot) = opened(&bytes);
    assert_eq!(names(&snapshot), ["x\u{fffd}y/", "x\u{fffd}y/a", "b"]);
    assert_eq!(
        snapshot.warnings,
        [
            "The list has names that are not Unicode. “\u{fffd}” stands for what cannot be shown in them."
        ]
    );
    let [outer, inner, other] = [0, 1, 2].map(|index: usize| &snapshot.entries[index]);
    assert_eq!(
        outer.warnings,
        ["The name in the list is not Unicode. “\u{fffd}” stands for what cannot be shown."]
    );
    assert_eq!(outer.raw_name_hex, "78eda08079");
    assert!(inner.warnings.is_empty() && other.warnings.is_empty());
    let out = folder.write("out", b"").with_file_name("extracted");
    let report = extract_archive(
        &snapshot,
        &ExtractionSelection::All,
        &out,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
    assert_eq!(std::fs::read(out.join("x\u{fffd}y/a")).unwrap(), b"b");

    let mut bytes = top(r#""abc":{"size":1,"offset":"0"}"#, b"b");
    let at = bytes.windows(3).position(|name| name == b"abc").unwrap();
    bytes[at + 1] = 0xff;
    let (_folder, snapshot) = opened(&bytes);
    assert_eq!(names(&snapshot), ["a\u{fffd}c"]);
    assert_eq!(read(&snapshot, 0).unwrap(), b"b");
}

/// One entry that says nothing about its data does not take the others with
/// it.
#[test]
fn a_damaged_entry_is_named_and_the_others_are_read() {
    let good = r#""b":{"size":1,"offset":"0"}"#;
    for (fields, reason) in [
        ("", "does not say what size"),
        (r#""size":1"#, "does not say where the data"),
        (r#""size":-1,"offset":"0""#, "the size of the file"),
        (r#""size":1,"offset":"-1""#, "the place of the data"),
    ] {
        let (_folder, snapshot) = opened(&top(&format!(r#""a":{{{fields}}},{good}"#), b"b"));
        assert_eq!(names(&snapshot), ["a", "b"]);
        assert_eq!(
            snapshot.warnings,
            ["The archive is damaged: 1 entry of its list is damaged."],
            "{fields}"
        );
        let warning = &entry(&snapshot, "a").warnings[0];
        assert!(warning.starts_with("Damaged: "), "{warning}");
        assert!(warning.contains(reason), "{fields}: {warning}");
        let error = read(&snapshot, 0).unwrap_err();
        assert!(
            matches!(error, ArchiveError::InvalidArchive(_)),
            "{error:?}"
        );
        assert!(message(&error).contains(reason), "{fields}: {error}");
        assert_eq!(read(&snapshot, 1).unwrap(), b"b");
        let report = test(&snapshot);
        assert_eq!(report.outcome, TestOutcome::Damaged, "{report:?}");
    }
    let both = top(
        &format!(r#""a":{{}},"c":{{}},"d":{{"size":9,"offset":"0"}},{good}"#),
        b"b",
    );
    let (_folder, snapshot) = opened(&both);
    assert_eq!(
        snapshot.warnings,
        [
            "The archive is damaged: it ends before the end of 1 file in its list, and 2 entries of its list are damaged."
        ]
    );
}

/// Other programs write lists that `@electron/asar` does not.
#[test]
fn unusual_lists_are_read() {
    let usual = top(
        r#""a":{"size":"1","offset":0,"unpacked":null,"executable":null},"b":{"size":1.0,"offset":1.0},"c":{"size":0}"#,
        b"",
    );
    let list = u32::from_le_bytes(usual[12..16].try_into().unwrap());
    // No padding, and more of it than usual.
    for padding in [0, 1, 9] {
        let mut bytes = usual[..16 + list as usize].to_vec();
        bytes[4..8].copy_from_slice(&(list + padding + 8).to_le_bytes());
        bytes[8..12].copy_from_slice(&(list + padding + 4).to_le_bytes());
        bytes.extend(std::iter::repeat_n(0, padding as usize));
        bytes.extend(b"xy");
        let (_folder, snapshot) = opened(&bytes);
        assert_eq!(names(&snapshot), ["a", "b", "c"]);
        assert_eq!(snapshot.warnings, Vec::<String>::new());
        for (id, contents) in [(0, &b"x"[..]), (1, b"y"), (2, b"")] {
            assert_eq!(read(&snapshot, id).unwrap(), contents, "{padding} {id}");
        }
    }
}

#[test]
fn a_changed_file_does_not_match_its_sha_256() {
    let mut bytes = std::fs::read(fixture("app.asar")).unwrap();
    let at = bytes.len() - 20;
    bytes[at] ^= 1;
    let (_folder, snapshot) = opened(&bytes);
    let report = test(&snapshot);
    assert_eq!(report.outcome, TestOutcome::Damaged, "{report:?}");
}

/// The whole file and each of its blocks have a SHA-256, and either can be the
/// one that is wrong.
#[test]
fn each_sha_256_of_a_file_is_compared() {
    let data: Vec<u8> = (0..250_u32).map(|byte| byte as u8).collect();
    let good = integrity(&data, 100);
    let read_with = |integrity: &str| {
        let list = format!(r#""a":{{"size":250,"offset":"0","integrity":{integrity}}}"#);
        let (_folder, snapshot) = opened(&top(&list, &data));
        read(&snapshot, 0)
    };
    assert_eq!(read_with(&good).unwrap(), data);
    let wrong = sha(b"something else");
    for (sum, expected) in [
        (sha(&data), "the SHA-256 of a file does not match"),
        (sha(&data[100..200]), "block 2 of a file does not match"),
        (sha(&data[200..]), "block 3 of a file does not match"),
    ] {
        let error = read_with(&good.replace(&sum, &wrong)).unwrap_err();
        assert!(message(&error).contains(expected), "{error:?}");
    }
    let last = format!(",\"{}\"", sha(&data[200..]));
    let error = read_with(&good.replace(&last, "")).unwrap_err();
    assert!(message(&error).contains("more or fewer"), "{error:?}");
    let error = read_with(&good.replace(&sha(&data), "no hash")).unwrap_err();
    assert!(message(&error).contains("is not a SHA-256"), "{error:?}");
    let error = read_with(&good.replace(":100,", ":0,")).unwrap_err();
    assert!(message(&error).contains("blocks of 0 bytes"), "{error:?}");
    // One block has the checksum of the file.
    let one = integrity(&data, 1000);
    assert_eq!(read_with(&one).unwrap(), data);
    let changed = one.replacen(&format!("[\"{}", sha(&data)), &format!("[\"{wrong}"), 1);
    let error = read_with(&changed).unwrap_err();
    assert!(message(&error).contains("not the same"), "{error:?}");
    // Upper case is as good as lower case.
    let upper = good.replace(&sha(&data), &sha(&data).to_uppercase());
    assert_eq!(read_with(&upper).unwrap(), data);
}

/// Version 3.2 of the program adds the checksum of an empty block to a file
/// that ends at the end of a block.
#[test]
fn a_file_of_whole_blocks_can_have_an_empty_block_after_them() {
    let data = [5_u8; 200];
    let good = integrity(&data, 100);
    let more = |sum: &str| good.replace("\"]", &format!("\",\"{sum}\"]"));
    for (integrity, reads) in [
        (good.clone(), true),
        (more(&sha(b"")), true),
        (more(&sha(b"x")), false),
    ] {
        let list = format!(r#""a":{{"size":200,"offset":"0","integrity":{integrity}}}"#);
        let (_folder, snapshot) = opened(&top(&list, &data));
        assert_eq!(read(&snapshot, 0).is_ok(), reads, "{integrity}");
    }
}

#[test]
fn a_file_without_a_known_checksum_says_so() {
    let (_folder, snapshot) = opened(&top(
        r#""a":{"size":1,"offset":"0","integrity":{"algorithm":"SHA512","hash":"00"}},"b":{"size":1,"offset":"0"}"#,
        b"x",
    ));
    assert!(entry(&snapshot, "a").warnings[0].contains("“SHA512”"));
    assert_eq!(read(&snapshot, 0).unwrap(), b"x");
    assert_eq!(test(&snapshot).outcome, TestOutcome::Unverified);
    let checks = detail(&snapshot, None, "Checks").unwrap();
    assert!(checks.contains("No file has a SHA-256"), "{checks}");
}

/// The files before the cut are read, and those behind it are named.
#[test]
fn a_cut_archive_shows_what_is_left() {
    let whole = std::fs::read(fixture("app.asar")).unwrap();
    let (_folder, snapshot) = opened(&whole[..whole.len() - 100]);
    assert!(
        snapshot.warnings[0].contains("The archive is damaged: it ends before the end of"),
        "{:?}",
        snapshot.warnings
    );
    assert!(read(&snapshot, entry(&snapshot, "bin/run.sh").id).is_ok());
    let cut = entry(&snapshot, "Привет/naïve 文件.txt");
    assert!(cut.warnings[0].starts_with("Damaged:"), "{cut:?}");
    let error = read(&snapshot, cut.id).unwrap_err();
    assert!(matches!(error, ArchiveError::InvalidArchive(_)));
    assert_eq!(test(&snapshot).outcome, TestOutcome::Damaged);
    // Without all of its list there is nothing to show.
    for length in [17, 18, 1000, 2787] {
        let error = refused(&whole[..length]);
        assert!(
            matches!(error, ArchiveError::InvalidArchive(_)),
            "{error:?}"
        );
    }
}

#[test]
fn places_and_sizes_that_overflow_are_damage() {
    let max = u64::MAX;
    for (offset, size) in [(max, 1), (max, max), (0, max), (1 << 40, 5), (5, 1)] {
        let list = format!(r#""a":{{"size":{size},"offset":"{offset}"}}"#);
        let (_folder, snapshot) = opened(&top(&list, b"12345"));
        let error = read(&snapshot, 0).unwrap_err();
        assert!(
            matches!(
                error,
                ArchiveError::InvalidArchive(_) | ArchiveError::LimitExceeded(_)
            ),
            "{offset} {size}: {error:?}"
        );
        assert_eq!(test(&snapshot).outcome, TestOutcome::Damaged);
    }
}

#[test]
fn a_list_that_is_no_list_is_refused_with_its_reason() {
    for (list, expected) in [
        (r#"{"files":[]}"#, "the files of a folder"),
        (r#"{"files":{"a":5}}"#, "a file, a folder or a link"),
        (r#"{"files":{"a":{"link":1}}}"#, "invalid type"),
        (r#"{"files":{},"files":{}}"#, "two lists of files"),
        (r#"{"other":{}}"#, "the list has no files"),
        (r#"{"files":{}} x"#, "trailing characters"),
        (r#"{"files":{"#, "EOF"),
    ] {
        let error = message(&refused(&asar(list, b"data")));
        assert!(error.contains(expected), "{list}: {error}");
    }
}

/// Fields that a later version adds do not stop the reader.
#[test]
fn unknown_fields_are_skipped() {
    let bytes = asar(
        r#"{"version":{"a":[1,2]},"files":{"a":{"new":[{"x":null}],"size":1,"offset":"0"}},"z":1}"#,
        b"x",
    );
    let (_folder, snapshot) = opened(&bytes);
    assert_eq!(read(&snapshot, 0).unwrap(), b"x");
}

/// A list can be small and ask for a lot.
#[test]
fn deep_long_and_many_names_stay_within_the_limits() {
    let nested = |depth: usize| {
        let mut list = r#"{"files":{"#.to_owned();
        list.push_str(&r#""d":{"files":{"#.repeat(depth));
        list.push_str(&"}}".repeat(depth + 1));
        asar(&list, b"")
    };
    let (_folder, snapshot) = opened(&nested(60));
    assert_eq!(snapshot.entries.len(), 60);
    for depth in [200, 100_000] {
        let error = message(&refused(&nested(depth)));
        assert!(error.contains("recursion limit"), "{error}");
    }
    let long = "n".repeat(4096);
    let error = message(&refused(&top(
        &format!(r#""{long}":{{"files":{{}}}}"#),
        b"",
    )));
    assert!(error.contains("more than 4095 bytes"), "{error}");

    // Each of these short entries has a path of 4,000 bytes.
    let long = "n".repeat(4000);
    let many: Vec<String> = (0..30_000)
        .map(|index| format!(r#""{index}":{{"files":{{}}}}"#))
        .collect();
    let list = format!(r#""{long}":{{"files":{{{}}}}}"#, many.join(","));
    let error = message(&refused(&top(&list, b"")));
    assert!(error.contains("many times longer"), "{error}");

    let folder = Folder::new();
    let path = folder.write("many", &top(&many.join(","), b""));
    let few = ArchiveLimits {
        max_entries: 1000,
        ..ArchiveLimits::default()
    };
    let error = open_with(&path, &few).unwrap_err();
    assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
    let short = ArchiveLimits {
        max_metadata_bytes: 1000,
        ..ArchiveLimits::default()
    };
    let error = open_with(&path, &short).unwrap_err();
    assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
}

#[test]
fn bytes_that_no_file_has_are_reported() {
    let (_folder, snapshot) = opened(&top(r#""a":{"size":1,"offset":"3"}"#, b"___x__"));
    assert_eq!(read(&snapshot, 0).unwrap(), b"x");
    assert!(
        snapshot.warnings[0].contains("5 bytes that no file in the list has"),
        "{:?}",
        snapshot.warnings
    );
}

#[test]
fn cancel_stops_inside_a_large_file() {
    let data = vec![3_u8; 40 << 20];
    let list = format!(
        r#""a":{{"size":{},"offset":"0","integrity":{}}}"#,
        data.len(),
        integrity(&data, 4 << 20)
    );
    let (_folder, snapshot) = opened(&top(&list, &data));
    cancel_inside(&snapshot, 0, 1 << 20);
}

#[test]
fn cancel_stops_opening() {
    let token = CancellationToken::new();
    token.cancel();
    let error = crate::archive::registry::builtin_registry()
        .open(
            &fixture("app.asar"),
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &token,
        )
        .unwrap_err();
    assert!(matches!(error, ArchiveError::Cancelled), "{error:?}");
}

/// One changed byte in any place of an archive is refused or read within the
/// limits.
#[test]
fn changed_bytes_are_refused_or_read_within_the_limits() {
    let data = b"some data of a file";
    let list = format!(
        r#""d":{{"files":{{"a":{{"size":19,"offset":"0","executable":true,"integrity":{}}}}}}},"l":{{"link":"d/a"}},"u":{{"size":3,"unpacked":true}}"#,
        integrity(data, 10)
    );
    let bytes = top(&list, data);
    let opened = change_bytes(&bytes, 0..bytes.len());
    assert!(opened > 0);
}
