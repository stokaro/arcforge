//! Installers of the author's compilers, without the parts of Inno Setup.
//! `research/installer-fixtures/samples.py` has their scripts, and
//! `docs/installer-files.md` says what was taken away.
use super::super::*;
use super::releases::{detail, read, read_with};

macro_rules! sample {
    ($name:literal) => {
        include_bytes!(concat!(
            "../../../../../../tests/fixtures/inno/real-",
            $name,
            ".bin"
        ))
    };
}

const SECRET: &str = "Field 42";
/// How the SHA-256 of `tool.dll` starts.
const PROGRAM: &str = "256a7ca7";

enum Lock {
    Open,
    Files,
    Everything,
}
use Lock::{Everything, Files, Open};

struct Sample {
    data: &'static [u8],
    format: &'static str,
    /// The Windows versions of the setup.
    windows: &'static str,
    lock: Lock,
    utc: bool,
    /// The last file, which has no time from 6.6.1 on.
    dated: bool,
}

fn samples() -> [Sample; 10] {
    let sample = |data, format, windows, lock| Sample {
        data,
        format,
        windows,
        lock,
        utc: false,
        dated: true,
    };
    const NT_5: &str = "5.0 and later";
    const SEVEN: &str = "6.1 Service Pack 1 and later";
    [
        sample(sample!("5.5.9"), "5.5.7 Unicode", NT_5, Files),
        sample(sample!("5.6.1"), "5.5.7 Unicode", NT_5, Open),
        Sample {
            utc: true,
            ..sample(sample!("6.1.2"), "6.1.0", SEVEN, Open)
        },
        sample(sample!("6.2.2"), "6.1.0", SEVEN, Files),
        sample(sample!("6.3.3"), "6.3.0", SEVEN, Files),
        sample(sample!("6.4.3"), "6.4.3", SEVEN, Files),
        sample(sample!("6.5.4"), "6.5.2", SEVEN, Everything),
        Sample {
            dated: false,
            ..sample(sample!("6.6.1"), "6.6.1", SEVEN, Open)
        },
        Sample {
            dated: false,
            ..sample(sample!("6.7.4"), "6.7.0", SEVEN, Files)
        },
        Sample {
            utc: true,
            dated: false,
            ..sample(sample!("7.1.1"), "7.1.1", SEVEN, Everything)
        },
    ]
}

/// The path, the contents or the start of their SHA-256, and a line of Info.
type Expected = (&'static str, Vec<u8>, Option<(&'static str, &'static str)>);

fn files() -> Vec<Expected> {
    vec![
        (
            "{app}/bin/tool.dll",
            PROGRAM.into(),
            Some(("Components", "main")),
        ),
        (
            "{app}/docs/First.txt",
            b"Light and shade\n".repeat(90),
            Some(("Tasks", "desk")),
        ),
        ("{app}/{x.txt", b"Braces in a folder.\n".to_vec(), None),
        (
            "{app}/Readme.txt",
            b"Read this first.\n".repeat(5),
            Some(("Languages", "en")),
        ),
        (
            "{app}/Readme.txt",
            "Bitte zuerst lesen. Grüße!\n".repeat(5).into(),
            Some(("Languages", "own")),
        ),
        (
            "{tmp}/small.txt",
            b"A small page.\n".to_vec(),
            Some(("Use", "For the setup itself; it is not installed")),
        ),
    ]
}

fn check(doc: &ArchiveSnapshot, files: &[Expected], format: &str) {
    let kind = detail(doc, None, "Format").unwrap();
    assert_eq!(kind, format!("Inno Setup {format}"));
    assert!(doc.warnings.is_empty(), "{format}: {:?}", doc.warnings);
    assert_eq!(doc.entries.len(), files.len(), "{format}");
    let cancel = CancellationToken::new();
    let mut stream = begin_stream(doc, &StreamLimits::user_started(), &cancel).unwrap();
    for (entry, (path, contents, condition)) in doc.entries.iter().zip(files) {
        assert_eq!(entry.name.display, *path, "{format}");
        let mut bytes = Vec::new();
        let report = stream
            .copy_entry(entry.id, &mut bytes, &mut |_| {})
            .unwrap();
        assert!(report.crc32_verified);
        if contents == PROGRAM.as_bytes() {
            let digest = <sha2::Sha256 as sha2::Digest>::digest(&bytes);
            assert_eq!(bytes.len(), 1500);
            assert_eq!(format!("{digest:x}")[..8], *PROGRAM, "{format}");
        } else {
            assert_eq!(bytes, *contents, "{format} {path}");
        }
        if let Some((label, value)) = condition {
            let found = detail(doc, Some(entry.id), label);
            assert_eq!(found.as_deref(), Some(*value), "{format} {path}");
        }
    }
}

#[test]
fn each_real_layout_opens_with_its_files_conditions_and_dates() {
    let mut files = files();
    files.push(("{app}/Файл.txt", b"Two\n".repeat(9), None));
    for sample in samples() {
        let format = sample.format;
        let file = TempArchive::new(sample.data);
        let refused = |entry| ArchiveError::WrongPassword {
            entry_id: entry,
            evidence: PasswordEvidence::CheckValue,
        };
        let doc = match sample.lock {
            Open => read(&file).unwrap(),
            Files | Everything => {
                let locked = read(&file).map(|doc| doc.entries.len());
                if matches!(sample.lock, Files) {
                    assert_eq!(locked, Ok(files.len()), "{format}");
                } else {
                    let needed = ArchiveError::PasswordRequired { entry_id: None };
                    assert_eq!(locked, Err(needed), "{format}");
                }
                let wrong = read_with(&file, "Field 43").map(|_| ());
                assert_eq!(wrong, Err(refused(None)), "{format}");
                read_with(&file, SECRET).unwrap()
            }
        };
        check(&doc, &files, format);
        let versions = |entry| detail(&doc, entry, "Windows versions");
        assert_eq!(versions(None).as_deref(), Some(sample.windows), "{format}");
        assert_eq!(versions(Some(0)).as_deref(), Some("Before 10.0.22000"));
        assert_eq!(versions(Some(1)), None, "{format}");
        assert_eq!(
            detail(&doc, None, "Other setup actions").unwrap(),
            "folders: 1, shortcuts: 1, INI entries: 1, registry entries: 1, deletions: 1, programs to run: 2"
        );

        // 2026-01-16 12:30:00 UTC, on a computer one hour ahead.
        let time = doc.entries[1].modified_time;
        if sample.utc {
            assert_eq!(time.utc_seconds, Some(1_768_566_600), "{format}");
        } else {
            assert_eq!(time.utc_seconds, None, "{format}");
            assert_eq!(time.dos_seconds, Some(1_768_566_600 + 3600), "{format}");
        }
        let time = doc.entries[6].modified_time;
        let dated = time.utc_seconds.or(time.dos_seconds).is_some();
        assert_eq!(dated, sample.dated, "{format}");
    }
}

#[test]
fn names_of_real_ansi_installers_are_read_in_the_code_page_of_their_computer() {
    for (data, encoding, page, names) in [
        (
            sample!("5.6.1-1251").as_slice(),
            FilenameEncoding::Windows1251,
            "1251",
            ["{app}/names/Привет.txt", "{app}/names/Папка/Файл.txt"],
        ),
        (
            sample!("5.6.1-932"),
            FilenameEncoding::ShiftJis,
            "932",
            ["{app}/names/表ソ能.txt", "{app}/names/概要/ソフト.txt"],
        ),
    ] {
        let file = TempArchive::new(data);
        let doc = read(&file).unwrap();
        let mut files = files();
        files.push((
            names[0],
            format!("A name in {page}.\n").repeat(6).into(),
            None,
        ));
        files.push((
            names[1],
            format!("A folder in {page}.\n").repeat(6).into(),
            None,
        ));
        check(&doc, &files, "5.5.7 ANSI");
        for entry in &doc.entries[6..] {
            assert_eq!(entry.name.encoding, Some(encoding));
            // The setup has English too.
            assert_eq!(entry.name.state, NameState::Provisional);
        }
    }
}
