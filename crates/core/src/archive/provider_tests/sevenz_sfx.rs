//! A 7z archive after a program, as in the self-extracting archives that
//! ArcForge creates for Windows (#120) and 7-Zip for Linux (#1084), opens
//! like the archive alone. The
//! archive counts only when its structure checks out: a program that holds
//! the 7z signature, a damaged archive after one, or an archive inside the
//! program's own image stays a program.
//!
//! As with a ZIP after a program (#857), the program stays the file's
//! default view and the checked archive is a choice of Open As.

use super::sevenz::sevenz_of;
use super::sevenz_codecs::{password, sha256};
use super::*;
use crate::archive::sevenz::SevenZipWriteOptions;

const SIGNATURE: &[u8] = b"7z\xbc\xaf\x27\x1c";

/// A small x86-64 Windows program whose code holds the 7z signature, as
/// the code of every 7z reader does.
fn program() -> Vec<u8> {
    arcforge_sfx::pe::test_program(0x8664, 0x900, SIGNATURE)
}

/// `bytes` written as `name` in a folder of their own.
fn executable(name: &str, bytes: &[u8]) -> (TempArchive, PathBuf) {
    let holder = TempArchive::new(b"");
    let path = holder.directory.join(name);
    fs::write(&path, bytes).unwrap();
    (holder, path)
}

fn open_path(path: &Path) -> Result<ArchiveSnapshot, ArchiveError> {
    open_archive(
        path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
}

fn budget() -> TraversalBudget {
    TraversalBudget::new(TraversalLimits::default(), &CancellationToken::new())
}

/// The interpretations detection finds in `path`, and its default.
fn detected(path: &Path) -> (Vec<String>, Option<String>) {
    let choices = builtin_registry()
        .detect(path, &budget(), &ArchiveLimits::default())
        .unwrap();
    let default = choices
        .default
        .map(|index| choices.interpretations[index].id.clone());
    (
        choices
            .interpretations
            .iter()
            .map(|interpretation| interpretation.id.clone())
            .collect(),
        default,
    )
}

/// The 7z after the program in `path`, opened as Open As opens it.
fn open_sfx(path: &Path, start: usize) -> ArchiveSnapshot {
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::default();
    let budget = budget();
    let mut request = OpenRequest::new(&policy, &limits, &budget);
    let id = format!("7z@{start}");
    request.open_as = Some(&id);
    builtin_registry().open_request(path, &request).unwrap()
}

fn details(snapshot: &ArchiveSnapshot) -> Vec<(String, String)> {
    archive_properties(
        snapshot,
        &BTreeSet::new(),
        &BTreeSet::new(),
        &CancellationToken::new(),
    )
    .unwrap()
    .format_details
    .into_iter()
    .map(|detail| (detail.label.to_owned(), detail.value))
    .collect()
}

fn detail(snapshot: &ArchiveSnapshot, label: &str) -> Option<String> {
    details(snapshot)
        .into_iter()
        .find(|(found, _)| found == label)
        .map(|(_, value)| value)
}

/// Every file of `snapshot`, extracted, by name.
fn extracted(snapshot: &ArchiveSnapshot, into: &Path) -> Vec<(String, Vec<u8>)> {
    let report = extract_archive(
        snapshot,
        &ExtractionSelection::All,
        into,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    snapshot
        .entries
        .iter()
        .filter(|entry| entry.kind == EntryKind::File)
        .map(|entry| {
            let name = entry.name.display.clone();
            let bytes = fs::read(into.join(&name)).unwrap();
            (name, bytes)
        })
        .collect()
}

/// What `path` opens as: a program opens as its sections and resources.
fn opens_as(path: &Path) -> String {
    open_path(path).unwrap().capabilities().format.id.clone()
}

#[test]
fn a_7z_after_a_windows_program_opens_like_the_archive_alone() {
    let data = vec![7_u8; 70_000];
    let archive = sevenz_of(&[("docs/readme.txt", b"read me\n"), ("data.bin", &data)]);
    let alone = TempArchive::new(&archive);
    let plain = alone.open();
    let mut bytes = program();
    let start = bytes.len();
    bytes.extend_from_slice(&archive);
    let (holder, path) = executable("setup.exe", &bytes);
    let (found, default) = detected(&path);
    assert_eq!(default.as_deref(), Some("pe@0"));
    assert!(found.contains(&format!("7z@{start}")), "{found:?}");
    let sfx = open_sfx(&path, start);
    assert_eq!(sfx.capabilities().format.id, "7z");
    let names = |snapshot: &ArchiveSnapshot| {
        snapshot
            .entries
            .iter()
            .map(|entry| {
                (
                    entry.name.display.clone(),
                    entry.size,
                    entry.compressed_size,
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&sfx), names(&plain));
    let cancel = CancellationToken::new();
    assert_eq!(
        preview_entry(&sfx, 0, &ArchiveLimits::default(), &cancel)
            .unwrap()
            .bytes,
        b"read me\n"
    );
    let report = test_archive(
        &sfx,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &StreamLimits::user_started(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    assert!(report.entries.iter().all(|entry| entry.verdict.verified()));
    assert_eq!(
        extracted(&sfx, &holder.directory.join("from sfx")),
        extracted(&plain, &holder.directory.join("from 7z"))
    );
    assert_eq!(detail(&sfx, "Self-extracting").as_deref(), Some("Yes"));
    assert_eq!(
        detail(&sfx, "Archive starts at"),
        Some(format!("byte {},{:03}", start / 1000, start % 1000))
    );
    assert_eq!(detail(&plain, "Self-extracting"), None);
    // A save would leave the program out: editing is off, with the reason.
    let capabilities = sfx.capabilities();
    for capability in [
        ArchiveCapability::Delete,
        ArchiveCapability::Rename,
        ArchiveCapability::SaveCopy,
    ] {
        assert!(!capabilities.supports(capability), "{capability:?}");
    }
    assert!(
        sfx.warnings
            .iter()
            .any(|warning| warning.contains("follows a program")),
        "{:?}",
        sfx.warnings
    );
}

#[test]
fn a_7z_after_a_linux_or_macos_program_opens_like_the_archive_alone() {
    macro_rules! sample {
        ($name:literal) => {
            (
                $name,
                include_bytes!(concat!(
                    "../../../../../tests/fixtures/object-views/",
                    $name,
                    ".bin"
                ))
                .as_slice(),
            )
        };
    }
    let data = vec![7_u8; 70_000];
    let archive = sevenz_of(&[("docs/readme.txt", b"read me\n"), ("data.bin", &data)]);
    for (name, program) in [
        sample!("linux"),
        sample!("linux32"),
        sample!("silicon"),
        sample!("intel32"),
        sample!("universal"),
    ] {
        for gap in [0, 300] {
            let mut bytes = program.to_vec();
            bytes.resize(program.len() + gap, 0);
            let start = bytes.len();
            bytes.extend_from_slice(&archive);
            let (holder, path) = executable(name, &bytes);
            let (found, default) = detected(&path);
            assert_eq!(default.as_deref(), Some("object-files@0"), "{name}");
            assert!(found.contains(&format!("7z@{start}")), "{name}: {found:?}");
            let sfx = open_sfx(&path, start);
            assert_eq!(
                extracted(&sfx, &holder.directory.join("out")),
                [
                    ("docs/readme.txt".to_owned(), b"read me\n".to_vec()),
                    ("data.bin".to_owned(), data.clone())
                ],
                "{name}"
            );
            assert!(!sfx.capabilities().supports(ArchiveCapability::Delete));
        }
        // One in the program itself is a part of it.
        let (_holder, path) = executable(name, program);
        let (found, _) = detected(&path);
        assert_eq!(found, ["object-files@0"], "{name}");
    }
}

/// A Linux program without a table of sections, whose segment is `code`.
fn linux_program(code: &[u8]) -> Vec<u8> {
    let mut bytes = b"\x7fELF\x02\x01\x01".to_vec();
    bytes.resize(64 + 56, 0);
    let mut put = |at: usize, value: u64, width: usize| {
        bytes[at..at + width].copy_from_slice(&value.to_le_bytes()[..width]);
    };
    // The version, where the segments are, and the size and count of them.
    put(20, 1, 4);
    put(32, 64, 8);
    put(54, 56, 2);
    put(56, 1, 2);
    // A segment to load, its place and its size.
    put(64, 1, 4);
    put(64 + 8, 120, 8);
    put(64 + 32, code.len() as u64, 8);
    bytes.extend_from_slice(code);
    bytes
}

#[test]
fn a_7z_in_a_segment_of_a_linux_program_is_not_one_after_it() {
    let archive = sevenz_of(&[("a.txt", b"alpha\n")]);
    let mut bytes = linux_program(&archive);
    let (_holder, path) = executable("tool", &bytes);
    assert_eq!(detected(&path).0, ["object-files@0"]);
    // This one has no sections to show, so it opens as the archive.
    let start = bytes.len();
    bytes.extend_from_slice(&archive);
    let (_holder, path) = executable("tool", &bytes);
    let id = format!("7z@{start}");
    let found = vec!["object-files@0".into(), id.clone()];
    assert_eq!(detected(&path), (found, Some(id)));
    assert_eq!(open_path(&path).unwrap().entries[0].name.display, "a.txt");
}

#[test]
fn a_program_that_holds_only_the_7z_signature_or_a_damaged_archive_stays_a_program() {
    let archive = sevenz_of(&[("a.txt", b"alpha\n")]);
    let mut decoys = vec![("the program alone", program())];
    let mut signature = program();
    signature.extend_from_slice(SIGNATURE);
    signature.extend_from_slice(&[0; 26]);
    signature.extend_from_slice(&archive[32..]);
    decoys.push(("a signature with an empty start header", signature));
    let mut start_crc = program();
    start_crc.extend_from_slice(&archive);
    let at = start_crc.len() - archive.len() + 9;
    start_crc[at] ^= 1;
    decoys.push(("a start header that fails its CRC", start_crc));
    let mut next_crc = program();
    next_crc.extend_from_slice(&archive);
    let last = next_crc.len() - 1;
    next_crc[last] ^= 1;
    decoys.push(("a next header that fails its CRC", next_crc));
    let mut truncated = program();
    truncated.extend_from_slice(&archive[..archive.len() - 1]);
    decoys.push(("a next header past the end", truncated));
    for (case, bytes) in decoys {
        let (_holder, path) = executable("tool.exe", &bytes);
        assert_eq!(opens_as(&path), "pe", "{case}");
        let (found, _) = detected(&path);
        assert!(
            !found.iter().any(|id| id.starts_with("7z@")),
            "{case}: {found:?}"
        );
    }
}

#[test]
fn a_7z_inside_the_program_image_is_not_one_after_the_program() {
    let archive = sevenz_of(&[("a.txt", b"alpha\n")]);
    let bytes = arcforge_sfx::pe::test_program(0x8664, archive.len(), &archive);
    let (_holder, path) = executable("tool.exe", &bytes);
    assert_eq!(opens_as(&path), "pe");
    let (found, _) = detected(&path);
    assert!(!found.iter().any(|id| id.starts_with("7z@")), "{found:?}");
}

#[test]
fn an_archive_after_the_signature_bytes_of_a_config_block_still_opens() {
    // Other self-extractors put a configuration between the program and
    // the archive; the search goes past it.
    let archive = sevenz_of(&[("a.txt", b"alpha\n")]);
    let mut bytes = program();
    bytes.extend_from_slice(
        b";!@Install@!UTF-8!\r\nTitle=\"7z\xbc\xaf\x27\x1c\"\r\n;!@InstallEnd@!",
    );
    let start = bytes.len();
    bytes.extend_from_slice(&archive);
    let (_holder, path) = executable("installer.exe", &bytes);
    let sfx = open_sfx(&path, start);
    assert_eq!(sfx.entries[0].name.display, "a.txt");
    assert_eq!(
        detail(&sfx, "Archive starts at"),
        Some(format!("byte {},{:03}", start / 1000, start % 1000))
    );
}

#[test]
fn the_search_reaches_64_kib_past_the_program_and_counts_against_the_read_limit() {
    let archive = sevenz_of(&[("a.txt", b"alpha\n")]);
    let image = program().len();
    let limit = 64 * 1024;
    for (gap, found) in [(limit - 1, true), (limit, false)] {
        let mut bytes = program();
        bytes.resize(image + gap, 0);
        bytes.extend_from_slice(&archive);
        let (_holder, path) = executable("large.exe", &bytes);
        let (ids, _) = detected(&path);
        assert_eq!(
            ids.contains(&format!("7z@{}", image + gap)),
            found,
            "{gap}: {ids:?}"
        );
    }
    let mut bytes = program();
    bytes.resize(image + 40_000, 0);
    let start = bytes.len();
    bytes.extend_from_slice(&archive);
    let (_holder, path) = executable("limited.exe", &bytes);
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits {
        max_read_bytes: 16 * 1024,
        ..ArchiveLimits::default()
    };
    let budget = budget();
    let mut request = OpenRequest::new(&policy, &limits, &budget);
    let id = format!("7z@{start}");
    request.open_as = Some(&id);
    let error = builtin_registry()
        .open_request(&path, &request)
        .unwrap_err();
    assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
}

/// The inputs of a new archive: a folder with a text file, a compressible
/// file, an empty file and an empty folder.
fn new_inputs(place: &TempArchive) -> NewArchiveInputs {
    let input = place.directory.join("Photos");
    fs::create_dir_all(input.join("raw/empty")).unwrap();
    fs::write(input.join("notes.txt"), b"holiday notes\n").unwrap();
    fs::write(input.join("raw/frames.bin"), vec![3_u8; 90_000]).unwrap();
    fs::write(input.join("raw/blank.txt"), b"").unwrap();
    plan_new_archive_inputs(
        std::slice::from_ref(&input),
        &InputLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap()
}

fn self_extracting(solid: bool) -> CreateOptions {
    CreateOptions {
        format: CreateFormat::SevenZip(SevenZipWriteOptions {
            solid,
            self_extracting: true,
            ..SevenZipWriteOptions::level(5)
        }),
        ..CreateOptions::default()
    }
}

/// The program the Windows package would carry, as a file.
fn packaged_program(place: &TempArchive, bytes: &[u8]) -> PathBuf {
    let path = place.directory.join("package/arcforge-sfx.exe");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, bytes).unwrap();
    path
}

fn create_with(
    program: &Path,
    inputs: &NewArchiveInputs,
    destination: &Path,
    options: &CreateOptions,
    encryption: Option<&NewArchiveEncryption>,
    cancel: &CancellationToken,
) -> Result<CreatedArchive, ArchiveError> {
    crate::archive::sevenz::with_self_extracting_program(program, "x86_64", || {
        create_archive_encrypted(
            inputs,
            destination,
            options,
            encryption,
            &StreamLimits::user_started(),
            cancel,
            &mut |_| {},
        )
    })
}

/// The names in `directory`, which a failed creation leaves as it was.
fn listing(directory: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_new_self_extracting_archive_is_the_program_then_a_7z_the_program_extracts() {
    let place = TempArchive::new(b"");
    let inputs = new_inputs(&place);
    let stub = arcforge_sfx::pe::test_program(0x8664, 0x600, b"stub");
    let program = packaged_program(&place, &stub);
    for solid in [false, true] {
        let destination = place.directory.join(format!("Photos-{solid}.exe"));
        let created = create_with(
            &program,
            &inputs,
            &destination,
            &self_extracting(solid),
            None,
            &CancellationToken::new(),
        )
        .unwrap();
        let report = created.report.self_extracting.clone().unwrap();
        assert_eq!(report.program, "arcforge-sfx.exe");
        assert_eq!(report.architecture, "x86_64");
        assert_eq!(report.program_bytes, stub.len() as u64);
        assert_eq!(report.archive_offset, stub.len() as u64);
        assert_eq!(report.program_sha256, sha256(&stub));
        assert_eq!(created.report.format, "7z");
        let bytes = fs::read(&destination).unwrap();
        assert_eq!(created.report.bytes_written, bytes.len() as u64);
        assert_eq!(&bytes[..stub.len()], stub.as_slice());

        // The program finds the archive and extracts it into a new folder.
        let mut archive =
            arcforge_sfx::Archive::open(fs::File::open(&destination).unwrap()).unwrap();
        let unpacked = place.directory.join(format!("unpacked-{solid}"));
        let summary = archive.extract(&unpacked, "Photos").unwrap();
        assert_eq!((summary.files, summary.bytes), (3, 90_014));
        let folder = unpacked.join("Photos/Photos");
        assert_eq!(
            fs::read(folder.join("notes.txt")).unwrap(),
            b"holiday notes\n"
        );
        assert_eq!(
            fs::read(folder.join("raw/frames.bin")).unwrap(),
            vec![3_u8; 90_000]
        );
        assert_eq!(fs::read(folder.join("raw/blank.txt")).unwrap(), b"");
        assert!(folder.join("raw/empty").is_dir());

        // ArcForge opens the new file as a program with the 7z after it.
        let start = stub.len();
        let (found, _) = detected(&destination);
        assert!(found.contains(&format!("7z@{start}")), "{found:?}");
        let reopened = open_sfx(&destination, start);
        let mut names: Vec<String> = reopened
            .entries
            .iter()
            .map(|entry| entry.name.display.clone())
            .collect();
        names.sort();
        let mut expected: Vec<String> = created
            .snapshot
            .entries
            .iter()
            .map(|entry| entry.name.display.clone())
            .collect();
        expected.sort();
        assert_eq!(names, expected);
        assert_eq!(
            detail(&created.snapshot, "Self-extracting").as_deref(),
            Some("Yes")
        );
    }
}

#[test]
fn a_self_extracting_archive_is_refused_before_anything_is_written() {
    let place = TempArchive::new(b"");
    let inputs = new_inputs(&place);
    let stub = arcforge_sfx::pe::test_program(0x8664, 0x600, b"stub");
    let program = packaged_program(&place, &stub);
    let cancel = CancellationToken::new();
    let before = listing(&place.directory);
    let refused = |program: &Path, name: &str, encryption: Option<&NewArchiveEncryption>| {
        let destination = place.directory.join(name);
        let error = create_with(
            program,
            &inputs,
            &destination,
            &self_extracting(false),
            encryption,
            &cancel,
        )
        .unwrap_err();
        let ArchiveError::Unsupported(reason) = error else {
            panic!("{name}: {error:?}");
        };
        reason
    };
    assert!(refused(&program, "Photos.7z", None).contains("must end in .exe"));
    let encryption = NewArchiveEncryption {
        password: password("secret"),
        encrypt_names: false,
    };
    assert!(refused(&program, "Photos.exe", Some(&encryption)).contains("cannot have a password"));
    assert!(
        refused(
            &place.directory.join("missing/arcforge-sfx.exe"),
            "Photos.exe",
            None
        )
        .contains("is missing")
    );
    let mut overlay = stub.clone();
    overlay.extend_from_slice(b"7z after it");
    let damaged = packaged_program(&place, &overlay);
    assert!(refused(&damaged, "Photos.exe", None).contains("data after its image"));
    fs::write(&damaged, b"MZ but nothing else").unwrap();
    assert!(refused(&damaged, "Photos.exe", None).contains("not a Windows program"));
    assert_eq!(listing(&place.directory), before);

    // The shared check refuses the same before a creation starts.
    let options = self_extracting(false);
    assert!(options.format.encryption_problem(false).is_some());
    assert_eq!(options.format.extension(), "exe");
    assert!(
        check_creation(
            &inputs,
            &place.directory.join("Photos.7z"),
            &options,
            false,
            &StreamLimits::user_started(),
            &cancel,
        )
        .is_err()
    );
}

#[test]
fn a_canceled_or_refused_self_extracting_creation_leaves_no_file_and_keeps_an_existing_one() {
    let place = TempArchive::new(b"");
    let inputs = new_inputs(&place);
    let stub = arcforge_sfx::pe::test_program(0x8664, 0x600, b"stub");
    let program = packaged_program(&place, &stub);
    let existing = place.directory.join("Photos.exe");
    fs::write(&existing, b"an older program").unwrap();
    let before = listing(&place.directory);
    let error = create_with(
        &program,
        &inputs,
        &existing,
        &self_extracting(false),
        None,
        &CancellationToken::new(),
    )
    .unwrap_err();
    assert!(!matches!(error, ArchiveError::Unsupported(_)), "{error:?}");
    assert_eq!(fs::read(&existing).unwrap(), b"an older program");

    let cancel = CancellationToken::new();
    let destination = place.directory.join("Photos (2).exe");
    let error = crate::archive::sevenz::with_self_extracting_program(&program, "x86_64", || {
        create_archive(
            &inputs,
            &destination,
            &self_extracting(true),
            &StreamLimits::user_started(),
            &cancel,
            &mut |progress| {
                if progress.entries_done > 0 {
                    cancel.cancel();
                }
            },
        )
    })
    .unwrap_err();
    assert!(matches!(error, ArchiveError::Cancelled), "{error:?}");
    assert_eq!(listing(&place.directory), before);
}

#[cfg(not(windows))]
#[test]
fn only_arcforge_for_windows_creates_self_extracting_archives() {
    let place = TempArchive::new(b"");
    let inputs = new_inputs(&place);
    let destination = place.directory.join("Photos.exe");
    let error = create_archive(
        &inputs,
        &destination,
        &self_extracting(false),
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    let ArchiveError::Unsupported(reason) = error else {
        panic!("{error:?}");
    };
    assert!(reason.contains("only ArcForge for Windows"), "{reason}");
    assert!(!destination.exists());
}

#[test]
fn the_packaged_program_must_match_the_requested_windows_architecture() {
    // The test package emulates a native x64 installation on every host.
    let place = TempArchive::new(b"");
    let inputs = new_inputs(&place);
    let arm = arcforge_sfx::pe::test_program(0xaa64, 0x600, b"stub");
    let wrong = packaged_program(&place, &arm);
    let out = place.directory.join("Notes.exe");
    let result = create_with(
        &wrong,
        &inputs,
        &out,
        &self_extracting(false),
        None,
        &CancellationToken::new(),
    );
    assert!(matches!(result,Err(ArchiveError::Unsupported(reason)) if reason.contains("x64")));
    assert!(!out.exists());
}

#[test]
fn arm64_uses_the_second_program_only_for_x64_and_never_falls_back() {
    let place = TempArchive::new(b"");
    let inputs = new_inputs(&place);
    let arm = arcforge_sfx::pe::test_program(0xaa64, 0x600, b"arm");
    let intel = arcforge_sfx::pe::test_program(0x8664, 0x700, b"intel");
    let native = packaged_program(&place, &arm);
    let alternate = native.with_file_name("arcforge-sfx-x64.exe");
    let create = |name: &str, cpu: &'static str, x64| {
        let mut options = self_extracting(false);
        let CreateFormat::SevenZip(ref mut settings) = options.format else {
            unreachable!()
        };
        settings.sfx_x64 = x64;
        let output = place.directory.join(name);
        let result = crate::archive::sevenz::with_self_extracting_program(&native, cpu, || {
            create_archive_encrypted(
                &inputs,
                &output,
                &options,
                None,
                &StreamLimits::user_started(),
                &CancellationToken::new(),
                &mut |_| {},
            )
        });
        if result.is_err() {
            assert!(!output.exists())
        }
        result.map(|created| {
            (
                created.report.self_extracting.unwrap(),
                fs::read(output).unwrap(),
            )
        })
    };
    assert!(
        matches!(create("Missing.exe","aarch64",true),Err(ArchiveError::Unsupported(r)) if r.contains("arcforge-sfx-x64.exe"))
    );
    fs::write(&alternate, &arm).unwrap();
    assert!(create("Mismatched.exe", "aarch64", true).is_err());
    fs::write(&alternate, &intel).unwrap();
    let (a, bytes) = create("Arm.exe", "aarch64", false).unwrap();
    assert_eq!(a.architecture, "aarch64");
    assert_eq!(a.program, "arcforge-sfx.exe");
    assert!(bytes.starts_with(&arm));
    let (b, bytes) = create("Compatible.exe", "aarch64", true).unwrap();
    assert_eq!(b.program, "arcforge-sfx-x64.exe");
    assert_eq!(b.architecture, "x86_64");
    assert_eq!(b.program_sha256, sha256(&intel));
    assert!(bytes.starts_with(&intel));
    fs::write(&native, &intel).unwrap();
    assert!(create("Substituted.exe", "aarch64", false).is_err());
    fs::remove_file(alternate).unwrap();
    assert!(
        create("Native.exe", "x86_64", true)
            .unwrap()
            .1
            .starts_with(&intel)
    );
}
