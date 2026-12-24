//! Archives after programs. The programs are built here: their headers say
//! what those of a compiler say, and nothing in them runs. Programs of the
//! time have no license that lets them into the repository.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::{Format, SEARCHED, search};
use crate::archive::installers::tests::{Zipped, program, sixteen_bit_program, zip};
use crate::archive::members::test_support::{
    Folder, change_bytes, detail, fixture_files, names, open_with, read, test,
};
use crate::archive::provider::BudgetReader;
use crate::archive::registry::builtin_registry;
use crate::archive::source::{
    HostFile, SourceWindow, TraversalBudget, TraversalLimits, group_digits,
};
use crate::archive::{ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken};

fn fixture(name: &str) -> Vec<u8> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    fs::read(folder.join(name)).unwrap()
}

/// The archives that are put after a program: the fixture, its format, and
/// its provider.
const ARCHIVES: [(&str, &str, &str); 7] = [
    ("arj/method1.arj", "arj", "arj-rs"),
    ("arc/method5.arc", "arc", "arc-rs"),
    ("arc/squashed.arc", "arc", "arc-rs"),
    (
        "libarchive-lha/test_read_format_lha_header0.lzh",
        "lha",
        "lha-rs",
    ),
    (
        "libarchive-lha/test_read_format_lha_header2.lzh",
        "lha",
        "lha-rs",
    ),
    ("lhasa-lha/lz5.lzs", "lha", "lha-rs"),
    ("lhasa-lha/pm2.pma", "lha", "lha-rs"),
];

/// A DOS program of `length` bytes.
fn dos(length: usize) -> Vec<u8> {
    let mut bytes = vec![0x90; length];
    bytes[..2].copy_from_slice(b"MZ");
    let field = |value: usize| u16::try_from(value).unwrap().to_le_bytes();
    bytes[2..4].copy_from_slice(&field(length % 512));
    bytes[4..6].copy_from_slice(&field(length.div_ceil(512)));
    // The relocations start before the place of a Windows header.
    bytes[24..26].copy_from_slice(&field(28));
    bytes
}

/// A Linux program whose last part is the table of its sections.
fn linux(class: u8) -> Vec<u8> {
    let mut bytes = vec![0x90; 0x240];
    bytes[..64].fill(0);
    bytes[..7].copy_from_slice(&[0x7f, b'E', b'L', b'F', class, 1, 1]);
    // Two entries of 64 bytes, or three of 40, up to the end.
    let (table, sizes, entry, count) = match class {
        1 => (0x20, 0x2e, 40_u16, 3_u16),
        _ => (0x28, 0x3a, 64, 2),
    };
    let start = bytes.len() - usize::from(entry * count);
    bytes[table..table + 4].copy_from_slice(&u32::try_from(start).unwrap().to_le_bytes());
    bytes[sizes..sizes + 2].copy_from_slice(&entry.to_le_bytes());
    bytes[sizes + 2..sizes + 4].copy_from_slice(&count.to_le_bytes());
    bytes
}

/// A program that starts with `start` and has nothing else to tell it.
fn bare(start: &[u8]) -> Vec<u8> {
    let mut bytes = start.to_vec();
    bytes.resize(700, 0x90);
    bytes
}

/// Every kind of program: a name, its bytes, and what detection calls it.
fn programs() -> Vec<(&'static str, Vec<u8>, &'static str)> {
    vec![
        ("DOS.EXE", dos(1234), "a DOS program"),
        ("PAGES.EXE", dos(1024), "a DOS program"),
        ("WIN16.EXE", sixteen_bit_program(), "a Windows program"),
        ("win32.exe", program(b""), "a Windows program"),
        ("linux32", linux(1), "a Linux program"),
        ("linux64", linux(2), "a Linux program"),
        ("SFX.COM", bare(&[0xeb, 0x1c]), "a DOS program"),
        ("LONG.COM", bare(&[0xe9, 0x1c, 2]), "a DOS program"),
        ("COM.EXE", bare(&[0xeb, 0x1c]), "a DOS program"),
        ("CPM.COM", bare(b"\x18\x20-pms-"), "a CP/M program"),
        ("amiga.run", bare(b"\0\0\x03\xf3"), "an Amiga program"),
        ("x68000.x", bare(b"HU\0\0"), "an X68000 program"),
        ("atari.tos", bare(b"\x60\x1a\0\0"), "an Atari program"),
    ]
}

/// What `path` can be opened as, its default first.
fn choices(path: &Path) -> Vec<(String, String)> {
    let budget = TraversalBudget::new(TraversalLimits::default(), &CancellationToken::new());
    let found = builtin_registry()
        .detect(path, &budget, &ArchiveLimits::default())
        .unwrap();
    let mut all = found.interpretations;
    if let Some(default) = found.default {
        all.swap(0, default);
    }
    all.into_iter()
        .map(|choice| (choice.id, choice.evidence))
        .collect()
}

fn open(path: &Path) -> Result<ArchiveSnapshot, ArchiveError> {
    open_with(path, &ArchiveLimits::default())
}

fn contents(snapshot: &ArchiveSnapshot) -> Vec<(String, Vec<u8>)> {
    let ids = snapshot.entries.iter().map(|entry| entry.id);
    names(snapshot)
        .into_iter()
        .zip(ids.map(|id| read(snapshot, id).unwrap_or_default()))
        .collect()
}

#[test]
fn an_archive_opens_after_each_kind_of_program() {
    let folder = Folder::new();
    for (archive, format, provider) in ARCHIVES {
        let packed = fixture(archive);
        let alone = open(&folder.write("alone", &packed)).unwrap();
        let expected = contents(&alone);
        assert!(expected.iter().any(|(_, bytes)| !bytes.is_empty()));
        for (name, stub, kind) in programs() {
            let bytes = [&stub[..], &packed].concat();
            let path = folder.write(name, &bytes);
            let case = format!("{archive} in {name}");
            let start = stub.len();
            let (id, evidence) = choices(&path).swap_remove(0);
            assert_eq!(id, format!("{format}@{start}"), "{case}");
            assert!(evidence.contains(kind), "{case}: {evidence}");
            let snapshot = open(&path).unwrap_or_else(|error| panic!("{case}: {error}"));
            assert_eq!(snapshot.capabilities.provider, provider, "{case}");
            assert_eq!(contents(&snapshot), expected, "{case}");
            let info = |label: &str| detail(&snapshot, None, label);
            assert_eq!(info("Self-extracting").as_deref(), Some("Yes"), "{case}");
            let place = format!("byte {}", group_digits(start as u64));
            assert_eq!(info("Archive starts at"), Some(place), "{case}");
            assert_eq!(test(&snapshot).entries.len(), expected.len(), "{case}");
        }
        assert_eq!(detail(&alone, None, "Self-extracting"), None);
    }
}

/// ARJ leaves 2 bytes after a DOS program and 8 after a Linux one. Explzh
/// goes on at the next multiple of its own.
#[test]
fn an_archive_can_start_a_few_bytes_after_the_program() {
    let folder = Folder::new();
    for (archive, format, _) in ARCHIVES {
        for (name, mut stub, _) in programs() {
            stub.resize(stub.len() + 2, 0);
            for gap in [0, 6, 988] {
                stub.resize(stub.len() + gap, 0);
                let path = folder.write(name, &[&stub[..], &fixture(archive)].concat());
                let choices = choices(&path);
                let expected = format!("{format}@{}", stub.len());
                assert_eq!(choices[0].0, expected, "{archive} in {name}");
            }
        }
    }
}

#[test]
fn the_view_of_the_program_stays_available() {
    let folder = Folder::new();
    let bytes = [program(b""), fixture("arj/method1.arj")].concat();
    let path = folder.write("setup.exe", &bytes);
    let ids: Vec<String> = choices(&path).into_iter().map(|(id, _)| id).collect();
    assert_eq!(ids, [format!("arj@{}", program(b"").len()), "pe@0".into()]);
}

/// What a program can hold without an archive after it.
#[test]
fn a_program_with_similar_bytes_is_no_archive() {
    let lzh = fixture("lhasa-lha/lh1.lzh");
    let arj = fixture("arj/method1.arj");
    let arc = fixture("arc/method5.arc");
    let changed = |bytes: &[u8], at: usize| {
        let mut bytes = bytes.to_vec();
        bytes[at] ^= 1;
        bytes
    };
    let similar = [
        b"SFX by LHA -lh5- -lz5- -pms- LhASFX V1.2, `\xea `\xea \x1a\x01 \x1a\x08".to_vec(),
        b"\x60\xea\x22\0\x22\x0b\x01\0\0\0\x02\0".to_vec(),
        // A header that does not match its checksum.
        changed(&arj, 20),
        // A header that is right, and nothing where the next one must be.
        lzh[..lzh.len() / 2].to_vec(),
        [&arc[..40], &[0x90; 4000]].concat(),
        b"\x1a\x08NAME.TXT\0\0\0\0\0\x05\0\0\0\0\0\0\0\0\0\x05\0\0\0hello".to_vec(),
        b"\x1a\x02A\0".to_vec(),
        b"\x1a\0".to_vec(),
    ];
    let folder = Folder::new();
    for (name, stub, _) in programs() {
        for (number, bytes) in similar.iter().enumerate() {
            let path = folder.write(name, &[&stub[..], bytes, &[0x90; 90]].concat());
            let found = choices(&path);
            assert!(
                !found.iter().any(|(id, _)| ["arj@", "lha@", "arc@"]
                    .iter()
                    .any(|own| id.starts_with(own))),
                "{name} {number}: {found:?}"
            );
        }
    }
}

/// The files after a damaged header are not shown as if they were all.
#[test]
fn an_lha_archive_with_a_damaged_first_header_does_not_open_from_the_second() {
    let folder = Folder::new();
    let mut archive = fixture("libarchive-lha/test_read_format_lha_header0.lzh");
    archive[22] ^= 1;
    for (name, stub, _) in programs() {
        let path = folder.write(name, &[&stub[..], &archive].concat());
        assert_eq!(choices(&path)[0].0, format!("lha@{}", stub.len()), "{name}");
        let error = open(&path).unwrap_err();
        assert!(matches!(error, ArchiveError::InvalidArchive(_)), "{error}");
    }
}

/// Code without a header of its own is a program only by its name.
#[test]
fn a_file_that_does_not_look_like_a_program_is_not_searched() {
    let folder = Folder::new();
    let bytes = [bare(&[0xeb, 0x1c]), fixture("arj/method1.arj")].concat();
    for name in ["data.bin", "com", "sfx.com.txt"] {
        assert!(choices(&folder.write(name, &bytes)).is_empty(), "{name}");
    }
    let bytes = [vec![0x90; 700], fixture("arj/method1.arj")].concat();
    assert!(choices(&folder.write("CODE.COM", &bytes)).is_empty());
}

/// The stored entry of a self-extracting ZIP can be an old archive.
#[test]
fn an_archive_inside_the_archive_after_a_program_is_not_taken() {
    let folder = Folder::new();
    for (archive, _, _) in ARCHIVES {
        let zip = zip(&[Zipped::new("a", &fixture(archive))]);
        for (name, stub, _) in programs() {
            let path = folder.write(name, &[&stub[..], &zip].concat());
            let found = choices(&path);
            assert!(found.iter().any(|(id, _)| id.starts_with("zip@")), "{name}");
            let own = ["arj@", "lha@", "arc@"];
            assert!(
                !found
                    .iter()
                    .any(|(id, _)| own.iter().any(|own| id.starts_with(own))),
                "{archive} in {name}: {found:?}"
            );
        }
    }
}

/// The program that LhA for the Amiga writes holds its help text as an
/// archive.
#[test]
fn an_archive_that_belongs_to_the_program_is_not_taken() {
    let folder = Folder::new();
    let first = fixture("libarchive-lha/test_read_format_lha_header0.lzh");
    let stub = [bare(b"\0\0\x03\xf3"), first.clone(), vec![0; 2]].concat();
    let path = folder.write(
        "amiga.run",
        &[&stub[..], &fixture("lhasa-lha/lh1.lzh")].concat(),
    );
    assert_eq!(choices(&path)[0].0, format!("lha@{}", stub.len()));
    // It is taken when nothing else follows.
    let stub = [bare(b"\0\0\x03\xf3"), first, vec![0x90; 5000]].concat();
    assert_eq!(
        choices(&folder.write("amiga.run", &stub))[0].0,
        "lha@700".to_owned()
    );
}

/// The volumes after a self-extracting one are named `.e01` and so on.
#[test]
fn a_set_can_start_with_a_program() {
    let folder = Folder::new();
    let first = [dos(1234), vec![0; 2], fixture("arj/parts.arj")].concat();
    let program = folder.write("parts.exe", &first);
    let second = folder.write("parts.e01", &fixture("arj/parts.a01"));
    folder.write("parts.e02", &fixture("arj/parts.a02"));
    let whole = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/arj/parts.arj");
    let expected = contents(&open(&whole).unwrap());
    for path in [&program, &second] {
        let snapshot = open(path).unwrap();
        assert_eq!(contents(&snapshot), expected, "{}", path.display());
        assert_eq!(
            detail(&snapshot, None, "Volumes").as_deref(),
            Some("parts.exe, parts.e01, parts.e02")
        );
    }
}

/// A checked header is needed wherever a program without a known end is
/// searched, so no other file has one in it by chance.
#[test]
fn no_fixture_holds_one_of_these_archives_by_chance() {
    let own = ["arj", "arc", "lzh", "lzs", "pma", "a01", "a02"];
    let (limits, cancel) = (ArchiveLimits::default(), CancellationToken::new());
    let mut others = 0;
    let mut found = Vec::new();
    for path in fixture_files() {
        let extension = path.extension().and_then(|extension| extension.to_str());
        if extension.is_some_and(|extension| own.contains(&extension)) {
            continue;
        }
        let file = fs::File::open(&path).unwrap();
        let window = SourceWindow::whole(file.metadata().unwrap().len());
        let mut reader = BudgetReader::windowed(file, window, None, &limits, &cancel);
        if let Some(place) = search(&mut reader, (0, SEARCHED, None)).unwrap() {
            found.push((path, place));
        }
        others += 1;
    }
    assert!(others > 100, "only {others} fixtures");
    assert_eq!(found, Vec::<(PathBuf, (Format, u64))>::new());
}

#[test]
fn changed_programs_open_or_are_refused() {
    for (_, stub, _) in programs() {
        let bytes = [&stub[..], &fixture("arc/method5.arc")].concat();
        change_bytes(&bytes, 0..64);
    }
}

#[test]
fn a_canceled_search_stops() {
    let folder = Folder::new();
    let bytes = [dos(1234), fixture("arj/method1.arj")].concat();
    let path = folder.write("SFX.EXE", &bytes);
    let cancel = CancellationToken::new();
    cancel.cancel();
    let file = fs::File::open(&path).unwrap();
    let error = super::locate(&file, &ArchiveLimits::default(), &cancel).unwrap_err();
    assert!(matches!(error, ArchiveError::Cancelled), "{error:?}");
    // Without a place from detection the search is done again.
    let source = Arc::new(HostFile::from_open(path, file, None, true).unwrap());
    for (format, expected) in [(Format::Arj, Some(1234)), (Format::Lha, None)] {
        let found = super::archive(
            source.clone(),
            format,
            None,
            &Default::default(),
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        );
        assert_eq!(found.unwrap().map(|(_, start)| start), expected);
    }
}
