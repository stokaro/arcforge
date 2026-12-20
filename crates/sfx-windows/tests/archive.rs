//! The self-extracting program on archives behind a small synthetic
//! program: what it lists, tests and extracts, and what it refuses before
//! it writes anything.

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::Command;

use arcforge_sfx::command::Action;
use arcforge_sfx::{Archive, Failure};
use sevenz_rust2::{
    ArchiveEntry, ArchiveWriter, EncoderConfiguration, EncoderMethod, SourceReader,
};

/// What an archive holds: a folder, or a file with its data.
enum Item<'a> {
    Folder(&'a str),
    File(&'a str, &'a [u8]),
}

/// The bytes of a 7z archive of `items`, with `method`, every file in a
/// block of its own or, with `solid`, all in one.
fn seven_zip(items: &[Item<'_>], method: EncoderMethod, solid: bool) -> Vec<u8> {
    seven_zip_entries(
        items
            .iter()
            .map(|item| match item {
                Item::Folder(name) => (ArchiveEntry::new_directory(name), None),
                Item::File(name, data) => (ArchiveEntry::new_file(name), Some(*data)),
            })
            .collect(),
        method,
        solid,
    )
}

fn seven_zip_entries(
    entries: Vec<(ArchiveEntry, Option<&[u8]>)>,
    method: EncoderMethod,
    solid: bool,
) -> Vec<u8> {
    let mut writer = ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
    writer.set_encrypt_header(false);
    writer.set_content_methods(vec![EncoderConfiguration::new(method)]);
    let mut block = (Vec::new(), Vec::new());
    for (entry, data) in entries {
        match data {
            Some(data) if solid && !data.is_empty() => {
                block.0.push(entry);
                block.1.push(SourceReader::new(data));
            }
            Some(data) if !data.is_empty() => {
                writer.push_archive_entry(entry, Some(data)).unwrap();
            }
            _ => {
                writer.push_archive_entry::<&[u8]>(entry, None).unwrap();
            }
        }
    }
    if !block.0.is_empty() {
        writer.push_archive_entries(block.0, block.1).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

/// A program for x86-64 Windows with `archive` after it, as ArcForge makes
/// one. The program holds the bytes of a 7z signature, as the real one does.
fn self_extracting(archive: &[u8]) -> Vec<u8> {
    let mut bytes = arcforge_sfx::pe::test_program(0x8664, 0x700, b"7z\xbc\xaf\x27\x1c");
    bytes.extend_from_slice(archive);
    bytes
}

/// Data that LZMA2 does not shrink to nothing, of `length` bytes.
fn noise(length: usize) -> Vec<u8> {
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    (0..length)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 24) as u8
        })
        .collect()
}

fn open(bytes: Vec<u8>) -> Result<Archive<Cursor<Vec<u8>>>, Failure> {
    Archive::open(Cursor::new(bytes))
}

fn read(path: &Path) -> Vec<u8> {
    fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// The files and folders under `root`, as relative paths with `/`, folders
/// ending with it.
fn tree(root: &Path) -> Vec<String> {
    fn walk(root: &Path, at: &Path, out: &mut Vec<String>) {
        for entry in fs::read_dir(at).unwrap() {
            let path = entry.unwrap().path();
            let relative = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if path.is_dir() {
                out.push(format!("{relative}/"));
                walk(root, &path, out);
            } else {
                out.push(relative);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out.sort();
    out
}

fn sample() -> (Vec<u8>, Vec<u8>) {
    let data = noise(200_000);
    let archive = seven_zip(
        &[
            Item::Folder("docs"),
            Item::File("docs/readme.txt", b"Read me.\r\n"),
            Item::File("data.bin", &data),
            Item::File("empty.txt", b""),
            Item::Folder("empty folder"),
            Item::File("\u{424}\u{430}\u{439}\u{43b} \u{2713}.txt", b"unicode"),
        ],
        EncoderMethod::LZMA2,
        true,
    );
    (self_extracting(&archive), data)
}

#[test]
fn files_and_folders_are_extracted_into_a_new_folder_named_after_the_program() {
    let directory = tempfile::tempdir().unwrap();
    let (program, data) = sample();
    let mut archive = open(program).unwrap();
    let summary = archive.extract(directory.path(), "Setup").unwrap();
    let folder = directory.path().join("Setup");
    assert_eq!(summary.folder.as_deref(), Some(folder.as_path()));
    assert_eq!((summary.files, summary.folders), (4, 2));
    assert_eq!(summary.bytes, 200_000 + 10 + 7);
    assert_eq!(
        tree(&folder),
        [
            "data.bin",
            "docs/",
            "docs/readme.txt",
            "empty folder/",
            "empty.txt",
            "\u{424}\u{430}\u{439}\u{43b} \u{2713}.txt"
        ]
    );
    assert_eq!(read(&folder.join("data.bin")), data);
    assert_eq!(read(&folder.join("docs/readme.txt")), b"Read me.\r\n");
    assert!(read(&folder.join("empty.txt")).is_empty());
}

#[test]
fn an_existing_folder_is_never_used_and_the_next_free_name_is_taken() {
    let directory = tempfile::tempdir().unwrap();
    let (program, _) = sample();
    let existing = directory.path().join("Setup");
    fs::create_dir(&existing).unwrap();
    fs::write(existing.join("data.bin"), b"keep").unwrap();
    fs::create_dir(directory.path().join("Setup (2)")).unwrap();
    let summary = open(program.clone())
        .unwrap()
        .extract(directory.path(), "Setup")
        .unwrap();
    assert_eq!(summary.folder, Some(directory.path().join("Setup (3)")));
    assert_eq!(read(&existing.join("data.bin")), b"keep");
    assert_eq!(
        tree(&directory.path().join("Setup (2)")),
        Vec::<String>::new()
    );
    let again = open(program)
        .unwrap()
        .extract(directory.path(), "Setup")
        .unwrap();
    assert_eq!(again.folder, Some(directory.path().join("Setup (4)")));
}

#[test]
fn listing_and_testing_write_nothing() {
    let directory = tempfile::tempdir().unwrap();
    let (program, _) = sample();
    let mut archive = open(program).unwrap();
    let mut listing = Vec::new();
    let summary = archive.list(&mut listing).unwrap();
    let listing = String::from_utf8(listing).unwrap();
    assert!(listing.contains("        200,000  data.bin\n"), "{listing}");
    assert!(listing.contains("         folder  docs\\\n"), "{listing}");
    assert!(listing.contains("docs\\readme.txt\n"), "{listing}");
    assert_eq!((summary.files, summary.folders), (4, 2));
    let tested = archive.test().unwrap();
    assert_eq!(
        (tested.files, tested.folders, tested.bytes),
        (4, 2, 200_017)
    );
    assert_eq!(tree(directory.path()), Vec::<String>::new());
}

#[test]
fn a_file_that_fails_its_checksum_is_removed_and_the_extraction_stops() {
    let directory = tempfile::tempdir().unwrap();
    let first = noise(3_000);
    let second = noise(5_000);
    let archive = seven_zip(
        &[
            Item::File("first.bin", &first),
            Item::File("second.bin", &second),
        ],
        EncoderMethod::COPY,
        false,
    );
    let mut program = self_extracting(&archive);
    // Stored data follows the signature header in order: change a byte of
    // the second file.
    let at = program.len() - archive.len() + 32 + 3_000 + 100;
    program[at] ^= 0x55;
    let mut opened = open(program.clone()).unwrap();
    let failure = opened.extract(directory.path(), "Setup").unwrap_err();
    assert!(matches!(failure, Failure::Archive(_)), "{failure:?}");
    assert_eq!(failure.exit_code(), 1);
    assert_eq!(tree(&directory.path().join("Setup")), ["first.bin"]);
    assert_eq!(read(&directory.path().join("Setup/first.bin")), first);
    // Testing finds the same damage.
    assert!(matches!(
        open(program).unwrap().test(),
        Err(Failure::Archive(_))
    ));
}

#[test]
fn names_windows_would_change_or_place_elsewhere_are_refused_before_anything_is_written() {
    for name in [
        "../outside.txt",
        "docs/../../outside.txt",
        "C:\\Windows\\win.ini",
        "notes.txt:hidden",
        "\\\\server\\share\\x",
        "CON",
        "logs/aux.log",
        "trailing.",
        "what?.txt",
    ] {
        let archive = seven_zip(&[Item::File(name, b"x")], EncoderMethod::COPY, false);
        let failure = open(self_extracting(&archive))
            .err()
            .unwrap_or_else(|| panic!("{name:?} must be refused"));
        assert!(
            matches!(failure, Failure::Archive(_)),
            "{name:?}: {failure:?}"
        );
    }
    for items in [
        &[
            Item::File("Readme.txt", b"1"),
            Item::File("README.TXT", b"2"),
        ][..],
        &[Item::File("a", b"file"), Item::File("a/b", b"inside")],
        &[Item::File("a/b", b"inside"), Item::File("A", b"file")],
    ] {
        let archive = seven_zip(items, EncoderMethod::COPY, false);
        let failure = open(self_extracting(&archive)).err().unwrap();
        assert_eq!(failure.exit_code(), 1, "{failure:?}");
    }
}

#[test]
fn links_and_deletion_marks_are_refused() {
    let mut link = ArchiveEntry::new_file("link");
    link.has_windows_attributes = true;
    link.windows_attributes = 0x400 | 0x20;
    let mut unix_link = ArchiveEntry::new_file("unix link");
    unix_link.has_windows_attributes = true;
    unix_link.windows_attributes = 0x8000 | (0o120_777 << 16);
    let mut anti = ArchiveEntry::new_file("gone");
    anti.is_anti_item = true;
    // An anti-item has no data: it stands for a file a later update deletes.
    for (entry, data) in [
        (link, Some(&b"target"[..])),
        (unix_link, Some(b"target")),
        (anti, None),
    ] {
        let name = entry.name.clone();
        let archive = seven_zip_entries(vec![(entry, data)], EncoderMethod::COPY, false);
        assert!(
            matches!(open(self_extracting(&archive)), Err(Failure::Archive(_))),
            "{name}"
        );
    }
    // A regular file with a Unix mode is a file.
    let mut file = ArchiveEntry::new_file("script.sh");
    file.has_windows_attributes = true;
    file.windows_attributes = 0x8000 | 0x20 | (0o100_755 << 16);
    let archive = seven_zip_entries(vec![(file, Some(b"echo"))], EncoderMethod::COPY, false);
    assert!(open(self_extracting(&archive)).is_ok());
}

#[test]
fn a_program_without_an_archive_says_so_with_exit_code_2() {
    let program = arcforge_sfx::pe::test_program(0x8664, 0x200, b"\x90");
    let failure = open(program).err().unwrap();
    assert!(matches!(failure, Failure::Usage(_)), "{failure:?}");
    assert_eq!(failure.exit_code(), 2);
}

/// `bytes` at `name` in `directory`.
fn write_program(directory: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = directory.join(name);
    fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn run_lists_tests_and_extracts_beside_the_program_or_in_another_folder() {
    let directory = tempfile::tempdir().unwrap();
    let (bytes, data) = sample();
    let program = write_program(directory.path(), "Tools 1.0.exe", &bytes);
    let mut out = Vec::new();
    arcforge_sfx::run(&program, "Tools 1.0", &Action::List, &mut out).unwrap();
    assert!(String::from_utf8_lossy(&out).ends_with("4 files, 2 folders, 200,017 bytes\n"));
    let mut out = Vec::new();
    arcforge_sfx::run(&program, "Tools 1.0", &Action::Test, &mut out).unwrap();
    assert!(String::from_utf8_lossy(&out).starts_with("Tested 4 files, 200,017 bytes"));
    let summary = arcforge_sfx::run(
        &program,
        "Tools 1.0",
        &Action::Extract { parent: None },
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(summary.folder, Some(directory.path().join("Tools 1.0")));
    let other = directory.path().join("other/place");
    let summary = arcforge_sfx::run(
        &program,
        "Tools 1.0",
        &Action::Extract {
            parent: Some(other.clone()),
        },
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(summary.folder, Some(other.join("Tools 1.0")));
    assert_eq!(read(&other.join("Tools 1.0/data.bin")), data);
}

#[test]
fn a_program_name_windows_cannot_give_a_folder_extracts_into_a_plain_name() {
    assert_eq!(arcforge_sfx::archive::folder_name("Setup"), "Setup");
    assert_eq!(
        arcforge_sfx::archive::folder_name("setup."),
        "Extracted files"
    );
    assert_eq!(arcforge_sfx::archive::folder_name("nul"), "Extracted files");
}

#[test]
fn the_licenses_name_every_component_in_the_lockfile_versions() {
    let lock = include_str!("../../../Cargo.lock");
    for (name, version) in [
        ("arcforge-sevenz-rust2", "0.27.0+arcforge"),
        ("arcforge-lzma-rust2", "0.26.0+arcforge"),
        ("crc32fast", "1.5.6"),
        ("cfg-if", "1.0.5"),
    ] {
        assert!(
            lock.contains(&format!("name = \"{name}\"\nversion = \"{version}\"")),
            "Cargo.lock no longer has {name} {version}: update LICENSES.txt"
        );
        assert!(
            arcforge_sfx::LICENSES.contains(&format!("- {name} {version},")),
            "{name}"
        );
    }
    assert!(arcforge_sfx::LICENSES.contains("Apache License"));
    assert!(arcforge_sfx::LICENSES.contains("Version 2.0, January 2004"));
}

fn stub() -> Command {
    Command::new(env!("CARGO_BIN_EXE_arcforge-sfx"))
}

#[test]
fn the_program_explains_its_options_and_refuses_unknown_ones() {
    let help = stub().arg("/?").output().unwrap();
    assert_eq!(help.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&help.stdout).contains("-o FOLDER"));
    let unknown = stub().args(["--run", "setup.exe"]).output().unwrap();
    assert_eq!(unknown.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&unknown.stderr).starts_with("arcforge-sfx: unknown option --run")
    );
    let licenses = stub().arg("--licenses").output().unwrap();
    assert_eq!(licenses.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&licenses.stdout).contains("sevenz-rust2 0.27.0"));
}

/// The built program itself, with an archive appended: only a Windows
/// program can be one.
#[cfg(windows)]
#[test]
fn the_built_program_extracts_the_archive_appended_to_it() {
    use std::io::Read as _;

    let directory = tempfile::tempdir().unwrap();
    let mut bytes = fs::read(env!("CARGO_BIN_EXE_arcforge-sfx")).unwrap();
    // Alone, the program has nothing to extract.
    let bare = write_program(directory.path(), "bare.exe", &bytes);
    let output = Command::new(&bare).output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&output.stderr).starts_with("bare: this program holds no archive")
    );
    let (_, data) = sample();
    let archive = seven_zip(
        &[Item::File("data.bin", &data), Item::Folder("empty")],
        EncoderMethod::LZMA2,
        false,
    );
    bytes.extend_from_slice(&archive);
    let program = write_program(directory.path(), "Tools.exe", &bytes);
    let out = directory.path().join("out");
    let output = Command::new(&program)
        .args(["-y", "-o"])
        .arg(&out)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(read(&out.join("Tools/data.bin")), data);
    assert!(out.join("Tools/empty").is_dir());
    let mut listing = String::new();
    Command::new(&program)
        .args(["-l", "-y"])
        .output()
        .unwrap()
        .stdout
        .as_slice()
        .read_to_string(&mut listing)
        .unwrap();
    assert!(listing.contains("data.bin"), "{listing}");
    // A byte after the archive is refused.
    bytes.push(0);
    let trailing = write_program(directory.path(), "Trailing.exe", &bytes);
    let output = Command::new(&trailing).args(["-t", "-y"]).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn the_program_decodes_storing_and_lzma_but_no_other_codec_or_aes() {
    for method in [
        EncoderMethod::COPY,
        EncoderMethod::LZMA,
        EncoderMethod::LZMA2,
        EncoderMethod::BCJ_X86_FILTER,
        EncoderMethod::BCJ_ARM64_FILTER,
        EncoderMethod::DELTA_FILTER,
    ] {
        assert!(arcforge_sfx::decodes(method.id()), "{method:?}");
    }
    for method in [
        EncoderMethod::AES256_SHA256,
        EncoderMethod::PPMD,
        EncoderMethod::BZIP2,
        EncoderMethod::DEFLATE,
        EncoderMethod::ZSTD,
        EncoderMethod::BCJ2_FILTER,
    ] {
        assert!(!arcforge_sfx::decodes(method.id()), "{method:?}");
    }
}
