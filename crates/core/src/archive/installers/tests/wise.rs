//! Wise installers.

use super::*;
use crate::archive::members::test_support::{
    Folder, cancel_inside, change_bytes, copy, detail, entry, extract_refusal, opened, refused,
};
use crate::archive::{
    ArchiveError, CancellationToken, ExtractionLimits, ExtractionSelection, FilenameChoice,
    FilenameEncoding, FilenamePolicy, OpenProgressSink, StreamLimits, plan_extraction,
};

/// What a script says of one of the installed files.
#[derive(Clone, Copy)]
struct Record<'a> {
    /// The number of the file.
    file: usize,
    path: &'a [u8],
    /// The oldest scripts have no CRC-32.
    old: bool,
}

fn record(file: usize, path: &str) -> Record<'_> {
    Record {
        file,
        path: path.as_bytes(),
        old: false,
    }
}

/// An installer behind `program`: a script and `front` before the installed
/// files. The script is not in the directory, as in all known installers.
struct Installer<'a> {
    program: Vec<u8>,
    /// Later versions put a bitmap first, and texts after the sizes.
    bitmap: Option<&'a [u8]>,
    front: &'a [Zipped<'a>],
    files: &'a [Zipped<'a>],
    records: &'a [Record<'a>],
}

impl Installer<'_> {
    fn bytes(&self) -> Vec<u8> {
        // The places of the installed files count from the first one.
        let (_, places, _) = zip_parts(self.files, 0);
        let mut script = b"\0\0WISE".to_vec();
        for record in self.records {
            let (start, end) = places[record.file];
            script.extend([0, 0]);
            script.extend((start as u32).to_le_bytes());
            script.extend((end as u32).to_le_bytes());
            script.extend(DATE.to_le_bytes());
            script.extend(TIME.to_le_bytes());
            script.extend((self.files[record.file].data.len() as u32).to_le_bytes());
            if !record.old {
                script.extend([0; 20]);
                script.extend(0xdead_beef_u32.to_le_bytes());
            }
            script.extend(record.path);
            script.push(0);
        }
        // Real scripts have more than the names.
        script.resize(script.len().max(400), 0);
        let hidden = |data| Zipped {
            listed: false,
            ..Zipped::new("", data).deflated()
        };
        let mut all: Vec<Zipped<'_>> = self.bitmap.map(hidden).into_iter().collect();
        all.push(hidden(&script));
        let again = |file: &Zipped<'_>| Zipped {
            name: file.name.to_vec().leak(),
            data: file.data.to_vec().leak(),
            ..*file
        };
        all.extend(self.front.iter().map(again));
        let front = all.len();
        all.extend(self.files.iter().map(again));
        // The header has one length, whatever its values are.
        let header = |base: usize, places: &[(usize, usize)], whole: usize| {
            let mut bytes = vec![0; 25];
            bytes.extend((script.len() as u32).to_le_bytes());
            let mut lengths = places[..front]
                .iter()
                .map(|(start, end)| (end - start) as u32);
            let bitmap = self.bitmap.and_then(|_| lengths.next());
            // A size that is not used has any value.
            for length in lengths.chain([0x1234, 99]) {
                bytes.extend(length.to_le_bytes());
            }
            bytes.extend((whole as u32).to_le_bytes());
            if let Some(bitmap) = bitmap {
                bytes.extend(bitmap.to_le_bytes());
                bytes.extend([1; 8]);
                bytes.extend(0x0008_u16.to_le_bytes());
                bytes.push(5);
                bytes.extend(b"Hello");
            }
            assert!(base == 0 || base == self.program.len() + bytes.len());
            bytes
        };
        let (_, places, _) = zip_parts(&all, 0);
        let base = self.program.len() + header(0, &places, 0).len();
        let (entries, places, directory) = zip_parts(&all, base);
        let whole = base + entries.len() + directory.len();
        let mut bytes = self.program.clone();
        bytes.extend(header(base, &places, whole));
        bytes.extend(entries);
        bytes.extend(directory);
        assert_eq!(bytes.len(), whole);
        bytes
    }
}

fn installer(files: &[Zipped<'_>], records: &[Record<'_>]) -> Vec<u8> {
    Installer {
        program: program(b""),
        bitmap: None,
        front: &[],
        files,
        records,
    }
    .bytes()
}

#[test]
fn an_installer_has_the_recorded_files_under_the_paths_of_its_script() {
    let snapshot = direct("wise.exe");
    assert_eq!(snapshot.capabilities.format.id, "wise");
    holds_what_is_recorded(&snapshot, "wise.exe");
    assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
    all_verified(&snapshot);
    let lines = entry(&snapshot, "MAINDIR/lines.txt");
    assert_eq!(
        detail(&snapshot, Some(lines.id), "Path in the script").unwrap(),
        "%MAINDIR%\\lines.txt"
    );
    assert_eq!(lines.modified.as_deref(), Some("2001-02-03 04:05:00"));
    assert_eq!(
        detail(&snapshot, None, "Paths").unwrap(),
        "The script gives the paths of 3 of the 6 files."
    );
}

/// The data starts before the end of the last unit of a 16-bit program,
/// which has no view of its own.
#[test]
fn an_installer_behind_a_sixteen_bit_program_opens_by_default() {
    let files = [Zipped::new("FILE0001.DAT", b"one").deflated()];
    let bytes = Installer {
        program: sixteen_bit_program(),
        bitmap: Some(b"bitmap"),
        front: &[Zipped::new("WISE0001.DLL", b"library").deflated()],
        files: &files,
        records: &[Record {
            old: true,
            ..record(0, "%MAINDIR%\\one.txt")
        }],
    }
    .bytes();
    let (_folder, snapshot) = opened(&bytes);
    assert_eq!(snapshot.capabilities.format.id, "wise");
    assert_eq!(
        names(&snapshot),
        [
            "MAINDIR/one.txt",
            "Installer data/WISE0001.DLL",
            "Installer data/data-1.bin",
            "Installer data/script.bin"
        ]
    );
    assert_eq!(read(&snapshot, 0).unwrap(), b"one");
    assert_eq!(read(&snapshot, 2).unwrap(), b"bitmap");
    all_verified(&snapshot);
}

/// A record counts only when all of it agrees with a file.
#[test]
fn a_file_that_the_script_does_not_name_keeps_its_number() {
    let files = [
        Zipped::new("FILE0001.DAT", b"one"),
        Zipped::new("FILE0002.DAT", b"two!"),
        Zipped::new("FILE0003.DAT", b"three"),
    ];
    let mut bytes = installer(
        &files,
        &[
            record(0, "%MAINDIR%\\50% of 100%.txt"),
            record(2, "no variable"),
        ],
    );
    let (_folder, snapshot) = opened(&bytes);
    assert_eq!(
        names(&snapshot),
        [
            "MAINDIR/50% of 100%.txt",
            "Installer data/FILE0002.DAT",
            "Installer data/FILE0003.DAT",
            "Installer data/script.bin"
        ]
    );
    // Another date in the directory than in the script.
    let at = bytes
        .windows(4)
        .position(|part| part == b"PK\x01\x02")
        .unwrap();
    bytes[at + 14] ^= 1;
    let (_folder, snapshot) = opened(&bytes);
    assert_eq!(names(&snapshot)[0], "Installer data/FILE0001.DAT");
}

/// Python 1.5.2 has 74 files whose path another file has. Neither is lost,
/// and nothing is written without a word.
#[test]
fn files_with_one_path_are_all_listed_and_extraction_names_them() {
    let files = [
        Zipped::new("FILE0001.DAT", b"first"),
        Zipped::new("FILE0002.DAT", b"second"),
    ];
    let bytes = installer(
        &files,
        &[
            record(0, "%MAINDIR%\\same.txt"),
            record(1, "%MAINDIR%\\same.txt"),
        ],
    );
    let (_folder, snapshot) = opened(&bytes);
    assert_eq!(names(&snapshot)[..2], ["MAINDIR/same.txt"; 2]);
    assert!(snapshot.entries[1].warnings[0].contains("also occurs at entry 0"));
    let plan = plan_extraction(
        &snapshot,
        &ExtractionSelection::All,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(plan.changed_names[0].path, "MAINDIR/same.txt");
    assert_eq!(plan.changed_names[0].written, "MAINDIR/same (1).txt");
    // One of them alone has the name.
    let one = plan_extraction(
        &snapshot,
        &ExtractionSelection::Entries([1].into()),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
    );
    assert_eq!(one.unwrap().changed_names, []);
}

#[test]
fn a_dangerous_path_does_not_leave_the_folder() {
    for path in ["%MAINDIR%\\..\\..\\evil.txt", "%A%\\..\\..\\evil.txt"] {
        let files = [Zipped::new("FILE0001.DAT", b"evil")];
        let (_folder, snapshot) = opened(&installer(&files, &[record(0, path)]));
        let error = extract_refusal(&snapshot);
        assert!(
            matches!(error, ArchiveError::UnsafeEntryPath { .. }),
            "{path}: {error:?}"
        );
    }
    let files = [Zipped::new("..\\..\\evil.txt", b"evil")];
    let (_folder, snapshot) = opened(&installer(&files, &[]));
    let error = extract_refusal(&snapshot);
    assert!(
        matches!(error, ArchiveError::UnsafeEntryPath { .. }),
        "{error:?}"
    );
}

/// The script does not say in which code page its names are.
#[test]
fn the_encoding_of_the_names_can_be_chosen() {
    let files = [Zipped::new("FILE0001.DAT", b"one")];
    let bytes = installer(
        &files,
        &[Record {
            path: b"%MAINDIR%\\\xcf\xf0\xe8\xe2\xe5\xf2.txt",
            ..record(0, "")
        }],
    );
    let (_folder, snapshot) = opened(&bytes);
    let policy = FilenamePolicy {
        archive: FilenameChoice {
            encoding: Some(FilenameEncoding::Windows1251),
            ..FilenameChoice::default()
        },
        ..FilenamePolicy::default()
    };
    let entries = snapshot
        .session
        .reinterpret(
            &policy,
            &CancellationToken::new(),
            &OpenProgressSink::default(),
        )
        .unwrap();
    assert_eq!(entries[0].name.shown(), "MAINDIR/Привет.txt");
}

#[test]
fn the_form_without_zip_records_is_named() {
    let mut bytes = program(b"");
    let start = bytes.len();
    bytes.extend([0; 25]);
    for word in [500_u32, 300, 200, 99] {
        bytes.extend(word.to_le_bytes());
    }
    let whole = bytes.len() + 4 + 600;
    bytes.extend((whole as u32).to_le_bytes());
    bytes.extend((0..600_u32).map(|n| (n * 7) as u8 | 1));
    let error = refused(&bytes);
    assert!(
        matches!(&error, ArchiveError::Unsupported(text)
            if text.starts_with("Wise installer") && text.contains("without ZIP records")),
        "{error:?}"
    );
    // Without the length of the file it is no Wise installer.
    bytes[start + 41] ^= 1;
    let (_folder, snapshot) = opened(&bytes);
    assert_eq!(snapshot.capabilities.format.id, "pe");
}

/// A length past the end, in each place that has one.
#[test]
fn lengths_past_the_end_are_refused() {
    let files = [Zipped::new("FILE0001.DAT", b"one").deflated()];
    let whole = installer(&files, &[record(0, "%MAINDIR%\\one.txt")]);
    let entry = whole
        .windows(4)
        .position(|part| part == b"PK\x03\x04")
        .unwrap();
    let directory = whole
        .windows(4)
        .position(|part| part == b"PK\x01\x02")
        .unwrap();
    let end = whole.len() - 22;
    for (at, width) in [
        (0x400 + 25, 4),
        (0x400 + 29, 4),
        (entry + 18, 4),
        (entry + 26, 2),
        (directory + 20, 4),
        (directory + 28, 2),
        (directory + 42, 4),
        (end + 10, 2),
        (end + 12, 4),
        (end + 16, 4),
    ] {
        let mut bytes = whole.clone();
        bytes[at..at + width].fill(0x7f);
        let folder = Folder::new();
        let error = open_with(&folder.write("test", &bytes), &ArchiveLimits::default());
        let error = error.map(|snapshot| names(&snapshot)).unwrap_err();
        assert!(
            matches!(
                error,
                ArchiveError::InvalidArchive(_)
                    | ArchiveError::Unsupported(_)
                    | ArchiveError::LimitExceeded(_)
            ),
            "{at}: {error:?}"
        );
    }
}

#[test]
fn output_is_limited_and_cancel_works_inside_a_large_file() {
    let large = vec![7; 3 << 20];
    let files = [Zipped::new("FILE0001.DAT", &large).deflated()];
    let (_folder, snapshot) = opened(&installer(&files, &[record(0, "%MAINDIR%\\large.bin")]));
    let limits = StreamLimits {
        max_entry_bytes: large.len() as u64 - 1,
        ..StreamLimits::user_started()
    };
    let mut output = Vec::new();
    let error = copy(
        &snapshot,
        0,
        &limits,
        &CancellationToken::new(),
        &mut output,
    );
    assert!(
        matches!(error, Err(ArchiveError::LimitExceeded(_))),
        "{error:?}"
    );
    assert!(output.is_empty());
    cancel_inside(&snapshot, 0, 100_000);
}

#[test]
fn changed_and_cut_installers_are_refused_or_read() {
    let bytes = std::fs::read(fixture("wise.exe")).unwrap();
    let data = bytes
        .windows(4)
        .position(|part| part == b"PK\x03\x04")
        .unwrap();
    let directory = bytes
        .windows(4)
        .position(|part| part == b"PK\x01\x02")
        .unwrap();
    let positions = (0x3f0..data + 90)
        .chain((data + 90..directory).step_by(41))
        .chain((directory..bytes.len()).step_by(3));
    assert!(change_bytes(&bytes, positions) > 100);
    let folder = Folder::new();
    for length in (0..bytes.len()).step_by(61) {
        let path = folder.write("cut", &bytes[..length]);
        if let Ok(snapshot) = open_with(&path, &ArchiveLimits::default()) {
            assert_ne!(snapshot.capabilities.format.id, "wise", "{length}");
        }
    }
}
