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
    HostFile, OpenRequest, SourceWindow, TraversalBudget, TraversalLimits, group_digits,
};
use crate::archive::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, FilenamePolicy,
};

/// A file, or the row of a corpus behind `#`.
fn fixture(name: &str) -> Vec<u8> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let Some((corpus, row)) = name.split_once('#') else {
        return fs::read(folder.join(name)).unwrap();
    };
    let corpus = fs::read_to_string(folder.join(corpus)).unwrap();
    let row = corpus.lines().find(|line| line.starts_with(row)).unwrap();
    let hex = row.split(' ').nth(1).unwrap().as_bytes();
    hex.chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

const CABINET: &str = "cab-corpus.txt#gcab-mszip.cab";

/// The archives that are put after a program: the fixture, its format, and
/// its provider.
const ARCHIVES: [(&str, &str, &str); 9] = [
    (CABINET, "cab", "cab-rs"),
    ("ace/solid.ace", "ace", "ace-rs"),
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

/// A program for a DOS extender (`LE`) or OS/2 (`LX`): a DOS program of 128
/// bytes, a header of 132, a table of its two pages, and the pages.
fn linear(signature: &[u8; 2]) -> Vec<u8> {
    const PAGE: usize = 512;
    const LAST: usize = 77;
    let mut bytes = vec![0; 0x200 + PAGE + LAST];
    let mut put = |at: usize, value: &[u8]| bytes[at..at + value.len()].copy_from_slice(value);
    let field = |value: usize| u32::try_from(value).unwrap().to_le_bytes();
    put(0, b"MZ\x80\0\x01\0");
    put(0x18, &[0x40]);
    put(0x3c, &field(0x80));
    put(0x80, signature);
    put(0x80 + 0x14, &field(2));
    put(0x80 + 0x28, &field(PAGE));
    // The size of the last page, or how far the places of the pages shift.
    put(
        0x80 + 0x2c,
        &field(if signature == b"LE" { LAST } else { 0 }),
    );
    put(0x80 + 0x48, &field(0x84));
    put(0x80 + 0x80, &field(0x200));
    if signature == b"LX" {
        for (page, (place, size)) in [(0, PAGE), (PAGE, LAST)].into_iter().enumerate() {
            put(0x104 + page * 8, &field(place));
            put(
                0x108 + page * 8,
                &u16::try_from(size).unwrap().to_le_bytes(),
            );
        }
    }
    // The program has the signature of ACE as a string, as that of ACE has.
    put(0x240, b"xxxxxxx**ACE**");
    bytes
}

/// A Linux program whose last part is the table of its sections.
fn linux(class: u8) -> Vec<u8> {
    let mut bytes = vec![0x90; 0x240];
    bytes[..64].fill(0);
    bytes[..7].copy_from_slice(&[0x7f, b'E', b'L', b'F', class, 1, 1]);
    bytes[20] = 1;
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

/// A Windows program whose only resource is `data`, as RCDATA under `name`.
fn with_resource(name: &str, data: &[u8]) -> Vec<u8> {
    const RVA: u32 = 0x1000;
    let mut rsrc = Vec::new();
    // The types, the names of RCDATA and the languages, one row in each: how
    // many have a name, the name or number, and the place of the next.
    for (named, key, next) in [
        (0_u16, 10, 0x8000_0018),
        (1, 0x8000_0058, 0x8000_0030),
        (0, 1033, 0x48_u32),
    ] {
        rsrc.extend([0; 12]);
        rsrc.extend(named.to_le_bytes());
        rsrc.extend((1 - named).to_le_bytes());
        rsrc.extend(u32::to_le_bytes(key));
        rsrc.extend(next.to_le_bytes());
    }
    let text: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let start = (0x5a + text.len()).next_multiple_of(8);
    rsrc.extend((RVA + start as u32).to_le_bytes());
    rsrc.extend((data.len() as u32).to_le_bytes());
    rsrc.extend([0; 8]);
    rsrc.extend((name.len() as u16).to_le_bytes());
    rsrc.extend(text);
    rsrc.resize(start, 0);
    rsrc.extend(data);
    rsrc.resize(rsrc.len().next_multiple_of(512), 0);
    let size = (rsrc.len() as u32).to_le_bytes();
    let mut file = vec![0; 0x200];
    let mut put = |at: usize, value: &[u8]| file[at..at + value.len()].copy_from_slice(value);
    put(0, b"MZ");
    put(0x3c, &[0x80]);
    put(0x80, b"PE\0\0\x4c\x01\x01\0");
    // The size of the header that follows, and what kind it is.
    put(0x94, &[0xe0, 0, 0x02, 0x01, 0x0b, 0x01]);
    // The alignment in memory and in the file, and both sizes.
    put(0xb8, &[0, 0x10, 0, 0, 0, 2]);
    put(0xd0, &[0, 0x20, 0, 0, 0, 2]);
    // Sixteen directories, the third of which is for the resources.
    put(0xf4, &[16]);
    put(0x108, &RVA.to_le_bytes());
    put(0x10c, &size);
    put(0x178, b".rsrc\0\0\0");
    put(0x180, &size);
    put(0x184, &RVA.to_le_bytes());
    put(0x188, &size);
    put(0x18c, &[0, 2]);
    file.extend(rsrc);
    file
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
        ("EXTENDER.EXE", linear(b"LE"), "a DOS program"),
        ("OS2.EXE", linear(b"LX"), "an OS/2 program"),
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

fn open_as(path: &Path, id: &str) -> Result<ArchiveSnapshot, ArchiveError> {
    let (policy, limits) = (FilenamePolicy::default(), ArchiveLimits::default());
    let budget = TraversalBudget::new(TraversalLimits::default(), &CancellationToken::new());
    let mut request = OpenRequest::new(&policy, &limits, &budget);
    request.open_as = Some(id);
    builtin_registry().open_request(path, &request)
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
    let ace = fixture("ace/solid.ace");
    let cab = fixture(CABINET);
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
        changed(&ace, 20),
        // Another version, no files, and a list of them behind the end.
        changed(&cab, 25),
        [&cab[..28], &[0; 2], &cab[30..]].concat(),
        [&cab[..19], &cab[18..]].concat(),
        cab[..cab.len() / 2].to_vec(),
        b"\0\0\x31\0\0\0\x90**ACE**\x14\x14\x02".to_vec(),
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
                !found
                    .iter()
                    .any(|(id, _)| ["ace@", "arj@", "lha@", "arc@", "cab@"]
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
            let own = ["ace@", "arj@", "lha@", "arc@", "cab@"];
            assert!(
                !found
                    .iter()
                    .any(|(id, _)| own.iter().any(|own| id.starts_with(own))),
                "{archive} in {name}: {found:?}"
            );
        }
    }
}

/// An old archive that is a file of an archive without compression.
#[test]
fn an_archive_inside_a_tar_after_a_program_is_not_taken() {
    let folder = Folder::new();
    let data = fixture("arj/method1.arj");
    for magic in [&b"ustar\x0000"[..], b""] {
        let mut tar = vec![0; 512];
        tar[..5].copy_from_slice(b"a.arj");
        for at in [100, 108, 116] {
            tar[at..at + 7].copy_from_slice(b"0000644");
        }
        tar[124..135].copy_from_slice(format!("{:011o}", data.len()).as_bytes());
        tar[136..147].copy_from_slice(b"07000000000");
        tar[156] = b'0';
        tar[257..257 + magic.len()].copy_from_slice(magic);
        tar[148..156].fill(b' ');
        let sum: u32 = tar.iter().copied().map(u32::from).sum();
        tar[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
        tar.extend(&data);
        tar.resize(tar.len().next_multiple_of(512) + 1024, 0);
        for (name, stub, _) in programs() {
            let found = choices(&folder.write(name, &[&stub[..], &tar].concat()));
            assert!(
                !found.iter().any(|(id, _)| id.starts_with("arj@")),
                "{name}: {found:?}"
            );
        }
    }
}

/// What is after an installer is no reason to open the file as the program.
#[test]
fn an_archive_after_an_installer_does_not_replace_it() {
    let folder = Folder::new();
    for (installer, format) in [
        ("installers/createinstall.exe", "createinstall@"),
        ("installers/install4j.exe", "install4j@"),
        ("installshield/setup/ISSetupStream.exe", "installshield"),
    ] {
        for (archive, _, _) in ARCHIVES {
            let bytes = [fixture(installer), fixture(archive)].concat();
            let found = choices(&folder.write("setup.exe", &bytes));
            assert!(found[0].0.starts_with(format), "{installer}: {found:?}");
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

/// ACE names the volumes after a self-extracting one as those of any set.
#[test]
fn an_ace_set_can_start_with_a_program() {
    let folder = Folder::new();
    let first = [dos(1234), fixture("ace/parts.ace")].concat();
    let program = folder.write("parts.exe", &first);
    let second = folder.write("parts.c00", &fixture("ace/parts.c00"));
    folder.write("parts.c01", &fixture("ace/parts.c01"));
    let whole = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/ace/parts.ace");
    let expected = contents(&open(&whole).unwrap());
    for path in [&program, &second] {
        let snapshot = open(path).unwrap();
        assert_eq!(contents(&snapshot), expected, "{}", path.display());
        assert_eq!(
            detail(&snapshot, None, "Volumes").as_deref(),
            Some("parts.exe, parts.c00, parts.c01")
        );
    }
}

/// Headers that point past the end, or have more pages than fit.
#[test]
fn a_damaged_header_of_a_linear_program_gives_no_end() {
    let folder = Folder::new();
    let archive = fixture("ace/solid.ace");
    for signature in [b"LE", b"LX"] {
        for (at, value) in [
            (0x14, 0),
            (0x14, u32::MAX),
            (0x80, u32::MAX),
            (0x48, u32::MAX),
        ] {
            let mut stub = linear(signature);
            stub[0x80 + at..][..4].copy_from_slice(&value.to_le_bytes());
            let path = folder.write("BROKEN.EXE", &[&stub[..], &archive].concat());
            for (id, _) in choices(&path) {
                assert!(
                    !id.starts_with("ace@") || id == format!("ace@{}", stub.len()),
                    "{at:#x} {value:#x}: {id}"
                );
            }
        }
        // The header itself is cut off.
        let path = folder.write("SHORT.EXE", &linear(signature)[..0x90]);
        assert!(!choices(&path).iter().any(|(id, _)| id.starts_with("ace@")));
    }
}

/// A checked header is needed wherever a program without a known end is
/// searched, so no other file has one in it by chance. Setup programs and
/// installer databases have real cabinets.
#[test]
fn no_fixture_holds_one_of_these_archives_by_chance() {
    let own = [
        "ace", "c00", "c01", "arj", "a01", "a02", "arc", "lzh", "lzs", "pma",
    ];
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
        if let Some(place) = search(&mut reader, (0, SEARCHED, None)).unwrap()
            && place.0 != Format::Cab
        {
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

/// The signature of the program is behind the cabinet.
#[test]
fn a_cabinet_ends_where_its_header_says() {
    let folder = Folder::new();
    let cabinet = fixture(CABINET);
    let alone = open(&folder.write("alone.cab", &cabinet)).unwrap();
    let sfx = [&program(b"")[..], &cabinet, b"signature"].concat();
    let snapshot = open(&folder.write("setup.exe", &sfx)).unwrap();
    assert_eq!(contents(&snapshot), contents(&alone));
    assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
}

/// A setup program of WiX has its own files in the first cabinet, then its
/// signature, and the files that it installs in the next cabinets.
#[test]
fn each_cabinet_behind_a_program_can_be_opened() {
    let folder = Folder::new();
    let cabinet = fixture(CABINET);
    let alone = open(&folder.write("alone.cab", &cabinet)).unwrap();
    let program = program(b"");
    let between = vec![b'M'; 40_000];
    let setup = [&program[..], &cabinet, &between, &cabinet, &cabinet, b"end"].concat();
    let path = folder.write("setup.exe", &setup);
    let first = program.len();
    let second = first + cabinet.len() + between.len();
    let starts = [first, second, second + cabinet.len()];
    let ids: Vec<String> = choices(&path).into_iter().map(|(id, _)| id).collect();
    for (number, start) in (1..).zip(starts) {
        let id = format!("cab@{start}");
        assert!(ids.contains(&id), "{ids:?}");
        let doc = open_as(&path, &id).unwrap();
        assert_eq!(contents(&doc), contents(&alone));
        let line = format!("The program has 3 cabinets, and this is number {number}.");
        assert!(doc.warnings[0].starts_with(&line), "{:?}", doc.warnings);
    }
    assert!(open(&path).unwrap().warnings[0].contains("number 1."));
    // A header that is cut, and a cabinet that is too far away.
    for rest in [&cabinet[..60], &[&vec![0; 80_000][..], &cabinet].concat()] {
        let path = folder.write("setup.exe", &[&program[..], &cabinet, rest].concat());
        assert!(open(&path).unwrap().warnings.is_empty());
    }
}

/// IExpress puts the cabinet in a resource of its setup program.
#[test]
fn the_cabinet_of_a_setup_program_opens_from_its_resources() {
    let folder = Folder::new();
    let cabinet = fixture(CABINET);
    let alone = open(&folder.write("alone.cab", &cabinet)).unwrap();
    let path = folder.write("setup.exe", &with_resource("CABINET", &cabinet));
    let ids: Vec<String> = choices(&path).into_iter().map(|(id, _)| id).collect();
    assert_eq!(ids, ["cab@616", "pe@0"]);
    assert_eq!(contents(&open(&path).unwrap()), contents(&alone));
    for (name, data) in [
        ("CABINEX", &cabinet[..]),
        ("CAB", &cabinet),
        ("CABINET", &cabinet[..cabinet.len() - 1]),
        ("CABINET", b"MSCF"),
    ] {
        let path = folder.write("setup.exe", &with_resource(name, data));
        assert_eq!(choices(&path).len(), 1, "{name}");
    }
}

/// A resource directory with any wrong number ends the search.
#[test]
fn changed_resources_do_not_stop_the_program_from_opening() {
    let folder = Folder::new();
    let setup = with_resource("CABINET", &fixture(CABINET));
    for at in (0x178..0x260).step_by(3) {
        for value in [0, 0x7f, 0xff] {
            let mut setup = setup.clone();
            setup[at] = value;
            choices(&folder.write("setup.exe", &setup));
        }
    }
}

fn tar_gz() -> Vec<u8> {
    use std::io::Write as _;
    let mut tar = vec![0; 512];
    tar[..5].copy_from_slice(b"a.txt");
    tar[100..107].copy_from_slice(b"0000644");
    tar[124..135].copy_from_slice(b"00000000005");
    tar[136..147].copy_from_slice(b"07000000000");
    tar[156] = b'0';
    tar[257..265].copy_from_slice(b"ustar\x0000");
    tar[148..156].fill(b' ');
    let sum: u32 = tar.iter().copied().map(u32::from).sum();
    tar[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
    tar.extend(b"hello");
    tar.resize(4 * 512, 0);
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gzip.write_all(&tar).unwrap();
    gzip.finish().unwrap()
}

/// A script of five lines, one of which is `line`.
fn script(line: &str) -> String {
    format!(
        "#!/bin/sh\n# This script was generated using Makeself 2.5.0\n{line}\necho \"Never run\"\nexit 0\n"
    )
}

/// The script of makeself has the number of its lines.
#[test]
fn the_archive_behind_a_makeself_script_opens() {
    let folder = Folder::new();
    let packed = tar_gz();
    for line in [
        "skip=\"5\"",
        "offset=`head -n 5 \"$0\" | wc -c | tr -d \" \"`",
    ] {
        let script = script(line);
        let path = folder.write("setup.run", &[script.as_bytes(), &packed].concat());
        let found = choices(&path);
        let ids: Vec<_> = found.iter().map(|(id, _)| &**id).collect();
        let start = script.len();
        assert_eq!(ids, [format!("tar-ustar@{start}"), format!("gzip@{start}")]);
        assert!(found[0].1.contains("makeself"), "{}", found[0].1);
        let snapshot = open(&path).unwrap();
        assert_eq!(contents(&snapshot), [("a.txt".into(), b"hello".to_vec())]);
        assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
    }
    // A license with lines that look the same.
    for license in ["skip=\"3\"", "skip=\"5\"\nskip=\"7\"\nskip=\"99\""] {
        let count = 5 + license.lines().count();
        let script = script(&format!("{license}\nskip=\"{count}\""));
        let path = folder.write("setup.run", &[script.as_bytes(), &packed].concat());
        let snapshot = open(&path).unwrap();
        assert_eq!(contents(&snapshot), [("a.txt".into(), b"hello".to_vec())]);
    }
    let five = script("skip=\"5\"");
    for (script, rest) in [
        // A number that leads elsewhere, or none.
        (script("skip=\"4\""), &packed[..]),
        (script("skip=\"900\""), &packed),
        (script("skip=\"1\""), &packed),
        (script("exit 1"), &packed),
        (five.replace("Makeself", "another program"), &packed),
        // Scripts in scripts, and nothing behind one.
        (five.clone(), [five.as_bytes(), &packed].concat().as_slice()),
        (five.clone(), b""),
        (five.clone(), b"text"),
    ] {
        let path = folder.write("setup.run", &[script.as_bytes(), rest].concat());
        assert_eq!(choices(&path), [], "{script}");
    }
}
