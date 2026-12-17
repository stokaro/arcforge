//! A 7z archive after a Windows program, as in the self-extracting
//! archives ArcForge creates (#120), opens like the archive alone. The
//! archive counts only when its structure checks out: a program that holds
//! the 7z signature, a damaged archive after one, or an archive inside the
//! program's own image stays a program.
//!
//! As with a ZIP after a program (#857), the program stays the file's
//! default view and the checked archive is a choice of Open As.

use super::sevenz::sevenz_of;
use super::*;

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
