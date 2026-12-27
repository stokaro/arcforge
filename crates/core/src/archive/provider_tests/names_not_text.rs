//! A name in an unknown encoding never stops an extraction (#1156).

use std::collections::BTreeSet;

use super::super::source::{OpenRequest, TraversalBudget, TraversalLimits};
use super::*;
#[cfg(all(unix, not(target_os = "macos")))]
use crate::archive::ConflictChoice;
use crate::archive::{
    GuessedName, NameChoice, StreamedExtraction, extract_archive_streaming, guessed_names_text,
};

const LATIN: &[u8] = b"caf\xe9.txt";

/// A USTAR archive of files that have their name as content.
fn tar(names: &[&[u8]]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for name in names {
        let mut block = [0_u8; 512];
        block[..name.len()].copy_from_slice(name);
        block[100..108].copy_from_slice(b"0000644\0");
        block[108..116].copy_from_slice(b"0000000\0");
        block[116..124].copy_from_slice(b"0000000\0");
        block[124..136].copy_from_slice(format!("{:011o}\0", name.len()).as_bytes());
        block[136..148].copy_from_slice(b"07346545000\0");
        block[148..156].fill(b' ');
        block[156] = b'0';
        block[257..265].copy_from_slice(b"ustar\x0000");
        let sum: u32 = block.iter().copied().map(u32::from).sum();
        block[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        bytes.extend_from_slice(&block);
        let mut data = [0_u8; 512];
        data[..name.len()].copy_from_slice(name);
        bytes.extend_from_slice(&data);
    }
    bytes.resize(bytes.len() + 1024, 0);
    bytes
}

fn open_with(archive: &Path, policy: &FilenamePolicy) -> ArchiveSnapshot {
    open_archive(
        archive,
        policy,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap()
}

fn extract(
    snapshot: &ArchiveSnapshot,
    output: &Path,
    options: &ExtractionOptions,
) -> Result<ExtractionReport, ArchiveError> {
    extract_archive_with(
        snapshot,
        &ExtractionSelection::All,
        output,
        options,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
}

/// The names in `folder` as bytes where the system has such names.
fn names(folder: &Path) -> BTreeSet<Vec<u8>> {
    fs::read_dir(folder)
        .unwrap()
        .map(|item| {
            let name = item.unwrap().file_name();
            #[cfg(unix)]
            {
                use std::os::unix::ffi::OsStringExt;
                name.into_vec()
            }
            #[cfg(not(unix))]
            name.into_string().unwrap().into_bytes()
        })
        .collect()
}

const BYTES: bool = cfg!(all(unix, not(target_os = "macos")));

/// What the names become: the bytes, or the ones that the list shows.
fn expected() -> BTreeSet<Vec<u8>> {
    let latin = if BYTES {
        LATIN.to_vec()
    } else {
        "caf\u{398}.txt".as_bytes().to_vec()
    };
    BTreeSet::from([latin, b"plain".to_vec()])
}

#[test]
fn a_tar_gives_its_bytes_back_and_elsewhere_the_shown_names() {
    let archive = TempArchive::new(&tar(&[b"plain", LATIN]));
    let snapshot = open_with(&archive.path, &FilenamePolicy::default());
    let out = archive.directory.join("out");
    let report = extract(&snapshot, &out, &ExtractionOptions::default()).unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(names(&out), expected());
    let guessed = if BYTES {
        Vec::new()
    } else {
        vec![GuessedName {
            entry_id: 1,
            path: "caf\u{398}.txt".into(),
            encoding: Some(FilenameEncoding::Cp437),
            two_names: false,
        }]
    };
    assert_eq!(report.guessed_names, guessed);

    // As `afc extract` does it.
    let cancel = CancellationToken::new();
    let (policy, limits) = (FilenamePolicy::default(), ArchiveLimits::default());
    let budget = TraversalBudget::new(TraversalLimits::default(), &cancel);
    let out = archive.directory.join("streamed");
    let streamed = extract_archive_streaming(
        &archive.path,
        &OpenRequest::new(&policy, &limits, &budget),
        &out,
        &ExtractionOptions::default(),
        &ExtractionLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    let StreamedExtraction::Extracted(streamed) = streamed else {
        panic!("not streamed")
    };
    assert_eq!(names(&out), expected());
    assert_eq!(streamed.report.guessed_names, guessed);

    // The user knows the encoding.
    let policy = FilenamePolicy {
        archive: FilenameChoice {
            encoding: Some(FilenameEncoding::Windows1252),
            ..FilenameChoice::default()
        },
        ..FilenamePolicy::default()
    };
    let out = archive.directory.join("chosen");
    let report = extract(
        &open_with(&archive.path, &policy),
        &out,
        &ExtractionOptions::default(),
    )
    .unwrap();
    let chosen = BTreeSet::from(["caf\u{e9}.txt".as_bytes().to_vec(), b"plain".to_vec()]);
    assert_eq!(names(&out), chosen);
    assert!(report.guessed_names.is_empty());
}

/// A ZIP from DOS or Windows has names in a code page, and so the bytes say
/// nothing to this system.
#[test]
fn a_zip_without_an_encoding_is_extracted_with_the_shown_names() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"plain", b"plain"),
            EntryFixture::stored(LATIN, b"latin"),
            EntryFixture::stored(b"\x82t\x82", b"DOS"),
        ],
        b"",
    );
    let archive = TempArchive::new(&fixture.bytes);
    let snapshot = open_with(&archive.path, &FilenamePolicy::default());
    let out = archive.directory.join("out");
    let report = extract(&snapshot, &out, &ExtractionOptions::default()).unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(
        names(&out),
        ["plain", "caf\u{398}.txt", "\u{e9}t\u{e9}"]
            .map(|name| name.as_bytes().to_vec())
            .into()
    );
    assert_eq!(
        guessed_names_text(&report.guessed_names).unwrap(),
        "2 names are in an encoding that the archive does not say. They were read as CP437 (DOS)."
    );
    // The names are not to be changed, so the user has to say what they are.
    let strict = ExtractionOptions {
        names: NameChoice::Stop,
        ..ExtractionOptions::default()
    };
    assert_eq!(
        extract(&snapshot, &archive.directory.join("strict"), &strict).unwrap_err(),
        ArchiveError::FilenameEncodingRequired(vec![1, 2])
    );
}

/// The two headers of an entry can have two names. The list shows one.
#[test]
fn two_different_names_of_one_entry_do_not_stop_an_extraction() {
    let mut entry = EntryFixture::stored(b"one", b"data");
    entry.local_name = Some(b"two".to_vec());
    let fixture = zip_fixture(&[entry, EntryFixture::stored(b"other", b"other")], b"");
    let archive = TempArchive::new(&fixture.bytes);
    let snapshot = open_with(&archive.path, &FilenamePolicy::default());
    let shown = snapshot.entries[0].name.display.clone();
    let out = archive.directory.join("out");
    let report = extract(&snapshot, &out, &ExtractionOptions::default()).unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(names(&out), [shown.into_bytes(), b"other".to_vec()].into());
    assert_eq!(report.guessed_names.len(), 1);
    assert!(report.guessed_names[0].two_names);
    assert_eq!(
        guessed_names_text(&report.guessed_names).unwrap(),
        "1 entry has two different names in the archive. The one that the list shows was used."
    );
}

/// The two names can also be in the Unicode fields, with the same old name in
/// both headers. The old name of a ZIP from Unix is then not the one to take.
#[test]
fn two_unicode_names_of_one_entry_do_not_stop_an_extraction() {
    let hex: String = include_str!("../../../../../tests/fixtures/zip-name-evidence.hex")
        .split_whitespace()
        .collect();
    let (pairs, _) = hex.as_bytes().as_chunks::<2>();
    let bytes: Vec<u8> = (pairs.iter())
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect();
    let archive = TempArchive::new(&bytes);
    let snapshot = open_with(&archive.path, &FilenamePolicy::default());
    assert_eq!(snapshot.entries[0].name.state, NameState::Conflict);
    assert!(snapshot.entries[0].posix_permissions.is_some());
    let out = archive.directory.join("out");
    let report = extract(&snapshot, &out, &ExtractionOptions::default()).unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(names(&out), [b"Central name.txt".to_vec()].into());
    assert!(report.guessed_names[0].two_names);
}

/// Every way to place a file goes through the name on the disk.
#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn bytes_are_kept_when_something_is_in_the_way() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let folder = b"d\xe9partement/";
    let inner = b"d\xe9partement/caf\xe9";
    let archive = TempArchive::new(&tar(&[inner, LATIN]));
    let snapshot = open_with(&archive.path, &FilenamePolicy::default());
    for (files, written, old) in [
        (ConflictChoice::Replace, &b"caf\xe9.txt"[..], None),
        (
            ConflictChoice::KeepBoth,
            b"caf\xe9 (2).txt",
            Some(b"caf\xe9.txt"),
        ),
        (ConflictChoice::Skip, b"caf\xe9.txt", None),
    ] {
        let out = archive.directory.join(format!("{files:?}"));
        let existing = out.join(OsStr::from_bytes(LATIN));
        fs::create_dir_all(out.join(OsStr::from_bytes(folder))).unwrap();
        fs::write(&existing, b"older").unwrap();
        let options = ExtractionOptions {
            placement: Placement::ExistingDirectory,
            files,
            folders: ConflictChoice::Merge,
            ..ExtractionOptions::default()
        };
        let report = extract(&snapshot, &out, &options).unwrap();
        assert_eq!(report.status, ExtractionStatus::Completed, "{files:?}");
        let read = |name: &[u8]| fs::read(out.join(OsStr::from_bytes(name))).unwrap();
        assert_eq!(read(inner), inner, "{files:?}");
        let wanted: &[u8] = if files == ConflictChoice::Skip {
            b"older"
        } else {
            LATIN
        };
        assert_eq!(read(written), wanted, "{files:?}");
        if let Some(old) = old {
            assert_eq!(read(old), b"older", "{files:?}");
        }
        assert_eq!(
            fs::read_dir(&out).unwrap().count(),
            2 + usize::from(old.is_some())
        );
    }
}
