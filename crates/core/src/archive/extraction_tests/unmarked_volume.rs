//! A volume without extended attributes gets them in a `._` file beside the
//! real one, and a server can refuse such names, as Samba does with
//! `veto files = /._*/`. An archive can cause the same error for one of its
//! files, with a folder that has the name of the `._` file.

use super::*;

/// Extract a downloaded archive to a real volume without extended
/// attributes: set `ARCFORGE_FAT_TEST_DIR` to an empty folder on exFAT or
/// FAT, or on a share that refuses `._` files, and run the ignored tests.
/// On the share no file can have the mark, and a warning says so. On FAT
/// only the one file is refused, and it must not appear without its mark.
#[test]
#[ignore = "needs ARCFORGE_FAT_TEST_DIR, a folder on a volume without extended attributes"]
fn volume_that_refuses_the_mark_keeps_the_files() {
    let root = PathBuf::from(
        std::env::var_os("ARCFORGE_FAT_TEST_DIR").expect("ARCFORGE_FAT_TEST_DIR is set"),
    );
    let folder = root.join(format!("arcforge-mark-{}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    let probe = folder.join("probe.txt");
    fs::write(&probe, b"probe").unwrap();
    let refuses_all = match rustix::fs::setxattr(
        &probe,
        "com.apple.quarantine",
        marks::VALUE,
        rustix::fs::XattrFlags::empty(),
    ) {
        Ok(()) => false,
        Err(rustix::io::Errno::PERM | rustix::io::Errno::ACCESS) => true,
        Err(error) => panic!("another kind of volume: {error}"),
    };
    fs::remove_file(&probe).unwrap();
    let extract = |entries: &[Entry], name: &str| {
        let fixture = Fixture::new(entries);
        assert!(marks::set(&fixture.archive()));
        let out = folder.join(name);
        let report = extract_archive_with(
            &fixture.snapshot(),
            &ExtractionSelection::All,
            &out,
            &ExtractionOptions::default(),
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        // The archive keeps its own mark.
        assert_eq!(
            marks::get(&fixture.archive()).as_deref(),
            Some(marks::VALUE)
        );
        (out, report)
    };

    let (out, report) = extract(
        &[
            Entry::file("guide.txt", b"guide"),
            Entry::file("docs/inner.txt", b"inner"),
        ],
        "plain",
    );
    assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
    assert_eq!(fs::read(out.join("guide.txt")).unwrap(), b"guide");
    assert_eq!(fs::read(out.join("docs/inner.txt")).unwrap(), b"inner");
    if refuses_all {
        assert_eq!(report.download_mark, DownloadMarkOutcome::NotStored);
        assert_eq!(report.warnings, [EXTRACTED_MARK_NOT_KEPT]);
        assert_eq!(marks::get(&out.join("guide.txt")), None);
    } else {
        assert_eq!(report.download_mark, DownloadMarkOutcome::Kept);
        assert_eq!(
            marks::get(&out.join("guide.txt")).as_deref(),
            Some(marks::VALUE)
        );
    }

    if !refuses_all {
        let (out, report) = extract(
            &[
                Entry::directory("._run.command/"),
                Entry::file("run.command", b"#!/bin/sh\n"),
                Entry::file("other.command", b"#!/bin/sh\n"),
            ],
            "tricked",
        );
        assert_eq!(report.status, ExtractionStatus::Failed, "{report:?}");
        assert!(
            matches!(&report.error, Some(ArchiveError::Io(reason)) if reason.contains("quarantine")),
            "{report:?}"
        );
        assert_eq!(report.files_written, 0);
        assert_eq!(fs::read(out.join("run.command")).unwrap_or_default(), b"");
    }
    // Nothing that was written to find this out stays.
    let left = fs::read_dir(&folder)
        .unwrap()
        .map(|item| item.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.contains("arcforge-mark"))
        .collect::<Vec<_>>();
    assert!(left.is_empty(), "{left:?}");
    fs::remove_dir_all(&folder).unwrap();
}
