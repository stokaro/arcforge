//! Files that were just written to a network volume go into a new archive
//! at the first try, and one that is written while the archive is made is
//! still reported (#1064). See `network_times`.

use std::time::SystemTime;

use super::super::network_flush::{Volume, test_volume};
use super::super::network_times::test_server;
use super::*;

/// Plan `paths`, run `then`, and make a ZIP of the plan.
fn planned_then(
    paths: &[PathBuf],
    output: &Path,
    then: impl FnOnce(),
) -> Result<CreatedArchive, ArchiveError> {
    let inputs = super::no_hard_links::plan(paths);
    then();
    super::no_hard_links::create(&inputs, output, CreateFormat::Zip)
}

fn is_reported(result: Result<CreatedArchive, ArchiveError>, files: &[PathBuf], case: &str) {
    let report = result
        .unwrap_or_else(|error| panic!("{case}: {error}"))
        .report;
    let changed: Vec<_> = report.changed().collect();
    assert_eq!(changed.len(), files.len(), "{case}: {changed:?}");
    for file in files {
        let name = file.file_name().unwrap().to_str().unwrap();
        assert!(
            changed.iter().any(|path| path.ends_with(name)),
            "{case}: {changed:?}"
        );
    }
}

/// A folder with a file in it, and a file beside it, both just written. The
/// server gives them times of its own `apart` later once they are opened.
fn written(root: &Path, apart: Duration) -> (Vec<PathBuf>, [PathBuf; 2]) {
    let folder = root.join("folder");
    fs::create_dir(&folder).unwrap();
    let files = [folder.join("inside.txt"), root.join("beside.txt")];
    for file in &files {
        fs::write(file, b"just written").unwrap();
        let time = fs::metadata(file).unwrap().modified().unwrap();
        test_server::will_set(file, time + apart);
    }
    (vec![folder, files[1].clone()], files)
}

#[test]
fn a_file_that_was_just_written_to_a_network_volume_is_added_at_once() {
    let _volume = test_volume::set(Volume::Network);
    // Also where the clock of the server is an hour ahead.
    for apart in [Duration::from_millis(3), Duration::from_secs(3600)] {
        let root = TempArchive::new(b"");
        let (sources, files) = written(&root.directory, apart);
        let output = root.directory.join("new.zip");
        let created = planned_then(&sources, &output, || {
            assert_eq!(test_server::pending(), 0, "the plan asked the server");
        })
        .unwrap();
        assert_eq!(created.report.files, 2);
        // The archive has the time of the server.
        for entry in created.snapshot.entries.iter() {
            let Some(file) = files.iter().find(|file| {
                entry
                    .name
                    .display
                    .ends_with(file.file_name().unwrap().to_str().unwrap())
            }) else {
                continue;
            };
            let time = fs::metadata(file).unwrap().modified().unwrap();
            let seconds = time
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_secs();
            assert_eq!(entry.modified_time.utc_seconds, Some(seconds as i64));
        }
    }
}

#[test]
fn a_file_that_changes_while_the_archive_is_made_is_reported_on_a_network_volume() {
    let _volume = test_volume::set(Volume::Network);
    for (case, data) in [
        ("another size", &b"written once more"[..]),
        ("the same size", b"JUST WRITTEN"),
    ] {
        let root = TempArchive::new(b"");
        let (sources, files) = written(&root.directory, Duration::from_millis(3));
        for (index, file) in files.iter().enumerate() {
            let output = root.directory.join(format!("{index}.zip"));
            let result = planned_then(&sources, &output, || {
                std::thread::sleep(Duration::from_millis(20));
                fs::write(file, data).unwrap();
            });
            is_reported(result, std::slice::from_ref(file), case);
        }
    }
}

/// Nothing is asked for a file on a local disk, and an older file on a
/// network volume is not opened either: a big folder is planned as fast as
/// before.
#[test]
fn only_a_fresh_file_on_a_network_volume_is_opened_for_the_plan() {
    let root = TempArchive::new(b"");
    let local = test_volume::set(Volume::Local);
    let (sources, files) = written(&root.directory, Duration::from_millis(3));
    let result = planned_then(&sources, &root.directory.join("new.zip"), || {
        assert_eq!(test_server::pending(), 2);
    });
    // Here the time of the file did change after the plan.
    is_reported(result, &files, "a local disk");
    drop(local);

    let _volume = test_volume::set(Volume::Network);
    files.iter().for_each(|file| test_server::asked(file));
    for file in &files {
        let old = SystemTime::now() - Duration::from_secs(3600);
        File::open(file).unwrap().set_modified(old).unwrap();
        test_server::will_set(file, old + Duration::from_millis(3));
    }
    let _ = super::no_hard_links::plan(&sources);
    assert_eq!(test_server::pending(), 2);
    for file in &files {
        test_server::asked(file);
    }
}

/// Run on a real volume: set `ARCFORGE_FAT_TEST_DIR` to a folder on an SMB
/// or NFS share.
#[test]
#[ignore = "needs ARCFORGE_FAT_TEST_DIR, a folder on a network volume"]
fn network_volume_inputs() {
    let root = PathBuf::from(
        std::env::var_os("ARCFORGE_FAT_TEST_DIR").expect("ARCFORGE_FAT_TEST_DIR is set"),
    )
    .join(format!("arcforge-inputs-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let mut failed = Vec::new();
    // The writer opens the files at once, and after the client has asked the
    // server for their attributes again.
    for (round, wait) in [0, 0, 0, 1_500, 3_500].into_iter().enumerate() {
        let folder = root.join(format!("{round}"));
        fs::create_dir_all(folder.join("inner")).unwrap();
        fs::write(folder.join("small.txt"), b"small").unwrap();
        fs::write(folder.join("inner/large.bin"), vec![round as u8; 5_000_000]).unwrap();
        for part in 0..3 {
            let mut file = File::options()
                .create(true)
                .append(true)
                .open(folder.join("inner/appended.txt"))
                .unwrap();
            writeln!(file, "part {part}").unwrap();
        }
        let output = root.join(format!("{round}.zip"));
        let result = planned_then(std::slice::from_ref(&folder), &output, || {
            // A second look must not change what the first plan holds.
            let _ = super::no_hard_links::plan(std::slice::from_ref(&folder));
            std::thread::sleep(Duration::from_millis(wait));
        });
        match result {
            Ok(created) => {
                assert_eq!(created.report.files, 3);
                // The new document is read again later.
                std::thread::sleep(Duration::from_millis(wait));
                super::no_hard_links::tests_clean(&created.snapshot, "the new archive");
            }
            Err(error) => failed.push(format!("round {round}, {wait} ms: {error}")),
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");

    let file = root.join("changing.txt");
    for data in [&b"another size"[..], b"PLANNED"] {
        for wait in [0, 3_500] {
            fs::write(&file, b"planned").unwrap();
            let output = root.join("changed.zip");
            let result = planned_then(std::slice::from_ref(&file), &output, || {
                std::thread::sleep(Duration::from_millis(20));
                fs::write(&file, data).unwrap();
                std::thread::sleep(Duration::from_millis(wait));
            });
            is_reported(result, std::slice::from_ref(&file), "a real volume");
        }
    }
    super::no_hard_links::remove_tree(&root);
}
