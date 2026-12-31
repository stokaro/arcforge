//! A volume without extended attributes gets them in a `._` file beside the
//! real one, and a server can refuse such names, as Samba does with
//! `veto files = /._*/`.

use super::*;

/// Extract a downloaded archive to a real volume that refuses the mark: set
/// `ARCFORGE_FAT_TEST_DIR` to an empty folder on exFAT or FAT, or on a share
/// that vetoes `._` files, and run the ignored tests. On FAT a folder that
/// has the name of the `._` file causes the same refusal.
#[test]
#[ignore = "needs ARCFORGE_FAT_TEST_DIR, a folder on a volume without extended attributes"]
fn volume_that_refuses_the_mark_keeps_the_files() {
    let root = PathBuf::from(
        std::env::var_os("ARCFORGE_FAT_TEST_DIR").expect("ARCFORGE_FAT_TEST_DIR is set"),
    );
    let folder = root.join(format!("arcforge-mark-{}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    // A share that vetoes these names refuses the folder too.
    let _ = fs::create_dir(folder.join("._guide.txt"));
    let probe = folder.join("guide.txt");
    fs::write(&probe, b"probe").unwrap();
    assert_eq!(
        rustix::fs::setxattr(
            &probe,
            "com.apple.quarantine",
            marks::VALUE,
            rustix::fs::XattrFlags::empty(),
        ),
        Err(rustix::io::Errno::PERM),
        "the volume stores the mark"
    );
    fs::remove_file(&probe).unwrap();

    let fixture = Fixture::new(&[
        Entry::file("guide.txt", b"guide"),
        Entry::file("docs/inner.txt", b"inner"),
    ]);
    assert!(marks::set(&fixture.archive()));
    let options = ExtractionOptions {
        placement: Placement::ExistingDirectory,
        ..ExtractionOptions::default()
    };
    let report = extract_archive_with(
        &fixture.snapshot(),
        &ExtractionSelection::All,
        &folder,
        &options,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
    assert_eq!(report.download_mark, DownloadMarkOutcome::NotStored);
    assert_eq!(report.warnings, [EXTRACTED_MARK_NOT_KEPT]);
    assert_eq!(fs::read(folder.join("guide.txt")).unwrap(), b"guide");
    assert_eq!(fs::read(folder.join("docs/inner.txt")).unwrap(), b"inner");
    assert_eq!(marks::get(&folder.join("guide.txt")), None);
    // The archive keeps its own mark.
    assert_eq!(
        marks::get(&fixture.archive()).as_deref(),
        Some(marks::VALUE)
    );
    fs::remove_dir_all(&folder).unwrap();
}
