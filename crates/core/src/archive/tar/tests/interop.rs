//! Archives written by the system's tar: GNU tar on Linux, bsdtar on macOS.
//! Skipped, with a message, where neither is installed.

#![cfg(unix)]

use std::fs;
use std::io::{Seek, SeekFrom, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

use super::super::super::{
    CancellationToken, ExtractionLimits, ExtractionSelection, ExtractionStatus, extract_archive,
};
use super::fixtures::{Folder, open, system_tar, tree};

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

/// Check that `file` under `root` came out with mode 0640, `days` with 0750,
/// and `file` with the sample's time: 1,700,000,000 seconds and `micros`
/// microseconds. Microseconds, since not every file system keeps more.
fn assert_promised(root: &Path, file: &str, micros: u32, name: &str) {
    let metadata = fs::metadata(root.join(file)).unwrap();
    assert_eq!(metadata.permissions().mode() & 0o7777, 0o640, "{name}");
    let days = fs::metadata(root.join("days")).unwrap();
    assert_eq!(days.permissions().mode() & 0o7777, 0o750, "{name}");
    let modified = metadata
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap();
    assert_eq!(modified.as_secs(), 1_700_000_000, "{name}");
    assert_eq!(modified.subsec_micros(), micros, "{name}");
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

#[test]
fn archives_arcforge_writes_and_saves_extract_with_the_system_tar() {
    use std::collections::BTreeSet;
    use std::sync::Arc;

    use super::super::super::stream::StreamFormat;
    use super::super::super::{
        ArchiveEdits, NO_STAGED_FILES, Renames, SaveTarget, StreamLimits, Utf8Conversions,
        create_archive, save_archive,
    };
    use super::super::TarVariant;
    use super::write::{plan, sample, tar_options};

    let Some((tar, gnu)) = system_tar() else {
        eprintln!("skipped: no tar program on this machine");
        return;
    };
    let short_folder = Folder::new();
    let short = sample(&short_folder, false);
    let long_folder = Folder::new();
    let long = sample(&long_folder, true);
    // Modes the reader must restore with -p; sample() gives readings.csv a
    // time with a fraction of a second.
    for root in [&short, &long] {
        fs::set_permissions(root.join("readings.csv"), fs::Permissions::from_mode(0o640)).unwrap();
        fs::set_permissions(root.join("days"), fs::Permissions::from_mode(0o750)).unwrap();
    }
    let folder = Folder::new();
    let cases = [
        (TarVariant::Ustar, None, &short),
        (TarVariant::Pax, None, &long),
        (TarVariant::Gnu, None, &long),
        (TarVariant::Pax, Some(StreamFormat::Gzip), &long),
        (TarVariant::Gnu, Some(StreamFormat::Xz), &long),
        (TarVariant::Pax, Some(StreamFormat::Bzip2), &long),
        (TarVariant::Pax, Some(StreamFormat::Zstd), &long),
    ];
    for (variant, compression, source) in cases {
        let options = tar_options(variant, compression);
        let name = format!("{}.{}", variant.id(), options.format.extension());
        let archive = folder.path(&name);
        create_archive(
            &plan(std::slice::from_ref(source)),
            &archive,
            &options,
            &StreamLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap_or_else(|error| panic!("{name}: {error}"));
        // GNU tar runs the zstd program; bsdtar decodes it itself.
        if gnu
            && compression == Some(StreamFormat::Zstd)
            && !run(Command::new("zstd").arg("--version"))
        {
            continue;
        }
        let output = folder.path(&format!("{name}-out"));
        fs::create_dir(&output).unwrap();
        let listed = Command::new(&tar)
            .arg("-tvf")
            .arg(&archive)
            .output()
            .unwrap();
        assert!(
            listed.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&listed.stderr)
        );
        assert!(
            listed.stderr.is_empty(),
            "{name}: {}",
            String::from_utf8_lossy(&listed.stderr)
        );
        assert!(
            run(Command::new(&tar)
                .arg("-xpf")
                .arg(&archive)
                .arg("-C")
                .arg(&output)),
            "{name}"
        );
        assert_eq!(tree(&output.join("Field Notes")), tree(source), "{name}");
        // The promised metadata: modes, and the time to the nanosecond in
        // PAX or to the second in USTAR and GNU.
        let fraction = if variant == TarVariant::Pax {
            123_456
        } else {
            0
        };
        assert_promised(&output.join("Field Notes"), "readings.csv", fraction, &name);
    }

    // An archive the system tar wrote, saved with a rename and a deletion.
    let written = folder.path("system.tar.gz");
    let mut command = Command::new(&tar);
    command.arg("-czf").arg(&written);
    if gnu {
        command.args(["--format=posix", "--pax-option=ARCFORGE.note=kept"]);
    } else {
        command.arg("--format=pax");
    }
    command
        .arg("-C")
        .arg(long.parent().unwrap())
        .arg("Field Notes");
    assert!(run(&mut command));
    let source = open(&written).unwrap();
    let find = |name: &str| {
        source
            .entries
            .iter()
            .find(|entry| entry.name.display == name)
            .unwrap_or_else(|| panic!("no {name}"))
            .id
    };
    let removed = BTreeSet::from([find("Field Notes/days/noise.bin")]);
    let renamed = Renames::from([(
        find("Field Notes/readings.csv"),
        Arc::<str>::from("Field Notes/renamed readings.csv"),
    )]);
    let saved_path = folder.path("saved.tar.gz");
    let conversions = Utf8Conversions::new();
    let saved = save_archive(
        &source,
        ArchiveEdits {
            removed: &removed,
            renamed: &renamed,
            utf8: &conversions,
            archive_comment: None,
            new_folders: &super::super::super::editing::NO_NEW_FOLDERS,
            files: &NO_STAGED_FILES,
        },
        SaveTarget::NewFile(&saved_path),
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    if gnu {
        let entry = saved
            .snapshot
            .entries
            .iter()
            .find(|entry| entry.name.display == "Field Notes/renamed readings.csv")
            .unwrap();
        // GNU tar writes the option as a global record: the save keeps
        // the global header, which still applies to the member.
        let details = super::super::super::entry_properties(&saved.snapshot, entry).format_details;
        assert!(
            details
                .iter()
                .any(|detail| detail.label == "PAX global records"),
            "{details:?}"
        );
        let archive = super::super::super::archive_properties(
            &saved.snapshot,
            &std::collections::BTreeSet::new(),
            &std::collections::BTreeSet::new(),
            &CancellationToken::new(),
        )
        .unwrap()
        .format_details;
        assert!(
            archive
                .iter()
                .any(|detail| detail.label == "PAX global records"
                    && detail.value.contains("ARCFORGE.note")),
            "{archive:?}"
        );
    }
    let output = folder.path("saved-out");
    fs::create_dir(&output).unwrap();
    assert!(run(Command::new(&tar)
        .arg("-xpzf")
        .arg(&saved_path)
        .arg("-C")
        .arg(&output)));
    // The system tar wrote PAX, so the renamed file keeps its fraction.
    assert_promised(
        &output.join("Field Notes"),
        "renamed readings.csv",
        123_456,
        "saved",
    );
    let mut expected = tree(&long);
    expected.retain(|(name, _)| name != "days/noise.bin");
    for item in &mut expected {
        if item.0 == "readings.csv" {
            item.0 = "renamed readings.csv".into();
        }
    }
    expected.sort();
    assert_eq!(tree(&output.join("Field Notes")), expected);
}
