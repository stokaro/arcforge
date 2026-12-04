//! Archives written by the system's tar: GNU tar on Linux, bsdtar on macOS.
//! Skipped, with a message, where neither is installed.

#![cfg(unix)]

use std::fs;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use super::super::super::{
    CancellationToken, ExtractionLimits, ExtractionSelection, ExtractionStatus, extract_archive,
};
use super::fixtures::{Folder, open, system_tar};

/// A tree with what TAR variants differ on: long and non-ASCII names, a
/// symbolic link, a hard link, an empty folder and a sparse file.
pub(super) fn source_tree(root: &Path) {
    let long = root.join(format!("{}/{}", "deep".repeat(30), "n".repeat(120)));
    fs::create_dir_all(long.parent().unwrap()).unwrap();
    fs::write(&long, b"long name").unwrap();
    fs::write(root.join("plain.txt"), b"plain\n").unwrap();
    fs::write(root.join("Привет – ünïcode.txt"), b"unicode").unwrap();
    fs::create_dir(root.join("empty")).unwrap();
    std::os::unix::fs::symlink("plain.txt", root.join("link")).unwrap();
    fs::hard_link(root.join("plain.txt"), root.join("hard.txt")).unwrap();
    let mut sparse = fs::File::create(root.join("sparse.bin")).unwrap();
    sparse.seek(SeekFrom::Start(1 << 20)).unwrap();
    sparse.write_all(b"middle").unwrap();
    sparse.set_len(4 << 20).unwrap();
}

/// Every file under `root` with its bytes, and every link with its target.
pub(super) fn tree(root: &Path) -> Vec<(String, Vec<u8>)> {
    let mut found = Vec::new();
    let mut stack = vec![PathBuf::new()];
    while let Some(relative) = stack.pop() {
        for item in fs::read_dir(root.join(&relative)).unwrap() {
            let item = item.unwrap();
            let path = relative.join(item.file_name());
            let kind = item.file_type().unwrap();
            let name = path.to_string_lossy().into_owned();
            if kind.is_symlink() {
                let target = fs::read_link(root.join(&path)).unwrap();
                found.push((format!("{name} ->"), target.as_os_str().as_encoded_bytes().to_vec()));
            } else if kind.is_dir() {
                found.push((format!("{name}/"), Vec::new()));
                stack.push(path);
            } else {
                found.push((name, fs::read(root.join(&path)).unwrap()));
            }
        }
    }
    found.sort();
    found
}

fn run(command: &mut Command) -> bool {
    match command.output() {
        Ok(output) if output.status.success() => true,
        Ok(output) => {
            eprintln!(
                "{command:?} failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            false
        }
        Err(error) => {
            eprintln!("{command:?} did not start: {error}");
            false
        }
    }
}

#[test]
fn archives_from_the_system_tar_extract_to_the_same_tree() {
    let Some((tar, gnu)) = system_tar() else {
        eprintln!("skipped: no tar program on this machine");
        return;
    };
    let folder = Folder::new();
    let source = folder.path("source");
    fs::create_dir(&source).unwrap();
    source_tree(&source);
    let expected = tree(&source);
    let mut cases: Vec<(&str, Vec<&str>, &str)> = if gnu {
        vec![
            ("gnu.tar", vec!["--format=gnu", "-S"], "tar-gnu"),
            ("posix.tar", vec!["--format=posix", "-S"], "tar-pax"),
            (
                "posix10.tar",
                vec!["--format=posix", "-S", "--sparse-version=1.0"],
                "tar-pax",
            ),
            ("posix.tar.gz", vec!["--format=posix", "-z"], "tar-pax"),
            ("gnu.tar.xz", vec!["--format=gnu", "-J"], "tar-gnu"),
            ("gnu.tar.bz2", vec!["--format=gnu", "-j"], "tar-gnu"),
        ]
    } else {
        vec![
            ("pax.tar", vec!["--format=pax"], "tar-pax"),
            ("gnutar.tar", vec!["--format=gnutar"], "tar-gnu"),
            ("pax.tgz", vec!["--format=pax", "-z"], "tar-pax"),
            ("pax.tar.xz", vec!["--format=pax", "-J"], "tar-pax"),
        ]
    };
    if gnu {
        cases.push(("posix.tar.zst", vec!["--format=posix", "--zstd"], "tar-pax"));
    }
    for (name, options, format) in cases {
        let archive = folder.path(name);
        let mut command = Command::new(&tar);
        command
            .arg("-cf")
            .arg(&archive)
            .args(&options)
            .arg("-C")
            .arg(&source)
            .arg(".");
        if !run(&mut command) {
            continue;
        }
        let snapshot = open(&archive).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(snapshot.capabilities().format.id, format, "{name}");
        let output = folder.path(&format!("{name}-out"));
        let report = extract_archive(
            &snapshot,
            &ExtractionSelection::All,
            &output,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(report.status, ExtractionStatus::Completed, "{name}");
        assert_eq!(tree(&output), expected, "{name}");
    }
}
