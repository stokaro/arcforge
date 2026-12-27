//! Archives that everyday programs write, from `everyday-corpus.txt`, which
//! `scripts/generate_everyday_fixtures.py` made with those programs.

use std::io::Read as _;

use super::*;
use crate::archive::source::{
    OpenRequest, SidecarPolicy, SidecarReference, TraversalBudget, TraversalLimits,
};
use crate::archive::{
    AppleDoubleChoice, EntryAccess, ExtractionLimits, ExtractionOptions, ExtractionReport,
    ExtractionSelection, ExtractionStatus, NameChoice, SkipReason, StreamedExtraction,
    extract_archive, extract_archive_streaming, extract_archive_with, preview_entry_payload,
};

const CORPUS: &str = include_str!("../../../../../tests/fixtures/everyday-corpus.txt");

/// The archive `name` of the corpus.
pub(in crate::archive) fn corpus(name: &str) -> Vec<u8> {
    packed(CORPUS, name)
}

/// The file `name` of a corpus: lines of a name and packed data.
pub(super) fn packed(corpus: &str, name: &str) -> Vec<u8> {
    let hex = corpus
        .lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix(' '))
        .unwrap_or_else(|| panic!("{name} is not in the corpus"));
    let packed: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect();
    let mut bytes = Vec::new();
    flate2::read::ZlibDecoder::new(&*packed)
        .read_to_end(&mut bytes)
        .unwrap();
    bytes
}

/// The archive `name` of the corpus under its own name on the disk.
fn on_disk(name: &str) -> TempArchive {
    let mut file = TempArchive::new(b"");
    file.path = file.directory.join(name);
    fs::write(&file.path, corpus(name)).unwrap();
    file
}

pub(super) fn extract_all(file: &TempArchive) -> ExtractionReport {
    extract_archive(
        &file.open(),
        &ExtractionSelection::All,
        &file.directory.join("out"),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap()
}

/// What an extraction wrote: each path with the data of a file, the target of
/// a link after `-> `, or `/` for a folder.
fn written(file: &TempArchive) -> Vec<(String, String)> {
    fn walk(root: &Path, folder: &Path, found: &mut Vec<(String, String)>) {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.strip_prefix(root).unwrap().to_str().unwrap();
            let name = name.replace('\\', "/");
            let kind = fs::symlink_metadata(&path).unwrap().file_type();
            let shown = if kind.is_symlink() {
                format!("-> {}", fs::read_link(&path).unwrap().display())
            } else if kind.is_dir() {
                walk(root, &path, found);
                "/".to_owned()
            } else {
                String::from_utf8_lossy(&fs::read(&path).unwrap()).into_owned()
            };
            found.push((name, shown));
        }
    }
    let root = file.directory.join("out");
    let mut found = Vec::new();
    walk(&root, &root, &mut found);
    found.sort();
    found
}

fn pairs(files: &[(&str, &str)]) -> Vec<(String, String)> {
    files
        .iter()
        .map(|&(name, data)| (name.to_owned(), data.to_owned()))
        .collect()
}

#[test]
fn an_entry_that_a_program_read_from_a_pipe_is_a_file() {
    for (archive, name) in [
        ("zip-pipe.zip", "-"),
        ("7z-pipe.7z", "dump.sql"),
        // 7-Zip stores no name here and gives the file that of the archive.
        ("7z-pipe-unnamed.zip", "7z-pipe-unnamed"),
        ("7z-pipe-unnamed.7z", "7z-pipe-unnamed"),
    ] {
        let file = on_disk(archive);
        assert_eq!(file.open().entries[0].kind, EntryKind::File, "{archive}");
        let report = extract_all(&file);
        assert!(report.is_complete(), "{archive}: {report:?}");
        assert_eq!(written(&file), pairs(&[(name, "sql\n")]), "{archive}");
    }
}

#[test]
fn a_real_pipe_is_left_out_and_the_report_is_not_complete() {
    let file = on_disk("bsdtar-real-pipe.7z");
    let report = extract_all(&file);
    assert_eq!(written(&file), pairs(&[("a.txt", "hello\n")]));
    assert_eq!(report.skipped.len(), 1);
    assert_eq!(report.skipped[0].path, "real-pipe");
    assert_eq!(report.skipped[0].reason, SkipReason::SpecialFile);
    assert!(report.is_whole() && !report.is_complete());
    assert_eq!((report.left_out(), report.finished()), (1, (1, 2)));
}

/// The formats say in different ways that an entry is no file, such as a
/// device in an NTFS volume, which has no Unix mode there. Whatever it is, it is
/// left out alone.
#[test]
fn an_entry_that_is_no_file_does_not_stop_the_others_in_any_format() {
    let entries = [
        EntryFixture::stored(b"odd", b""),
        EntryFixture::stored(b"a.txt", b"hello\n"),
    ];
    let file = TempArchive::new(&zip_fixture(&entries, b"").bytes);
    for (kind, mode, size, reason) in [
        (EntryKind::Special, None, 0, SkipReason::UnknownType),
        (
            EntryKind::Special,
            Some(0o010_644),
            0,
            SkipReason::SpecialFile,
        ),
        (
            EntryKind::Special,
            Some(0o020_666),
            0,
            SkipReason::SpecialFile,
        ),
        (
            EntryKind::Special,
            Some(0o060_660),
            0,
            SkipReason::SpecialFile,
        ),
        (
            EntryKind::Special,
            Some(0o140_755),
            0,
            SkipReason::SpecialFile,
        ),
        // A link whose target is not known, and a folder that has data.
        (EntryKind::Symlink, None, 0, SkipReason::UnknownType),
        (EntryKind::Directory, None, 5, SkipReason::UnknownType),
    ] {
        let mut snapshot = file.open();
        snapshot.entries[0].kind = kind;
        snapshot.entries[0].unix_mode = mode;
        snapshot.entries[0].size = size;
        let output = file.directory.join("out");
        let report = extract_archive(
            &snapshot,
            &ExtractionSelection::All,
            &output,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        let skipped: Vec<_> = report.skipped.iter().map(|output| output.reason).collect();
        assert_eq!(skipped, [reason], "{kind:?} {mode:?}");
        assert_eq!((report.left_out(), report.files_written), (1, 1));
        assert_eq!(written(&file), pairs(&[("a.txt", "hello\n")]));
        fs::remove_dir_all(&output).unwrap();
    }
}

#[test]
fn names_in_utf8_without_the_flag_are_read_and_extracted() {
    for archive in ["zip-utf8.zip", "perl-utf8.zip"] {
        let file = on_disk(archive);
        let snapshot = file.open();
        for entry in &snapshot.entries {
            assert_eq!(entry.flags & 0x800, 0, "{archive}");
            assert_eq!(entry.name.state, NameState::Resolved, "{archive}");
            assert_eq!(entry.name.provenance, NameProvenance::UndeclaredUtf8);
        }
        assert!(extract_all(&file).is_complete());
        assert_eq!(
            written(&file),
            pairs(&[("été.txt", "summer\n"), ("日本語.txt", "Japanese\n")])
        );
        let info = archive_properties(
            &snapshot,
            &BTreeSet::new(),
            &BTreeSet::new(),
            &CancellationToken::new(),
        );
        let details = info.unwrap().format_details;
        let encoding = details
            .iter()
            .find(|detail| detail.label == "Filename encoding");
        assert_eq!(
            encoding.unwrap().value,
            "UTF-8, found by the bytes of 2 names without a mark"
        );
    }
}

/// The Finder keeps the form that a name has on the disk, which can be the
/// decomposed one, and puts the metadata of a file under the same name.
#[test]
fn names_of_the_finder_and_their_metadata_are_read_in_both_forms() {
    let file = on_disk("finder.zip");
    let snapshot = file.open();
    for entry in &snapshot.entries {
        assert_eq!(entry.flags & 0x800, 0);
        assert_eq!(
            entry.name.state,
            NameState::Resolved,
            "{}",
            entry.name.display
        );
    }
    let files = [
        ("Фото", "/"),
        ("Фото/re\u{301}sume\u{301}.txt", "decomposed\n"),
        ("Фото/Ёлка.txt", "composed\n"),
    ];
    for apple_double in [AppleDoubleChoice::Skip, AppleDoubleChoice::Keep] {
        let report = extract_archive_with(
            &snapshot,
            &ExtractionSelection::All,
            &file.directory.join("out"),
            &ExtractionOptions {
                apple_double,
                ..ExtractionOptions::default()
            },
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert!(report.is_complete(), "{report:?}");
        assert_eq!(report.apple_double.len(), 2);
        let mut found = written(&file);
        if apple_double == AppleDoubleChoice::Keep {
            for name in ["re\u{301}sume\u{301}.txt", "Ёлка.txt"] {
                let kept = format!("__MACOSX/Фото/._{name}");
                assert!(found.iter().any(|(path, _)| *path == kept), "{kept}");
            }
            found.retain(|(path, _)| !path.starts_with("__MACOSX"));
        }
        assert_eq!(found, pairs(&files));
        fs::remove_dir_all(file.directory.join("out")).unwrap();
    }
}

/// A ZIP whose entries come from the system `host`, with `names`.
fn from_system(host: u8, names: &[&[u8]]) -> TempArchive {
    let entries: Vec<_> = names
        .iter()
        .map(|name| EntryFixture::stored(name, b"data"))
        .collect();
    let mut fixture = zip_fixture(&entries, b"");
    for &central in &fixture.central_headers {
        fixture.bytes[central + 5] = host;
    }
    TempArchive::new(&fixture.bytes)
}

#[test]
fn names_in_another_encoding_follow_the_code_page_rule_beside_utf8_names() {
    let names: [&[u8]; 4] = [
        "Übersicht der Änderungen für Köln.txt".as_bytes(),
        b"caf\x82.txt",
        "été.txt".as_bytes(),
        b"plain.txt",
    ];
    let read = |file: &TempArchive| -> Vec<(String, NameState)> {
        let entries = file.open().entries;
        entries
            .into_iter()
            .map(|entry| (entry.name.display, entry.name.state))
            .collect()
    };
    let long = (
        "Übersicht der Änderungen für Köln.txt".to_owned(),
        NameState::Resolved,
    );
    let legacy = ("café.txt".to_owned(), NameState::Provisional);
    let plain = ("plain.txt".to_owned(), NameState::Resolved);
    let short = |state| ("été.txt".to_owned(), state);
    // From Unix every name that is UTF-8 is read so.
    assert_eq!(
        read(&from_system(3, &names)),
        [
            long.clone(),
            legacy.clone(),
            short(NameState::Resolved),
            plain.clone()
        ]
    );
    // From Windows a short one is as likely in a code page as its neighbor.
    let windows = read(&from_system(0, &names));
    assert_eq!(windows[2].1, NameState::Provisional);
    assert_ne!(windows[2].0, "été.txt");
    assert_eq!((&windows[0], &windows[1]), (&long, &legacy));
    // Where all the others are UTF-8, it is shown so and stays provisional.
    let windows = read(&from_system(10, &[names[0], names[2]]));
    assert_eq!(windows, [long, short(NameState::Provisional)]);
}

fn detail(snapshot: &ArchiveSnapshot, label: &str) -> Option<String> {
    let none = BTreeSet::new();
    let info = archive_properties(snapshot, &none, &none, &CancellationToken::new()).unwrap();
    info.format_details
        .into_iter()
        .find(|detail| detail.label == label)
        .map(|detail| detail.value)
}

#[test]
fn a_dot_in_front_of_each_name_is_no_folder() {
    for archive in ["bsdtar-dot.zip", "bsdtar-dot.7z"] {
        let file = on_disk(archive);
        let snapshot = file.open();
        let names: BTreeSet<_> = snapshot
            .entries
            .iter()
            .map(|entry| (entry.name.display.as_str(), entry.is_top_folder()))
            .collect();
        assert_eq!(
            names.into_iter().collect::<Vec<_>>(),
            [
                ("./", true),
                ("a.txt", false),
                ("d/", false),
                ("d/b.txt", false)
            ]
        );
        let report = extract_all(&file);
        assert!(report.is_complete(), "{archive}: {report:?}");
        assert!(report.skipped.is_empty(), "{archive}: {report:?}");
        assert_eq!(
            written(&file),
            pairs(&[("a.txt", "hello\n"), ("d", "/"), ("d/b.txt", "world\n")])
        );
    }
}

#[test]
fn sizes_of_eight_bytes_behind_the_data_of_a_small_entry_are_read() {
    let file = on_disk("bsdtar-zip64.zip");
    assert_eq!(preview(&file.open(), 0).bytes, b"hello\n");
    assert!(extract_all(&file).is_complete());
}

#[test]
fn a_zip_with_padding_or_data_behind_it_opens_and_info_counts_that() {
    let padded = on_disk("bsdtar-stdout.zip");
    let length = fs::metadata(&padded.path).unwrap().len();
    let snapshot = padded.open();
    let count = detail(&snapshot, "Data behind the archive").unwrap();
    assert!(
        count.ends_with(" bytes, all of them zero"),
        "{count} of {length}"
    );
    let report = extract_all(&padded);
    assert!(report.is_complete());
    let other_data = |warnings: &[String]| {
        (warnings.iter())
            .filter(|warning| warning.contains("other data behind the ZIP archive"))
            .count()
    };
    // Padding is nobody's data.
    assert_eq!(other_data(&snapshot.warnings), 0);
    assert_eq!(other_data(&report.warnings), 0);
    assert_eq!(written(&padded), pairs(&[("a.txt", "hello\n")]));

    let whole = zip_fixture(&[EntryFixture::stored(b"a.txt", b"hello")], b"a comment").bytes;
    assert_eq!(
        detail(&TempArchive::new(&whole).open(), "Data behind the archive"),
        None
    );
    for rest in [
        &b"junk"[..],
        &[b'x'; 300_000],
        b"PK\x05\x06 is no end record, PK\x01\x02 no entry\0\0",
    ] {
        let bytes = [&whole, rest].concat();
        let file = TempArchive::new(&bytes);
        let snapshot = file.open();
        let count = detail(&snapshot, "Data behind the archive").unwrap();
        assert_eq!(count.replace(',', ""), format!("{} bytes", rest.len()));
        assert_eq!(
            snapshot.comment_hex,
            crate::settings::hex_encode(b"a comment")
        );
        assert_eq!(preview(&snapshot, 0).bytes, b"hello");
        assert_eq!(other_data(&snapshot.warnings), 1);
        let report = extract_all(&file);
        assert!(report.is_complete());
        assert_eq!(other_data(&report.warnings), 1, "{:?}", report.warnings);
        fs::remove_dir_all(file.directory.join("out")).unwrap();
        // A save writes the archive alone, so it is refused with the reason.
        for capability in [ArchiveCapability::Delete, ArchiveCapability::ReplaceArchive] {
            let error = snapshot.require(capability).unwrap_err().to_string();
            assert!(
                error.contains("behind its end, which a save would lose"),
                "{error}"
            );
        }
        assert_eq!(fs::read(&file.path).unwrap(), bytes);
    }
}

#[test]
fn a_zip_inside_the_data_of_a_cut_one_is_not_taken_for_it() {
    let inner = zip_fixture(&[EntryFixture::stored(b"inner.txt", b"inner")], b"").bytes;
    let outer = zip_fixture(
        &[
            EntryFixture::stored(b"inner.zip", &inner),
            EntryFixture::stored(b"later.txt", &[b'x'; 5000]),
        ],
        b"",
    );
    let cut = &outer.bytes[..outer.bytes.len() - 3000];
    let error = open_archive(
        &TempArchive::new(cut).path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap_err();
    assert!(error.to_string().contains("EOCD"), "{error}");
}

#[test]
fn a_zip_behind_a_script_or_a_header_opens_when_its_program_reads_it() {
    let files = pairs(&[("a.txt", "hello\n"), ("d", "/"), ("d/b.txt", "world\n")]);
    for (archive, expected) in [
        ("zipapp.pyz", pairs(&[("__main__.py", "print(1)\n")])),
        ("script-adjusted.zip", files.clone()),
        ("script.zip", files.clone()),
        ("extension.crx", files.clone()),
        ("module.jmod", files.clone()),
    ] {
        let file = on_disk(archive);
        let snapshot = file.open();
        assert!(snapshot.capabilities().format.id.starts_with("zip"));
        assert!(!snapshot.capabilities().supports(ArchiveCapability::Delete));
        assert!(snapshot.require(ArchiveCapability::Delete).is_err());
        assert!(extract_all(&file).is_complete(), "{archive}");
        assert_eq!(written(&file), expected, "{archive}");
    }
    let adjusted = on_disk("script-adjusted.zip").open();
    assert_eq!(
        detail(&adjusted, "Data before the archive").as_deref(),
        Some("17 bytes")
    );
    // A disk or a download can add zeros, and somebody other data.
    for (archive, expected) in [
        ("zipapp.pyz", pairs(&[("__main__.py", "print(1)\n")])),
        ("script-adjusted.zip", files.clone()),
        ("script.zip", files.clone()),
        ("extension.crx", files.clone()),
        ("module.jmod", files.clone()),
    ] {
        for (rest, shown) in [
            (vec![0; 100_000], "100,000 bytes, all of them zero"),
            (vec![b'x'; 5000], "5,000 bytes"),
        ] {
            let file = on_disk(archive);
            fs::write(&file.path, [corpus(archive), rest].concat()).unwrap();
            let snapshot = file.open();
            assert_eq!(
                detail(&snapshot, "Data behind the archive").as_deref(),
                Some(shown),
                "{archive}"
            );
            assert!(snapshot.require(ArchiveCapability::Delete).is_err());
            assert!(extract_all(&file).is_complete(), "{archive}");
            assert_eq!(written(&file), expected, "{archive}");
        }
    }
    // Nothing says that a picture is read as a ZIP.
    let file = on_disk("picture-and.zip");
    let error = open_archive(
        &file.path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap_err();
    assert!(
        matches!(error, ArchiveError::InterpretationRequired { .. }),
        "{error:?}"
    );
}

/// The skipped outputs of a report: the path and the reason.
fn skipped(report: &ExtractionReport) -> Vec<(&str, SkipReason)> {
    report
        .skipped
        .iter()
        .map(|output| (output.path.as_str(), output.reason))
        .collect()
}

#[test]
fn paths_from_the_root_and_doubled_separators_are_written_below_the_destination() {
    let root = pairs(&[("a.txt", "hello\n"), ("d", "/"), ("d/b.txt", "world\n")]);
    let seven = pairs(&[
        ("a.txt", "hello\n"),
        ("tmp", "/"),
        ("tmp/arcforge-everyday", "/"),
        ("tmp/arcforge-everyday/a.txt", "hello\n"),
    ]);
    for (archive, expected, relative) in [
        ("tar-absolute.tar", &root, 3),
        ("tar-doubled.tar", &root, 1),
        ("7z-absolute.7z", &seven, 1),
    ] {
        let file = on_disk(archive);
        let report = extract_all(&file);
        assert!(report.is_complete(), "{archive}: {report:?}");
        assert!(report.changed_names.is_empty(), "{archive}: {report:?}");
        assert_eq!(report.relative_paths, relative, "{archive}");
        assert_eq!(&written(&file), expected, "{archive}");
    }
}

#[test]
fn a_path_out_of_the_destination_is_left_out_alone() {
    let file = on_disk("tar-parent.tar");
    let report = extract_all(&file);
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(skipped(&report), [("../d/b.txt", SkipReason::UnsafePath)]);
    assert!(!report.is_whole() && !report.is_complete());
    assert_eq!(
        report.warnings,
        ["“../d/b.txt” cannot be extracted: its path leads out of the destination."]
    );
    assert_eq!(written(&file), pairs(&[("a.txt", "hello\n")]));
    assert!(!file.directory.join("d").exists());
}

#[test]
fn every_kind_of_path_is_extracted_or_left_out_for_itself() {
    let long = "p/".repeat(3000) + "a.txt";
    let names: [&[u8]; 14] = [
        b"ok.txt",
        b"/etc/passwd",
        b"C:/Windows/win.ini",
        b"d//x.txt",
        b"d/./y.txt",
        b"d/../z.txt",
        b"../up.txt",
        b"d/../../up2.txt",
        b"/../up3.txt",
        b"//server/share/s.txt",
        b"n\0ul.txt",
        b"m/._.",
        long.as_bytes(),
        b"/ok.txt",
    ];
    let file = from_system(3, &names);
    let report = extract_all(&file);
    assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
    let left: BTreeSet<_> = skipped(&report).into_iter().map(|(path, _)| path).collect();
    assert_eq!(
        left,
        BTreeSet::from(["../up.txt", "d/../../up2.txt", "/../up3.txt", long.as_str()])
    );
    assert_eq!(report.left_out(), 4);
    let files: BTreeSet<_> = written(&file)
        .into_iter()
        .filter(|(_, data)| data == "data")
        .map(|(name, _)| name)
        .collect();
    let expected = [
        "ok.txt",
        "ok (1).txt",
        "etc/passwd",
        "Windows/win.ini",
        "d/x.txt",
        "d/y.txt",
        "z.txt",
        "server/share/s.txt",
        "n_ul.txt",
        "m/.__",
    ];
    assert_eq!(files, expected.map(str::to_owned).into());
    // Nothing but the archive and its output is there.
    assert_eq!(fs::read_dir(&file.directory).unwrap().count(), 2);
    assert_eq!(report.relative_paths, 7);
}

/// A script that needs the names of the archive gets them or nothing.
#[test]
fn names_that_must_stay_are_not_made_relative() {
    let options = ExtractionOptions {
        names: NameChoice::Stop,
        ..ExtractionOptions::default()
    };
    for name in [&b"/etc/passwd"[..], b"d//x.txt", b"../x.txt"] {
        let file = from_system(3, &[name]);
        let out = file.directory.join("out");
        let error = extract_archive_with(
            &file.open(),
            &ExtractionSelection::All,
            &out,
            &options,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap_err();
        assert!(
            matches!(error, ArchiveError::UnsafeEntryPath { .. }),
            "{error:?}"
        );
        assert!(!out.exists());
    }
}

#[test]
fn a_name_with_a_colon_is_an_ordinary_one_except_on_windows() {
    let file = from_system(3, &[b"a:b.txt"]);
    assert!(extract_all(&file).is_complete());
    let name = if cfg!(windows) { "a_b.txt" } else { "a:b.txt" };
    assert_eq!(written(&file), pairs(&[(name, "data")]));
}

/// A link of the archive is never a way out, whatever its own path was.
#[test]
fn a_link_at_an_absolute_path_is_checked_from_where_it_is_written() {
    let mut entries = [
        EntryFixture::stored(b"/l/in", b"../a.txt"),
        EntryFixture::stored(b"d/../out", b"../a.txt"),
        EntryFixture::stored(b"/l/in/through.txt", b"data"),
        EntryFixture::stored(b"/a.txt", b"data"),
    ];
    entries[3].data = b"data".to_vec();
    let mut fixture = zip_fixture(&entries, b"");
    for (index, &central) in fixture.central_headers.iter().enumerate() {
        fixture.bytes[central + 5] = 3;
        let mode: u32 = if index < 2 { 0o120_777 } else { 0o100_644 };
        fixture.bytes[central + 38..central + 42].copy_from_slice(&(mode << 16).to_le_bytes());
    }
    let file = TempArchive::new(&fixture.bytes);
    let report = extract_all(&file);
    assert_eq!(skipped(&report), [("out", SkipReason::LinkTargetOutside)]);
    let out = file.directory.join("out");
    assert_eq!(fs::read(out.join("a.txt")).unwrap(), b"data");
    assert_eq!(fs::read(out.join("l/in (1)/through.txt")).unwrap(), b"data");
    #[cfg(unix)]
    assert_eq!(
        fs::read_link(out.join("l/in")).unwrap(),
        Path::new("../a.txt")
    );
}

#[test]
fn links_in_7z_are_listed_with_their_target_and_created() {
    for archive in ["7z-links.7z", "bsdtar-links.7z"] {
        let file = on_disk(archive);
        let snapshot = file.open();
        let targets: BTreeSet<_> = snapshot
            .entries
            .iter()
            .filter(|entry| entry.kind == EntryKind::Symlink)
            .map(|entry| match &entry.link {
                Some(EntryLink::Symbolic { target, .. }) => {
                    (entry.name.display.as_str(), target.as_deref().unwrap())
                }
                other => panic!("{archive}: {other:?}"),
            })
            .collect();
        assert_eq!(
            targets,
            BTreeSet::from([
                ("d/up", "../a.txt"),
                ("folder", "d"),
                ("link", "a.txt"),
                ("root", "/etc/hosts"),
            ]),
            "{archive}"
        );
        // A link is never written as a file.
        let id = snapshot
            .entries
            .iter()
            .find(|entry| entry.name.display == "link")
            .unwrap()
            .id;
        let mut stream = begin_stream(
            &snapshot,
            &StreamLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap();
        let mut sink = Vec::new();
        assert!(stream.copy_entry(id, &mut sink, &mut |_| {}).is_err());
        assert!(sink.is_empty());
        drop(stream);
        // Its preview is the target, as in a ZIP.
        let preview = preview_entry(
            &snapshot,
            id,
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        );
        assert_eq!(preview.unwrap().text.as_deref(), Some("a.txt"));
        let report = extract_all(&file);
        assert_eq!(
            skipped(&report),
            [("root", SkipReason::LinkTargetOutside)],
            "{archive}"
        );
        assert_eq!((report.links_created, report.files_written), (3, 2));
        #[cfg(unix)]
        assert_eq!(
            written(&file),
            pairs(&[
                ("a.txt", "hello\n"),
                ("d", "/"),
                ("d/b.txt", "world\n"),
                ("d/up", "-> ../a.txt"),
                ("folder", "-> d"),
                ("link", "-> a.txt"),
            ])
        );
        let tested = test_archive(
            &snapshot,
            &(0..snapshot.entries.len() as u64).collect(),
            IntegrityMode::Test,
            &StreamLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        );
        assert_eq!(tested.unwrap().outcome, TestOutcome::Verified, "{archive}");
    }
}

#[test]
fn a_tar_with_a_label_opens_and_info_shows_it() {
    for archive in ["tar-label.tar", "tar-label.tar.gz", "tar-label-posix.tar"] {
        let file = on_disk(archive);
        let snapshot = file.open();
        assert_eq!(snapshot.entries.len(), 1, "{archive}");
        assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
        assert_eq!(detail(&snapshot, "Volume label").as_deref(), Some("Backup"));
        assert!(extract_all(&file).is_complete());
        assert_eq!(written(&file), pairs(&[("a.txt", "hello\n")]));
    }
}

#[test]
fn a_tar_without_members_is_an_empty_archive() {
    for archive in ["tar-empty.tar", "tar-empty.tar.gz"] {
        let file = on_disk(archive);
        assert!(file.open().entries.is_empty(), "{archive}");
        let report = extract_all(&file);
        assert!(report.is_complete() && !report.wrote_something());
        assert!(written(&file).is_empty());
    }
    // Zeros without the name of a TAR, or with something behind them, are none.
    let mut bytes = corpus("tar-empty.tar");
    let mut file = TempArchive::new(&bytes);
    let open = |path: &Path| {
        open_archive(
            path,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
    };
    assert!(open(&file.path).is_err());
    file.path = file.directory.join("disk.tar");
    bytes[9000] = 1;
    fs::write(&file.path, &bytes).unwrap();
    assert!(open(&file.path).is_err());
}

/// The volumes `volume-SET-N.tar` of the corpus in one folder, called as
/// `name` says. The set has the number of the last one.
fn volumes(set: &str, name: impl Fn(u32) -> String) -> (TempArchive, u32) {
    let file = TempArchive::new(b"");
    let mut count = 0;
    while CORPUS.contains(&format!("\nvolume-{set}-{}.tar ", count + 1)) {
        count += 1;
        let bytes = corpus(&format!("volume-{set}-{count}.tar"));
        fs::write(file.directory.join(name(count)), bytes).unwrap();
    }
    assert!(count > 1, "{set}: {count}");
    (file, count)
}

#[test]
fn the_volumes_of_a_tar_open_together_from_any_of_them() {
    let expected = pairs(&[
        ("v", "/"),
        ("v/one.bin", &"one\n".repeat(1000)),
        ("v/three.txt", &"three\n".repeat(700)),
        ("v/two.txt", "two\n"),
    ]);
    let namings: [fn(u32) -> String; 5] = [
        |number| format!("backup-{number}.tar"),
        |number| format!("backup.{number:03}.tar"),
        |number| format!("backup.tar.{number}"),
        // The script in the manual of GNU tar leaves the number out of the
        // first name.
        |number| match number {
            1 => "backup.tar".to_owned(),
            number => format!("backup.tar-{number}"),
        },
        |number| match number {
            1 => "backup.tar".to_owned(),
            number => format!("backup-{number}.tar"),
        },
    ];
    for set in ["gnu", "label", "posix"] {
        for (index, name) in namings.iter().enumerate() {
            let (mut file, count) = volumes(set, name);
            for selected in 1..=count {
                let case = format!("{set} {index} {selected}");
                file.path = file.directory.join(name(selected));
                let snapshot = file.open();
                // A volume that starts with a header of the archive has no
                // mark.
                assert!(
                    (snapshot.warnings.iter()).all(|warning| warning.contains("its name")),
                    "{case}: {:?}",
                    snapshot.warnings
                );
                let layer = snapshot.location.as_ref().unwrap().layers.last().unwrap();
                assert!(
                    layer
                        .interpretation
                        .evidence
                        .contains(&format!("{count} volumes")),
                    "{case}: {}",
                    layer.interpretation.evidence
                );
                let info = archive_properties(
                    &snapshot,
                    &BTreeSet::new(),
                    &BTreeSet::new(),
                    &CancellationToken::new(),
                );
                assert_eq!(info.unwrap().volume_count, Some(count), "{case}");
                assert!(
                    !snapshot
                        .capabilities()
                        .supports(ArchiveCapability::ReplaceArchive)
                );
                let report = extract_all(&file);
                assert!(report.is_complete(), "{case}: {report:?}");
                assert_eq!(written(&file), expected, "{case}");
                fs::remove_dir_all(file.directory.join("out")).unwrap();
            }
        }
    }
}

#[test]
fn a_missing_or_wrong_volume_is_named() {
    let name = |number| format!("backup-{number}.tar");
    let open = |file: &TempArchive| {
        open_archive(
            &file.path,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
    };
    for set in ["gnu", "label", "posix"] {
        // The last volume of two sets has only the end of the archive, which
        // does not say that there are others.
        for missing in [1, 2] {
            let (mut file, _) = volumes(set, name);
            fs::remove_file(file.directory.join(name(missing))).unwrap();
            file.path = file.directory.join(name(3));
            match open(&file) {
                Err(ArchiveError::MissingSidecar { reference, .. }) => {
                    assert_eq!(reference, name(missing), "{set}");
                }
                other => panic!("{set} {missing}: {other:?}"),
            }
        }
        // The third one is there twice.
        let (mut file, _) = volumes(set, name);
        fs::copy(file.directory.join(name(3)), file.directory.join(name(2))).unwrap();
        file.path = file.directory.join(name(3));
        assert!(open(&file).is_err(), "{set}");
    }
    // Without the others the first one is what it was: a cut archive.
    let (mut file, count) = volumes("gnu", name);
    for number in 2..=count {
        fs::remove_file(file.directory.join(name(number))).unwrap();
    }
    file.path = file.directory.join(name(1));
    assert!(file.open().session.damage().is_some());
}

fn open_result(file: &TempArchive) -> Result<ArchiveSnapshot, ArchiveError> {
    open_archive(
        &file.path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
}

/// GNU tar announces the next file when a volume ends between two members. In
/// front of a folder, and inside the records of a long name, it says nothing.
#[test]
fn a_volume_can_end_between_members_and_inside_a_long_name() {
    let (one, two, three) = ("1".repeat(30000), "2".repeat(9000), "3".repeat(12000));
    let files = [
        ("v", "/"),
        ("v/one.bin", &*one),
        ("v/three.bin", &*three),
        ("v/two.bin", &*two),
    ];
    let long = format!("v/{}", "long-name-".repeat(12));
    let (whole, pad, less) = ("7".repeat(19968), "8".repeat(3072), "9".repeat(2560));
    let folder = [
        ("v", "/"),
        ("v/link", "-> one.bin"),
        ("v/sub", "/"),
        ("v/whole.bin", &*whole),
    ];
    let name = [
        ("v", "/"),
        ("v/link", "-> one.bin"),
        (&*long, "long\n"),
        ("v/pad.bin", &*pad),
    ];
    let label = [
        ("v", "/"),
        ("v/less.bin", &*less),
        ("v/link", "-> one.bin"),
        (&*long, "long\n"),
    ];
    for (set, expected) in [
        ("between", &files),
        ("between-label", &files),
        ("between-posix", &files),
        ("folder", &folder),
        ("name", &name),
        ("name-label", &label),
    ] {
        let (mut file, count) = volumes(set, |number| format!("x-{number}.tar"));
        for selected in 1..=count {
            // It is an archive of its own as well, and on macOS a look beside
            // it could ask the user for access to the folder.
            if cfg!(target_os = "macos") && set == "folder" && selected == count {
                continue;
            }
            file.path = file.directory.join(format!("x-{selected}.tar"));
            let report = extract_all(&file);
            // Windows creates links only in its developer mode.
            assert!(
                report.is_complete() || cfg!(windows),
                "{set} {selected}: {report:?}"
            );
            // Nothing but its name says that the volume comes next.
            let by_name = (report.warnings.iter()).any(|warning| warning.contains("its name"));
            let marked = !matches!(set, "folder" | "between");
            assert_eq!(by_name, !marked, "{set}: {:?}", report.warnings);
            if cfg!(unix) {
                assert_eq!(written(&file), pairs(expected), "{set} {selected}");
            }
            fs::remove_dir_all(file.directory.join("out")).unwrap();
        }
        // Without its end the set is not whole, and nothing else says so.
        fs::remove_file(file.directory.join(format!("x-{count}.tar"))).unwrap();
        file.path = file.directory.join("x-1.tar");
        match open_result(&file) {
            Err(ArchiveError::MissingSidecar { reference, .. }) if count > 2 => {
                assert_eq!(reference, format!("x-{count}.tar"), "{set}");
            }
            Ok(_) if count == 2 => {
                let report = extract_all(&file);
                let cautioned = report
                    .warnings
                    .iter()
                    .any(|warning| warning.contains("no end marker"));
                assert!(
                    cautioned || report.archive_damage.is_some(),
                    "{set}: {report:?}"
                );
            }
            other => panic!("{set}: {other:?}"),
        }
    }
}

/// The volumes of two sets that have the same sizes.
#[test]
fn volumes_of_two_sets_are_never_joined() {
    let name = |number| format!("x-{number}.tar");
    for (first, second, changed) in [
        ("between", "other", 2),
        ("other", "between", 2),
        ("between-label", "between", 2),
        ("between", "between-label", 2),
    ] {
        let (mut file, count) = volumes(first, name);
        let other = corpus(&format!("volume-{second}-{changed}.tar"));
        fs::write(file.directory.join(name(changed)), other).unwrap();
        for selected in 1..=count {
            file.path = file.directory.join(name(selected));
            let case = format!("{first} {second} {changed} {selected}");
            let Err(error) = open_result(&file) else {
                panic!("{case} opens");
            };
            let case = format!("{case}: {error}");
            assert!(matches!(error, ArchiveError::InvalidArchive(_)), "{case}");
            assert!(
                error.to_string().contains(&format!("“{}”", name(changed))),
                "{case}"
            );
        }
    }
}

/// A volume that ends between two members does not say what comes next, and the
/// one behind it does not say what came before. GNU tar cannot tell them apart
/// either, so there is a note.
#[test]
fn a_volume_that_only_its_name_puts_in_its_place_is_named() {
    for (third, expected) in [("between", "v/three.bin"), ("other", "w/three.bin")] {
        let (mut file, _) = volumes("between", |number| format!("x-{number}.tar"));
        let last = corpus(&format!("volume-{third}-3.tar"));
        fs::write(file.directory.join("x-3.tar"), last).unwrap();
        file.path = file.directory.join("x-1.tar");
        let snapshot = file.open();
        assert_eq!(snapshot.entries[2].name.display, expected);
        for warnings in [&snapshot.warnings, &extract_all(&file).warnings] {
            assert_eq!(warnings.len(), 1, "{warnings:?}");
            assert!(warnings[0].contains("“x-3.tar”"), "{warnings:?}");
        }
    }
}

/// `x-9.tar` comes before `x-10.tar`, and `x-09.tar` as well.
#[test]
fn ten_and_more_volumes_open_from_any_of_them() {
    for name in [
        |number: u32| format!("x-{}.tar", number + 7),
        |number: u32| format!("x-{:02}.tar", number + 7),
        |number: u32| format!("x-{}.tar", number + 97),
    ] {
        let (mut file, count) = volumes("between", name);
        for selected in 1..=count {
            file.path = file.directory.join(name(selected));
            assert_eq!(file.open().entries.len(), 3, "{}", name(selected));
        }
    }
}

/// A user can call an archive `Photos Volume 2`. It ends, and no volume before
/// it goes on, so it is one of its own.
#[test]
fn an_archive_with_the_label_of_a_volume_opens_alone() {
    for archive in ["tar-label-volume.tar", "tar-label-volume-posix.tar"] {
        for (name, others) in [
            ("holiday.tar", &[][..]),
            ("holiday-2.tar", &["holiday-1.tar", "holiday-3.tar"]),
        ] {
            let mut file = TempArchive::new(b"");
            for name in others.iter().chain([&name]) {
                fs::write(file.directory.join(name), corpus(archive)).unwrap();
            }
            file.path = file.directory.join(name);
            let snapshot = file.open();
            assert_eq!(snapshot.entries.len(), 1, "{archive} {name}");
            assert_eq!(
                detail(&snapshot, "Volume label").as_deref(),
                Some("Photos Volume 2")
            );
            assert!(
                snapshot
                    .capabilities()
                    .supports(ArchiveCapability::ReplaceArchive)
            );
            let report = extract_all(&file);
            assert!(report.is_complete());
            // It could be a volume all the same.
            assert!(
                report
                    .warnings
                    .iter()
                    .any(|warning| warning.contains("“Photos Volume 2”")),
                "{:?}",
                report.warnings
            );
        }
    }
}

/// Many healthy archives have no end marker, so that is no damage. A volume
/// that is alone looks the same, so the report has a note.
#[test]
fn an_archive_without_an_end_marker_is_whole_and_says_so() {
    let mut file = TempArchive::new(b"");
    file.path = file.directory.join("a.tar");
    fs::write(&file.path, &corpus("tar-label.tar")[..1536]).unwrap();
    let snapshot = file.open();
    let said = |warnings: &[String]| {
        warnings
            .iter()
            .filter(|text| text.contains("no end marker"))
            .count()
    };
    assert_eq!(said(&snapshot.warnings), 1);
    let opened = extract_all(&file);
    let streamed = extract_archive_streaming(
        &file.path,
        &OpenRequest::new(
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &TraversalBudget::new(TraversalLimits::default(), &CancellationToken::new()),
        ),
        &file.directory.join("streamed"),
        &ExtractionOptions::default(),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    );
    let StreamedExtraction::Extracted(streamed) = streamed.unwrap() else {
        panic!("not streamed");
    };
    for report in [opened, streamed.report] {
        assert!(report.is_complete());
        assert_eq!(said(&report.warnings), 1, "{:?}", report.warnings);
    }
}

/// Two archives whose names count are two archives.
#[test]
fn a_file_with_the_next_number_that_continues_nothing_stays_out() {
    let mut file = TempArchive::new(b"");
    for number in 1..=3 {
        let path = file.directory.join(format!("day-{number}.tar"));
        fs::write(path, corpus("tar-label.tar")).unwrap();
    }
    file.path = file.directory.join("day-2.tar");
    let snapshot = file.open();
    assert_eq!(snapshot.entries.len(), 1);
    assert!(
        snapshot
            .capabilities()
            .supports(ArchiveCapability::ReplaceArchive)
    );
}

#[test]
fn the_holes_of_a_file_take_no_room() {
    for archive in [
        "tar-sparse-gnu.tar",
        "tar-sparse-pax.tar",
        "tar-sparse-pax-0.1.tar",
    ] {
        let file = on_disk(archive);
        for streamed in [false, true] {
            let out = file
                .directory
                .join(if streamed { "streamed" } else { "out" });
            if streamed {
                let budget =
                    TraversalBudget::new(TraversalLimits::default(), &CancellationToken::new());
                let (policy, limits) = (FilenamePolicy::default(), ArchiveLimits::default());
                let done = extract_archive_streaming(
                    &file.path,
                    &OpenRequest::new(&policy, &limits, &budget),
                    &out,
                    &ExtractionOptions::default(),
                    &ExtractionLimits::default(),
                    &CancellationToken::new(),
                    &mut |_| {},
                );
                let Ok(StreamedExtraction::Extracted(done)) = done else {
                    panic!("{archive}: {done:?}");
                };
                assert_eq!(done.report.bytes_written, 64 << 20);
            } else {
                assert!(extract_all(&file).is_complete());
            }
            let image = out.join("disk.img");
            let bytes = fs::read(&image).unwrap();
            assert_eq!(bytes.len(), 64 << 20, "{archive}");
            let set: Vec<_> = (0..bytes.len()).filter(|&at| bytes[at] != 0).collect();
            assert_eq!(set, [32 << 20], "{archive}");
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt as _;
                let used = fs::metadata(&image).unwrap().blocks() * 512;
                // The disk of the test may be one without holes.
                let probe = file.directory.join("probe");
                File::create(&probe).unwrap().set_len(1 << 20).unwrap();
                if fs::metadata(&probe).unwrap().blocks() == 0 {
                    assert!(used < 1 << 20, "{archive}: {used}");
                }
            }
        }
    }
}

/// `./` is the folder that everything is extracted to. When it has data, that
/// data would be lost, so it is an entry that is left out.
#[test]
fn a_top_folder_that_has_data_is_not_lost_without_a_word() {
    for name in [&b"./"[..], b"/"] {
        let file = from_system(3, &[name, b"a.txt"]);
        let snapshot = file.open();
        assert!(!snapshot.entries[0].is_top_folder());
        let report = extract_all(&file);
        assert_eq!(report.left_out(), 1, "{report:?}");
        assert_eq!(report.skipped[0].reason, SkipReason::UnknownType);
        assert_eq!(report.files_written, 1);
    }
}

#[cfg(unix)]
#[test]
fn a_link_to_a_name_with_a_colon_is_created() {
    let mut fixture = zip_fixture(
        &[
            EntryFixture::stored(b"a:b.txt", b"data"),
            EntryFixture::stored(b"link", b"a:b.txt"),
            EntryFixture::stored(b"drive", b"C:/a.txt"),
        ],
        b"",
    );
    for link in [1, 2] {
        // The external attributes, with the Unix mode of a link.
        let at = fixture.central_headers[link] + 38;
        fixture.bytes[at..at + 4].copy_from_slice(&(0o120_777_u32 << 16).to_le_bytes());
    }
    let file = TempArchive::new(&fixture.bytes);
    let report = extract_all(&file);
    assert_eq!(skipped(&report), [("drive", SkipReason::LinkTargetOutside)]);
    assert_eq!(
        written(&file),
        pairs(&[("a:b.txt", "data"), ("link", "-> a:b.txt")])
    );
}

/// What an image that starts Linux holds, whatever the order of its archives.
/// `release` is the text of the file that two of them have.
#[cfg(unix)]
fn start_image(release: &str) -> Vec<(String, String)> {
    pairs(&[
        ("bin", "-> usr/bin"),
        ("etc", "/"),
        ("etc/release", release),
        ("four", "a link of the last\n"),
        ("init", "#!/bin/sh\n"),
        ("kernel", "/"),
        ("kernel/x86", "/"),
        ("kernel/x86/microcode", "/"),
        ("kernel/x86/microcode/AuthenticAMD.bin", "amd\n"),
        ("kernel/x86/microcode/GenuineIntel.bin", "intel\n"),
        ("one", "a link of the first\n"),
        ("three", "a link of the last\n"),
        ("two", "a link of the first\n"),
        ("usr", "/"),
        ("usr/bin", "/"),
        ("usr/bin/tool", "tool\n"),
    ])
}

/// Linux unpacks all archives of the image, one after the other, so the last
/// file with a name stays (#1117).
#[test]
fn all_archives_of_an_image_that_starts_linux_are_listed_and_the_last_file_wins() {
    for (name, compression, release) in [
        ("initrd.img", "None, gzip", "main\n"),
        ("initrd-late.img", "gzip, None, XZ", "early\n"),
    ] {
        let file = on_disk(name);
        let snapshot = file.open();
        assert_eq!(snapshot.capabilities().format.id, "cpio", "{name}");
        let detail = |label| detail(&snapshot, label).unwrap();
        assert_eq!(detail("Archives"), "3, one after the other");
        assert_eq!(detail("Compression"), compression, "{name}");
        // A folder that comes again is no second item to choose from.
        let warned: Vec<_> = (snapshot.entries.iter())
            .filter(|entry| !entry.warnings.is_empty())
            .map(|entry| entry.name.display.as_str())
            .collect();
        assert_eq!(warned, ["etc/release"], "{name}");
        let report = extract_all(&file);
        assert!(report.is_complete(), "{name}: {report:?}");
        assert!(report.warnings.is_empty(), "{name}: {:?}", report.warnings);
        assert_eq!(report.relative_links, 1, "{name}");
        // Only the file that comes twice was left out, and no folder.
        assert_eq!(
            skipped(&report),
            [("etc/release", SkipReason::Superseded)],
            "{name}"
        );
        #[cfg(unix)]
        assert_eq!(written(&file), start_image(release), "{name}");
        #[cfg(not(unix))]
        let _ = release;
    }
}

/// Linux writes through a link of the archive. The list has the path where the file
/// ends, so an extraction does not have to.
#[test]
fn a_file_below_a_link_of_an_image_is_where_the_link_leads() {
    let file = on_disk("initrd-links.img");
    let snapshot = file.open();
    let named = |name: &str| {
        let entry = (snapshot.entries.iter()).find(|entry| entry.name.display == name);
        entry.unwrap_or_else(|| panic!("no {name}"))
    };
    for (name, stored) in [("usr/bin/new", "bin/new"), ("usr/more", "etc/up/more")] {
        let details = entry_properties(&snapshot, named(name)).format_details;
        let shown = details.iter().find(|detail| detail.label == "Stored as");
        assert_eq!(shown.map(|detail| detail.value.as_str()), Some(stored));
    }
    let report = extract_all(&file);
    assert!(report.is_complete(), "{report:?}");
    assert!(report.changed_names.is_empty() && report.skipped.is_empty());
    let out = file.directory.join("out");
    assert_eq!(fs::read(out.join("usr/bin/new")).unwrap(), b"new\n");
    assert_eq!(fs::read(out.join("usr/more")).unwrap(), b"more\n");
    #[cfg(unix)]
    assert_eq!(fs::read(out.join("bin/new")).unwrap(), b"new\n");
}

#[test]
fn what_follows_the_archives_of_an_image_is_told() {
    let bytes = corpus("initrd.img");
    let whole = on_disk("initrd.img").open().entries.len();
    let gzip = |data: &[u8]| {
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    };
    // Linux itself can have settings there. No text is an archive, and neither is
    // packed data without one.
    for more in [
        b"\0\0\0\0#BOOTCONFIG\n".to_vec(),
        b"init=/bin/sh quiet, and a text that is as long as a header\n".repeat(20),
        b"]\0\0\x80\0 looks like LZMA to Linux".to_vec(),
        b"BZh is how bzip2 starts, and a digit from 1 to 9 follows".to_vec(),
        gzip(b"only a text"),
    ] {
        let file = TempArchive::new(&[&bytes[..], &more].concat());
        let snapshot = file.open();
        assert_eq!(snapshot.entries.len(), whole);
        let warnings = ["Data that is not part of the archive follows its end."];
        assert_eq!(snapshot.warnings, warnings);
        let report = extract_all(&file);
        assert!(report.is_complete(), "{report:?}");
        assert_eq!(report.warnings, warnings);
    }
    // The last archive is cut off. The files of the others are there, and the
    // extraction says that some can be missing.
    let start = bytes.windows(3).rposition(|bytes| bytes == [0x1f, 0x8b, 8]);
    let start = start.unwrap();
    let plain = corpus("root-links.cpio");
    for rest in [
        bytes[start..bytes.len() - 60].to_vec(),
        plain[..150].to_vec(),
        gzip(&plain[..150]),
    ] {
        let file = TempArchive::new(&[&bytes[..start], &rest].concat());
        let snapshot = file.open();
        let two = |entry: &ArchiveEntry| entry.name.display == "two";
        assert!(snapshot.entries.iter().any(two));
        let report = extract_all(&file);
        assert!(!report.is_complete(), "{report:?}");
        assert!(report.archive_damage.is_some());
    }
}

/// The formats in which an archive can follow the first one of an image, and how many
/// bytes of a file say which one it is.
const NEXT: [(&str, &str, usize); 8] = [
    ("gz", "gzip", 2),
    ("bz2", "bzip2", 4),
    ("xz", "XZ", 6),
    ("zst", "Zstandard", 4),
    ("lz4", "LZ4", 4),
    ("legacy.lz4", "LZ4", 4),
    ("lzma", "LZMA", 13),
    ("lzo", "lzop", 4),
];

/// The files and folders of each of them.
const NEXT_FILES: usize = 6;

/// Open an image with an archive and `rest` behind it. Returns how many files the
/// rest has, the warnings of the list, and what an extraction says of damage.
fn behind_an_archive(rest: &[u8]) -> (usize, Vec<String>, Option<String>) {
    let first = first_archive();
    let alone = TempArchive::new(&first).open().entries.len();
    let snapshot = TempArchive::new(&[&first[..], rest].concat()).open();
    (
        snapshot.entries.len() - alone,
        snapshot.warnings.clone(),
        snapshot.session.extraction_damage(),
    )
}

const OTHER_DATA: &str = "Data that is not part of the archive follows its end.";

fn unread(format: &str) -> String {
    format!(
        "hat follows archive 1 looks like {format} and cannot be read, so files can be missing."
    )
}

#[test]
fn an_archive_behind_another_is_read_or_missed() {
    for (suffix, format, _) in NEXT {
        let next = corpus(&format!("next.{suffix}"));
        assert_eq!(
            behind_an_archive(&next),
            (NEXT_FILES, vec![], None),
            "{suffix}"
        );
        // Nothing of it can be read.
        let bytes = [&first_archive()[..], &next[..20]].concat();
        let file = TempArchive::new(&bytes);
        assert_eq!(
            file.open().warnings,
            [format!("W{}", unread(format))],
            "{suffix}"
        );
        let report = extract_all(&file);
        assert!(!report.is_whole(), "{suffix}");
        let damage = format!("The archive is damaged: w{}", unread(format));
        assert_eq!(report.archive_damage, Some(damage), "{suffix}");
        // A stream without an archive.
        let file =
            TempArchive::new(&[&first_archive()[..], &corpus(&format!("text.{suffix}"))].concat());
        let report = extract_all(&file);
        assert!(report.is_whole(), "{suffix}");
        assert_eq!(file.open().warnings, [OTHER_DATA], "{suffix}");
        assert!(
            report.warnings.iter().any(|note| note == OTHER_DATA),
            "{suffix}"
        );
    }
}

/// An image of a disk can follow, with many packed files. Not all of them are looked
/// at, and that is what is told.
#[test]
fn many_streams_in_other_data_are_not_called_an_archive() {
    let disk = |count| {
        let file = [&corpus("text.gz")[..], b"more of the disk"].concat();
        [&b"a disk"[..], &file.repeat(count)].concat()
    };
    let (_, warnings, damage) = behind_an_archive(&disk(100));
    assert_eq!((warnings, damage), (vec![OTHER_DATA.to_owned()], None));
    let (_, warnings, damage) = behind_an_archive(&disk(101));
    assert_eq!(
        warnings,
        [
            "What follows archive 1 has many compressed streams that were not all looked at, so files can be missing."
        ]
    );
    assert!(damage.is_some());
}

/// The files of an archive can be archives too, such as the parts of the kernel. A
/// damaged header in front of them is what is told.
#[test]
fn a_damaged_plain_archive_is_told_as_one() {
    let mut damaged = small_archive("lost");
    damaged[0] ^= 1;
    let rest = [damaged, corpus("next.gz")].concat();
    let (_, warnings, _) = behind_an_archive(&rest);
    assert_eq!(warnings, [format!("W{}", unread("CPIO"))]);
}

fn first_archive() -> Vec<u8> {
    corpus("root-links.cpio")
}

/// A window that no computer has room for is no reason to refuse the archives before
/// it, whether it is in the first frame or in a later one.
#[test]
fn a_window_of_two_terabytes_behind_an_archive_is_told() {
    // No size, no check, and the largest window there is, before an empty block.
    let frame = b"\x28\xb5\x2f\xfd\x00\xf8\x01\x00\x00";
    let (files, warnings, damage) = behind_an_archive(frame);
    assert_eq!(
        (files, warnings),
        (0, vec![format!("W{}", unread("Zstandard"))])
    );
    assert!(damage.is_some());
    let next = [&corpus("next.zst")[..], frame].concat();
    let (files, _, damage) = behind_an_archive(&next);
    assert_eq!(files, NEXT_FILES);
    assert!(damage.is_some());
}

/// An archive with one file.
fn small_archive(name: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    for (name, mode, data) in [(name, 0o100_644, &b"data\n"[..]), ("TRAILER!!!", 0, b"")] {
        let fields = [
            1,
            mode,
            0,
            0,
            1,
            0,
            data.len(),
            0,
            0,
            0,
            0,
            name.len() + 1,
            0,
        ];
        bytes.extend(b"070701");
        for field in fields {
            bytes.extend(format!("{field:08x}").bytes());
        }
        bytes.extend(name.bytes().chain([0]));
        bytes.resize(bytes.len().next_multiple_of(4), 0);
        bytes.extend(data);
        bytes.resize(bytes.len().next_multiple_of(4), 0);
    }
    bytes
}

/// What an image has must not depend on which of its parts are packed, and how. Each
/// file of each archive is listed, or the extraction says that some can be missing.
#[test]
fn the_parts_of_an_image_are_found_however_they_are_packed() {
    use crate::archive::stream::{CompressWriter, StreamFormat, StreamWriteOptions, lzop_tests};
    let formats = [
        None,
        Some(StreamFormat::Lzop),
        Some(StreamFormat::Gzip),
        Some(StreamFormat::Xz),
        Some(StreamFormat::Zstd),
    ];
    let pack = |format: Option<StreamFormat>, data: &[u8]| {
        let Some(format) = format else {
            return data.to_vec();
        };
        if format == StreamFormat::Lzop {
            return lzop_tests::Writer::default().file(data);
        }
        let options = StreamWriteOptions { format, level: 1 };
        let mut writer = CompressWriter::new(&options, Vec::new(), None).unwrap();
        writer.write_all(data).unwrap();
        writer.finish().unwrap()
    };
    // Each part with what to call it, and the file that it has.
    let parts = |file: &'static str| {
        let text = b"a text and no archive\n".repeat(30);
        let contents = [
            ("archive", small_archive(file), Some(file)),
            ("empty", Vec::new(), None),
            ("zeros", vec![0; 512], None),
            ("text", text.clone(), None),
            (
                "text and archive",
                [text, small_archive(file)].concat(),
                Some(file),
            ),
        ];
        let mut parts = Vec::new();
        for (what, data, file) in &contents {
            for format in formats {
                let name = format!("{} {what}", format.map_or("raw", StreamFormat::name));
                parts.push((name, pack(format, data), *file));
            }
        }
        parts
    };
    let (seconds, thirds) = (parts("second"), parts("third"));
    let none = ("nothing".to_owned(), Vec::new(), None);
    for first in &parts("first")[..formats.len()] {
        for second in &seconds {
            for third in thirds.iter().chain([&none]) {
                let all = [first, second, third];
                let what = all.map(|part| part.0.as_str()).join(", ");
                let file = TempArchive::new(&all.map(|part| &part.1[..]).concat());
                let snapshot = file.open();
                let listed = |name| {
                    let mut entries = snapshot.entries.iter();
                    entries.any(|entry| entry.name.display == name)
                };
                let complete = all.iter().filter_map(|part| part.2).all(listed);
                let damage = snapshot.session.extraction_damage();
                assert!(
                    complete || damage.is_some(),
                    "{what}: {:?}",
                    snapshot.warnings
                );
                if what.contains("text") {
                    assert!(!snapshot.warnings.is_empty(), "{what}");
                } else {
                    assert!(
                        complete && snapshot.warnings.is_empty(),
                        "{what}: {damage:?}"
                    );
                }
            }
        }
    }
}

/// Change one bit of the second archive, in every byte. Its files are listed then, or
/// the extraction says that some can be missing. Where a stream has no check, a name
/// can change without a trace.
#[test]
fn no_changed_bit_hides_an_archive_behind_another() {
    for (suffix, _, signature) in NEXT {
        let next = corpus(&format!("next.{suffix}"));
        for at in 0..next.len() {
            let mut changed = next.clone();
            changed[at] ^= 1 << (at % 8);
            let (files, warnings, damage) = behind_an_archive(&changed);
            let told = damage.is_some() || at < signature && warnings == [OTHER_DATA];
            assert!(
                files >= NEXT_FILES || told,
                "{suffix} at {at}: {files} {warnings:?}"
            );
        }
    }
    // The same without a stream. A name or a time can change without a trace.
    let next = first_archive();
    let files = TempArchive::new(&next).open().entries.len();
    for at in (0..next.len()).step_by(3) {
        let mut changed = next.clone();
        changed[at] ^= 1 << (at % 8);
        let (found, _, damage) = behind_an_archive(&changed);
        assert!(found >= files || damage.is_some(), "{at}: {found}");
    }
}

/// In a package and in the image of a disk with Linux, a link to `/usr` leads to
/// the `usr` that is next to it. It is written as a relative link to the same place
/// below the destination (#1117).
#[test]
fn a_link_from_the_top_of_a_file_system_is_written_as_a_relative_link() {
    for name in [
        "root-links.squashfs",
        "root-links.cramfs",
        "root-links.ext2",
        "root-links.deb",
        "root-links.rpm",
    ] {
        let file = on_disk(name);
        let report = extract_all(&file);
        // Out of the destination is still out.
        assert_eq!(
            skipped(&report),
            [("etc/out", SkipReason::LinkTargetOutside)],
            "{name}"
        );
        assert_eq!(
            (report.links_created, report.relative_links),
            (5, 4),
            "{name}"
        );
        #[cfg(unix)]
        {
            let links: Vec<_> = written(&file)
                .into_iter()
                .filter(|(_, shown)| shown.starts_with("-> "))
                .collect();
            assert_eq!(
                links,
                pairs(&[
                    ("bin", "-> usr/bin"),
                    ("etc/mtab", "-> ../proc/mounts"),
                    ("etc/top", "-> .."),
                    ("usr/bin/same", "-> tool"),
                    ("usr/sbin/start", "-> ../bin/tool"),
                ]),
                "{name}"
            );
            let out = file.directory.join("out");
            assert_eq!(fs::read(out.join("usr/sbin/start")).unwrap(), b"tool\n");
        }
    }
    // Any other archive can be of a folder, so such a link leads to the computer.
    let file = on_disk("root-links.cpio");
    let report = extract_all(&file);
    assert_eq!((report.links_created, report.relative_links), (1, 0));
    assert_eq!(report.left_out(), 5);
}

/// `wimlib-imagex capture --delta-from` leaves out what the other WIM has. Such a
/// file is whole, and what is not in it is not damaged (#1116).
#[test]
fn a_wim_without_its_base_says_that_data_is_in_another_file() {
    let file = on_disk("delta.wim");
    let snapshot = file.open();
    assert_eq!(snapshot.warnings.len(), 1, "{:?}", snapshot.warnings);
    let warning = &snapshot.warnings[0];
    assert!(warning.contains("2 files"), "{warning}");
    let missing = snapshot.missing_source().unwrap();
    assert_eq!(missing.files, 2);
    let needs_the_base = |error: &ArchiveError| match error {
        ArchiveError::MissingSidecar { kind, native, .. } => {
            assert_eq!(
                (kind.as_str(), native.to_str()),
                ("base WIM", Some("base.wim"))
            );
        }
        other => panic!("{other:?}"),
    };
    needs_the_base(&missing.error);
    for entry in &snapshot.entries {
        let found = snapshot.check_entry(EntryAccess::Preview, entry.id);
        if ["kept.txt", "sub/also.txt"].contains(&entry.name.display.as_str()) {
            needs_the_base(&found.unwrap_err());
        } else {
            found.unwrap();
        }
    }
    let report = extract_all(&file);
    assert_eq!(
        skipped(&report),
        [
            ("kept.txt", SkipReason::NotRead),
            ("sub/also.txt", SkipReason::NotRead)
        ]
    );
    let new = pairs(&[("new.txt", "new\n"), ("sub", "/")]);
    assert_eq!(written(&file), new);
}

#[test]
fn testing_a_delta_wim_identifies_the_entries_that_need_its_base() {
    let file = on_disk("delta.wim");
    let test = |snapshot: &ArchiveSnapshot| {
        test_archive(
            snapshot,
            &Default::default(),
            IntegrityMode::Test,
            &StreamLimits::user_started(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap()
    };
    let report = test(&file.open());
    assert_eq!(report.outcome, TestOutcome::Unverified);
    assert_eq!(report.damaged, 0);
    assert_eq!(
        report.missing_files(),
        [("base.wim", std::ffi::OsStr::new("base.wim"))]
    );
    let missing: Vec<_> = report
        .problems()
        .filter(|entry| matches!(&entry.verdict, EntryVerdict::MissingFile { needs, .. } if needs == "base WIM"))
        .map(|entry| entry.name.as_str())
        .collect();
    assert_eq!(missing, ["kept.txt", "sub/also.txt"]);
    let base = file.directory.join("original.wim");
    fs::write(&base, corpus("base.wim")).unwrap();
    let complete = test(&open_based_on(&file, &[&base]).unwrap());
    assert!(complete.missing_files().is_empty());
    assert_eq!(complete.verified, report.verified + 2);
}

/// Open `file` with `bases` as the files that it is based on.
fn open_based_on(file: &TempArchive, bases: &[&Path]) -> Result<ArchiveSnapshot, ArchiveError> {
    let mut policy = SidecarPolicy::none();
    for (name, path) in ["base.wim", "base2.wim"].iter().zip(bases) {
        policy.approve(&SidecarReference::Derived(name.into()), path.to_path_buf());
    }
    let (names, limits) = (FilenamePolicy::default(), ArchiveLimits::default());
    let budget = TraversalBudget::new(TraversalLimits::default(), &CancellationToken::new());
    let mut request = OpenRequest::new(&names, &limits, &budget);
    request.sidecars = Some(&policy);
    builtin_registry().open_request(&file.path, &request)
}

/// The file that was chosen is the one that is read, named in Info, and looked at
/// again when something is read.
#[test]
fn a_wim_reads_from_the_base_that_was_chosen_until_that_changes() {
    let file = on_disk("delta.wim");
    let base = file.directory.join("Last year.wim");
    fs::write(&base, corpus("base.wim")).unwrap();
    let snapshot = open_based_on(&file, &[&base]).unwrap();
    assert!(snapshot.missing_source().is_none());
    assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
    let facts = snapshot.session.metadata_properties(None).format_details;
    let based_on = facts.iter().find(|fact| fact.label == "Based on").unwrap();
    assert_eq!(based_on.items, [base.to_string_lossy()]);
    let kept = snapshot
        .entries
        .iter()
        .find(|e| e.name.display == "kept.txt");
    let kept = kept.unwrap().id;
    let read = || {
        let (limits, cancel) = (ArchiveLimits::default(), CancellationToken::new());
        preview_entry_payload(&snapshot, kept, &limits, &cancel).map(|preview| preview.bytes)
    };
    assert_eq!(*read().unwrap(), b"kept\n".repeat(40));
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(100);
    let written = fs::File::options().append(true).open(&base).unwrap();
    (&written).write_all(b"more").unwrap();
    written.set_modified(later).unwrap();
    drop(written);
    assert_eq!(read(), Err(ArchiveError::SourceChanged));
}

/// A WIM that has nothing of what is missing is the wrong one. Without a word, the
/// user would look for the fault in the archive.
#[test]
fn a_base_that_has_none_of_the_missing_data_is_refused_and_named() {
    let file = on_disk("delta.wim");
    let other = file.directory.join("Other.wim");
    let packed = include_bytes!("../../../../../tests/fixtures/wim/none.wim.gz");
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(&packed[..])
        .read_to_end(&mut bytes)
        .unwrap();
    fs::write(&other, bytes).unwrap();
    let base = file.directory.join("Base.wim");
    fs::write(&base, corpus("base.wim")).unwrap();
    let refused = |bases: &[&Path], number: &str| match open_based_on(&file, bases) {
        Err(ArchiveError::SidecarDenied {
            reason,
            selectable: true,
            native,
            ..
        }) => {
            assert_eq!(native.to_str(), Some(number));
            assert!(
                reason.contains("Other.wim” has none of the data"),
                "{reason}"
            );
        }
        other => panic!("{:?}", other.map(|snapshot| snapshot.warnings)),
    };
    refused(&[&other], "base.wim");
    // Nothing is missing any more, so one too many does no harm.
    let snapshot = open_based_on(&file, &[&base, &other]).unwrap();
    assert!(snapshot.missing_source().is_none());
    // A file that lacks nothing takes any.
    let whole = TempArchive::new(&corpus("base.wim"));
    assert!(open_based_on(&whole, &[&other]).is_ok());
}

/// The time in the header of a gzip file is the one that the list shows.
#[test]
fn a_decompressed_file_gets_the_time_of_its_gzip_header() {
    let mut encoder = flate2::GzBuilder::new()
        .filename("notes.txt")
        .mtime(1_600_000_001)
        .write(Vec::new(), flate2::Compression::fast());
    encoder.write_all(b"notes\n").unwrap();
    let file = TempArchive::new(&encoder.finish().unwrap());
    let snapshot = file.open();
    let time = snapshot.entries[0].modified_time.utc_seconds;
    assert_eq!(time, Some(1_600_000_001));
    let report = extract_archive_with(
        &snapshot,
        &ExtractionSelection::All,
        &file.directory.join("out"),
        &ExtractionOptions {
            preserve_metadata: true,
            ..ExtractionOptions::default()
        },
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.metadata.unwrap().modification_times_restored, 1);
    let written = file.directory.join("out").join(&report.outputs[0]);
    let modified = fs::metadata(written).unwrap().modified();
    let since = modified.unwrap().duration_since(std::time::UNIX_EPOCH);
    assert_eq!(since.unwrap().as_secs(), 1_600_000_001);
}

/// Day 0 of month 0 is no date. The file is written, and the report counts it.
#[test]
fn a_file_with_an_impossible_time_is_counted() {
    let mut bytes = corpus("zipapp.pyz");
    for (signature, offset) in [(b"PK\x03\x04", 12), (b"PK\x01\x02", 14)] {
        let at = bytes.windows(4).position(|found| found == signature);
        let at = at.unwrap() + offset;
        bytes[at..at + 2].fill(0);
    }
    let file = TempArchive::new(&bytes);
    let report = extract_archive_with(
        &file.open(),
        &ExtractionSelection::All,
        &file.directory.join("out"),
        &ExtractionOptions {
            preserve_metadata: true,
            ..ExtractionOptions::default()
        },
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert!(report.is_complete(), "{report:?}");
    let metadata = report.metadata.unwrap();
    let files = report.files_written;
    assert_eq!(metadata.files_without_time, 1);
    assert_eq!(metadata.modification_times_restored, files - 1);
}
