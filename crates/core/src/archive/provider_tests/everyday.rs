//! Archives that everyday programs write, from `everyday-corpus.txt`, which
//! `scripts/generate_everyday_fixtures.py` made with those programs.

use std::io::Read as _;

use super::*;
use crate::archive::{
    AppleDoubleChoice, ExtractionLimits, ExtractionOptions, ExtractionReport, ExtractionSelection,
    ExtractionStatus, NameChoice, SkipReason, extract_archive, extract_archive_with,
};

const CORPUS: &str = include_str!("../../../../../tests/fixtures/everyday-corpus.txt");

/// The archive `name` of the corpus.
pub(in crate::archive) fn corpus(name: &str) -> Vec<u8> {
    let hex = CORPUS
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

fn extract_all(file: &TempArchive) -> ExtractionReport {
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
    assert!(extract_all(&padded).is_complete());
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
