//! Kill a real extraction worker in the middle of a new file, then retry.
//! Only the parent owns the temporary directory and its cleanup.

use std::io::Write;
use std::process::Command;

use super::*;

const FIRST: &[u8] = b"ready\n";
const LAST: &[u8] = b"last\n";

fn output(parent: &Path) -> PathBuf {
    // A user-chosen directory can contain a literal newline on Unix.
    // In archive entries the portable policy rejects it on every OS.
    parent.join(if cfg!(unix) {
        "work\nnotes"
    } else {
        "work notes"
    })
}

#[test]
fn extraction_writer() {
    let Some(archive) = std::env::var_os("ARCFORGE_INTERRUPTED_EXTRACTION_FIXTURE") else {
        return;
    };
    let archive = Path::new(&archive);
    let cancel = CancellationToken::new();
    let snapshot = open_archive(
        archive,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &cancel,
    )
    .unwrap();
    let destination = output(archive.parent().unwrap());
    let result = extract_archive(
        &snapshot,
        &ExtractionSelection::All,
        &destination,
        &ExtractionLimits::default(),
        &cancel,
        &mut |progress| {
            if progress.completed_entries == 1 && progress.bytes_written > FIRST.len() as u64 {
                println!("WRITTEN {}", progress.bytes_written);
                std::io::stdout().flush().unwrap();
                // The parent holds the pipe until it kills us. If it exits
                // early, the reader gets EOF instead of orphaning a writer.
                let _ = std::io::stdin().read_line(&mut String::new());
                panic!("writer resumed without being stopped");
            }
        },
    );
    panic!("expected to stop partway through the second entry: {result:?}");
}

fn names(path: &Path) -> BTreeSet<String> {
    fs::read_dir(path)
        .unwrap()
        .map(|item| item.unwrap().file_name().into_string().unwrap())
        .collect()
}

#[test]
fn interrupted_extraction_preserves_the_exact_prefix_and_retries_only_on_request() {
    let middle: Vec<_> = (0..256 * 1024).map(|i| (i % 251) as u8).collect();
    let fixture = Fixture::new(&[
        Entry::file("01.txt", FIRST),
        Entry::file("02.bin", &middle),
        Entry::file("03.txt", LAST),
    ]);
    let archive = fixture.archive();
    let original = fs::read(&archive).unwrap();
    let directory = output(&fixture.0);
    let mut writer = Command::new(std::env::current_exe().unwrap());
    writer
        .args([
            "--exact",
            "archive::extraction::tests::interrupted::extraction_writer",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("ARCFORGE_INTERRUPTED_EXTRACTION_FIXTURE", &archive);
    let count = crate::archive::interrupted_writer::kill_at(&mut writer, "WRITTEN ", |bytes| {
        bytes.parse::<usize>().expect("a single byte count")
    });
    let prefix = count.checked_sub(FIRST.len()).unwrap();
    assert!(prefix > 0 && prefix < middle.len());
    let interrupted = || {
        assert_eq!(
            names(&directory),
            BTreeSet::from(["01.txt".into(), "02.bin".into()])
        );
        assert_eq!(fs::read(directory.join("01.txt")).unwrap(), FIRST);
        assert_eq!(
            fs::read(directory.join("02.bin")).unwrap(),
            middle[..prefix]
        );
        assert_eq!(fs::read(&archive).unwrap(), original);
    };
    interrupted();

    let snapshot = fixture.snapshot();
    let retry = |options: &ExtractionOptions| {
        extract_archive_with(
            &snapshot,
            &ExtractionSelection::All,
            &directory,
            options,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
    };
    assert!(matches!(
        retry(&ExtractionOptions::default()),
        Err(ArchiveError::DestinationExists(_))
    ));
    interrupted();
    let report = retry(&ExtractionOptions {
        placement: Placement::ExistingDirectory,
        files: ConflictChoice::Replace,
        ..ExtractionOptions::default()
    })
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(report.files_written, 3);
    assert_eq!(
        names(&directory),
        BTreeSet::from(["01.txt".into(), "02.bin".into(), "03.txt".into()])
    );
    assert_eq!(fs::read(directory.join("01.txt")).unwrap(), FIRST);
    assert_eq!(fs::read(directory.join("02.bin")).unwrap(), middle);
    assert_eq!(fs::read(directory.join("03.txt")).unwrap(), LAST);
    assert_eq!(fs::read(&archive).unwrap(), original);
}
