//! Every fixture against what cabextract, 7-Zip and expand.exe extracted.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use super::super::super::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, ConflictChoice,
    ExtractionLimits, ExtractionOptions, ExtractionSelection, IntegrityMode, NameChoice,
    StreamLimits, TestOutcome, TestReport, extract_archive_with, preview_entry, test_archive,
};
use super::fixtures::{Expected, Folder, expected, fixture, open, write_set};

fn test(snapshot: &ArchiveSnapshot, mode: IntegrityMode) -> TestReport {
    test_archive(
        snapshot,
        &BTreeSet::new(),
        mode,
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap()
}

/// The entries in archive order, with the SHA-256 a test computes.
fn found(snapshot: &ArchiveSnapshot) -> Vec<Expected> {
    let report = test(snapshot, IntegrityMode::Sha256);
    let digests: BTreeMap<_, _> = report
        .entries
        .into_iter()
        .map(|entry| (entry.entry_id, entry.sha256))
        .collect();
    snapshot
        .entries
        .iter()
        .map(|entry| Expected {
            path: entry.name.display.clone(),
            size: entry.size,
            sha256: digests[&entry.id].clone().unwrap_or_default(),
        })
        .collect()
}

/// Open the fixture `name`, writing the rest of its set beside it.
fn open_fixture(folder: &Folder, name: &str) -> ArchiveSnapshot {
    let path = match name.strip_suffix("1.cab") {
        Some(stem) if stem.ends_with("-set") => {
            write_set(folder, stem);
            folder.0.join(name)
        }
        _ => folder.write(name, &fixture(name)),
    };
    open(&path).unwrap_or_else(|error| panic!("{name}: {error}"))
}

#[test]
fn every_fixture_lists_and_reads_as_cabextract_does() {
    for (name, wanted) in expected() {
        let folder = Folder::new();
        let snapshot = open_fixture(&folder, name);
        assert_eq!(snapshot.capabilities().format.id, "cab", "{name}");
        assert_eq!(found(&snapshot), wanted, "{name}");
        let report = test(&snapshot, IntegrityMode::Test);
        assert_eq!(report.outcome, TestOutcome::Verified, "{name}: {report:?}");
        assert_eq!(report.verified, wanted.len(), "{name}");
    }
}

/// A set opens from any of its cabinets as the whole set.
#[test]
fn a_set_opens_from_any_of_its_cabinets() {
    let expected = expected();
    for (stem, count) in [
        ("mszip-set", 3),
        ("lzx-set", 3),
        ("none-set", 2),
        ("quantum-set", 3),
    ] {
        let folder = Folder::new();
        let paths = write_set(&folder, stem);
        assert_eq!(paths.len(), count, "{stem}");
        let wanted = &expected
            .iter()
            .find(|(name, _)| *name == format!("{stem}1.cab"))
            .unwrap()
            .1;
        for number in 1..=count {
            let snapshot = open(&folder.0.join(format!("{stem}{number}.cab"))).unwrap();
            assert_eq!(&found(&snapshot), wanted, "{stem}{number}");
            assert_eq!(snapshot.source_files().len(), count, "{stem}{number}");
            assert_eq!(
                snapshot.session.metadata_properties(None).volume_count,
                Some(count as u32)
            );
        }
    }
}

/// Files of one name are files of their own: extraction writes each, the
/// second with a number, where expand.exe keeps the first and cabextract the
/// last. A strict extraction refuses them before writing anything.
#[test]
fn files_of_one_name_are_both_written_or_refused_together() {
    let folder = Folder::new();
    let snapshot = open(&folder.write("duplicates.cab", &fixture("duplicates.cab"))).unwrap();
    assert!(!snapshot.session.later_entries_replace());
    assert!(
        snapshot.entries[1].warnings[0].contains("also occurs at entry 0"),
        "{:?}",
        snapshot.entries[1].warnings
    );
    let extract = |output: &std::path::Path, options: &ExtractionOptions| {
        extract_archive_with(
            &snapshot,
            &ExtractionSelection::All,
            output,
            options,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
    };
    let refused = folder.0.join("refused");
    let strict = ExtractionOptions {
        names: NameChoice::Stop,
        ..ExtractionOptions::default()
    };
    let result = extract(&refused, &strict);
    assert!(
        matches!(&result, Err(ArchiveError::PathCollision { path, .. }) if path == "same.txt"),
        "{result:?}"
    );
    assert!(!refused.exists());
    let flat = ExtractionOptions {
        flatten: true,
        files: ConflictChoice::KeepBoth,
        ..ExtractionOptions::default()
    };
    let sizes: Vec<u64> = snapshot
        .entries
        .iter()
        .map(|entry| entry.recorded_size().unwrap())
        .collect();
    for (name, options) in [("both", ExtractionOptions::default()), ("flat", flat)] {
        let output = folder.0.join(name);
        extract(&output, &options).unwrap();
        for (file, size) in ["same.txt", "same (1).txt"].iter().zip(&sizes) {
            assert_eq!(fs::metadata(output.join(file)).unwrap().len(), *size);
        }
    }
}

/// Extraction writes the paths of the set, separators turned into `/`,
/// with Unicode names as gcab stores them.
#[test]
fn extraction_writes_the_files_of_a_set_and_unicode_names() {
    let folder = Folder::new();
    for (name, file, size) in [
        ("lzx-set1.cab", "docs/readme.txt", 5700),
        ("mszip-set1.cab", "data/zeros.bin", 40_000),
        ("gcab-mszip.cab", "unicode/Привет – naïve.txt", 37),
        ("quantum-set1.cab", "last.txt", 170_173),
        ("quantum-folders.cab", "slots.bin", 2_200_000),
    ] {
        let snapshot = open_fixture(&folder, name);
        let output = folder.0.join(format!("out-{name}"));
        let report = extract_archive_with(
            &snapshot,
            &ExtractionSelection::All,
            &output,
            &ExtractionOptions::default(),
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(report.error, None, "{name}");
        assert_eq!(
            fs::metadata(output.join(file)).unwrap().len(),
            size,
            "{name}"
        );
    }
}

/// A preview reads one file; a file late in a compressed folder decodes
/// the folder up to it.
#[test]
fn previews_read_one_file() {
    let folder = Folder::new();
    for name in [
        "mszip.cab",
        "lzx21.cab",
        "none.cab",
        "reserve.cab",
        "quantum-text.cab",
        "quantum-window10.cab",
    ] {
        let snapshot = open_fixture(&folder, name);
        for entry in &snapshot.entries {
            let preview = preview_entry(
                &snapshot,
                entry.id,
                &ArchiveLimits::default(),
                &CancellationToken::new(),
            )
            .unwrap_or_else(|error| panic!("{name}: {error}"));
            assert_eq!(preview.bytes.len() as u64, entry.size, "{name}");
        }
    }
}

/// The signature after a signed cabinet is named, and not checked; it is
/// not taken for data after the cabinet.
#[test]
fn a_signature_is_present_and_not_checked() {
    let folder = Folder::new();
    let snapshot = open_fixture(&folder, "signed.cab");
    let details = snapshot.session.metadata_properties(None).format_details;
    let signature = details
        .iter()
        .find(|detail| detail.label == "Authenticode signature")
        .unwrap();
    assert!(
        signature.value.contains("present, not checked"),
        "{signature:?}"
    );
    assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
    let report = test(&snapshot, IntegrityMode::Test);
    assert_eq!(report.outcome, TestOutcome::Verified);
    assert!(
        report
            .checks
            .iter()
            .any(|check| check.contains("signature is present and not checked")),
        "{:?}",
        report.checks
    );
    let unsigned = open_fixture(&folder, "mszip.cab");
    let details = unsigned.session.metadata_properties(None).format_details;
    assert!(
        details
            .iter()
            .any(|detail| detail.label == "Authenticode signature" && detail.value == "None")
    );
}

/// Info shows the folder, method, attributes and the cabinets a file of a
/// set is stored in.
#[test]
fn info_shows_folders_attributes_and_cabinets() {
    let folder = Folder::new();
    let snapshot = open_fixture(&folder, "mszip-set1.cab");
    let zeros = snapshot
        .entries
        .iter()
        .find(|entry| entry.name.display == "data/zeros.bin")
        .unwrap();
    let details = snapshot
        .session
        .metadata_properties(Some(zeros.id))
        .format_details;
    let value = |label: &str| {
        details
            .iter()
            .find(|detail| detail.label == label)
            .map(|detail| detail.value.clone())
    };
    assert_eq!(value("Folder").as_deref(), Some("1 of 1, MSZIP"));
    assert_eq!(value("Listed in").as_deref(), Some("mszip-set1.cab"));
    // makecab cut the folder's first block across the three cabinets.
    assert_eq!(
        value("Stored in").as_deref(),
        Some("mszip-set1.cab, mszip-set2.cab, mszip-set3.cab")
    );
    let readme = snapshot
        .entries
        .iter()
        .find(|entry| entry.name.display == "docs/readme.txt")
        .unwrap();
    let details = snapshot
        .session
        .metadata_properties(Some(readme.id))
        .format_details;
    assert!(
        details
            .iter()
            .any(|detail| detail.label == "Attributes" && detail.value == "hidden, archive"),
        "{details:?}"
    );
    assert_eq!(readme.modified.as_deref(), Some("2024-02-29 14:37:42"));
    assert_eq!(readme.container.codec.as_deref(), Some("mszip"));
}

/// A cabinet that the original Quantum compressor wrote: exav's test
/// fixture `mszip_lzx_qtm.cab`, whose files are compressed with MSZIP, LZX
/// and Quantum. It probably comes from libmspack's tests, so it is not
/// copied here; docs/cab.md says where to get it.
#[test]
#[ignore = "needs ARCFORGE_QUANTUM_SAMPLE, the path of a cabinet the repository does not hold"]
fn the_original_compressors_cabinet_reads_as_cabextract_does() {
    let path = std::env::var_os("ARCFORGE_QUANTUM_SAMPLE")
        .expect("ARCFORGE_QUANTUM_SAMPLE names the cabinet");
    let snapshot = open(std::path::Path::new(&path)).unwrap();
    let quantum = found(&snapshot)
        .into_iter()
        .find(|entry| entry.path == "qtm.txt")
        .expect("the Quantum file");
    // cabextract 1.11 and 7-Zip 25.01 extract the same 59 bytes.
    assert_eq!(quantum.size, 59);
    assert_eq!(
        quantum.sha256,
        "bdcfdaf09e54d61f950b165b201d4ad5f5acfdecff1fc5641e382aa382c74b45"
    );
}
