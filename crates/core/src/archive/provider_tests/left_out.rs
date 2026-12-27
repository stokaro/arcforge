//! A new archive names what it does not have of its inputs and what it has
//! in another way (#1153).

use std::collections::BTreeMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::super::rar::{RarVersion, RarWriteOptions};
use super::super::sevenz::SevenZipWriteOptions;
use super::super::tar::{TarVariant, TarWriteOptions, create_tar_report};
use super::super::wim::WimWriteOptions;
use super::filtered_inputs::rules;
use super::no_hard_links::plan;
use super::*;
use crate::archive::{
    CreateReport, CreatedFiles, InputSkip, NoteKind, create_archive_files,
    plan_filtered_archive_inputs,
};

const USTAR: TarWriteOptions = TarWriteOptions {
    variant: TarVariant::Ustar,
    compression: None,
};

fn write(path: &Path, seconds: i64) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, b"data").unwrap();
    let distance = Duration::from_secs(seconds.unsigned_abs());
    let time = if seconds < 0 {
        UNIX_EPOCH - distance
    } else {
        UNIX_EPOCH + distance
    };
    let file = OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(time).unwrap();
}

fn create(
    inputs: &NewArchiveInputs,
    destination: &Path,
    format: CreateFormat,
    skip_problems: bool,
) -> Result<CreateReport, ArchiveError> {
    create_archive_files(
        inputs,
        destination,
        &CreateOptions {
            format,
            skip_problems,
            ..CreateOptions::default()
        },
        None,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .map(|CreatedFiles { report, .. }| report)
}

/// The paths that a report leaves out, with the name of each reason.
fn left_out(report: &CreateReport) -> Vec<(&str, String)> {
    let named = |reason: &InputSkip| {
        let reason = serde_json::to_value(reason).unwrap();
        reason["kind"].as_str().unwrap().to_owned()
    };
    let items = report.left_out.iter();
    items
        .map(|item| (item.path.as_str(), named(&item.reason)))
        .collect()
}

fn notes(report: &CreateReport) -> Vec<(&str, &NoteKind)> {
    let notes = report.notes.iter();
    notes.map(|item| (item.path.as_str(), &item.note)).collect()
}

fn formats() -> [(&'static str, CreateFormat); 8] {
    [
        ("a.zip", CreateFormat::Zip),
        (
            "a.7z",
            CreateFormat::SevenZip(SevenZipWriteOptions::level(1)),
        ),
        (
            "pax.tar",
            CreateFormat::Tar(TarWriteOptions {
                variant: TarVariant::Pax,
                compression: None,
            }),
        ),
        ("ustar.tar", CreateFormat::Tar(USTAR)),
        ("a.rar", CreateFormat::Rar(RarWriteOptions::default())),
        (
            "old.rar",
            CreateFormat::Rar(RarWriteOptions {
                version: RarVersion::Rar4,
                ..RarWriteOptions::default()
            }),
        ),
        ("a.wim", CreateFormat::Wim(WimWriteOptions::default())),
        ("a.cab", CreateFormat::Cab),
    ]
}

#[cfg(unix)]
#[test]
fn a_report_names_links_and_pipes_that_the_archive_does_not_have() {
    use std::os::unix::fs::symlink;
    let place = TempArchive::new(b"");
    let root = place.directory.join("in");
    write(&root.join("file.txt"), 1_700_000_000);
    write(&root.join("cache/old.tmp"), 1_700_000_000);
    symlink("file.txt", root.join("link")).unwrap();
    let made = std::process::Command::new("mkfifo")
        .arg(root.join("pipe"))
        .status()
        .unwrap();
    assert!(made.success());
    let inputs = plan(std::slice::from_ref(&root));
    for (name, format) in formats() {
        let report = create(&inputs, &place.directory.join(name), format, false).unwrap();
        let pipe = ("in/pipe", "special".to_owned());
        let expected = if format.stores_links() {
            vec![pipe]
        } else {
            vec![("in/link", "link".to_owned()), pipe]
        };
        assert_eq!(left_out(&report), expected, "{name}");
        assert_eq!(report.skipped, expected.len(), "{name}");
        assert!(!report.is_complete());
        assert_eq!(notes(&report), [], "{name}");
    }
    // The way of the CLI for a TAR, which keeps no list of the inputs.
    let (report, _) = create_tar_report(
        std::slice::from_ref(&root),
        &place.directory.join("cli.tar"),
        &TarWriteOptions::default(),
        false,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(left_out(&report), [("in/pipe", "special".to_owned())]);
}

/// What the user chose to leave out is no loss.
#[test]
fn a_filter_leaves_an_archive_complete() {
    let place = TempArchive::new(b"");
    let root = place.directory.join("in");
    write(&root.join("file.txt"), 1_700_000_000);
    write(&root.join("cache/old.tmp"), 1_700_000_000);
    let filter = rules(serde_json::json!({
        "version": 1, "include": {"name": {"test": "glob", "value": "*.txt"}}
    }));
    let inputs = plan_filtered_archive_inputs(
        std::slice::from_ref(&root),
        Some(&filter),
        &InputLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let report = create(
        &inputs,
        &place.directory.join("a.zip"),
        CreateFormat::Zip,
        false,
    )
    .unwrap();
    assert!(report.is_complete());
    assert_eq!(left_out(&report), []);
    assert!(report.skipped > 0);
}

/// Without permission to skip problems nothing is written, and with it only
/// the items stay out that the format cannot hold.
#[test]
fn what_ustar_and_cab_cannot_hold_stays_out_with_a_reason() {
    let place = TempArchive::new(b"");
    let root = place.directory.join("in");
    write(&root.join("file.txt"), 1_700_000_000);
    let long = format!("{}.txt", "n".repeat(120));
    write(&root.join(&long), 1_700_000_000);
    let deep = format!("deep/{0}/{0}/{0}", "d".repeat(90));
    write(&root.join(&deep).join("a.txt"), 1_700_000_000);
    fs::create_dir_all(root.join("empty/inside")).unwrap();
    let inputs = plan(std::slice::from_ref(&root));
    let path = |name: &str| format!("in/{name}");
    let cases = [
        (
            "ustar.tar",
            CreateFormat::Tar(USTAR),
            vec![
                path(&format!("{deep}/")),
                path(&format!("{deep}/a.txt")),
                path(&long),
            ],
        ),
        (
            "a.cab",
            CreateFormat::Cab,
            // The folders of a file that stays out are empty then.
            vec![
                path("deep/"),
                path(&format!("deep/{}/", "d".repeat(90))),
                path(&format!("deep/{0}/{0}/", "d".repeat(90))),
                path(&format!("{deep}/")),
                path(&format!("{deep}/a.txt")),
                path("empty/"),
                path("empty/inside/"),
            ],
        ),
    ];
    for (name, format, expected) in cases {
        let output = place.directory.join(name);
        let refused = create(&inputs, &output, format, false).unwrap_err();
        assert!(
            matches!(refused, ArchiveError::InputUnavailable { .. }),
            "{name}: {refused}"
        );
        assert!(!output.exists(), "{name}");
        let report = create(&inputs, &output, format, true).unwrap();
        let mut found: Vec<&str> = report.left_out.iter().map(|item| &*item.path).collect();
        found.sort_unstable();
        let mut expected: Vec<&str> = expected.iter().map(String::as_str).collect();
        expected.sort_unstable();
        assert_eq!(found, expected, "{name}");
        for item in &report.left_out {
            assert!(
                matches!(item.reason, InputSkip::NotStorable { .. }),
                "{name}"
            );
        }
    }
    let (report, _) = create_tar_report(
        std::slice::from_ref(&root),
        &place.directory.join("cli.tar"),
        &USTAR,
        true,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.left_out.len(), 3);
}

/// The time of each file in the archive, in seconds since 1970.
fn times(path: &Path) -> BTreeMap<String, Option<i64>> {
    let snapshot = open_archive(
        path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let entries = snapshot.entries.iter();
    entries
        .filter(|entry| !entry.is_directory)
        .map(|entry| {
            let time = entry.modified_time;
            (
                entry.name.display.clone(),
                time.utc_seconds.or(time.dos_seconds),
            )
        })
        .collect()
}

const Y1960: i64 = -315_619_200;
const Y2040: i64 = 2_208_988_800;
const Y2300: i64 = 10_413_792_000;

#[test]
fn a_time_that_the_format_cannot_hold_is_noted() {
    let place = TempArchive::new(b"");
    let root = place.directory.join("in");
    write(&root.join("now"), 1_700_000_000);
    write(&root.join("y1960"), Y1960);
    write(&root.join("y2040"), Y2040);
    write(&root.join("y2300"), Y2300);
    if fs::metadata(root.join("y2300"))
        .unwrap()
        .modified()
        .unwrap()
        != UNIX_EPOCH + Duration::from_secs(Y2300 as u64)
    {
        return; // The disk of the test does not hold the time itself.
    }
    let inputs = plan(std::slice::from_ref(&root));
    let nearest = [
        ("in/y1960", &NoteKind::TimeNearest),
        ("in/y2300", &NoteKind::TimeNearest),
    ];
    for (name, format) in formats() {
        let output = place.directory.join(name);
        if name == "ustar.tar" {
            let refused = create(&inputs, &output, format, false).unwrap_err();
            assert!(refused.to_string().contains("in/y1960"), "{refused}");
        }
        let report = create(&inputs, &output, format, true).unwrap();
        assert!(report.is_complete(), "{name}");
        let exact = [Some(Y1960), Some(Y2040), Some(Y2300)];
        let found = times(&output);
        let found = ["in/y1960", "in/y2040", "in/y2300"].map(|name| found[name]);
        match name {
            "ustar.tar" => {
                assert_eq!(notes(&report), nearest, "{name}");
                assert_eq!(found, [Some(0), Some(Y2040), Some(8_589_934_591)]);
            }
            "a.cab" => assert_eq!(notes(&report), nearest, "{name}"),
            "old.rar" => {
                let lost = nearest.map(|(name, _)| (name, &NoteKind::TimeLeftOut));
                assert_eq!(notes(&report), lost, "{name}");
            }
            _ => {
                assert_eq!(notes(&report), [], "{name}");
                assert_eq!(found, exact, "{name}");
            }
        }
    }
}

/// The exact time of a ZIP decides what is newer, and comes back to the disk.
#[test]
fn a_zip_keeps_a_time_of_1960_for_keep_newer_and_for_the_disk() {
    let place = TempArchive::new(b"");
    let root = place.directory.join("in");
    write(&root.join("old"), Y1960);
    let output = place.directory.join("a.zip");
    create(
        &plan(std::slice::from_ref(&root)),
        &output,
        CreateFormat::Zip,
        false,
    )
    .unwrap();
    let snapshot = open_archive(
        &output,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let extract = |into: &Path, options: &ExtractionOptions| {
        extract_archive_with(
            &snapshot,
            &ExtractionSelection::All,
            into,
            options,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap()
    };
    let modified = |path: &Path| fs::metadata(path).unwrap().modified().unwrap();
    let y1960: SystemTime = UNIX_EPOCH - Duration::from_secs(Y1960.unsigned_abs());
    let restored = place.directory.join("out");
    extract(
        &restored,
        &ExtractionOptions {
            preserve_metadata: true,
            ..ExtractionOptions::default()
        },
    );
    assert_eq!(modified(&restored.join("in/old")), y1960);
    // A file of 1970 on the disk is newer than the one in the archive. The
    // nearest DOS time, 1980, would say the opposite.
    let existing = place.directory.join("existing");
    write(&existing.join("in/old"), 86_400);
    let report = extract(
        &existing,
        &ExtractionOptions {
            placement: Placement::ExistingDirectory,
            files: ConflictChoice::KeepNewer,
            folders: ConflictChoice::Merge,
            ..ExtractionOptions::default()
        },
    );
    assert!(report.replaced.is_empty(), "{:?}", report.replaced);
    assert_eq!(report.skipped.len(), 1);
}
