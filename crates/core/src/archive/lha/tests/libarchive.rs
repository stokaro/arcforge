//! The same archives read by libarchive, for comparison. ArcForge does not
//! need the program: a computer without it skips these tests, and CI, which
//! has it on every system, fails instead.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use super::{Folder, direct, fixture, open_bytes, preview};
use crate::archive::members::test_support::test;
use crate::archive::registry::builtin_registry;
use crate::archive::{
    ArchiveLimits, ArchiveSnapshot, CancellationToken, EntryKind, EntryLink, FilenamePolicy,
    TestOutcome,
};

/// libarchive gives names in UTF-8 only under such a locale on Linux.
const LOCALE: &str = if cfg!(target_vendor = "apple") {
    "C"
} else {
    "C.UTF-8"
};

/// The system's bsdtar, which is `tar.exe` on Windows.
fn bsdtar() -> Option<PathBuf> {
    let program = match std::env::var_os("SystemRoot") {
        Some(root) if cfg!(windows) => Path::new(&root).join("System32").join("tar.exe"),
        _ => PathBuf::from("bsdtar"),
    };
    let found = Command::new(&program)
        .arg("--version")
        .output()
        .is_ok_and(|output| String::from_utf8_lossy(&output.stdout).contains("libarchive"));
    assert!(
        found || std::env::var_os("CI").is_none(),
        "bsdtar is required in CI: install it so this test runs"
    );
    if !found {
        eprintln!("skipped: bsdtar is not installed");
    }
    found.then_some(program)
}

fn run(program: &Path, arguments: &[&str], archive: &Path) -> Output {
    Command::new(program)
        .args(arguments)
        .arg(archive)
        .env("LC_ALL", LOCALE)
        .output()
        .unwrap()
}

/// What libarchive reads from `archive`, as the TAR it writes of it.
fn read_by_libarchive(program: &Path, folder: &Folder, archive: &Path) -> ArchiveSnapshot {
    let copy = folder.path().join("libarchive.tar");
    let mut source = std::ffi::OsString::from("@");
    source.push(archive);
    let output = Command::new(program)
        .args(["-c", "-P", "--format", "pax", "-f"])
        .arg(&copy)
        .arg(source)
        .env("LC_ALL", LOCALE)
        .output()
        .unwrap();
    assert!(output.status.success(), "{}: {output:?}", archive.display());
    builtin_registry()
        .open(
            &copy,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap()
}

/// The name, size, link target and data of every entry.
fn contents(snapshot: &ArchiveSnapshot) -> Vec<(String, u64, Option<String>, Vec<u8>)> {
    snapshot
        .entries
        .iter()
        .map(|entry| {
            let name = entry.name.shown();
            let target = match &entry.link {
                Some(EntryLink::Symbolic { target, .. }) => target.clone(),
                _ => None,
            };
            let data = if entry.kind == EntryKind::File {
                preview(snapshot, &name)
            } else {
                Vec::new()
            };
            (name, entry.size, target, data)
        })
        .collect()
}

#[test]
fn lha_names_sizes_links_and_data_are_the_ones_libarchive_reads() {
    let Some(program) = bsdtar() else { return };
    for name in [
        "test_read_format_lha_header0.lzh",
        "test_read_format_lha_header1.lzh",
        "test_read_format_lha_header2.lzh",
        "test_read_format_lha_lh6.lzh",
        "test_read_format_lha_lh7.lzh",
    ] {
        let folder = Folder::new();
        let theirs = contents(&read_by_libarchive(&program, &folder, &fixture(name)));
        let ours = contents(&direct(name));
        assert_eq!(ours.len(), 6, "{name}");
        assert_eq!(ours, theirs, "{name}");
    }
}

/// Windows' tar.exe has only the names of the system's code page and stops
/// with a fault on the others.
#[cfg(unix)]
#[test]
fn lha_names_in_code_page_932_are_the_ones_libarchive_reads() {
    let Some(program) = bsdtar() else { return };
    let name = "test_read_format_lha_filename_cp932.lzh";
    let folder = Folder::new();
    let theirs = contents(&read_by_libarchive(&program, &folder, &fixture(name)));
    let ours = contents(&direct(name));
    assert_eq!(ours, theirs);
    let names: Vec<&str> = ours.iter().map(|(name, ..)| name.as_str()).collect();
    assert_eq!(names, ["漢字.txt", "表.txt"]);
}

#[test]
fn lha_damage_that_libarchive_finds_is_found_here_too() {
    let Some(program) = bsdtar() else { return };
    let good = std::fs::read(fixture("test_read_format_lha_lh6.lzh")).unwrap();
    // A byte of the last member's compressed data, which only its CRC-16
    // shows.
    let mut data = good.clone();
    let at = data.len() - 6;
    data[at] ^= 0x10;
    let mut truncated = good.clone();
    truncated.truncate(300);
    let mut header = good.clone();
    header[30] ^= 0x01;
    for (case, bytes, damaged) in [
        ("intact", good, false),
        ("data", data, true),
        ("truncated", truncated, true),
        ("header", header, true),
    ] {
        let folder = Folder::new();
        let path = folder.path().join("case.lzh");
        std::fs::write(&path, &bytes).unwrap();
        let output = run(&program, &["-x", "-O", "-P", "-f"], &path);
        assert_eq!(!output.status.success(), damaged, "{case}: {output:?}");
        // Opening reads the headers, and a test the data.
        let ours = open_bytes(&folder, &bytes).map(|snapshot| test(&snapshot).outcome);
        let found = !matches!(ours, Ok(TestOutcome::Verified));
        assert_eq!(found, damaged, "{case}: {ours:?}");
    }
}
