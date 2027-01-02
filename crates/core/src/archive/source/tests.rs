//! Tests for sources, detection, nesting, sidecars and budgets (#53). Every
//! fixture is generated here, in its own temporary folder.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use super::*;
use crate::archive::registry::{
    ArchiveProvider, OpenedArchive, ProviderRegistry, ProviderSource, builtin_registry,
};
use crate::archive::{
    ArchiveCapability, ArchiveError, ArchiveLimits, ArchivePassword, ArchiveSnapshot,
    CancellationToken, EntryId, FilenamePolicy, FormatCapabilities, ProviderDescriptor,
    StreamLimits, UnsupportedLayout, begin_stream, open_archive,
};

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// A temporary folder of its own, removed afterwards.
struct Folder(PathBuf);

#[cfg(not(arcforge_variant = "unpacker-free"))]
mod ace;
mod arc;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod arj_chm;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod asar;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod encrypted_dmg;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod engines;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod games;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod installers;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod installshield;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod linked_disks;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod partitions;

#[cfg(not(arcforge_variant = "unpacker-free"))]
mod filesystems;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod mac_files;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod mail;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod outlook;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod source_files;
mod split_files;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod stuffit;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod tables;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod udif;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod virtual_disks;

impl Folder {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "arcforge-source-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A ZIP of stored files whose offsets count from `base`, as a ZIP after a
/// program has when its offsets were adjusted to the whole file.
fn zip_based(entries: &[(&str, &[u8])], base: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        let offset = base + bytes.len() as u32;
        let crc = crc32fast::hash(data);
        bytes.extend_from_slice(b"PK\x03\x04");
        for word in [20_u16, 0x800, 0, 0, 0x21] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        for word in [crc, data.len() as u32, data.len() as u32] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        bytes.extend_from_slice(&(name.len() as u16).to_le_bytes());
        bytes.extend_from_slice(&0_u16.to_le_bytes());
        bytes.extend_from_slice(name.as_bytes());
        bytes.extend_from_slice(data);
        central.extend_from_slice(b"PK\x01\x02");
        for word in [0x0314_u16, 20, 0x800, 0, 0, 0x21] {
            central.extend_from_slice(&word.to_le_bytes());
        }
        for word in [crc, data.len() as u32, data.len() as u32] {
            central.extend_from_slice(&word.to_le_bytes());
        }
        for word in [name.len() as u16, 0, 0, 0, 0] {
            central.extend_from_slice(&word.to_le_bytes());
        }
        central.extend_from_slice(&(0o100644_u32 << 16).to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let directory = base + bytes.len() as u32;
    bytes.extend_from_slice(&central);
    bytes.extend_from_slice(b"PK\x05\x06\0\0\0\0");
    for _ in 0..2 {
        bytes.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    }
    bytes.extend_from_slice(&(central.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&directory.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes
}

fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    zip_based(entries, 0)
}

/// A Windows program's first bytes, padded to `length`.
fn program(length: usize) -> Vec<u8> {
    let mut bytes = b"MZ\x90\0".to_vec();
    bytes.resize(length, 0);
    bytes
}

fn budget() -> TraversalBudget {
    TraversalBudget::new(TraversalLimits::default(), &CancellationToken::new())
}

fn detect_file(path: &Path, budget: &TraversalBudget) -> Result<Detection, ArchiveError> {
    builtin_registry().detect(path, budget, &ArchiveLimits::default())
}

fn open(
    path: &Path,
    budget: &TraversalBudget,
    open_as: Option<&str>,
) -> Result<ArchiveSnapshot, ArchiveError> {
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::default();
    let mut request = OpenRequest::new(&policy, &limits, budget);
    request.open_as = open_as;
    builtin_registry().open_request(path, &request)
}

fn nested(
    parent: &ArchiveSnapshot,
    entry: EntryId,
    budget: &TraversalBudget,
    spool_limit: Option<u64>,
) -> Result<ArchiveSnapshot, ArchiveError> {
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::default();
    let mut request = OpenRequest::new(&policy, &limits, budget);
    request.spool_limit = spool_limit;
    builtin_registry().open_nested(parent, entry, &request)
}

fn entry(snapshot: &ArchiveSnapshot, name: &str) -> EntryId {
    snapshot
        .entries
        .iter()
        .find(|entry| entry.name.display == name)
        .unwrap_or_else(|| panic!("no entry {name}"))
        .id
}

fn read_entry(snapshot: &ArchiveSnapshot, id: EntryId) -> Result<Vec<u8>, ArchiveError> {
    let cancel = CancellationToken::new();
    let mut stream = begin_stream(snapshot, &StreamLimits::default(), &cancel)?;
    stream.preflight_entries(&mut std::iter::once(id))?;
    let mut bytes = Vec::new();
    stream.copy_entry(id, &mut bytes, &mut |_| {})?;
    stream.finish()?;
    Ok(bytes)
}

/// Replace the file at `path` with `bytes` through a new file, as an editor
/// saving it would.
fn replace(path: &Path, bytes: &[u8]) {
    let staged = path.with_extension("replacement");
    fs::write(&staged, bytes).unwrap();
    fs::rename(&staged, path).unwrap();
}

#[cfg(not(arcforge_variant = "unpacker-free"))]
#[test]
fn direct_lha_uses_only_the_checked_zip_copy_and_refuses_a_replaced_parent() {
    use crate::archive::{IntegrityMode, TestOutcome, test_archive};
    let root = Folder::new();
    let data = fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/libarchive-lha/test_read_format_lha_lh6.lzh"),
    )
    .unwrap();
    let file = root.write("container.zip", &zip(&[("notes.lzh", &data)]));
    // A ZIP member must go through its parent stream for CRC verification.
    // Allow precisely that copy, with no room for a second archive.
    let length = data.len() as u64;
    let traversal = TraversalBudget::new(
        TraversalLimits {
            max_temp_bytes: length,
            ..Default::default()
        },
        &CancellationToken::new(),
    );
    let parent = open(&file, &traversal, None).unwrap();
    let doc = nested(
        &parent,
        entry(&parent, "notes.lzh"),
        &traversal,
        Some(length),
    )
    .unwrap();
    assert_eq!(traversal.usage().temp_bytes, length);
    assert_eq!(doc.capabilities.provider, "lha-rs");
    let file1 = entry(&doc, "file1");
    let test = |limits: &StreamLimits| {
        test_archive(
            &doc,
            &[file1].into(),
            IntegrityMode::Test,
            limits,
            &CancellationToken::new(),
            &mut |_| {},
        )
    };
    let report = test(&StreamLimits::default()).unwrap();
    assert!(!report.whole_archive);
    assert_eq!(report.outcome, TestOutcome::Verified);
    assert_eq!(report.bytes_verified, 60);
    assert_eq!(read_entry(&doc, file1).unwrap().len(), 60);
    let limited = test(&StreamLimits {
        max_entry_bytes: 59,
        ..StreamLimits::default()
    })
    .unwrap();
    // Per-entry caps skip that entry. A depleted shared budget stops the test.
    assert_eq!(limited.outcome, TestOutcome::Unverified);
    assert_eq!(limited.bytes_verified, 0);
    let stopped = test(&StreamLimits {
        max_total_bytes: 59,
        ..StreamLimits::default()
    })
    .unwrap();
    assert_eq!(stopped.outcome, TestOutcome::Incomplete);
    assert_eq!(stopped.bytes_verified, 0);
    replace(&file, &zip(&[("other.txt", b"new parent")]));
    assert!(matches!(
        test(&StreamLimits::default()),
        Err(ArchiveError::SourceChanged)
    ));
    assert!(matches!(
        read_entry(&doc, file1),
        Err(ArchiveError::SourceChanged)
    ));
}

// Detection.

#[test]
fn a_signature_at_the_start_decides_and_embedded_magic_cannot_replace_it() {
    let folder = Folder::new();
    // A ZIP whose last entry is itself a complete ZIP, after a program's
    // and a RAR signature's bytes: the end record that ends the file is
    // the outer one, and the outer interpretation is the only one.
    let inner = zip(&[("deep.txt", b"deep")]);
    let mut decoy = program(64);
    decoy.extend_from_slice(b"Rar!\x1a\x07\x01\0");
    let outer = zip(&[("decoy.exe", &decoy), ("inner.zip", &inner)]);
    let path = folder.write("outer.zip", &outer);
    let detection = detect_file(&path, &budget()).unwrap();
    assert_eq!(detection.interpretations.len(), 1, "{detection:?}");
    let only = &detection.interpretations[0];
    assert_eq!(only.id, "zip@0");
    assert_eq!(only.confidence, Confidence::Signature);
    assert_eq!(detection.default, Some(0));
    assert_eq!(detection.program, None);

    // A stored ZIP that ends the file but is not the archive: an outer
    // archive that ends with an inner one's bytes still opens as itself.
    let snapshot = open(&path, &budget(), None).unwrap();
    assert_eq!(snapshot.entries.len(), 2);
    let location = snapshot.location.as_ref().unwrap();
    assert_eq!(location.layers.len(), 1);
    assert_eq!(location.layers[0].interpretation.id, "zip@0");
    assert!(location.read_only_reason().is_none());
    assert!(snapshot.capabilities().supports(ArchiveCapability::Rename));
}

#[test]
fn a_program_with_one_checked_zip_opens_it_read_only_by_default() {
    let folder = Folder::new();
    let mut bytes = program(4096);
    bytes.extend_from_slice(&zip(&[("readme.txt", b"hello"), ("data.bin", b"\x01\x02")]));
    let path = folder.write("setup.exe", &bytes);
    let detection = detect_file(&path, &budget()).unwrap();
    assert_eq!(detection.program, Some("a Windows program"));
    assert_eq!(detection.interpretations.len(), 1, "{detection:?}");
    let found = &detection.interpretations[0];
    assert_eq!(found.id, "zip@4096");
    assert_eq!(found.offset, 4096);
    assert_eq!(found.length, bytes.len() as u64 - 4096);
    assert_eq!(found.confidence, Confidence::Structure);
    assert_eq!(detection.default, Some(0));
    assert!(found.evidence.contains("4,096"), "{}", found.evidence);

    let snapshot = open(&path, &budget(), None).unwrap();
    assert_eq!(snapshot.entries.len(), 2);
    assert_eq!(
        read_entry(&snapshot, entry(&snapshot, "readme.txt")).unwrap(),
        b"hello"
    );
    let reason = snapshot
        .location
        .as_ref()
        .unwrap()
        .read_only_reason()
        .unwrap();
    assert!(reason.contains("a Windows program"), "{reason}");
    for capability in [
        ArchiveCapability::Rename,
        ArchiveCapability::Delete,
        ArchiveCapability::SaveCopy,
        ArchiveCapability::ReplaceArchive,
        ArchiveCapability::AddFiles,
    ] {
        assert!(
            !snapshot.capabilities().supports(capability),
            "{capability:?}"
        );
    }
    let error = snapshot.require(ArchiveCapability::Rename).unwrap_err();
    assert!(
        error.to_string().contains("part of a larger file"),
        "{error}"
    );
    assert!(snapshot.capabilities().supports(ArchiveCapability::Extract));

    // Opening the same file through `open_archive` takes the same route.
    let plain = open_archive(
        &path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(plain.metadata_revision, snapshot.metadata_revision);
    assert!(!plain.capabilities().supports(ArchiveCapability::Rename));
}

#[test]
fn a_zip_whose_offsets_count_from_the_program_opens_as_one_after_it() {
    // `zip -A` adjusts the offsets of a ZIP after a program so.
    let folder = Folder::new();
    let mut bytes = program(2048);
    bytes.extend_from_slice(&zip_based(&[("a.txt", b"adjusted")], 2048));
    let path = folder.write("adjusted.exe", &bytes);
    let detection = detect_file(&path, &budget()).unwrap();
    let [found] = &detection.interpretations[..] else {
        panic!("{detection:?}");
    };
    assert_eq!((&*found.id, found.offset), ("zip@2048", 0));
    assert_eq!(found.description(), "ZIP archive at byte 2,048");
    assert_eq!(detection.program, Some("a Windows program"));
    let snapshot = open(&path, &budget(), None).unwrap();
    assert_eq!(snapshot.entries[0].name.display, "a.txt");
    assert!(
        !snapshot
            .capabilities()
            .supports(crate::archive::ArchiveCapability::Rename)
    );
    // An entry that is not where the offset says is none.
    bytes[2048] = b'X';
    let path = folder.write("broken.exe", &bytes);
    let detection = detect_file(&path, &budget()).unwrap();
    assert!(detection.interpretations.is_empty(), "{detection:?}");
}

#[test]
fn magic_bytes_without_a_checked_structure_are_never_an_interpretation() {
    let folder = Folder::new();
    // A program holding ZIP signatures as constants, none ending the file.
    let mut constants = program(1024);
    constants.extend_from_slice(b"PK\x03\x04PK\x01\x02PK\x05\x06\0\0\0\0\x01\0\x01\0");
    constants.extend_from_slice(&[0; 300]);
    let path = folder.write("constants.exe", &constants);
    let detection = detect_file(&path, &budget()).unwrap();
    assert!(detection.interpretations.is_empty(), "{detection:?}");
    assert_eq!(detection.default, None);
    let error = open(&path, &budget(), None).unwrap_err();
    assert!(matches!(error, ArchiveError::Unsupported(_)), "{error:?}");

    // An end record that ends the file but whose central directory is not
    // where it says.
    let mut broken = program(1024);
    let mut archive = zip(&[("x.txt", b"x")]);
    let length = archive.len();
    // Point the directory offset one byte off.
    archive[length - 6] ^= 1;
    broken.extend_from_slice(&archive);
    let path = folder.write("broken.exe", &broken);
    let detection = detect_file(&path, &budget()).unwrap();
    assert!(detection.interpretations.is_empty(), "{detection:?}");

    // An end record whose first local header is missing.
    let mut missing = program(1024);
    let mut archive = zip(&[("y.txt", b"y")]);
    archive[0] = b'Q';
    missing.extend_from_slice(&archive);
    let path = folder.write("missing.exe", &missing);
    assert!(
        detect_file(&path, &budget())
            .unwrap()
            .interpretations
            .is_empty()
    );

    // An empty ZIP after a program is a cheap decoy and not offered.
    let mut empty = program(512);
    empty.extend_from_slice(&zip(&[]));
    let path = folder.write("empty.exe", &empty);
    assert!(
        detect_file(&path, &budget())
            .unwrap()
            .interpretations
            .is_empty()
    );
}

#[test]
fn raw_readers_are_scoped_to_an_exact_choice_and_do_not_change_detection() {
    let folder = Folder::new();
    let path = folder.write("data.deflate", &[3, 0]);
    assert!(
        detect_file(&path, &budget())
            .unwrap()
            .interpretations
            .is_empty()
    );
    for id in ["deflate", "stream-rs", "deflate-raw@1", "lzma2", "gzip"] {
        assert!(open(&path, &budget(), Some(id)).is_err(), "{id}");
    }
    for id in ["deflate-raw", "DEFLATE-RAW@0"] {
        let snapshot = open(&path, &budget(), Some(id)).unwrap();
        let found = &snapshot.location.as_ref().unwrap().layers[0].interpretation;
        assert_eq!(found.confidence, Confidence::Explicit);
        assert_eq!(found.format, "deflate-raw");
        assert_eq!(found.id, "deflate-raw@0");
    }
    assert!(open(&path, &budget(), None).is_err());
    // This name and first byte would otherwise suggest Brotli.
    let other = folder.write("other.br", &[3, 0]);
    let raw = open(&other, &budget(), Some("deflate-raw")).unwrap();
    assert_eq!(raw.capabilities().format.id, "deflate-raw");
    assert_eq!(raw.entries[0].name.display, "other.br.out");
    let automatic = open(&other, &budget(), None).unwrap();
    assert_eq!(automatic.capabilities().format.id, "brotli");
}

#[test]
fn detection_is_deterministic_and_reports_choices_for_other_content() {
    let folder = Folder::new();
    // An image with a ZIP appended: offered, but not opened by default.
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.resize(700, 7);
    bytes.extend_from_slice(&zip(&[("hidden.txt", b"hidden")]));
    let path = folder.write("picture.png", &bytes);
    let first = detect_file(&path, &budget()).unwrap();
    let second = detect_file(&path, &budget()).unwrap();
    assert_eq!(first, second);
    assert_eq!(first.interpretations.len(), 1);
    assert_eq!(first.default, None);
    assert!(first.interpretations[0].evidence.contains("other content"));
    match open(&path, &budget(), None).unwrap_err() {
        ArchiveError::InterpretationRequired {
            interpretations,
            choice: None,
        } => {
            assert_eq!(interpretations, first.interpretations);
        }
        other => panic!("{other:?}"),
    }
    // Open As by ID, by format and by label.
    for choice in ["zip@700", "zip", "ZIP"] {
        let snapshot = open(&path, &budget(), Some(choice)).unwrap();
        assert_eq!(read_entry(&snapshot, 0).unwrap(), b"hidden");
        assert!(!snapshot.capabilities().supports(ArchiveCapability::Delete));
    }
    match open(&path, &budget(), Some("rar")).unwrap_err() {
        ArchiveError::InterpretationRequired {
            interpretations,
            choice,
        } => {
            assert_eq!(interpretations, first.interpretations);
            assert_eq!(choice.as_deref(), Some("rar"));
        }
        other => panic!("{other:?}"),
    }
}

/// An interpretation for a hand-made detection, read through its window.
fn found(id: &str, format: &str, label: &str, provider: &str, offset: u64) -> Interpretation {
    Interpretation {
        id: id.into(),
        format: format.into(),
        label: label.into(),
        provider: provider.into(),
        offset,
        length: 1024,
        confidence: Confidence::Structure,
        evidence: "Recognized by a test.".into(),
        route: Default::default(),
    }
}

/// After an exact ID, format, label or provider, a choice names a format
/// family: the start of the ID before `-` or `@`, ignoring case. A family
/// with several interpretations still asks which one.
#[test]
fn a_choice_names_a_format_family_when_nothing_else_matches() {
    let detection = Detection {
        length: 4096,
        program: None,
        interpretations: vec![
            found("gzip@0", "gzip", "gzip", "stream-rs", 0),
            found("tar-pax@0", "tar-pax", "TAR (PAX)", "tar-rs", 0),
            found("zip@1024", "zip", "ZIP", "zip-rs", 1024),
            found("split-zip@2048", "split-zip", "Split ZIP", "split-rs", 2048),
        ],
        default: None,
    };
    let id = |choice: &str| detection.find(choice).map(|found| found.id.clone());
    for (choice, expected) in [
        ("tar", "tar-pax@0"),
        ("TAR", "tar-pax@0"),
        ("gzip", "gzip@0"),
        ("split", "split-zip@2048"),
        // An exact format still wins over the family it shares.
        ("zip", "zip@1024"),
        ("tar-pax", "tar-pax@0"),
    ] {
        assert_eq!(id(choice).unwrap(), expected, "{choice}");
    }
    // Only the whole family matches, not any start of the ID.
    for choice in ["ta", "pax", "tar-"] {
        assert!(
            matches!(
                detection.find(choice),
                Err(ArchiveError::InterpretationRequired { .. })
            ),
            "{choice}"
        );
    }
    // Two TARs at different offsets: the family names both, so the
    // choice is refused with the two to choose from.
    let two = Detection {
        length: 8192,
        program: None,
        interpretations: vec![
            found("tar-gnu@512", "tar-gnu", "TAR (GNU)", "tar-rs", 512),
            found("tar-ustar@4096", "tar-ustar", "TAR (USTAR)", "tar-rs", 4096),
        ],
        default: None,
    };
    match two.find("tar").unwrap_err() {
        ArchiveError::InterpretationRequired {
            interpretations,
            choice,
        } => {
            assert_eq!(interpretations, two.interpretations);
            assert_eq!(choice.as_deref(), Some("tar"));
        }
        other => panic!("{other:?}"),
    }
}

/// A provider that recognizes `fixture:` and counts its calls; it fails to
/// open and does not meter what it read.
struct Counting {
    id: &'static str,
    calls: Arc<AtomicUsize>,
}

impl ArchiveProvider for Counting {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: self.id.into(),
            version: "1".into(),
            variants: vec![FormatCapabilities {
                id: self.id.into(),
                label: self.id.to_uppercase(),
                extension: "fixture".into(),
                operations: vec![ArchiveCapability::List],
                preview_compression: Vec::new(),
                extraction_compression: Vec::new(),
                write_compression: Vec::new(),
                encrypted_content: false,
                multi_disk: false,
                write_encryption: Vec::new(),
                encrypted_headers: false,
                solid_streams: false,
                metadata_policies: Vec::new(),
                write: false,
            }],
        }
    }

    fn recognizes(&self, prefix: &[u8]) -> bool {
        prefix.starts_with(b"fixture:")
    }

    fn open(
        &self,
        _source: ProviderSource,
        _policy: &FilenamePolicy,
        _limits: &ArchiveLimits,
        _cancel: &CancellationToken,
        _password: Option<&ArchivePassword>,
    ) -> Result<OpenedArchive, ArchiveError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Err(ArchiveError::InvalidArchive("the fixture is broken".into()))
    }
}

#[test]
fn two_signature_matches_list_both_and_open_neither_without_a_choice() {
    let folder = Folder::new();
    let path = folder.write("both.fixture", b"fixture:1234");
    let calls = Arc::new(AtomicUsize::new(0));
    let mut registry = ProviderRegistry::default();
    for id in ["alpha", "beta"] {
        registry
            .register(Counting {
                id,
                calls: Arc::clone(&calls),
            })
            .unwrap();
    }
    let budget = budget();
    let detection = registry
        .detect(&path, &budget, &ArchiveLimits::default())
        .unwrap();
    let ids: Vec<_> = detection
        .interpretations
        .iter()
        .map(|item| item.id.as_str())
        .collect();
    assert_eq!(ids, ["alpha@0", "beta@0"]);
    assert_eq!(detection.default, None);
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::default();
    let request = OpenRequest::new(&policy, &limits, &budget);
    assert!(matches!(
        registry.open_request(&path, &request),
        Err(ArchiveError::InterpretationRequired { .. })
    ));
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

// Budgets.

#[test]
fn a_provider_retry_cannot_reset_the_traversal_budget() {
    let folder = Folder::new();
    let path = folder.write("broken.fixture", b"fixture:1234");
    let calls = Arc::new(AtomicUsize::new(0));
    let mut registry = ProviderRegistry::default();
    registry
        .register(Counting {
            id: "alpha",
            calls: Arc::clone(&calls),
        })
        .unwrap();
    // Detection reads the 12-byte file once; each attempt of a provider
    // that does not meter its reads is charged one pass of it.
    let budget = TraversalBudget::new(
        TraversalLimits {
            max_read_bytes: 12 + 12 + 12 + 6,
            ..TraversalLimits::default()
        },
        &CancellationToken::new(),
    );
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::default();
    let request = OpenRequest::new(&policy, &limits, &budget);
    let first = registry.open_request(&path, &request).unwrap_err();
    assert!(
        matches!(first, ArchiveError::InvalidArchive(_)),
        "{first:?}"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let left = budget.remaining_read();
    assert!(left < 12 + 12 + 6, "{left}");
    // A retry, a clone of the budget and a fresh request all draw on what
    // is left, until none is left and none reaches the provider again.
    let mut reached = 1;
    for _ in 0..4 {
        let attempt = budget.clone();
        let request = OpenRequest::new(&policy, &limits, &attempt);
        match registry.open_request(&path, &request).unwrap_err() {
            ArchiveError::InvalidArchive(_) => reached += 1,
            ArchiveError::LimitExceeded(_) => {}
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(budget.remaining_read(), 0);
    assert_eq!(calls.load(Ordering::SeqCst), reached);
    assert!(reached < 5, "{reached}");
}

/// A failed attempt of a provider that meters its reads is charged what it
/// read, not what it was allowed, so a fallback still has the traversal
/// (#458): a gzip of a truncated TAR fails as a TAR and opens as a stream
/// under a script's read limit.
#[test]
fn a_failed_tar_attempt_leaves_the_rest_of_the_read_limit_to_the_stream() {
    let folder = Folder::new();
    let mut tar = vec![0_u8; 1024];
    tar[..7].copy_from_slice(b"big.bin");
    // A ustar header for a 100,000-byte member, cut after its header.
    tar[100..108].copy_from_slice(b"0000644\0");
    tar[124..136].copy_from_slice(b"00000303240\0");
    tar[156] = b'0';
    tar[257..263].copy_from_slice(b"ustar\0");
    tar[263..265].copy_from_slice(b"00");
    tar[148..156].copy_from_slice(b"        ");
    let sum: u32 = tar[..512].iter().map(|&byte| u32::from(byte)).sum();
    tar[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(&tar).unwrap();
    let path = folder.write("cut.tar.gz", &encoder.finish().unwrap());
    let budget = TraversalBudget::new(
        TraversalLimits {
            max_read_bytes: 10_000_000,
            ..TraversalLimits::default()
        },
        &CancellationToken::new(),
    );
    let snapshot = open(&path, &budget, None).unwrap();
    assert_eq!(
        snapshot.capabilities().provider,
        crate::archive::stream::STREAM_PROVIDER
    );
    let read = budget.usage().read_bytes;
    assert!(read < 64 * 1024, "{read}");

    // The same inside a ZIP, as `--inner` opens it.
    let gz = fs::read(&path).unwrap();
    let outer = folder.write("outer.zip", &zip(&[("cut.tar.gz", &gz)]));
    let budget = TraversalBudget::new(
        TraversalLimits {
            max_read_bytes: 10_000_000,
            ..TraversalLimits::default()
        },
        &CancellationToken::new(),
    );
    let parent = open(&outer, &budget, None).unwrap();
    let child = nested(&parent, entry(&parent, "cut.tar.gz"), &budget, None).unwrap();
    assert_eq!(
        child.capabilities().provider,
        crate::archive::stream::STREAM_PROVIDER
    );
    let read = budget.usage().read_bytes;
    assert!(read < 64 * 1024, "{read}");
}

/// A test of an archive inside another one reads its private copy, which
/// can be far larger than the enclosing file (#458); a test has no read
/// allowance of its own, so it reads all of it (#543).
#[test]
fn a_test_of_an_inner_archive_reads_all_of_the_inner_archive() {
    let folder = Folder::new();
    // Zeros compress well: the inner archive is far larger than the file
    // it is in.
    let inner = zip(&[("zeros.bin", &vec![0_u8; 4 << 20])]);
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    encoder.write_all(&inner).unwrap();
    let outer_path = folder.write("inner.zip.gz", &encoder.finish().unwrap());
    let budget = budget();
    let parent = open(&outer_path, &budget, None).unwrap();
    let child = nested(&parent, 0, &budget, None).unwrap();
    let outer_length = fs::metadata(&outer_path).unwrap().len();
    assert_eq!(parent.layer_len(), Some(outer_length));
    assert_eq!(child.layer_len(), Some(inner.len() as u64));
    assert!(inner.len() as u64 > 4 * outer_length);
    let report = crate::archive::test_archive(
        &child,
        &std::collections::BTreeSet::new(),
        crate::archive::IntegrityMode::Test,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.outcome, crate::archive::TestOutcome::Verified);
    assert!(report.bytes_read >= 4 << 20, "{}", report.bytes_read);
}

/// A header-encrypted RAR asks for its password; the attempt without it is
/// charged its header reads, so the retry with the password opens under a
/// script's read limit (#458).
#[test]
fn a_password_retry_has_the_read_limit_the_first_attempt_left() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/rars/rar50/header_encrypted.rar");
    let budget = TraversalBudget::new(
        TraversalLimits {
            max_read_bytes: 100_000_000,
            ..TraversalLimits::default()
        },
        &CancellationToken::new(),
    );
    assert_eq!(
        open(&path, &budget, None).unwrap_err(),
        ArchiveError::PasswordRequired { entry_id: None }
    );
    let length = fs::metadata(&path).unwrap().len();
    assert!(budget.usage().read_bytes <= 2 * length);
    let password = ArchivePassword::new("password".into()).unwrap();
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::default();
    let mut request = OpenRequest::new(&policy, &limits, &budget);
    request.password = Some(&password);
    let snapshot = builtin_registry().open_request(&path, &request).unwrap();
    assert!(!snapshot.entries.is_empty());
}

#[test]
fn budgets_count_across_clones_and_refuse_before_allocating() {
    let budget = TraversalBudget::new(
        TraversalLimits {
            max_memory_bytes: 1000,
            max_temp_bytes: 500,
            max_decoded_bytes: 100,
            ..TraversalLimits::default()
        },
        &CancellationToken::new(),
    );
    let clone = budget.clone();
    let held = budget.reserve_memory(600).unwrap();
    assert!(matches!(
        clone.reserve_memory(401),
        Err(ArchiveError::LimitExceeded(_))
    ));
    let mut more = clone.reserve_memory(400).unwrap();
    assert!(matches!(more.grow(1), Err(ArchiveError::LimitExceeded(_))));
    drop(held);
    more.grow(600).unwrap();
    assert_eq!(budget.usage().memory_bytes, 1000);
    assert_eq!(budget.usage().peak_memory_bytes, 1000);
    drop(more);
    assert_eq!(budget.usage().memory_bytes, 0);
    // A reservation near u64::MAX overflows nothing and is refused.
    assert!(budget.reserve_temp(u64::MAX).is_err());
    assert!(budget.reserve_temp(501).is_err());
    assert_eq!(budget.usage().temp_bytes, 0);
    // Charges stay counted past the limit, so the traversal stays spent.
    budget.charge_decoded(60).unwrap();
    assert!(clone.charge_decoded(60).is_err());
    assert!(budget.charge_decoded(0).is_err());
    assert!(budget.charge_decoded(u64::MAX).is_err());
    assert_eq!(budget.remaining_decoded(), 0);
}

#[test]
fn cancellation_and_the_deadline_stop_every_layer() {
    let folder = Folder::new();
    let path = folder.write("a.zip", &zip(&[("a.txt", b"a")]));
    let cancel = CancellationToken::new();
    let budget = TraversalBudget::new(TraversalLimits::default(), &cancel);
    let snapshot = open(&path, &budget, None).unwrap();
    cancel.cancel();
    assert_eq!(budget.check(), Err(ArchiveError::Cancelled));
    assert_eq!(
        open(&path, &budget, None).unwrap_err(),
        ArchiveError::Cancelled
    );
    assert_eq!(
        nested(&snapshot, 0, &budget, None).unwrap_err(),
        ArchiveError::Cancelled
    );
    assert!(SpoolWriter::create(&budget, "x", None, 10).is_err());

    let expired = TraversalBudget::new(
        TraversalLimits {
            time_limit: Duration::ZERO,
            ..TraversalLimits::default()
        },
        &CancellationToken::new(),
    );
    assert!(matches!(
        open(&path, &expired, None),
        Err(ArchiveError::LimitExceeded(_))
    ));
}

// Sources and slices.

/// A source of a given length that must never be read.
#[derive(Debug)]
struct Unreadable {
    length: u64,
    identity: SourceIdentity,
    reads: AtomicUsize,
    /// Bytes each read claims, to test a parent that returns too many.
    claims: Option<usize>,
}

impl Unreadable {
    fn new(length: u64) -> Arc<Self> {
        Arc::new(Self {
            length,
            identity: SourceIdentity { layers: Vec::new() },
            reads: AtomicUsize::new(0),
            claims: None,
        })
    }
}

impl ReadSource for Unreadable {
    fn len(&self) -> u64 {
        self.length
    }
    fn read_at(&self, _offset: u64, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        Ok(self.claims.unwrap_or(buffer.len()))
    }
    fn identity(&self) -> &SourceIdentity {
        &self.identity
    }
    fn check_unchanged(&self) -> Result<(), ArchiveError> {
        Ok(())
    }
}

#[test]
fn slices_near_the_end_of_u64_fail_before_any_read() {
    assert!(SourceWindow::new(u64::MAX, 1).is_err());
    assert!(SourceWindow::new(u64::MAX - 1, 1).is_ok());
    let window = SourceWindow::new(u64::MAX - 10, 10).unwrap();
    assert_eq!(window.end(), u64::MAX);
    assert!(window.narrow(5, 6).is_err());
    assert!(window.narrow(u64::MAX, 1).is_err());
    assert_eq!(window.narrow(5, 5).unwrap().start(), u64::MAX - 5);
    assert_eq!(SourceWindow::whole(u64::MAX).end(), u64::MAX);

    let parent = Unreadable::new(u64::MAX);
    let as_source = || Arc::clone(&parent) as Arc<dyn ReadSource>;
    for (offset, length) in [
        (u64::MAX, 1),
        (1, u64::MAX),
        (u64::MAX - 1, 2),
        (u64::MAX / 2 + 1, u64::MAX / 2 + 1),
    ] {
        let error = SourceSlice::new(as_source(), offset, length).unwrap_err();
        assert!(
            matches!(error, ArchiveError::InvalidArchive(_)),
            "{error:?}"
        );
    }
    assert_eq!(parent.reads.load(Ordering::SeqCst), 0);

    // The last byte of the largest source is readable, and nothing past it.
    let slice = SourceSlice::new(as_source(), u64::MAX - 4, 4).unwrap();
    let mut buffer = [0; 16];
    assert_eq!(slice.read_at(3, &mut buffer).unwrap(), 1);
    assert_eq!(slice.read_at(4, &mut buffer).unwrap(), 0);
    assert_eq!(slice.read_at(u64::MAX, &mut buffer).unwrap(), 0);
    let nested = SourceSlice::new(Arc::new(slice), 1, 3).unwrap();
    assert!(SourceSlice::new(Arc::new(nested), 1, 3).is_err());
}

/// A source of `u64::MAX` bytes whose last 22 are a ZIP end record with
/// the longest comment, so the end of that comment does not fit a `u64`.
#[derive(Debug)]
struct EndRecordAtTheTop {
    identity: SourceIdentity,
}

impl ReadSource for EndRecordAtTheTop {
    fn len(&self) -> u64 {
        u64::MAX
    }
    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        let mut record = [0u8; 22];
        record[..4].copy_from_slice(b"PK\x05\x06");
        record[20..].copy_from_slice(&u16::MAX.to_le_bytes());
        let start = u64::MAX - 22;
        for (index, byte) in buffer.iter_mut().enumerate() {
            let at = offset + index as u64;
            *byte = at
                .checked_sub(start)
                .map_or(0, |inside| record[inside as usize]);
        }
        Ok(buffer
            .len()
            .min(usize::try_from(u64::MAX - offset).unwrap_or(usize::MAX)))
    }
    fn identity(&self) -> &SourceIdentity {
        &self.identity
    }
    fn check_unchanged(&self) -> Result<(), ArchiveError> {
        Ok(())
    }
}

#[test]
fn detection_near_the_end_of_u64_does_not_overflow() {
    let source: Arc<dyn ReadSource> = Arc::new(EndRecordAtTheTop {
        identity: SourceIdentity { layers: Vec::new() },
    });
    let detection = detect(
        builtin_registry(),
        &source,
        "huge.bin",
        &budget(),
        &ArchiveLimits::default(),
    )
    .unwrap();
    assert!(detection.interpretations.is_empty(), "{detection:?}");
}

#[test]
fn a_parent_that_returns_more_than_asked_is_an_error() {
    let parent = Arc::new(Unreadable {
        length: 100,
        identity: SourceIdentity { layers: Vec::new() },
        reads: AtomicUsize::new(0),
        claims: Some(64),
    });
    let slice = SourceSlice::new(parent, 10, 20).unwrap();
    let mut buffer = [0; 64];
    assert!(slice.read_at(0, &mut buffer).is_err());
}

#[test]
fn a_cursor_cannot_seek_or_read_outside_its_source() {
    use std::io::{Read as _, Seek as _, SeekFrom};
    let folder = Folder::new();
    let path = folder.write("bytes.bin", b"0123456789");
    let host: Arc<dyn ReadSource> = Arc::new(HostFile::open_selected(&path).unwrap());
    let slice: Arc<dyn ReadSource> = Arc::new(SourceSlice::new(host, 2, 5).unwrap());
    let budget = budget();
    let mut cursor = SourceCursor::new(slice, &budget);
    let mut all = Vec::new();
    cursor.read_to_end(&mut all).unwrap();
    assert_eq!(all, b"23456");
    assert!(cursor.seek(SeekFrom::Start(6)).is_err());
    assert!(cursor.seek(SeekFrom::Current(-6)).is_err());
    assert!(cursor.seek(SeekFrom::End(1)).is_err());
    assert_eq!(cursor.seek(SeekFrom::End(-1)).unwrap(), 4);
    assert_eq!(budget.usage().read_bytes, 5);
}

#[test]
fn replacing_the_selected_file_mid_read_fails_with_source_changed() {
    let folder = Folder::new();
    let path = folder.write("source.zip", &zip(&[("a.txt", b"first")]));
    let host = HostFile::open_selected(&path).unwrap();
    host.check_unchanged().unwrap();
    replace(&path, &zip(&[("a.txt", b"other")]));
    assert_eq!(host.check_unchanged(), Err(ArchiveError::SourceChanged));
    assert!(matches!(
        host.host_window().unwrap(),
        Err(ArchiveError::SourceChanged)
    ));
    // A slice and a spool copied from it see the change too.
    let host: Arc<dyn ReadSource> = Arc::new(host);
    let slice = SourceSlice::new(Arc::clone(&host), 0, 4).unwrap();
    assert_eq!(slice.check_unchanged(), Err(ArchiveError::SourceChanged));
    let budget = budget();
    let mut writer = SpoolWriter::create(&budget, "copy", Some(4), 4).unwrap();
    writer.write_all(b"abcd").unwrap();
    let spool = writer
        .finish(host.identity().clone(), Some(Arc::clone(&host)))
        .unwrap();
    assert_eq!(spool.check_unchanged(), Err(ArchiveError::SourceChanged));
}

/// A rewrite in place that keeps the length and puts the modification time
/// back, as `cp -p` or `rsync -t` do, still changes the change time.
#[test]
fn a_same_size_rewrite_with_the_old_modification_time_is_a_change() {
    let folder = Folder::new();
    let path = folder.write("same.bin", b"AAAA");
    let host = HostFile::open_selected(&path).unwrap();
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    std::thread::sleep(Duration::from_millis(20));
    let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
    (&file).write_all(b"BBBB").unwrap();
    file.set_modified(modified).unwrap();
    drop(file);
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), modified);
    assert_eq!(fs::metadata(&path).unwrap().len(), 4);
    assert_eq!(host.check_unchanged(), Err(ArchiveError::SourceChanged));
}

/// Write `bytes` at `offset` of the file at `path` and put its modification
/// time back, as a writer that hides its change does.
fn rewrite_quietly(path: &Path, offset: u64, bytes: &[u8]) {
    std::thread::sleep(Duration::from_millis(20));
    let modified = fs::metadata(path).unwrap().modified().unwrap();
    let mut file = fs::OpenOptions::new().write(true).open(path).unwrap();
    file.seek(SeekFrom::Start(offset)).unwrap();
    file.write_all(bytes).unwrap();
    file.set_modified(modified).unwrap();
}

/// A change of the permissions, of an attribute or of a hard link leaves the
/// data alone, and an open file stays the same file (#1054). A write is a
/// change, also with the old modification time put back and after such a
/// change of status.
#[test]
fn a_status_change_is_no_change_of_an_open_file() {
    let folder = Folder::new();
    for (how, change) in status_changes() {
        let path = folder.write("kept.bin", b"AAAA");
        let host = HostFile::open_selected(&path).unwrap();
        change(&path);
        assert_eq!(host.check_unchanged(), Ok(()), "{how}");
        change(&path);
        assert_eq!(host.check_unchanged(), Ok(()), "{how}, again");
        rewrite_quietly(&path, 1, b"B");
        change(&path);
        assert_eq!(
            host.check_unchanged(),
            Err(ArchiveError::SourceChanged),
            "{how}, then a write"
        );
    }
}

/// Where the volume counts writes, the count finds a write anywhere in the
/// file. Elsewhere the ends of the file are compared, which is where an
/// archive has its header and its list.
#[test]
fn a_quiet_write_is_found_by_the_count_of_writes_or_at_the_ends() {
    let folder = Folder::new();
    let length = 200_000;
    for offset in [0, 100_000, length - 1] {
        let path = folder.write("large.bin", &vec![b'A'; length as usize]);
        let host = HostFile::open_selected(&path).unwrap();
        let counted = SourceStamp::of(&open_regular(&path).unwrap())
            .unwrap()
            .has_write_count();
        assert!(counted || !cfg!(target_os = "macos"), "APFS counts writes");
        rewrite_quietly(&path, offset, b"B");
        let found = host.check_unchanged() == Err(ArchiveError::SourceChanged);
        assert_eq!(found, counted || offset != 100_000, "{offset}");
    }
}

/// While a program has a file mapped for writing, macOS gives no count, and
/// the times decide.
#[cfg(target_os = "macos")]
#[test]
fn a_count_of_another_file_or_none_says_nothing() {
    use crate::archive::stamp::WriteCount;
    let folder = Folder::new();
    let count = |name: &str| WriteCount::of(&open_regular(&folder.write(name, b"AAAA")).unwrap());
    let (first, second) = (count("first.bin"), count("second.bin"));
    assert!(first.is_some() && second.is_some());
    assert_eq!(WriteCount::unwritten(first, first), Some(true));
    assert_eq!(WriteCount::unwritten(first, second), None);
    assert_eq!(WriteCount::unwritten(first, None), None);
    assert_eq!(WriteCount::unwritten(None, None), None);
}

/// A nested archive keeps working when the status of the file it is read
/// from changes, and still notices that file being replaced.
#[test]
fn a_status_change_keeps_nested_snapshots() {
    let folder = Folder::new();
    let inner = zip(&[("deep.txt", b"deep")]);
    let path = folder.write("outer.zip", &zip(&[("inner.zip", &inner)]));
    let budget = budget();
    let parent = open(&path, &budget, None).unwrap();
    let child = nested(&parent, 0, &budget, None).unwrap();
    for (how, change) in status_changes() {
        change(&path);
        assert_eq!(child.check_backing(), Ok(()), "{how}");
        assert_eq!(read_entry(&child, 0).unwrap(), b"deep", "{how}");
        assert_eq!(read_entry(&parent, 0).unwrap(), inner, "{how}");
    }
    replace(
        &path,
        &zip(&[("inner.zip", &zip(&[("deep.txt", b"DEEP")]))]),
    );
    assert_eq!(child.check_backing(), Err(ArchiveError::SourceChanged));
}

/// When a disk goes away, nothing was changed and nothing says that the archive is
/// damaged. A file that is gone while its folder is there was moved or deleted.
#[cfg(unix)]
#[test]
fn a_disk_that_goes_away_did_not_change_the_archive() {
    use crate::archive::{IntegrityMode, test_archive};
    let folder = Folder::new();
    let disk = folder.0.join("disk");
    fs::create_dir(&disk).unwrap();
    let path = disk.join("a.zip");
    let archive = zip(&[("deep.txt", b"deep")]);
    fs::write(&path, &archive).unwrap();
    let damaged = || ArchiveError::InvalidArchive("no directory".into());
    let failed = || ArchiveError::Io("Input/output error (os error 5)".into());
    let budget = budget();
    let snapshot = open(&path, &budget, None).unwrap();
    let before = FileState::of(&path).unwrap();
    let told = |error: ArchiveError| [before.or_changed(error.clone()), snapshot.or_changed(error)];
    let says = |error: ArchiveError, expected: &ArchiveError| {
        for said in told(error) {
            assert_eq!(said, *expected);
        }
    };
    says(damaged(), &damaged());
    says(failed(), &failed());

    let away = folder.0.join("away");
    fs::rename(&disk, &away).unwrap();
    says(failed(), &failed());
    for said in told(damaged()) {
        assert!(matches!(said, ArchiveError::Io(_)), "{said:?}");
    }
    let test = test_archive(
        &snapshot,
        &Default::default(),
        IntegrityMode::Test,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    );
    assert!(matches!(test, Err(ArchiveError::Io(_))), "{test:?}");
    fs::rename(&away, &disk).unwrap();
    says(damaged(), &damaged());

    fs::remove_file(&path).unwrap();
    says(failed(), &ArchiveError::SourceChanged);
    says(damaged(), &ArchiveError::SourceChanged);
    // Something else has its name.
    fs::create_dir(&path).unwrap();
    says(damaged(), &ArchiveError::SourceChanged);
}

/// Another volume that is cut while the set opens.
#[test]
fn a_volume_that_changes_while_the_set_opens_is_not_called_damaged() {
    use std::cell::Cell;
    use std::rc::Rc;
    let folder = Folder::new();
    let whole = zip(&[("a.txt", &[7; 3000][..]), ("b.txt", &[9; 3000][..])]);
    let third = whole.len().div_ceil(3);
    let paths: Vec<_> = (1..)
        .zip(whole.chunks(third))
        .map(|(number, bytes)| folder.write(&format!("set.zip.{number:03}"), bytes))
        .collect();
    assert_eq!(paths.len(), 3);
    for victim in &paths[1..] {
        let bytes = fs::read(victim).unwrap();
        let cut = Rc::new(Cell::new(false));
        let result = {
            let (cut, victim) = (Rc::clone(&cut), victim.clone());
            let _hook = nested::on_open_for_tests(move |path| {
                if path == victim && !cut.replace(true) {
                    fs::write(path, b"cut").unwrap();
                }
            });
            open(&paths[0], &budget(), None).map(|snapshot| snapshot.entries.len())
        };
        assert!(cut.get(), "{}", victim.display());
        assert_eq!(
            result,
            Err(ArchiveError::SourceChanged),
            "{}",
            victim.display()
        );
        fs::write(victim, bytes).unwrap();
    }
    open(&paths[0], &budget(), None).unwrap();
}

/// A TAR ends where its members end, so one that was cut between the first look and the
/// extraction can look like a whole one with fewer files.
#[test]
fn a_tar_that_is_cut_before_its_only_pass_is_not_extracted_as_a_whole_one() {
    use crate::archive::{
        ExtractionLimits, ExtractionOptions, ExtractionStatus, StreamedExtraction,
        extract_archive_streaming,
    };
    use std::cell::Cell;
    use std::rc::Rc;
    let mut whole = Vec::new();
    for name in ["a.txt", "b.txt", "c.txt"] {
        let mut member = vec![0; 1024];
        member[..5].copy_from_slice(name.as_bytes());
        member[100..107].copy_from_slice(b"0000644");
        member[124..135].copy_from_slice(b"00000000004");
        member[136..147].copy_from_slice(b"00000000000");
        member[148..156].fill(b' ');
        member[156] = b'0';
        member[257..265].copy_from_slice(b"ustar\x0000");
        let sum: u32 = member[..512].iter().map(|byte| u32::from(*byte)).sum();
        member[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
        member[512..516].copy_from_slice(b"text");
        whole.extend(member);
    }
    whole.extend([0; 1024]);
    for nth in 1..=4 {
        let folder = Folder::new();
        let path = folder.write("a.tar", &whole);
        let opened = Rc::new(Cell::new(0));
        let result = {
            let opened = Rc::clone(&opened);
            let _hook = nested::on_open_for_tests(move |path| {
                opened.set(opened.get() + 1);
                if opened.get() == nth {
                    // Two of the members.
                    fs::File::options()
                        .write(true)
                        .open(path)
                        .unwrap()
                        .set_len(2048)
                        .unwrap();
                }
            });
            let (policy, limits) = (FilenamePolicy::default(), ArchiveLimits::default());
            let budget = budget();
            extract_archive_streaming(
                &path,
                &OpenRequest::new(&policy, &limits, &budget),
                &folder.0.join("out"),
                &ExtractionOptions::default(),
                &ExtractionLimits::default(),
                &CancellationToken::new(),
                &mut |_| {},
            )
        };
        let whole = match &result {
            Ok(StreamedExtraction::Extracted(streamed)) => {
                streamed.report.status == ExtractionStatus::Completed
            }
            _ => false,
        };
        assert_eq!(whole, opened.get() < nth, "{nth}: {result:?}");
        assert!(opened.get() > 0);
    }
}

/// An open that follows an earlier look at the same file knows how the file was then.
#[test]
fn a_second_look_knows_the_file_of_the_first() {
    let folder = Folder::new();
    let whole = zip(&[("a.txt", b"text")]);
    let path = folder.write("a.zip", &whole);
    let since = FileState::of(&path).unwrap();
    let again = || {
        let (policy, limits) = (FilenamePolicy::default(), ArchiveLimits::default());
        let budget = budget();
        let mut request = OpenRequest::new(&policy, &limits, &budget);
        request.since = Some(since.clone());
        builtin_registry()
            .open_request(&path, &request)
            .map(|snapshot| snapshot.entries.len())
    };
    assert_eq!(again(), Ok(1));
    // Without the first look it is an archive that ends too early.
    fs::write(&path, &whole[..whole.len() - 8]).unwrap();
    assert!(open(&path, &budget(), None).is_err_and(|error| error != ArchiveError::SourceChanged));
    assert_eq!(again(), Err(ArchiveError::SourceChanged));
    // A whole archive that is another one was not what the look began with either.
    fs::write(&path, zip(&[("b.txt", b"other"), ("c.txt", b"")])).unwrap();
    assert_eq!(again(), Err(ArchiveError::SourceChanged));
    fs::remove_file(&path).unwrap();
    assert_eq!(again(), Err(ArchiveError::SourceChanged));
    fs::create_dir(&path).unwrap();
    assert_eq!(again(), Err(ArchiveError::SourceChanged));
    fs::remove_dir(&path).unwrap();
    fs::remove_dir(&folder.0).unwrap();
    assert!(matches!(again(), Err(ArchiveError::Io(_))));
}

/// A damaged file on FAT gets another number while ArcForge reads it (#1134). It
/// did not change for that, and one that was written to did.
#[test]
fn a_file_with_a_number_that_does_not_last_is_not_taken_for_a_changed_one() {
    use super::super::stamp::{Forgetting, Identities};
    let folder = Folder::new();
    let damaged = || ArchiveError::InvalidArchive("no directory".into());
    for identities in [Identities::MadeUp, Identities::Unsure, Identities::Last] {
        let _volume = Forgetting::on(identities);
        let path = folder.write("damaged.zip", b"some bytes");
        let metadata = fs::metadata(&path).unwrap();
        let before = FileState::new(&path, &metadata);
        assert_eq!(before.or_changed(damaged()), damaged());
        Forgetting::forget();
        let told = before.or_changed(damaged());
        if cfg!(unix) && matches!(identities, Identities::Last) {
            // On such a volume it is another file.
            assert_eq!(told, ArchiveError::SourceChanged);
        } else {
            assert_eq!(told, damaged(), "{identities:?}");
        }
        // A second write can land in the same clock tick (#1180). Make
        // every case grow the file and test that the size alone suffices.
        fs::write(&path, b"more bytes than before").unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(metadata.modified().unwrap())
            .unwrap();
        assert_eq!(before.or_changed(damaged()), ArchiveError::SourceChanged);
        // The file did not make this error.
        assert_eq!(
            before.or_changed(ArchiveError::Cancelled),
            ArchiveError::Cancelled
        );
    }
}

/// Count each open of a file named `name` on this thread, and run
/// `change` on the `nth` one (from 1), until the guard is dropped.
fn on_open_of(
    name: &'static str,
    nth: usize,
    change: impl Fn(&Path) + 'static,
) -> (Arc<AtomicUsize>, OpenHookGuard) {
    let opens = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&opens);
    let guard = on_open_for_tests(move |path| {
        if path.file_name() == Some(std::ffi::OsStr::new(name))
            && seen.fetch_add(1, Ordering::SeqCst) + 1 == nth
        {
            change(path);
        }
    });
    (opens, guard)
}

fn open_plainly(path: &Path, cancel: &CancellationToken) -> Result<ArchiveSnapshot, ArchiveError> {
    open_archive(
        path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        cancel,
    )
}

/// The system may write an attribute of a file just as ArcForge reads it.
/// The open goes on, reads the file once, and the snapshot holds.
#[test]
fn a_status_change_while_a_file_opens_does_not_stop_it() {
    for (how, change) in status_changes() {
        let folder = Folder::new();
        let path = folder.write("opened.zip", &zip(&[("a.txt", b"first")]));
        let (opens, guard) = on_open_of("opened.zip", 1, change);
        let opened = open_plainly(&path, &CancellationToken::new());
        drop(guard);
        let snapshot = opened.unwrap_or_else(|error| panic!("{how}: {error:?}"));
        assert_eq!(opens.load(Ordering::SeqCst), 1, "{how}");
        assert_eq!(snapshot.entries.len(), 1, "{how}");
        assert_eq!(
            snapshot
                .session
                .verify_metadata(&ArchiveLimits::default(), &CancellationToken::new()),
            Ok(()),
            "{how}"
        );
    }
}

/// A file whose bytes, length, modification time or identity change while
/// it opens fails with `SourceChanged`: the same bytes written in place, a
/// longer file, and a copy with the old modification time renamed over it.
/// Windows may refuse to write a file, or to rename over it, while another
/// handle reads it, so this runs on Unix.
#[cfg(unix)]
#[test]
fn a_file_rewritten_or_replaced_while_it_opens_fails_at_once() {
    let bytes = zip(&[("a.txt", b"first")]);
    // The same bytes written over themselves.
    let rewrite = |path: &Path| {
        let bytes = fs::read(path).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        fs::OpenOptions::new()
            .write(true)
            .open(path)
            .unwrap()
            .write_all(&bytes)
            .unwrap();
    };
    let lengthen = |path: &Path| {
        let modified = fs::metadata(path).unwrap().modified().unwrap();
        let mut file = fs::OpenOptions::new().append(true).open(path).unwrap();
        file.write_all(b"more").unwrap();
        file.set_modified(modified).unwrap();
    };
    let replace = |path: &Path| {
        let copy = path.with_extension("copy");
        fs::copy(path, &copy).unwrap();
        let modified = fs::metadata(path).unwrap().modified().unwrap();
        fs::File::options()
            .write(true)
            .open(&copy)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        fs::rename(&copy, path).unwrap();
    };
    type Change = fn(&Path);
    let changes: [(&str, Change); 3] = [
        ("rewritten", rewrite),
        ("lengthened", lengthen),
        ("replaced", replace),
    ];
    for (how, change) in changes {
        let folder = Folder::new();
        let path = folder.write("changed.zip", &bytes);
        let (opens, guard) = on_open_of("changed.zip", 1, change);
        let opened = open_plainly(&path, &CancellationToken::new());
        drop(guard);
        assert_eq!(
            opened.map(|snapshot| snapshot.entries.len()),
            Err(ArchiveError::SourceChanged),
            "{how}"
        );
        assert_eq!(opens.load(Ordering::SeqCst), 1, "{how}");
    }
}

// Spools.

/// A failure while finishing a copy removes it, and a process that exits on
/// a signal can remove every copy it still holds.
#[test]
fn a_private_copy_never_outlives_a_failure_or_a_signal() {
    let budget = budget();
    let mut writer = SpoolWriter::create(&budget, "partial", None, 1 << 20).unwrap();
    writer.write_all(b"abcd").unwrap();
    let path = writer.path().to_owned();
    assert!(path.exists() && live::holds(&path));
    // Something else lengthens the file before the copy is finished.
    fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(b"e")
        .unwrap();
    let error = writer
        .finish(SourceIdentity { layers: Vec::new() }, None)
        .unwrap_err();
    assert_eq!(error, ArchiveError::SourceChanged);
    assert!(!path.exists());
    assert!(!path.parent().unwrap().exists());
    assert!(!live::holds(&path));

    let mut writer = SpoolWriter::create(&budget, "decrypted", None, 1 << 20).unwrap();
    writer.write_all(b"secret").unwrap();
    let path = writer.path().to_owned();
    // What remove_private_copies does, limited to this test's copy so the
    // copies of tests running beside it stay.
    remove_listed(live::take(|copy| copy == path));
    assert!(!path.exists() && !path.parent().unwrap().exists());
    assert!(!live::holds(&path));
    drop(writer);
}

/// A copy has no size limit; like extraction, it stops while its volume
/// keeps the free-space reserve, and says which folder and reserve.
#[test]
fn a_private_copy_keeps_the_free_space_reserve_of_its_volume() {
    use crate::archive::FREE_SPACE_RESERVE;
    use crate::archive::free_space::test_space;
    let budget = budget();
    let _space = test_space::set(FREE_SPACE_RESERVE + 10);
    let refused = SpoolWriter::create(&budget, "big", Some(11), u64::MAX).unwrap_err();
    let ArchiveError::SpoolSpace {
        folder,
        needed: Some(11),
        reserve,
        ..
    } = &refused
    else {
        panic!("{refused:?}");
    };
    assert_eq!(*reserve, FREE_SPACE_RESERVE);
    assert!(refused.to_string().contains("256 MiB"), "{refused}");
    assert!(refused.to_string().contains(folder.as_str()), "{refused}");
    // The system temporary folder that holds the recovery root.
    let root = crate::archive::temporary::recovery_root().unwrap();
    assert_eq!(Path::new(folder), root.parent().unwrap());
    let mut fits = SpoolWriter::create(&budget, "fits", Some(10), u64::MAX).unwrap();
    test_space::replace(FREE_SPACE_RESERVE - 1);
    let error = fits.write_all(b"0123456789").unwrap_err();
    assert!(
        error.to_string().contains("not enough free space"),
        "{error}"
    );
}

/// An entry holding the archive it is inside is refused, so no chain of
/// nested opens can go round forever.
#[test]
fn a_copy_that_repeats_an_enclosing_one_is_a_cycle() {
    let chain = SourceIdentity {
        layers: vec![
            SourceLayer::File {
                path: "outer.zip".into(),
                length: 100,
                native: "outer.zip".into(),
            },
            SourceLayer::Spool {
                length: 40,
                crc32: 0xdead_beef,
            },
        ],
    };
    assert!(chain.repeats_copy(40, 0xdead_beef));
    assert!(!chain.repeats_copy(40, 0xdead_bee0));
    assert!(!chain.repeats_copy(41, 0xdead_beef));
}

#[test]
fn a_spool_is_private_bounded_and_removed() {
    let budget = TraversalBudget::new(
        TraversalLimits {
            max_temp_bytes: 64,
            ..TraversalLimits::default()
        },
        &CancellationToken::new(),
    );
    // A declared size over the limit is refused before anything is created.
    assert!(matches!(
        SpoolWriter::create(&budget, "big", Some(65), 1 << 20),
        Err(ArchiveError::LimitExceeded(_))
    ));
    assert!(matches!(
        SpoolWriter::create(&budget, "big", Some(33), 32),
        Err(ArchiveError::LimitExceeded(_))
    ));
    assert_eq!(budget.usage().temp_bytes, 0);

    // Writing past the spool limit fails and leaves nothing behind.
    let mut writer = SpoolWriter::create(&budget, "../../escape", None, 16).unwrap();
    let directory = writer.folder().as_ref().unwrap().path().to_owned();
    assert!(writer.path.starts_with(&directory));
    assert_eq!(writer.path.file_name().unwrap(), "escape");
    // A private folder of the process session, recorded as one that may
    // hold decrypted data, so a recovery scan never lists its file.
    let session = crate::archive::temporary::process_session().unwrap();
    assert!(Arc::ptr_eq(
        writer.folder().as_ref().unwrap().session(),
        &session
    ));
    assert_eq!(directory.parent(), Some(session.path()));
    assert_eq!(
        writer.folder().as_ref().unwrap().sensitivity(),
        crate::archive::temporary::Sensitivity::Sensitive
    );
    let record = fs::read_to_string(directory.join("work.json")).unwrap();
    assert!(record.contains("\"purpose\": \"spool\""), "{record}");
    assert!(record.contains("\"sensitive\": true"), "{record}");
    assert!(!record.contains("escape"), "{record}");
    drop(session);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = fs::metadata(&directory).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }
    writer.write_all(&[1; 16]).unwrap();
    assert!(writer.write_all(&[1]).is_err());
    drop(writer);
    assert!(!directory.exists());
    assert_eq!(budget.usage().temp_bytes, 0);

    // The traversal's temporary disk is shared by every spool.
    let mut first = SpoolWriter::create(&budget, "one", None, 64).unwrap();
    first.write_all(&[2; 40]).unwrap();
    let mut second = SpoolWriter::create(&budget, "two", None, 64).unwrap();
    let error = second.write_all(&[3; 30]).unwrap_err();
    assert!(error.to_string().contains("temporary disk"), "{error}");
    let spool = first
        .finish(SourceIdentity { layers: Vec::new() }, None)
        .unwrap();
    let path = spool.path().to_owned();
    assert_eq!(spool.len(), 40);
    assert_eq!(budget.usage().temp_bytes, 40);
    assert_eq!(budget.usage().peak_temp_bytes, 40);
    drop(spool);
    assert!(!path.exists());
    assert_eq!(budget.usage().temp_bytes, 0);

    // A spool that ends short of its declared size is refused.
    let mut short = SpoolWriter::create(&budget, "short", Some(8), 64).unwrap();
    short.write_all(&[4; 7]).unwrap();
    assert!(
        short
            .finish(SourceIdentity { layers: Vec::new() }, None)
            .is_err()
    );
    let mut long = SpoolWriter::create(&budget, "long", Some(8), 64).unwrap();
    assert!(long.write_all(&[4; 9]).is_err());
}

#[test]
fn spool_names_cannot_leave_their_folder_or_name_a_device() {
    for (name, expected) in [
        ("inner.zip", "inner.zip"),
        ("docs/inner.zip", "inner.zip"),
        ("..", "entry"),
        ("", "entry"),
        ("CON.zip", "_CON.zip"),
        ("a:b?.zip", "a_b_.zip"),
        ("trailing. ", "trailing"),
    ] {
        assert_eq!(spool_name(name), expected, "{name:?}");
    }
    assert!(spool_name(&"x".repeat(400)).len() <= 120);
}

// Nesting.

#[test]
fn a_zip_inside_a_zip_opens_read_only_with_its_nesting_path() {
    let folder = Folder::new();
    let inner = zip(&[("deep.txt", b"deep data"), ("other.txt", b"other")]);
    let big = vec![0x5a; 256 * 1024];
    let outer = zip(&[("big.bin", &big), ("docs/inner.zip", &inner)]);
    let path = folder.write("outer.zip", &outer);
    let budget = budget();
    let parent = open(&path, &budget, None).unwrap();
    let before = budget.usage();
    let child = nested(&parent, entry(&parent, "docs/inner.zip"), &budget, None).unwrap();
    let after = budget.usage();
    // Only the selected entry was decoded, not the rest of the archive.
    assert_eq!(
        after.decoded_bytes - before.decoded_bytes,
        inner.len() as u64
    );
    assert!(after.read_bytes - before.read_bytes < big.len() as u64);
    assert_eq!(after.peak_temp_bytes, inner.len() as u64);

    assert_eq!(child.entries.len(), 2);
    assert_eq!(
        read_entry(&child, entry(&child, "deep.txt")).unwrap(),
        b"deep data"
    );
    let location = child.location.as_ref().unwrap();
    assert_eq!(location.depth(), 1);
    assert_eq!(location.nesting_path(" › "), "outer.zip › docs/inner.zip");
    assert_eq!(child.nesting_path("/"), "outer.zip/docs/inner.zip");
    let layer = location.current().unwrap();
    let from = layer.entry.as_ref().unwrap();
    assert_eq!(from.entry_id, 1);
    assert_eq!(from.parent_snapshot, parent.id);
    assert_eq!(from.parent_revision, parent.metadata_revision);
    assert_eq!(from.parent_provider, parent.capabilities().provider);
    assert_eq!(layer.interpretation.id, "zip@0");
    assert!(layer.read_only.as_deref().unwrap().contains("outer.zip"));
    assert!(!child.capabilities().supports(ArchiveCapability::Rename));
    assert!(!child.capabilities().supports(ArchiveCapability::SaveCopy));
    let error = child.require(ArchiveCapability::Delete).unwrap_err();
    assert!(error.to_string().contains("inside"), "{error}");
    assert_ne!(child.metadata_revision, parent.metadata_revision);
    assert_eq!(child.path(), parent.path());

    // The location is part of the snapshot's JSON.
    let json = serde_json::to_value(&child).unwrap();
    assert_eq!(
        json["location"]["layers"][1]["entry"]["name"],
        "docs/inner.zip"
    );
    assert_eq!(
        json["location"]["layers"][1]["interpretation"]["id"],
        "zip@0"
    );
    assert!(json["capabilities"]["read_only"].is_string());
}

#[test]
fn duplicate_display_paths_keep_distinct_ids_and_provenance() {
    let folder = Folder::new();
    let first = zip(&[("one.txt", b"1")]);
    let second = zip(&[("two.txt", b"2")]);
    let outer = zip(&[("inner.zip", &first), ("inner.zip", &second)]);
    let path = folder.write("dupes.zip", &outer);
    let budget = budget();
    let parent = open(&path, &budget, None).unwrap();
    let ids: Vec<_> = parent
        .entries
        .iter()
        .filter(|entry| entry.name.display == "inner.zip")
        .map(|entry| entry.id)
        .collect();
    assert_eq!(ids.len(), 2);
    let children: Vec<_> = ids
        .iter()
        .map(|id| nested(&parent, *id, &budget, None).unwrap())
        .collect();
    assert_eq!(children[0].entries[0].name.display, "one.txt");
    assert_eq!(children[1].entries[0].name.display, "two.txt");
    let from = |child: &ArchiveSnapshot| {
        child
            .location
            .as_ref()
            .unwrap()
            .current()
            .unwrap()
            .entry
            .clone()
            .unwrap()
    };
    assert_eq!(from(&children[0]).entry_id, ids[0]);
    assert_eq!(from(&children[1]).entry_id, ids[1]);
    assert_eq!(from(&children[0]).name, from(&children[1]).name);
    assert_ne!(children[0].metadata_revision, children[1].metadata_revision);
    assert_ne!(children[0].id, children[1].id);
}

/// A failed attempt in a traversal without a read limit, here one that
/// needs the password, leaves the traversal for the retry with it.
#[test]
fn a_failed_attempt_leaves_an_unlimited_traversal_for_the_retry() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/rars/rar50/header_encrypted.rar");
    let budget = budget();
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::user_started();
    let request = OpenRequest::new(&policy, &limits, &budget);
    let error = builtin_registry()
        .open_request(&path, &request)
        .unwrap_err();
    assert!(
        matches!(error, ArchiveError::PasswordRequired { .. }),
        "{error:?}"
    );
    let password = ArchivePassword::new("password".into()).unwrap();
    let mut request = OpenRequest::new(&policy, &limits, &budget);
    request.password = Some(&password);
    let snapshot = builtin_registry().open_request(&path, &request).unwrap();
    assert!(!snapshot.entries.is_empty());
    // Both attempts are counted, and the traversal stays without a limit.
    let length = fs::metadata(&path).unwrap().len();
    let read = budget.usage().read_bytes;
    assert!(read >= length, "{read} of {length} bytes");
    assert_eq!(budget.remaining_read(), u64::MAX);
}

#[test]
fn nesting_is_limited_in_depth_and_by_the_spool_limit() {
    let folder = Folder::new();
    let level2 = zip(&[("leaf.txt", b"leaf")]);
    let level1 = zip(&[("level2.zip", &level2)]);
    let level0 = zip(&[("level1.zip", &level1)]);
    let path = folder.write("level0.zip", &level0);

    let shallow = TraversalBudget::new(
        TraversalLimits {
            max_depth: 1,
            ..TraversalLimits::default()
        },
        &CancellationToken::new(),
    );
    let top = open(&path, &shallow, None).unwrap();
    let one = nested(&top, 0, &shallow, None).unwrap();
    let error = nested(&one, 0, &shallow, None).unwrap_err();
    assert!(error.to_string().contains("nested more than 1"), "{error}");

    let budget = budget();
    let top = open(&path, &budget, None).unwrap();
    let one = nested(&top, 0, &budget, None).unwrap();
    let two = nested(&one, 0, &budget, None).unwrap();
    // Each layer says what its whole chain read: the opens above it, each
    // copy and its own open, which is all the traversal read.
    let read = |snapshot: &ArchiveSnapshot| snapshot.bytes_read_opening().unwrap();
    assert!(0 < read(&top) && read(&top) < read(&one) && read(&one) < read(&two));
    assert_eq!(read(&two), budget.usage().read_bytes);
    assert_eq!(read_entry(&two, 0).unwrap(), b"leaf");
    let location = two.location.as_ref().unwrap();
    assert_eq!(location.depth(), 2);
    assert_eq!(
        location.nesting_path(" › "),
        "level0.zip › level1.zip › level2.zip"
    );
    // A spool limit below the entry's recorded size is refused before
    // anything is decoded.
    let before = budget.usage().decoded_bytes;
    let error = nested(&top, 0, &budget, Some(level1.len() as u64 - 1)).unwrap_err();
    assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
    assert_eq!(budget.usage().decoded_bytes, before);
}

#[test]
fn spool_exhaustion_fails_the_nested_open_and_frees_the_disk() {
    let folder = Folder::new();
    let inner = zip(&[("payload.bin", &[9; 4096])]);
    let outer = zip(&[("inner.zip", &inner)]);
    let path = folder.write("outer.zip", &outer);
    let budget = TraversalBudget::new(
        TraversalLimits {
            max_temp_bytes: 1024,
            ..TraversalLimits::default()
        },
        &CancellationToken::new(),
    );
    let parent = open(&path, &budget, None).unwrap();
    let error = nested(&parent, 0, &budget, None).unwrap_err();
    assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
    assert_eq!(budget.usage().temp_bytes, 0);

    // The decoded-byte budget is spent by a first copy and not restored by
    // a retry.
    let budget = TraversalBudget::new(
        TraversalLimits {
            max_decoded_bytes: inner.len() as u64 + 10,
            ..TraversalLimits::default()
        },
        &CancellationToken::new(),
    );
    let parent = open(&path, &budget, None).unwrap();
    let child = nested(&parent, 0, &budget, None).unwrap();
    drop(child);
    assert!(matches!(
        nested(&parent, 0, &budget, None),
        Err(ArchiveError::LimitExceeded(_))
    ));
}

/// The one open path reports progress: a selected file through
/// `open_with_progress` and an `OpenRequest`, and a nested open with the
/// copy of its entry first and then the inner archive's own phases.
#[test]
fn every_open_reports_its_progress_to_the_request_s_sink() {
    use crate::archive::{OpenPhase, OpenProgress, OpenProgressSink};
    use std::sync::Mutex;
    let folder = Folder::new();
    let inner = zip(&[("payload.bin", &[7; 4096])]);
    let outer = zip(&[("inner.zip", &inner)]);
    let path = folder.write("outer.zip", &outer);
    let seen: Arc<Mutex<Vec<OpenProgress>>> = Arc::default();
    let sink = {
        let seen = Arc::clone(&seen);
        OpenProgressSink::new(move |sample| seen.lock().unwrap().push(sample))
    };
    let phases = |seen: &Mutex<Vec<OpenProgress>>| {
        let mut phases: Vec<OpenPhase> = Vec::new();
        for sample in seen.lock().unwrap().drain(..) {
            if phases.last() != Some(&sample.phase) {
                phases.push(sample.phase);
            }
        }
        phases
    };

    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::user_started();
    let parent = builtin_registry()
        .open_with_progress(
            &path,
            &policy,
            &limits,
            &CancellationToken::new(),
            None,
            &sink,
        )
        .unwrap();
    let opened = phases(&seen);
    assert!(opened.contains(&OpenPhase::Listing), "{opened:?}");
    assert!(!opened.contains(&OpenPhase::Copying), "{opened:?}");

    let budget = budget();
    let mut request = OpenRequest::new(&policy, &limits, &budget);
    request.progress = sink.clone();
    let child = builtin_registry()
        .open_nested(&parent, 0, &request)
        .unwrap();
    assert_eq!(child.entries.len(), 1);
    let samples = seen.lock().unwrap().clone();
    let copied = samples
        .iter()
        .filter(|sample| sample.phase == OpenPhase::Copying)
        .collect::<Vec<_>>();
    assert_eq!(
        copied.first().map(|sample| sample.total_bytes),
        Some(Some(inner.len() as u64)),
        "{samples:?}"
    );
    let nested = phases(&seen);
    assert_eq!(nested.first(), Some(&OpenPhase::Copying), "{nested:?}");
    assert!(nested.contains(&OpenPhase::Listing), "{nested:?}");
}

/// A ZIP named as part 1 of a split, beside an unrelated shorter file
/// named as part 2, opens alone and editable, with an open's default
/// limits too, although the joined reading was tried first and failed;
/// the parts joined stay an Open As choice. A lone part offers its bytes
/// once, not again as a split (#84).
#[test]
fn an_archive_that_ends_inside_part_one_opens_alone() {
    let folder = Folder::new();
    let bytes = zip(&[("a.bin", &[7; 30_000]), ("b.txt", b"hello\n")]);
    let first = folder.0.join("y.001");
    fs::write(&first, &bytes).unwrap();
    fs::write(folder.0.join("y.002"), [0x5a; 5_000]).unwrap();
    let expect_alone = |snapshot: &ArchiveSnapshot, case: &str| {
        let layer = snapshot.location.as_ref().unwrap().layers.last().unwrap();
        assert_eq!(layer.interpretation.id, "zip@0", "{case}");
        assert!(
            layer
                .alternatives
                .iter()
                .any(|choice| choice.id == SPLIT_CHOICE),
            "{case}: {:?}",
            layer.alternatives
        );
        assert!(
            snapshot
                .capabilities()
                .supports(crate::archive::ArchiveCapability::ReplaceArchive),
            "{case}"
        );
        assert_eq!(snapshot.entries.len(), 2, "{case}");
    };
    expect_alone(&open(&first, &budget(), None).unwrap(), "unlimited");
    let defaults = builtin_registry()
        .open_with_progress(
            &first,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &CancellationToken::new(),
            None,
            &crate::archive::OpenProgressSink::default(),
        )
        .unwrap();
    expect_alone(&defaults, "default limits");
    // Joined, the ZIP has the other file behind it.
    let joined = open(&first, &budget(), Some(SPLIT_CHOICE)).unwrap();
    assert_eq!(joined.entries.len(), 2);
    assert!(
        !joined
            .capabilities()
            .supports(crate::archive::ArchiveCapability::ReplaceArchive)
    );

    let lone = folder.0.join("w.001");
    fs::write(&lone, &bytes).unwrap();
    let snapshot = open(&lone, &budget(), None).unwrap();
    let layer = snapshot.location.as_ref().unwrap().layers.last().unwrap();
    assert_eq!(layer.interpretation.id, "zip@0");
    assert!(layer.alternatives.is_empty(), "{:?}", layer.alternatives);
}

/// A split of several parts opens through a private copy that the open's
/// budget does not pay for, past its read limit, and reports the copy. It
/// saves only as a new file: Save As writes the archive whole, and nothing
/// replaces the parts (#84).
#[test]
fn a_split_past_the_open_budget_opens_and_saves_only_as_a_new_file() {
    use crate::archive::editing::{NO_NEW_FOLDERS, Renames};
    use crate::archive::{
        ArchiveEdits, NO_STAGED_FILES, OpenPhase, OpenProgressSink, SaveTarget, Utf8Conversions,
        save_archive,
    };
    use std::collections::BTreeSet;
    use std::sync::Mutex;
    let folder = Folder::new();
    let mut state = 0x2545_f491_u32;
    let noise: Vec<u8> = (0..200_000)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as u8
        })
        .collect();
    let bytes = zip(&[("payload.bin", &noise), ("note.txt", b"kept")]);
    let size = bytes.len().div_ceil(3);
    let parts: Vec<PathBuf> = bytes
        .chunks(size)
        .enumerate()
        .map(|(index, chunk)| folder.write(&format!("Backup.zip.{:03}", index + 1), chunk))
        .collect();
    let original: Vec<Vec<u8>> = parts.iter().map(|part| fs::read(part).unwrap()).collect();
    let seen: Arc<Mutex<Vec<crate::archive::OpenProgress>>> = Arc::default();
    let sink = {
        let seen = Arc::clone(&seen);
        OpenProgressSink::new(move |sample| seen.lock().unwrap().push(sample))
    };
    let policy = FilenamePolicy::default();
    // Enough for the provider to open the archive itself, not for that
    // and the copy as well.
    let limits = ArchiveLimits {
        max_read_bytes: bytes.len() as u64 + 32 * 1024,
        ..ArchiveLimits::default()
    };
    let whole = folder.write("whole.zip", &bytes);
    builtin_registry()
        .open_with_progress(
            &whole,
            &policy,
            &limits,
            &CancellationToken::new(),
            None,
            &OpenProgressSink::default(),
        )
        .expect("the archive itself opens within the limit");
    let snapshot = builtin_registry()
        .open_with_progress(
            &parts[1],
            &policy,
            &limits,
            &CancellationToken::new(),
            None,
            &sink,
        )
        .unwrap();
    assert_eq!(snapshot.entries.len(), 2);
    // Test and Hash count the joined archive, not the part opened.
    assert_eq!(snapshot.archive_bytes(), bytes.len() as u64);
    // The copy was not charged to the open's limits, but what the open
    // read counts it, besides detection and the provider's reads.
    let uncharged = snapshot.origin.as_ref().unwrap().uncharged_read;
    assert_eq!(uncharged, bytes.len() as u64);
    assert!(
        snapshot.bytes_read_opening().unwrap() > uncharged,
        "{:?}",
        snapshot.bytes_read_opening()
    );
    let copied = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|sample| sample.phase == OpenPhase::Copying)
        .map(|sample| sample.total_bytes)
        .collect::<Vec<_>>();
    assert_eq!(
        copied.first(),
        Some(&Some(bytes.len() as u64)),
        "{copied:?}"
    );

    let capabilities = snapshot.capabilities();
    assert!(capabilities.supports(ArchiveCapability::SaveCopy));
    assert!(capabilities.supports(ArchiveCapability::Delete));
    assert!(!capabilities.supports(ArchiveCapability::ReplaceArchive));
    let reason = capabilities
        .unavailable_reason(ArchiveCapability::ReplaceArchive)
        .unwrap_or_default();
    assert!(reason.contains("joined from 3 parts"), "{reason}");
    let location = snapshot.location.as_ref().unwrap();
    assert_eq!(location.read_only_reason(), None);

    let removed = BTreeSet::from([entry(&snapshot, "note.txt")]);
    let edits = ArchiveEdits {
        removed: &removed,
        renamed: &Renames::new(),
        utf8: &Utf8Conversions::new(),
        archive_comment: None,
        new_folders: &NO_NEW_FOLDERS,
        files: &NO_STAGED_FILES,
    };
    let cancel = CancellationToken::new();
    assert!(matches!(
        save_archive(
            &snapshot,
            edits,
            SaveTarget::ReplaceSource,
            &StreamLimits::default(),
            &cancel,
        ),
        Err(ArchiveError::Unsupported(reason)) if reason.contains("joined from 3 parts")
    ));
    let copy = folder.0.join("Backup copy.zip");
    let saved = save_archive(
        &snapshot,
        edits,
        SaveTarget::NewFile(&copy),
        &StreamLimits::default(),
        &cancel,
    )
    .unwrap();
    assert_eq!(saved.snapshot.entries.len(), 1);
    let reopened = open_archive(
        &copy,
        &policy,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(
        read_entry(&reopened, entry(&reopened, "payload.bin")).unwrap(),
        noise
    );
    for (part, bytes) in parts.iter().zip(&original) {
        assert_eq!(&fs::read(part).unwrap(), bytes, "{}", part.display());
    }
    // The copy is listed with the private copies, so a process ending on
    // a signal removes it.
    let copied = snapshot
        .origin
        .as_ref()
        .unwrap()
        .source
        .host_window()
        .unwrap()
        .unwrap()
        .path;
    assert!(super::remove_listed_at(&copied));
    assert!(!copied.exists());
}

/// Limits the caller set, as a script's --max-read-bytes does, hold the
/// copy of a split's parts too, and what the open read is what the budget
/// was charged.
#[test]
fn a_split_copy_is_held_to_the_limits_a_caller_set() {
    let folder = Folder::new();
    let bytes = zip(&[("payload.bin", &[7_u8; 60_000]), ("note.txt", b"kept")]);
    let size = bytes.len().div_ceil(3);
    let parts: Vec<PathBuf> = bytes
        .chunks(size)
        .enumerate()
        .map(|(index, chunk)| folder.write(&format!("Backup.zip.{:03}", index + 1), chunk))
        .collect();
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::default();
    let open = |max_read_bytes: u64| {
        let cancel = CancellationToken::new();
        let budget = TraversalBudget::new(
            TraversalLimits {
                max_read_bytes,
                ..TraversalLimits::default()
            },
            &cancel,
        );
        let request = OpenRequest::new(&policy, &limits, &budget);
        builtin_registry()
            .open_request(&parts[0], &request)
            .map(|snapshot| (snapshot, budget.usage()))
    };
    let refused = open(bytes.len() as u64 / 2);
    assert!(
        matches!(refused, Err(ArchiveError::LimitExceeded(_))),
        "{refused:?}"
    );
    let (snapshot, usage) = open(u64::MAX).unwrap();
    assert_eq!(snapshot.entries.len(), 2);
    // The copy was made under the caller's budget.
    assert!(usage.peak_temp_bytes >= bytes.len() as u64, "{usage:?}");
    assert!(usage.read_bytes > bytes.len() as u64, "{usage:?}");
    assert_eq!(snapshot.bytes_read_opening(), Some(usage.read_bytes));
}

#[test]
fn unknown_size_preview_prepares_a_checked_range_with_cancellable_byte_progress() {
    use std::sync::Mutex;

    use crate::archive::{PreviewRangeIntegrity, prepare_entry_preview_range};

    let fixture = Folder::new();
    let path = fixture.0.join("notes.gz");
    let block = b"cancellable preview\n".repeat(4096);
    let repetitions = (65 << 20) / block.len() + 1;
    let length = (repetitions * block.len()) as u64;
    let mut encoder = flate2::write::GzEncoder::new(
        std::fs::File::create(&path).unwrap(),
        flate2::Compression::fast(),
    );
    for _ in 0..repetitions {
        encoder.write_all(&block).unwrap();
    }
    encoder.finish().unwrap();
    let original = std::fs::read(&path).unwrap();
    let cancel = CancellationToken::new();
    let snapshot = open_archive(
        &path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &cancel,
    )
    .unwrap();
    let entry = &snapshot.entries[0];
    assert_eq!(entry.recorded_size(), None);
    let limits = StreamLimits::user_started();
    let reports = Arc::new(Mutex::new(Vec::new()));
    let reports_sink = Arc::clone(&reports);
    let progress = OpenProgressSink::every_report(move |report| {
        reports_sink.lock().unwrap().push(report);
    });

    let range = prepare_entry_preview_range(&snapshot, entry.id, &limits, &cancel, &progress)
        .expect("an unknown-length entry prepares a file for paging");
    assert_eq!(range.integrity(), PreviewRangeIntegrity::Verified);
    assert_eq!(range.size(), length);
    let tail = range
        .read(range.size() - 13, &ArchiveLimits::default(), &cancel)
        .unwrap();
    assert_eq!(tail.bytes, block[block.len() - 13..]);
    let reports = reports.lock().unwrap();
    assert!(
        reports
            .iter()
            .any(|at| at.bytes > 0 && at.total_bytes.is_none())
    );
    assert_eq!(reports.last().unwrap().bytes, length);

    let stop = CancellationToken::new();
    let stop_signal = stop.clone();
    let stop_progress = OpenProgressSink::every_report(move |at| {
        if at.bytes > 0 {
            stop_signal.cancel();
        }
    });
    assert!(matches!(
        prepare_entry_preview_range(&snapshot, entry.id, &limits, &stop, &stop_progress),
        Err(ArchiveError::Cancelled)
    ));
    assert_eq!(std::fs::read(&path).unwrap(), original);
    replace(&path, &original);
    assert!(matches!(
        range.read(0, &ArchiveLimits::default(), &cancel),
        Err(ArchiveError::SourceChanged)
    ));
}

#[test]
fn a_nested_preview_range_keeps_its_spool_and_detects_parent_replacement() {
    let folder = Folder::new();
    let inner = zip(&[("deep.txt", b"deep")]);
    let outer = zip(&[("inner.zip", &inner)]);
    let path = folder.write("outer.zip", &outer);
    let budget = budget();
    let parent = open(&path, &budget, None).unwrap();
    let child = nested(&parent, 0, &budget, None).unwrap();
    let spool = child
        .origin
        .as_ref()
        .unwrap()
        .source
        .host_window()
        .unwrap()
        .unwrap()
        .path;
    assert_ne!(spool, path);
    let limits = ArchiveLimits::default();
    let cancel = CancellationToken::new();
    let range = crate::archive::open_entry_preview_range(&child, 0, &limits, &cancel)
        .unwrap()
        .unwrap();

    drop(child);
    drop(parent);
    assert!(spool.is_file(), "the range still owns the private copy");
    assert_eq!(range.read(0, &limits, &cancel).unwrap().bytes, b"deep");
    replace(&path, &outer);
    assert!(matches!(
        range.read(0, &limits, &cancel),
        Err(ArchiveError::SourceChanged)
    ));

    drop(range);
    assert!(!spool.exists(), "ending the range freed the private copy");
    assert_eq!(budget.usage().temp_bytes, 0);
}

#[test]
fn changing_the_enclosing_file_invalidates_nested_snapshots() {
    let folder = Folder::new();
    let inner = zip(&[("deep.txt", b"deep")]);
    let outer = zip(&[("inner.zip", &inner)]);
    let path = folder.write("outer.zip", &outer);
    let budget = budget();
    let parent = open(&path, &budget, None).unwrap();
    let child = nested(&parent, 0, &budget, None).unwrap();
    let grandchild_source = child.location.clone();
    child.check_backing().unwrap();
    replace(
        &path,
        &zip(&[("inner.zip", &zip(&[("deep.txt", b"DEEP")]))]),
    );
    assert_eq!(child.check_backing(), Err(ArchiveError::SourceChanged));
    assert_eq!(
        read_entry(&child, 0).unwrap_err(),
        ArchiveError::SourceChanged
    );
    // Asking whether an entry can be read uses only retained metadata, so
    // an interface can ask while drawing; the operations that read find
    // the change when they start.
    child
        .check_entry(crate::archive::EntryAccess::Extract, 0)
        .unwrap();
    child
        .check_entry(crate::archive::EntryAccess::Preview, 0)
        .unwrap();
    assert_eq!(
        crate::archive::preview_entry(
            &child,
            0,
            &ArchiveLimits::default(),
            &CancellationToken::new()
        )
        .unwrap_err(),
        ArchiveError::SourceChanged
    );
    assert_eq!(
        begin_stream(&child, &StreamLimits::default(), &CancellationToken::new())
            .err()
            .unwrap(),
        ArchiveError::SourceChanged
    );
    // A test reads every entry too, so it finds the change before it
    // reports the copy intact (#54).
    assert_eq!(
        crate::archive::test_archive(
            &child,
            &std::collections::BTreeSet::new(),
            crate::archive::IntegrityMode::Test,
            &StreamLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap_err(),
        ArchiveError::SourceChanged
    );
    assert_eq!(
        nested(&parent, 0, &budget, None).unwrap_err(),
        ArchiveError::SourceChanged
    );
    assert!(grandchild_source.is_some());
}

/// A parent read straight from its file with no private copy behind it,
/// such as a listing from Scan for Entries or the copy a save wrote, still
/// links its children to that file.
#[test]
fn a_child_of_a_parent_without_a_recorded_source_still_notices_changes() {
    let folder = Folder::new();
    let inner = zip(&[("deep.txt", b"deep")]);
    let path = folder.write("outer.zip", &zip(&[("inner.zip", &inner)]));
    let parent = crate::archive::scan_entries(
        &path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert!(parent.origin.is_none());
    let child = nested(&parent, 0, &budget(), None).unwrap();
    child.check_backing().unwrap();
    replace(
        &path,
        &zip(&[("inner.zip", &zip(&[("deep.txt", b"DEEP")]))]),
    );
    assert_eq!(child.check_backing(), Err(ArchiveError::SourceChanged));
    assert_eq!(
        read_entry(&child, 0).unwrap_err(),
        ArchiveError::SourceChanged
    );
}

#[test]
fn a_gzip_of_a_zip_is_decoded_sequentially_into_one_spool() {
    let folder = Folder::new();
    let inner = zip(&[("in.txt", b"inside the stream")]);
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(&inner).unwrap();
    let path = folder.write("inner.zip.gz", &encoder.finish().unwrap());
    let budget = budget();
    let parent = open(&path, &budget, None).unwrap();
    assert_eq!(parent.capabilities().format.id, "gzip");
    let child = nested(&parent, 0, &budget, None).unwrap();
    assert_eq!(read_entry(&child, 0).unwrap(), b"inside the stream");
    assert_eq!(
        child.nesting_path(" › "),
        format!("inner.zip.gz › {}", parent.entries[0].name.display)
    );
}

// Sidecars.

fn request<'a>(kind: SidecarKind, name: &str, chain: &'a [sidecar::FileKey]) -> SidecarRequest<'a> {
    SidecarRequest {
        kind,
        reference: SidecarReference::Stored(name.into()),
        chain,
        expect: None,
    }
}

#[test]
fn sidecars_resolve_plain_names_beside_the_selected_file_only() {
    let folder = Folder::new();
    let first = folder.write("set.part1.rar", b"first");
    folder.write("set.part2.rar", b"second");
    let resolver = SidecarResolver::new(SidecarPolicy::siblings_of(&first));
    let budget = budget();
    let volume = SidecarKind::Volume { index: 1 };
    let resolved = resolver
        .resolve(&request(volume, "set.part2.rar", &[]), &budget)
        .unwrap();
    assert_eq!(resolved.path, folder.0.join("set.part2.rar"));
    assert_eq!(resolved.source().len(), 6);
    let derived = SidecarRequest {
        kind: volume,
        reference: SidecarReference::Derived("set.part2.rar".into()),
        chain: &[],
        expect: Some(resolved.seal.clone()),
    };
    assert_eq!(
        resolver.resolve(&derived, &budget).unwrap().key,
        resolved.key
    );

    match resolver.resolve(&request(volume, "set.part3.rar", &[]), &budget) {
        Err(ArchiveError::MissingSidecar {
            kind,
            reference,
            searched,
            native,
        }) => {
            assert_eq!(kind, "volume 2");
            assert_eq!(reference, "set.part3.rar");
            assert_eq!(*native, "set.part3.rar");
            assert_eq!(searched, [folder.0.to_string_lossy().into_owned()]);
        }
        other => panic!("{other:?}"),
    }
    // Nothing resolves without a root.
    let none = SidecarResolver::new(SidecarPolicy::none());
    assert!(matches!(
        none.resolve(&request(volume, "set.part2.rar", &[]), &budget),
        Err(ArchiveError::MissingSidecar { .. })
    ));
}

#[test]
fn sidecar_traversal_absolute_and_device_names_are_refused_before_opening() {
    let folder = Folder::new();
    let first = folder.write("set.rar", b"first");
    fs::create_dir(folder.0.join("sub")).unwrap();
    folder.write("sub/inner.r00", b"inner");
    let resolver = SidecarResolver::new(SidecarPolicy::siblings_of(&first));
    let budget = budget();
    for name in [
        "../set.r00",
        "..",
        ".",
        "sub/inner.r00",
        "sub\\inner.r00",
        "/etc/passwd",
        "\\\\server\\share\\x.r00",
        "C:\\set.r00",
        "c:set.r00",
        "set.r00:stream",
        "CON",
        "nul.r00",
        "COM1.rar",
        "LPT9",
        "con .r00",
        "set.r00.",
        "a\0b",
        "a\nb",
        "",
        "a?b",
    ] {
        match resolver.resolve(
            &request(SidecarKind::Volume { index: 1 }, name, &[]),
            &budget,
        ) {
            Err(ArchiveError::SidecarDenied { selectable, .. }) => {
                assert!(!selectable, "{name:?}");
            }
            other => panic!("{name:?}: {other:?}"),
        }
        assert!(validate_sidecar_name(name).is_err(), "{name:?}");
    }
    assert!(validate_sidecar_name("set.r00").is_ok());
    assert!(validate_sidecar_name("CONFIG.rar").is_ok());
    assert!(validate_sidecar_name("COM10.rar").is_ok());
}

#[cfg(unix)]
#[test]
fn sidecar_links_are_not_followed_and_need_an_explicit_choice() {
    let folder = Folder::new();
    let outside = Folder::new();
    let secret = outside.write("secret.bin", b"secret");
    let first = folder.write("set.part1.rar", b"first");
    std::os::unix::fs::symlink(&secret, folder.0.join("set.part2.rar")).unwrap();
    let mut policy = SidecarPolicy::siblings_of(&first);
    let resolver = SidecarResolver::new(policy.clone());
    let budget = budget();
    let volume = SidecarKind::Volume { index: 1 };
    match resolver.resolve(&request(volume, "set.part2.rar", &[]), &budget) {
        Err(ArchiveError::SidecarDenied {
            selectable, reason, ..
        }) => {
            assert!(selectable);
            assert!(reason.contains("link"), "{reason}");
        }
        other => panic!("{other:?}"),
    }
    // The user chose that file for that reference: it is followed.
    policy.approve(
        &SidecarReference::Stored("set.part2.rar".into()),
        folder.0.join("set.part2.rar"),
    );
    let resolver = SidecarResolver::new(policy);
    let resolved = resolver
        .resolve(&request(volume, "set.part2.rar", &[]), &budget)
        .unwrap();
    assert_eq!(resolved.source().len(), 6);
    // A root that is a link to a folder is opened once, as chosen; a
    // folder link inside it is still refused, as a name with a folder.
    assert!(matches!(
        resolver.resolve(&request(volume, "set.part3.rar", &[]), &budget),
        Err(ArchiveError::MissingSidecar { .. })
    ));
}

/// A file the user chose for a name is used as chosen, before a file
/// beside the archive under that name, and opening it again opens the
/// chosen file even after a file with the name appears beside the archive
/// (#84 review).
#[test]
fn a_file_chosen_for_its_name_wins_over_one_beside_the_archive() {
    let folder = Folder::new();
    let elsewhere = Folder::new();
    let first = folder.write("set.part1.rar", b"first");
    let chosen_path = elsewhere.write("right.bin", b"right file");
    let mut policy = SidecarPolicy::siblings_of(&first);
    policy.approve(
        &SidecarReference::Derived("set.part2.rar".into()),
        chosen_path.clone(),
    );
    let resolver = SidecarResolver::new(policy);
    let budget = budget();
    let volume = SidecarKind::Volume { index: 1 };
    let chosen = resolver
        .resolve(&request(volume, "set.part2.rar", &[]), &budget)
        .unwrap();
    assert_eq!(chosen.path, chosen_path);
    assert_eq!(chosen.found, SidecarFound::Chosen);
    folder.write("set.part2.rar", b"a wrong file beside");
    let again = resolver
        .resolve(&request(volume, "set.part2.rar", &[]), &budget)
        .unwrap();
    assert_eq!(again.path, chosen_path);
    let mut expect = request(volume, "set.part2.rar", &[]);
    expect.expect = Some(chosen.seal.clone());
    let reopened = resolver
        .reopen(&expect, &chosen.path, chosen.found, &budget)
        .unwrap();
    assert_eq!(reopened.path, chosen_path);
    assert_eq!(reopened.source().len(), 10);
}

/// A file found beside the archive is opened again by the path it was
/// found at, never resolved anew: a choice made since for its name, or a
/// file put in another root, does not take its place, and a replaced file
/// is a changed source (#84 review).
#[test]
fn a_file_found_beside_the_archive_is_opened_again_where_it_was() {
    let folder = Folder::new();
    let first = folder.write("set.part1.rar", b"first");
    folder.write("set.part2.rar", b"second");
    let resolver = SidecarResolver::new(SidecarPolicy::siblings_of(&first));
    let budget = budget();
    let volume = SidecarKind::Volume { index: 1 };
    let found = resolver
        .resolve(&request(volume, "set.part2.rar", &[]), &budget)
        .unwrap();
    assert_eq!(found.found, SidecarFound::Root(0));
    let mut expect = request(volume, "set.part2.rar", &[]);
    expect.expect = Some(found.seal.clone());
    let reopened = resolver
        .reopen(&expect, &found.path, found.found, &budget)
        .unwrap();
    assert_eq!(reopened.path, found.path);
    assert_eq!(reopened.key, found.key);
    fs::remove_file(&found.path).unwrap();
    folder.write("set.part2.rar", b"other!");
    assert!(matches!(
        resolver.reopen(&expect, &found.path, found.found, &budget),
        Err(ArchiveError::SourceChanged)
    ));
}

#[test]
fn backing_files_cycles_and_replaced_sidecars_are_refused() {
    let folder = Folder::new();
    let child = folder.write("child.vhd", b"child");
    folder.write("base.vhd", b"base");
    let budget = budget();
    let mut policy = SidecarPolicy::siblings_of(&child);
    let resolver = SidecarResolver::new(policy.clone());
    // A backing file is opened only once chosen.
    match resolver.resolve(&request(SidecarKind::BackingFile, "base.vhd", &[]), &budget) {
        Err(ArchiveError::SidecarDenied { selectable, .. }) => assert!(selectable),
        other => panic!("{other:?}"),
    }
    policy.backing_files_in_roots = true;
    let resolver = SidecarResolver::new(policy.clone());
    let base = resolver
        .resolve(&request(SidecarKind::BackingFile, "base.vhd", &[]), &budget)
        .unwrap();

    // A file that refers back to one already in the chain is a cycle.
    let child_key = sidecar::FileKey::of(&fs::File::open(&child).unwrap()).unwrap();
    let chain = [child_key, base.key];
    match resolver.resolve(
        &request(SidecarKind::BackingFile, "child.vhd", &chain),
        &budget,
    ) {
        Err(ArchiveError::SidecarDenied {
            selectable, reason, ..
        }) => {
            assert!(!selectable);
            assert!(reason.contains("cycle"), "{reason}");
        }
        other => panic!("{other:?}"),
    }
    // Even when the user chose it.
    policy.approve(&SidecarReference::Stored("child.vhd".into()), child.clone());
    let resolver = SidecarResolver::new(policy);
    assert!(matches!(
        resolver.resolve(
            &request(SidecarKind::BackingFile, "child.vhd", &chain),
            &budget
        ),
        Err(ArchiveError::SidecarDenied { .. })
    ));

    // A sidecar replaced since it was first resolved no longer matches.
    let expected = base.seal.clone();
    drop(base);
    replace(&folder.0.join("base.vhd"), b"other base");
    let again = SidecarRequest {
        expect: Some(expected),
        ..request(SidecarKind::BackingFile, "base.vhd", &[])
    };
    assert_eq!(
        resolver.resolve(&again, &budget).unwrap_err(),
        ArchiveError::SourceChanged
    );
}

#[test]
fn open_sidecar_handles_are_bounded() {
    let folder = Folder::new();
    let first = folder.write("v.rar", b"0");
    folder.write("v.r00", b"1");
    folder.write("v.r01", b"2");
    let mut policy = SidecarPolicy::siblings_of(&first);
    policy.max_open_handles = 1;
    let resolver = SidecarResolver::new(policy);
    let budget = budget();
    let held = resolver
        .resolve(
            &request(SidecarKind::Volume { index: 1 }, "v.r00", &[]),
            &budget,
        )
        .unwrap();
    assert_eq!(budget.open_file_handles(), 1);
    assert!(matches!(
        resolver.resolve(
            &request(SidecarKind::Volume { index: 2 }, "v.r01", &[]),
            &budget
        ),
        Err(ArchiveError::LimitExceeded(_))
    ));
    drop(held);
    assert_eq!(budget.open_file_handles(), 0);
    resolver
        .resolve(
            &request(SidecarKind::Volume { index: 2 }, "v.r01", &[]),
            &budget,
        )
        .unwrap();

    // The bound belongs to the traversal, and a handle reopened from a
    // resolved file takes a place too: another resolver under the same
    // budget gets no fresh allowance.
    let mut policy = SidecarPolicy::siblings_of(&first);
    policy.max_open_handles = 2;
    let second = SidecarResolver::new(policy);
    let held = second
        .resolve(
            &request(SidecarKind::Volume { index: 1 }, "v.r00", &[]),
            &budget,
        )
        .unwrap();
    let window = held.source().host_window().unwrap().unwrap();
    assert_eq!(budget.open_file_handles(), 2);
    for resolving in [&resolver, &second] {
        assert!(matches!(
            resolving.resolve(
                &request(SidecarKind::Volume { index: 2 }, "v.r01", &[]),
                &budget
            ),
            Err(ArchiveError::LimitExceeded(_))
        ));
    }
    assert!(matches!(
        held.source().host_window().unwrap(),
        Err(ArchiveError::LimitExceeded(_))
    ));
    drop(window);
    assert_eq!(budget.open_file_handles(), 1);
    drop(held);
    assert_eq!(budget.open_file_handles(), 0);
}

/// A sidecar rewritten in place with its old length and modification time
/// no longer matches the seal it was resolved with.
#[test]
fn a_sidecar_seal_covers_the_change_time() {
    let folder = Folder::new();
    let first = folder.write("set.part1.rar", b"first");
    let second = folder.write("set.part2.rar", b"second");
    let resolver = SidecarResolver::new(SidecarPolicy::siblings_of(&first));
    let budget = budget();
    let volume = SidecarKind::Volume { index: 1 };
    let resolved = resolver
        .resolve(&request(volume, "set.part2.rar", &[]), &budget)
        .unwrap();
    let seal = resolved.seal.clone();
    drop(resolved);
    let modified = fs::metadata(&second).unwrap().modified().unwrap();
    std::thread::sleep(Duration::from_millis(20));
    let file = fs::OpenOptions::new().write(true).open(&second).unwrap();
    (&file).write_all(b"SECOND").unwrap();
    file.set_modified(modified).unwrap();
    drop(file);
    let again = SidecarRequest {
        expect: Some(seal),
        ..request(volume, "set.part2.rar", &[])
    };
    assert_eq!(
        resolver.resolve(&again, &budget).unwrap_err(),
        ArchiveError::SourceChanged
    );
}

/// A FIFO, chosen or found, is refused at once instead of waiting for a
/// writer; a second name for a file elsewhere needs the user's choice.
#[cfg(unix)]
#[test]
fn sidecar_fifos_are_refused_without_blocking_and_hard_links_need_a_choice() {
    let folder = Folder::new();
    let outside = Folder::new();
    let first = folder.write("set.part1.rar", b"first");
    let fifo = folder.0.join("set.part2.rar");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );
    let secret = outside.write("secret.bin", b"secret");
    fs::hard_link(&secret, folder.0.join("set.part3.rar")).unwrap();
    let budget = budget();
    let started = Instant::now();
    let mut policy = SidecarPolicy::siblings_of(&first);
    let resolver = SidecarResolver::new(policy.clone());
    assert!(matches!(
        resolver.resolve(
            &request(SidecarKind::Volume { index: 1 }, "set.part2.rar", &[]),
            &budget
        ),
        Err(ArchiveError::SidecarDenied {
            selectable: false,
            ..
        })
    ));
    match resolver.resolve(
        &request(SidecarKind::Volume { index: 2 }, "set.part3.rar", &[]),
        &budget,
    ) {
        Err(ArchiveError::SidecarDenied {
            selectable, reason, ..
        }) => {
            assert!(selectable);
            assert!(reason.contains("2 names"), "{reason}");
        }
        other => panic!("{other:?}"),
    }
    policy.approve(&SidecarReference::Stored("set.part2.rar".into()), fifo);
    policy.approve(
        &SidecarReference::Stored("set.part3.rar".into()),
        folder.0.join("set.part3.rar"),
    );
    let resolver = SidecarResolver::new(policy);
    assert!(matches!(
        resolver.resolve(
            &request(SidecarKind::Volume { index: 1 }, "set.part2.rar", &[]),
            &budget
        ),
        Err(ArchiveError::SidecarDenied { .. })
    ));
    assert!(started.elapsed() < Duration::from_secs(5));
    // The user chose the linked file: it is followed.
    let chosen = resolver
        .resolve(
            &request(SidecarKind::Volume { index: 2 }, "set.part3.rar", &[]),
            &budget,
        )
        .unwrap();
    assert_eq!(chosen.source().len(), 6);
}

/// A file found beside an archive that is later named by a link, even to
/// the same unchanged file, or replaced by a FIFO is changed: checking it
/// neither follows the link nor waits for a writer. A FIFO selected as an
/// archive is refused at once too.
#[cfg(unix)]
#[test]
fn a_resolved_file_named_by_a_link_or_a_fifo_later_is_changed_without_blocking() {
    let folder = Folder::new();
    let root = folder.0.join("a");
    fs::create_dir(&root).unwrap();
    let first = root.join("set.part1.rar");
    fs::write(&first, b"first").unwrap();
    fs::write(root.join("set.part2.rar"), b"second").unwrap();
    let resolver = SidecarResolver::new(SidecarPolicy::siblings_of(&first));
    let budget = budget();
    let resolved = resolver
        .resolve(
            &request(SidecarKind::Volume { index: 1 }, "set.part2.rar", &[]),
            &budget,
        )
        .unwrap();
    let source = resolved.source();
    source.check_unchanged().unwrap();
    // Moving the folder leaves the file as it was; the old path now holds
    // a link to it.
    fs::rename(&root, folder.0.join("b")).unwrap();
    fs::create_dir(&root).unwrap();
    std::os::unix::fs::symlink(folder.0.join("b/set.part2.rar"), root.join("set.part2.rar"))
        .unwrap();
    assert_eq!(source.check_unchanged(), Err(ArchiveError::SourceChanged));
    assert!(matches!(
        source.host_window(),
        Some(Err(ArchiveError::SourceChanged))
    ));

    fs::remove_file(root.join("set.part2.rar")).unwrap();
    let fifo = root.join("set.part2.rar");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );
    let started = Instant::now();
    assert_eq!(source.check_unchanged(), Err(ArchiveError::SourceChanged));
    assert!(HostFile::open_selected(&fifo).is_err());
    assert!(started.elapsed() < Duration::from_secs(5));
}

/// A folder the resolver may not read is a refusal the user can resolve by
/// choosing the file, not a missing file.
#[cfg(unix)]
#[test]
fn an_unreadable_root_is_reported_as_a_refusal() {
    use std::os::unix::fs::PermissionsExt as _;
    if rustix::process::geteuid().is_root() {
        return;
    }
    let folder = Folder::new();
    let locked = folder.0.join("locked");
    fs::create_dir(&locked).unwrap();
    fs::write(locked.join("set.part2.rar"), b"second").unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    let resolver = SidecarResolver::new(SidecarPolicy::siblings_of(&locked.join("set.part1.rar")));
    let result = resolver.resolve(
        &request(SidecarKind::Volume { index: 1 }, "set.part2.rar", &[]),
        &budget(),
    );
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
    match result {
        Err(ArchiveError::SidecarDenied {
            selectable, reason, ..
        }) => {
            assert!(selectable);
            // macOS refuses to open the folder itself. Linux opens a handle
            // to it without read permission and refuses the file inside.
            assert!(
                reason.contains("may not read the folder")
                    || reason.contains("could not be opened: Permission denied"),
                "{reason}"
            );
        }
        other => panic!("{other:?}"),
    }
}

/// How many times a resolver opened `folder`, a folder of the calling
/// test's own, however it was spelled.
#[cfg(unix)]
fn root_opens(folder: &Path) -> usize {
    let folder = fs::canonicalize(folder).unwrap();
    sidecar::OPENED_ROOTS
        .lock()
        .unwrap()
        .iter()
        .filter(|root| fs::canonicalize(root).is_ok_and(|root| root == folder))
        .count()
}

/// A TAR of one regular file.
#[cfg(any(unix, all(windows, not(arcforge_variant = "unpacker-free"))))]
fn tar_of(name: &str, data: &[u8]) -> Vec<u8> {
    let mut header = [0u8; 512];
    header[..name.len()].copy_from_slice(name.as_bytes());
    header[100..108].copy_from_slice(b"0000644\0");
    header[108..116].copy_from_slice(b"0000000\0");
    header[116..124].copy_from_slice(b"0000000\0");
    header[124..136].copy_from_slice(format!("{:011o}\0", data.len()).as_bytes());
    header[136..148].copy_from_slice(b"00000000000\0");
    header[156] = b'0';
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");
    header[148..156].copy_from_slice(b"        ");
    let sum: u32 = header.iter().map(|&byte| u32::from(byte)).sum();
    header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    let mut tar = header.to_vec();
    tar.extend_from_slice(data);
    tar.resize(tar.len().next_multiple_of(512) + 1024, 0);
    tar
}

/// An archive that needs no file beside it opens without its folder being
/// opened. On macOS, reading a folder such as Downloads makes the system
/// ask the user for access, which opening one file the user chose must not
/// do (#685). Windows opens the folder at once: it asks nothing.
#[cfg(unix)]
#[test]
fn an_archive_that_needs_nothing_beside_it_leaves_its_folder_unopened() {
    let folder = Folder::new();
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(&tar_of("notes.txt", b"hello")).unwrap();
    let tar_gz = folder.write("notes.tar.gz", &encoder.finish().unwrap());
    let zip = folder.write("notes.zip", &zip(&[("notes.txt", b"hello")]));
    let mut paths = vec![tar_gz, zip];
    if cfg!(not(arcforge_variant = "unpacker-free")) {
        paths.push(folder.write("notes.tar", &tar_of("notes.txt", b"hello")));
        // This number can be that of a volume. Only macOS asks the user.
        if cfg!(target_os = "macos") {
            paths.push(folder.write("notes-2.tar", &tar_of("notes.txt", b"hello")));
        }
    }
    for path in &paths {
        open_plainly(path, &CancellationToken::new()).unwrap();
    }
    // The last volume of a TAR can be only zeros, but so can any other file.
    let zeros = folder.write("disk-2.img", &[0; 4096]);
    assert!(open_plainly(&zeros, &CancellationToken::new()).is_err());
    assert_eq!(root_opens(&folder.0), 0);
}

/// A resolver opens its folder the first time it looks there, and only
/// once.
#[cfg(unix)]
#[test]
fn a_resolver_opens_its_folder_when_it_first_looks_there() {
    let folder = Folder::new();
    let first = folder.write("set.part1.rar", b"first");
    folder.write("set.part2.rar", b"second");
    let resolver = SidecarResolver::new(SidecarPolicy::siblings_of(&first));
    assert_eq!(root_opens(&folder.0), 0);
    let budget = budget();
    let volume = request(SidecarKind::Volume { index: 1 }, "set.part2.rar", &[]);
    resolver.resolve(&volume, &budget).unwrap();
    assert_eq!(root_opens(&folder.0), 1);
    resolver.resolve(&volume, &budget).unwrap();
    assert!(resolver.names(&budget).unwrap().len() >= 2);
    assert_eq!(root_opens(&folder.0), 1);
}

/// The folder a resolver was made for is the one it reads: a folder that
/// takes its path before the resolver first looks there is not followed.
#[cfg(unix)]
#[test]
fn a_folder_replaced_before_the_resolver_looks_there_is_not_followed() {
    let folder = Folder::new();
    let set = folder.0.join("set");
    fs::create_dir(&set).unwrap();
    let first = set.join("set.part1.rar");
    fs::write(&first, b"first").unwrap();
    fs::write(set.join("set.part2.rar"), b"second").unwrap();
    let resolver = SidecarResolver::new(SidecarPolicy::siblings_of(&first));
    fs::rename(&set, folder.0.join("moved")).unwrap();
    fs::create_dir(&set).unwrap();
    fs::write(set.join("set.part2.rar"), b"planted").unwrap();
    let result = resolver.resolve(
        &request(SidecarKind::Volume { index: 1 }, "set.part2.rar", &[]),
        &budget(),
    );
    assert!(
        matches!(result, Err(ArchiveError::SourceChanged)),
        "{result:?}"
    );
}

/// Listing a replaced folder fails as reading from it does, so a caller
/// does not take the planted folder's names, or none, for the set's.
#[cfg(unix)]
#[test]
fn a_folder_replaced_before_the_resolver_lists_it_is_not_listed() {
    let folder = Folder::new();
    let set = folder.0.join("set");
    fs::create_dir(&set).unwrap();
    let first = set.join("set.part1.rar");
    fs::write(&first, b"first").unwrap();
    let resolver = SidecarResolver::new(SidecarPolicy::siblings_of(&first));
    fs::rename(&set, folder.0.join("moved")).unwrap();
    fs::create_dir(&set).unwrap();
    fs::write(set.join("set.part2.rar"), b"planted").unwrap();
    let result = resolver.names(&budget());
    assert!(
        matches!(result, Err(ArchiveError::SourceChanged)),
        "{result:?}"
    );
}

// Measurement.

/// Tells a measurement's child process which fixture to open. The parent
/// builds the fixture, so the child's peak memory is that of the opens.
const MEASURED_FIXTURE: &str = "ARCFORGE_MEASURED_FIXTURE";

/// The resident set's high-water mark, where /proc reports it.
fn peak_resident_bytes() -> Option<u64> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|line| line.starts_with("VmHWM:"))?;
    let kib: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kib * 1024)
}

fn resident_bytes() -> Option<u64> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|line| line.starts_with("VmRSS:"))?;
    let kib: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kib * 1024)
}

/// Write a ZIP of one stored entry, `payload.bin`, of `payload` bytes of
/// `a`, a mebibyte at a time.
fn write_stored_zip(out: &mut impl std::io::Write, payload: usize) {
    let chunk = vec![0x61_u8; 1 << 20];
    let crc = {
        let mut hasher = crc32fast::Hasher::new();
        for _ in 0..payload / chunk.len() {
            hasher.update(&chunk);
        }
        hasher.finalize()
    };
    let name = b"payload.bin";
    let mut header = b"PK\x03\x04".to_vec();
    for word in [20_u16, 0x800, 0, 0, 0x21] {
        header.extend_from_slice(&word.to_le_bytes());
    }
    for word in [crc, payload as u32, payload as u32] {
        header.extend_from_slice(&word.to_le_bytes());
    }
    header.extend_from_slice(&(name.len() as u16).to_le_bytes());
    header.extend_from_slice(&0_u16.to_le_bytes());
    header.extend_from_slice(name);
    out.write_all(&header).unwrap();
    for _ in 0..payload / chunk.len() {
        out.write_all(&chunk).unwrap();
    }
    let mut central = b"PK\x01\x02".to_vec();
    for word in [0x0314_u16, 20, 0x800, 0, 0, 0x21] {
        central.extend_from_slice(&word.to_le_bytes());
    }
    for word in [crc, payload as u32, payload as u32] {
        central.extend_from_slice(&word.to_le_bytes());
    }
    for word in [name.len() as u16, 0, 0, 0, 0] {
        central.extend_from_slice(&word.to_le_bytes());
    }
    central.extend_from_slice(&(0o100644_u32 << 16).to_le_bytes());
    central.extend_from_slice(&0_u32.to_le_bytes());
    central.extend_from_slice(name);
    let directory = (header.len() + payload) as u32;
    out.write_all(&central).unwrap();
    let mut end = b"PK\x05\x06\0\0\0\0\x01\0\x01\0".to_vec();
    end.extend_from_slice(&(central.len() as u32).to_le_bytes());
    end.extend_from_slice(&directory.to_le_bytes());
    end.extend_from_slice(&0_u16.to_le_bytes());
    out.write_all(&end).unwrap();
    out.flush().unwrap();
}

/// `length` bytes of words from a vocabulary of 1,024, as in a log or a
/// text file: RAR packs them to about a third and decodes them at the pace
/// of real text, not of a run of zeros.
fn write_text(out: &mut impl std::io::Write, length: usize) {
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let words: Vec<Vec<u8>> = (0..1024)
        .map(|_| {
            let letters = 3 + next() % 7;
            let mut word: Vec<u8> = (0..letters).map(|_| b'a' + (next() % 26) as u8).collect();
            word.push(if next() % 9 == 0 { b'\n' } else { b' ' });
            word
        })
        .collect();
    let mut buffer = Vec::with_capacity(1 << 20);
    let mut written = 0;
    while written < length {
        buffer.clear();
        while buffer.len() < (1 << 20) - 16 {
            buffer.extend_from_slice(&words[(next() % 1024) as usize]);
        }
        let take = buffer.len().min(length - written);
        out.write_all(&buffer[..take]).unwrap();
        written += take;
    }
    out.flush().unwrap();
}

/// When a measurement cancels its second open.
#[derive(Clone, Copy)]
enum CancelWhile {
    /// Copying the entry: a quarter of the full open's time in.
    Copying,
    /// Decoding the members before the entry: halfway to the time the full
    /// open's copy got its first byte.
    Skipping,
}

/// Build a fixture with `build` and measure, in a child process of this
/// test binary, a nested open of its entry `wanted`, which holds a ZIP of
/// one `payload`-byte entry. The child reports its own peak resident set
/// from /proc on Linux; on macOS `/usr/bin/time -l` reports it.
fn measure_in_child(
    test: &str,
    wanted: &str,
    payload: u64,
    during: CancelWhile,
    build: impl FnOnce(&Folder) -> PathBuf,
) {
    if let Some(path) = std::env::var_os(MEASURED_FIXTURE) {
        measure_nested_open(Path::new(&path), wanted, payload, during);
        return;
    }
    let folder = Folder::new();
    let path = build(&folder);
    println!(
        "measure: {} is {} bytes",
        path.file_name().unwrap().to_string_lossy(),
        fs::metadata(&path).unwrap().len()
    );
    let binary = std::env::current_exe().unwrap();
    let mut command = if cfg!(target_os = "macos") {
        let mut command = std::process::Command::new("/usr/bin/time");
        command.arg("-l").arg(binary);
        command
    } else {
        std::process::Command::new(binary)
    };
    let (_, module) = module_path!().split_once("::").unwrap();
    let output = command
        .arg(format!("{module}::{test}"))
        .args(["--exact", "--ignored", "--nocapture", "--test-threads=1"])
        .env(MEASURED_FIXTURE, &path)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stdout}\n{stderr}");
    // The child's first line follows the harness's name of the test.
    for line in stdout
        .lines()
        .filter_map(|line| line.find("measure:").map(|at| &line[at..]))
    {
        println!("{line}");
    }
    if let Some(peak) = stderr
        .lines()
        .find(|line| line.ends_with("maximum resident set size"))
        .and_then(|line| line.split_whitespace().next())
    {
        println!("measure: child process peak resident {peak} bytes");
    }
}

/// A nested open of `id` that notes in `first_copy` when its copy writes
/// its first byte.
fn nested_noting_copy(
    parent: &ArchiveSnapshot,
    id: EntryId,
    budget: &TraversalBudget,
    first_copy: &Arc<std::sync::Mutex<Option<Instant>>>,
) -> Result<ArchiveSnapshot, ArchiveError> {
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::default();
    let mut request = OpenRequest::new(&policy, &limits, budget);
    let noted = Arc::clone(first_copy);
    request.progress = OpenProgressSink::new(move |progress| {
        if progress.phase == OpenPhase::Copying && progress.bytes > 0 {
            noted.lock().unwrap().get_or_insert_with(Instant::now);
        }
    });
    builtin_registry().open_nested(parent, id, &request)
}

/// The full nested open of `wanted`, then the same open canceled `during`
/// one of its phases.
fn measure_nested_open(path: &Path, wanted: &str, payload: u64, during: CancelWhile) {
    let resident_before = resident_bytes();
    let budget = budget();
    let parent = open(path, &budget, None).unwrap();
    let id = entry(&parent, wanted);
    let first_copy = Arc::new(std::sync::Mutex::new(None));
    let started = Instant::now();
    let child = nested_noting_copy(&parent, id, &budget, &first_copy).unwrap();
    let full = started.elapsed();
    let before_copy = first_copy.lock().unwrap().unwrap().duration_since(started);
    assert_eq!(child.entries.len(), 1);
    assert_eq!(child.entries[0].size, payload);
    let usage = budget.usage();
    drop(child);
    drop(parent);

    let cancel = CancellationToken::new();
    let cancelled_budget = TraversalBudget::new(TraversalLimits::default(), &cancel);
    let parent = open(path, &cancelled_budget, None).unwrap();
    let after = match during {
        CancelWhile::Copying => full / 4,
        CancelWhile::Skipping => before_copy / 2,
    };
    let first_copy = Arc::new(std::sync::Mutex::new(None));
    let canceller = {
        let cancel = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(after);
            let at = Instant::now();
            cancel.cancel();
            at
        })
    };
    let outcome = nested_noting_copy(&parent, id, &cancelled_budget, &first_copy);
    let returned = Instant::now();
    let cancelled_at = canceller.join().unwrap();
    assert_eq!(
        outcome.err(),
        Some(ArchiveError::Cancelled),
        "the nested open finished before it was canceled"
    );
    let copying = first_copy
        .lock()
        .unwrap()
        .is_some_and(|first| first < cancelled_at);
    assert_eq!(copying, matches!(during, CancelWhile::Copying));
    let latency = returned.duration_since(cancelled_at);
    let cancelled_usage = cancelled_budget.usage();
    assert_eq!(cancelled_usage.temp_bytes, 0);

    println!(
        "measure: full nested open {:.3} s, the copy's first byte {:.3} s in, decoded {} bytes, read {} bytes",
        full.as_secs_f64(),
        before_copy.as_secs_f64(),
        usage.decoded_bytes,
        usage.read_bytes
    );
    println!(
        "measure: peak temporary disk {} bytes, peak budgeted memory {} bytes",
        usage.peak_temp_bytes, usage.peak_memory_bytes
    );
    println!(
        "measure: canceled {:.3} s in, while {}, latency {:.3} ms, temporary disk after {} bytes",
        after.as_secs_f64(),
        if copying {
            "copying"
        } else {
            "decoding the members before the entry"
        },
        latency.as_secs_f64() * 1000.0,
        cancelled_usage.temp_bytes
    );
    if let (Some(before), Some(peak)) = (resident_before, peak_resident_bytes()) {
        println!("measure: resident before {before} bytes, process peak {peak} bytes");
    }
    assert!(latency < Duration::from_secs(1), "{latency:?}");
}

/// Cancellation latency, peak temporary disk and memory for a nested open
/// of a 512 MiB ZIP inside a gzip stream, which can only be decoded in
/// order. Run alone, in release: `cargo test --release -p arcforge-core --lib
/// measure_sequential_nested_open -- --ignored --nocapture --test-threads=1`.
#[test]
#[ignore = "measurement; writes 512 MiB to the temporary folder"]
fn measure_sequential_nested_open() {
    const PAYLOAD: usize = 512 << 20;
    measure_in_child(
        "measure_sequential_nested_open",
        "big.zip",
        PAYLOAD as u64,
        CancelWhile::Copying,
        |folder| {
            let path = folder.0.join("big.zip.gz");
            let file = fs::File::create(&path).unwrap();
            let mut encoder = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
            write_stored_zip(&mut encoder, PAYLOAD);
            encoder.finish().unwrap();
            path
        },
    );
}

/// The same for a 128 MiB ZIP in a solid RAR after 256 MiB of text, which
/// the open decodes, and discards, before the ZIP. The cancel comes while
/// it decodes the text. Run alone, in release: `cargo test --release
/// -p arcforge-core --lib measure_solid_rar_nested_open -- --ignored
/// --nocapture --test-threads=1`.
#[test]
#[ignore = "measurement; writes 384 MiB to the temporary folder"]
fn measure_solid_rar_nested_open() {
    const PREFIX: usize = 256 << 20;
    const PAYLOAD: usize = 128 << 20;
    measure_in_child(
        "measure_solid_rar_nested_open",
        "big.zip",
        PAYLOAD as u64,
        CancelWhile::Skipping,
        |folder| {
            use crate::archive::{
                CreateFormat, CreateOptions, InputLimits, create_archive, plan_new_archive_inputs,
            };
            let prefix = folder.0.join("a.txt");
            write_text(
                &mut std::io::BufWriter::new(fs::File::create(&prefix).unwrap()),
                PREFIX,
            );
            let inner = folder.0.join("big.zip");
            write_stored_zip(
                &mut std::io::BufWriter::new(fs::File::create(&inner).unwrap()),
                PAYLOAD,
            );
            let inputs = plan_new_archive_inputs(
                &[prefix.clone(), inner.clone()],
                &InputLimits::from(&StreamLimits::user_started()),
                &CancellationToken::new(),
            )
            .unwrap();
            let destination = folder.0.join("solid.rar");
            let started = Instant::now();
            create_archive(
                &inputs,
                &destination,
                &CreateOptions {
                    format: CreateFormat::Rar(crate::archive::rar::RarWriteOptions {
                        version: crate::archive::rar::RarVersion::Rar5,
                        level: 1,
                        solid: true,
                        volume_size: None,
                        recovery_record: None,
                        recovery_volumes: None,
                    }),
                    ..CreateOptions::default()
                },
                &StreamLimits::user_started(),
                &CancellationToken::new(),
                &mut |_| {},
            )
            .unwrap();
            println!(
                "measure: the fixture took {:.1} s to write",
                started.elapsed().as_secs_f64()
            );
            fs::remove_file(prefix).unwrap();
            fs::remove_file(inner).unwrap();
            destination
        },
    );
}

// Measurement of nested chains (#331).

/// The manifest `scripts/measure_nested_archives.py` writes: the fixtures
/// and, for each, the entries to open one inside the other.
const NESTED_MANIFEST: &str = "ARCFORGE_NESTED_MANIFEST";

/// What one opening of a chain took and used.
#[derive(Clone, Copy, Debug)]
struct ChainRun {
    elapsed: Duration,
    /// What opening the selected file alone read.
    outer_read: u64,
    usage: BudgetUsage,
    entries: usize,
}

/// Open `chain` as `afc --inner` does with no script limits: the
/// selected file, then each entry through `open_nested`, under one
/// unlimited budget, keeping only the last snapshot.
fn open_chain(path: &Path, chain: &[&str]) -> ChainRun {
    let budget = budget();
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::user_started();
    let request = OpenRequest::new(&policy, &limits, &budget);
    let started = Instant::now();
    let mut snapshot = builtin_registry().open_request(path, &request).unwrap();
    let outer_read = budget.usage().read_bytes;
    for name in chain {
        let id = entry(&snapshot, name);
        snapshot = builtin_registry()
            .open_nested(&snapshot, id, &request)
            .unwrap();
    }
    ChainRun {
        elapsed: started.elapsed(),
        outer_read,
        usage: budget.usage(),
        entries: snapshot.entries.len(),
    }
}

/// A prototype for #331, not the shipped path: open `chain` through
/// windows of the selected file, with no private copy, when every step is
/// a stored, unencrypted entry of a ZIP; `None` otherwise. With `check`,
/// each window is read once first and its CRC-32 compared with the
/// entry's.
fn open_chain_directly(path: &Path, chain: &[&str], check: bool) -> Option<ChainRun> {
    let registry = builtin_registry();
    let budget = budget();
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::user_started();
    let request = OpenRequest::new(&policy, &limits, &budget);
    let started = Instant::now();
    let mut source: Arc<dyn ReadSource> = Arc::new(HostFile::open_selected(path).unwrap());
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    let mut snapshot =
        nested::open_detected(registry, Arc::clone(&source), &name, path, None, &request).unwrap();
    let outer_read = budget.usage().read_bytes;
    for name in chain {
        let record = snapshot.entry(entry(&snapshot, name)).unwrap();
        if !matches!(snapshot.capabilities().format.id.as_str(), "zip" | "zip64")
            || record.compression_method != 0
            || record.encrypted
        {
            return None;
        }
        // The data follows the local header's 30 bytes, name and extra
        // field; offsets count from the start of the window.
        let header =
            (record.raw_local_name_hex.len() + record.raw_local_extra_hex.len()) as u64 / 2;
        let start = record.local_header_offset + 30 + header;
        let window: Arc<dyn ReadSource> =
            Arc::new(SourceSlice::new(Arc::clone(&source), start, record.compressed_size).unwrap());
        if check {
            let mut cursor = SourceCursor::new(Arc::clone(&window), &budget);
            let mut hasher = crc32fast::Hasher::new();
            let mut buffer = vec![0; READ_CHUNK];
            loop {
                let read = std::io::Read::read(&mut cursor, &mut buffer).unwrap();
                if read == 0 {
                    break;
                }
                hasher.update(&buffer[..read]);
            }
            assert_eq!(hasher.finalize(), record.crc32, "{name}");
        }
        snapshot = nested::open_detected(registry, Arc::clone(&window), name, path, None, &request)
            .unwrap();
        source = window;
    }
    Some(ChainRun {
        elapsed: started.elapsed(),
        outer_read,
        usage: budget.usage(),
        entries: snapshot.entries.len(),
    })
}

/// `runs` timed openings after one untimed one, as JSON: the median,
/// fastest and slowest time and the counters, which every run must
/// repeat.
fn chain_runs(runs: usize, open: impl Fn() -> Option<ChainRun>) -> serde_json::Value {
    if open().is_none() {
        return serde_json::Value::Null;
    }
    let mut measured: Vec<ChainRun> = (0..runs).filter_map(|_| open()).collect();
    let first = measured[0];
    for run in &measured {
        assert_eq!(
            (
                run.usage.read_bytes,
                run.usage.decoded_bytes,
                run.usage.peak_temp_bytes
            ),
            (
                first.usage.read_bytes,
                first.usage.decoded_bytes,
                first.usage.peak_temp_bytes
            )
        );
    }
    measured.sort_by_key(|run| run.elapsed);
    serde_json::json!({
        "seconds_median": measured[measured.len() / 2].elapsed.as_secs_f64(),
        "seconds_min": measured[0].elapsed.as_secs_f64(),
        "seconds_max": measured[measured.len() - 1].elapsed.as_secs_f64(),
        "outer_read_bytes": first.outer_read,
        "read_bytes": first.usage.read_bytes,
        "decoded_bytes": first.usage.decoded_bytes,
        "peak_temp_bytes": first.usage.peak_temp_bytes,
        "peak_memory_bytes": first.usage.peak_memory_bytes,
        "entries": first.entries,
    })
}

/// What opening each chain of the #331 fixtures reads, decodes and holds
/// on disk, through `open_nested` as `afc --inner` does, and, for
/// a chain of stored ZIP entries, through windows of the selected file
/// with and without a CRC-32 pass. `scripts/measure_nested_archives.py
/// --core` writes the fixtures and runs it in release:
/// `ARCFORGE_NESTED_MANIFEST=… cargo test --release -p arcforge-core --lib
/// measure_nested_chains -- --ignored --nocapture --test-threads=1`.
#[test]
#[ignore = "measurement; needs the fixtures of scripts/measure_nested_archives.py"]
fn measure_nested_chains() {
    let Some(manifest) = std::env::var_os(NESTED_MANIFEST) else {
        println!(
            "measure: skipped; scripts/measure_nested_archives.py --core sets {NESTED_MANIFEST}"
        );
        return;
    };
    let manifest: serde_json::Value = serde_json::from_slice(&fs::read(manifest).unwrap()).unwrap();
    let runs = manifest["runs"].as_u64().unwrap_or(3).max(1) as usize;
    for case in manifest["cases"].as_array().unwrap() {
        let path = PathBuf::from(case["file"].as_str().unwrap());
        let chain: Vec<&str> = case["chain"]
            .as_array()
            .unwrap()
            .iter()
            .map(|name| name.as_str().unwrap())
            .collect();
        let result = serde_json::json!({
            "name": case["name"],
            "nested": chain_runs(runs, || Some(open_chain(&path, &chain))),
            "direct": chain_runs(runs, || open_chain_directly(&path, &chain, false)),
            "direct_checked": chain_runs(runs, || open_chain_directly(&path, &chain, true)),
        });
        println!("measure-json: {result}");
    }
}

// A solid RAR whose wanted entry follows a large member (#53, review
// finding 1).

/// A solid RAR 5 of `a.bin`, `prefix` zero bytes, then `b.zip`, a ZIP of
/// one file, written by ArcForge's own RAR writer.
fn solid_rar(folder: &Folder, prefix: usize) -> PathBuf {
    use crate::archive::{
        CreateFormat, CreateOptions, InputLimits, create_archive, plan_new_archive_inputs,
    };
    let big = folder.write("a.bin", &vec![0; prefix]);
    let inner = folder.write("b.zip", &zip(&[("deep.txt", b"deep data\n")]));
    let inputs = plan_new_archive_inputs(
        &[big, inner],
        &InputLimits::from(&StreamLimits::default()),
        &CancellationToken::new(),
    )
    .unwrap();
    let destination = folder.0.join("solid.rar");
    create_archive(
        &inputs,
        &destination,
        &CreateOptions {
            format: CreateFormat::Rar(crate::archive::rar::RarWriteOptions {
                version: crate::archive::rar::RarVersion::Rar5,
                level: 1,
                solid: true,
                volume_size: None,
                recovery_record: None,
                recovery_volumes: None,
            }),
            ..CreateOptions::default()
        },
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    destination
}

const SOLID_PREFIX: usize = 32 << 20;

#[test]
fn decoding_the_members_before_an_entry_reports_progress_and_can_be_canceled() {
    let folder = Folder::new();
    let path = solid_rar(&folder, SOLID_PREFIX);
    let cancel = CancellationToken::new();
    let parent = open_archive(
        &path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &cancel,
    )
    .unwrap();
    let wanted = parent
        .entries
        .iter()
        .find(|entry| entry.name.display == "b.zip")
        .unwrap()
        .id;

    // Before any byte of b.zip arrives, the stream reports the bytes of the
    // members it decodes to reach it, as they are decoded, and a
    // cancellation then stops it. The second round starts waiting for b.zip
    // only once the producer has decoded some of those members, as on a
    // loaded machine, where the report was once never made.
    for ahead in [false, true] {
        let _ahead = ahead.then(crate::archive::rar::stream_test_hooks::producer_ahead);
        let cancel = CancellationToken::new();
        let mut stream = begin_stream(&parent, &StreamLimits::user_started(), &cancel).unwrap();
        let mut seen = 0;
        let mut sink = Vec::new();
        let started = Instant::now();
        let result = stream.copy_entry(wanted, &mut sink, &mut |progress| {
            if progress.bytes_discarded > 0 && progress.entry_bytes_written == 0 {
                seen = progress.bytes_discarded;
                cancel.cancel();
            }
        });
        assert!(
            matches!(result, Err(ArchiveError::Cancelled)),
            "ahead {ahead}: {result:?}"
        );
        assert!(
            seen > 0 && seen <= SOLID_PREFIX as u64,
            "ahead {ahead}: {seen}"
        );
        assert!(sink.is_empty(), "ahead {ahead}");
        let discarded = stream.totals().bytes_discarded;
        assert!(
            discarded >= seen && discarded <= SOLID_PREFIX as u64,
            "ahead {ahead}: {discarded}"
        );
        drop(stream);
        eprintln!(
            "solid prefix canceled after {:?} (ahead {ahead})",
            started.elapsed()
        );
    }

    // Without a cancellation the entry opens, and the members decoded to
    // reach it count as decoded bytes of the traversal.
    let cancel = CancellationToken::new();
    let budget = TraversalBudget::new(TraversalLimits::default(), &cancel);
    let child = nested(&parent, wanted, &budget, None).unwrap();
    assert_eq!(child.entries.len(), 1);
    assert!(
        budget.usage().decoded_bytes >= SOLID_PREFIX as u64,
        "{:?}",
        budget.usage()
    );
}

/// Opening an entry of a solid RAR as an archive, as `--inner` does,
/// reports the members decoded before it apart from the entry's bytes, and
/// before them (#564).
#[test]
fn opening_an_entry_of_a_solid_rar_reports_the_members_decoded_before_it() {
    let prefix = 4 << 20;
    let folder = Folder::new();
    let path = solid_rar(&folder, prefix);
    let budget = budget();
    let parent = open(&path, &budget, None).unwrap();
    let wanted = entry(&parent, "b.zip");
    let size = parent.entries[wanted as usize].size;
    let samples: Arc<std::sync::Mutex<Vec<OpenProgress>>> = Arc::default();
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::default();
    let mut request = OpenRequest::new(&policy, &limits, &budget);
    request.progress = {
        let samples = Arc::clone(&samples);
        OpenProgressSink::every_report(move |sample| samples.lock().unwrap().push(sample))
    };
    let child = builtin_registry()
        .open_nested(&parent, wanted, &request)
        .unwrap();
    assert_eq!(child.entries.len(), 1);
    let samples = samples.lock().unwrap();
    let copying: Vec<OpenProgress> = samples
        .iter()
        .copied()
        .filter(|sample| sample.phase == OpenPhase::Copying)
        .collect();
    assert_decoded_before_the_entry(&copying, prefix as u64, size);
}

/// What a copy of an entry after `prefix` decoded bytes of a solid block
/// reports: the decoded bytes, while nothing of the entry is written yet,
/// then the entry's `size` bytes with the whole prefix decoded.
fn assert_decoded_before_the_entry(copying: &[OpenProgress], prefix: u64, size: u64) {
    let first_written = copying
        .iter()
        .position(|sample| sample.bytes > 0)
        .unwrap_or_else(|| panic!("the copy wrote nothing: {copying:?}"));
    let before = &copying[..first_written];
    assert!(
        before
            .iter()
            .any(|sample| sample.decoded_bytes > 0 && sample.decoded_bytes <= prefix),
        "{copying:?}"
    );
    assert!(
        before
            .windows(2)
            .all(|pair| pair[0].decoded_bytes <= pair[1].decoded_bytes),
        "{before:?}"
    );
    assert!(
        copying
            .iter()
            .all(|sample| sample.total_bytes == Some(size) && sample.total_decoded_bytes.is_none()),
        "{copying:?}"
    );
    let last = copying.last().unwrap();
    assert_eq!((last.bytes, last.decoded_bytes), (size, prefix), "{last:?}");
}

/// A real ZIP reader with one simulated blocked positional read. The gate
/// does not inspect the cancellation token, just as a pending file-system
/// request may not see it.
#[derive(Debug)]
struct BlockedPreviewSource {
    file: HostFile,
    written: Arc<AtomicU64>,
    entered: std::sync::mpsc::SyncSender<u64>,
    release: std::sync::Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

impl ReadSource for BlockedPreviewSource {
    fn len(&self) -> u64 {
        self.file.len()
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        let written = self.written.load(Ordering::Acquire);
        if written > 0
            && let Some(release) = self.release.lock().unwrap().take()
        {
            self.entered
                .send(written)
                .map_err(|error| ArchiveError::Io(error.to_string()))?;
            release
                .recv_timeout(Duration::from_secs(10))
                .map_err(|error| ArchiveError::Io(error.to_string()))?;
        }
        self.file.read_at(offset, buffer)
    }

    fn identity(&self) -> &SourceIdentity {
        self.file.identity()
    }

    fn check_unchanged(&self) -> Result<(), ArchiveError> {
        self.file.check_unchanged()
    }
}

#[test]
#[ignore = "isolated #545 measurement of the process's in-flight preview spool"]
fn canceled_zip_preview_releases_its_partial_copy_after_a_blocked_read_returns() {
    use crate::archive::{PreviewRangeIntegrity, prepare_entry_preview_range};
    use std::sync::{Mutex, mpsc};

    let folder = Folder::new();
    crate::archive::temporary::use_process_root(folder.0.join("sessions"));
    let path = folder.0.join("Blocked read.zip");
    let mut payload = vec![0; 1024 * 1024];
    // Keep the compressed data larger than a single provider read.
    let mut sequence = 1_u32;
    for word in payload.as_chunks_mut::<4>().0 {
        sequence = sequence.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *word = sequence.to_le_bytes();
    }
    let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
    zip.start_file(
        "Preview.txt",
        zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .compression_level(Some(1)),
    )
    .unwrap();
    zip.write_all(&payload).unwrap();
    zip.finish().unwrap();
    let source_bytes = fs::read(&path).unwrap();
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::user_started();
    let cancel = CancellationToken::new();
    let mut snapshot = open_archive(&path, &policy, &limits, &cancel).unwrap();
    let wanted = entry(&snapshot, "Preview.txt");
    assert!(
        super::super::open_entry_preview_range(&snapshot, wanted, &limits, &cancel)
            .unwrap()
            .is_none()
    );

    let written = Arc::new(AtomicU64::new(0));
    let (entered, observed_read) = mpsc::sync_channel(1);
    let (release_read, release) = mpsc::channel();
    let source = Arc::new(BlockedPreviewSource {
        file: HostFile::open_selected(&path).unwrap(),
        written: Arc::clone(&written),
        entered,
        release: Mutex::new(Some(release)),
    });
    // Substitute the normal provider session with the same ZIP parser and
    // extractor reading the instrumented file via its positional adapter.
    let opened = crate::archive::provider::ZipProvider
        .open_set(
            ProviderSource::new(path.clone(), fs::File::open(&path).unwrap()),
            source,
            &ReadMeter::default(),
            &policy,
            &limits,
            &cancel,
            None,
            &OpenProgressSink::default(),
        )
        .unwrap();
    assert_eq!(opened.metadata_revision, snapshot.metadata_revision);
    snapshot.session = opened.session;
    assert!(live::lock().is_empty(), "run this measurement in isolation");

    let progress = OpenProgressSink::every_report(move |sample| {
        written.store(sample.bytes, Ordering::Release);
    });
    let (returned, result) = mpsc::channel();
    let preparing = {
        let snapshot = snapshot.clone();
        let cancel = cancel.clone();
        std::thread::spawn(move || {
            let outcome = prepare_entry_preview_range(
                &snapshot,
                wanted,
                &StreamLimits::user_started(),
                &cancel,
                &progress,
            );
            let _ = returned.send((Instant::now(), outcome));
        })
    };
    let written = observed_read.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!((1..payload.len() as u64).contains(&written));
    let copy = live::lock()[0].0.clone();
    assert_eq!(fs::metadata(&copy).unwrap().len(), written);

    let canceled = Instant::now();
    cancel.cancel();
    assert!(matches!(
        result.recv_timeout(Duration::from_millis(200)),
        Err(mpsc::RecvTimeoutError::Timeout)
    ));
    assert_eq!(fs::metadata(&copy).unwrap().len(), written);
    let released = Instant::now();
    release_read.send(()).unwrap();
    let (ended, outcome) = result.recv_timeout(Duration::from_secs(5)).unwrap();
    preparing.join().unwrap();
    assert!(
        matches!(outcome, Err(ArchiveError::Cancelled)),
        "{outcome:?}"
    );
    assert!(!copy.parent().unwrap().exists());
    assert!(live::lock().is_empty());

    let retry = prepare_entry_preview_range(
        &snapshot,
        wanted,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &OpenProgressSink::default(),
    )
    .unwrap();
    assert_eq!(retry.integrity(), PreviewRangeIntegrity::Verified);
    let window = retry.read(0, &limits, &CancellationToken::new()).unwrap();
    assert_eq!(window.bytes.as_slice(), &payload[..window.bytes.len()]);
    let retry_copy = live::lock()[0].0.clone();
    drop(retry);
    assert!(!retry_copy.parent().unwrap().exists());
    assert!(live::lock().is_empty());
    assert_eq!(fs::read(path).unwrap(), source_bytes);
    println!(
        "{}",
        serde_json::json!({
            "bytes_written_when_blocked": written,
            "canceled_until_read_release_us": released.duration_since(canceled).as_micros(),
            "read_release_until_canceled_us": ended.duration_since(released).as_micros(),
            "private_copy_removed": true,
            "retry_crc_verified": true,
        })
    );
}

/// Cancel while the RAR producer is blocked in a call that does not look
/// at Cancel, as in a read of a share that stopped answering, returns at
/// once: the producer is left to end by itself. It ends when the block is
/// released, and then lets the archive go (#564).
#[test]
fn a_canceled_rar_read_returns_while_its_producer_is_blocked() {
    use crate::archive::rar::stream_test_hooks::stall_producer;
    use std::sync::mpsc;
    let folder = Folder::new();
    let path = solid_rar(&folder, 1 << 20);
    let parent = open_archive(
        &path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let wanted = entry(&parent, "b.zip");
    let stall = stall_producer(&path);
    let cancel = CancellationToken::new();
    let (returned, after_return) = mpsc::channel::<()>();
    // Cancel once the producer is blocked. A producer joined on drop would
    // hold the read until the block ends: release it after ten seconds so
    // that the test then fails rather than hangs.
    let canceler = {
        let stall = Arc::clone(&stall);
        let cancel = cancel.clone();
        std::thread::spawn(move || {
            assert!(stall.wait_stalled(Duration::from_secs(60)), "no stall");
            let canceled = Instant::now();
            cancel.cancel();
            if after_return.recv_timeout(Duration::from_secs(10)).is_err() {
                stall.release();
            }
            canceled
        })
    };
    let mut stream = begin_stream(&parent, &StreamLimits::user_started(), &cancel).unwrap();
    stream
        .preflight_entries(&mut std::iter::once(wanted))
        .unwrap();
    let result = stream.copy_entry(wanted, &mut Vec::new(), &mut |_| {});
    drop(stream);
    let back = Instant::now();
    let _ = returned.send(());
    let canceled = canceler.join().unwrap();
    assert!(matches!(result, Err(ArchiveError::Cancelled)), "{result:?}");
    // A producer joined on drop would hold the read for the ten seconds
    // before the release; a loaded runner can take more than 100 ms to
    // schedule the threads.
    let waited = back.duration_since(canceled);
    eprintln!("canceled RAR read returned after {waited:?}");
    assert!(waited < Duration::from_secs(2), "{waited:?}");
    let producer = stall.take_thread().expect("the producer was left running");
    assert!(!producer.is_finished(), "the producer ended while blocked");
    // The blocked producer still holds its handle of the archive, after
    // the document let go of its own.
    drop(parent);
    #[cfg(target_os = "linux")]
    assert!(open_handles(&path) > 0);
    stall.release();
    let (ended, end) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = ended.send(producer.join());
    });
    end.recv_timeout(Duration::from_secs(30))
        .expect("the producer did not end after its block")
        .expect("the producer panicked");
    #[cfg(target_os = "linux")]
    assert_eq!(open_handles(&path), 0, "the producer kept the archive open");
}

/// How many of this process's open files are `path`, from the list Linux
/// keeps in /proc.
#[cfg(target_os = "linux")]
fn open_handles(path: &Path) -> usize {
    let path = fs::canonicalize(path).unwrap();
    fs::read_dir("/proc/self/fd")
        .unwrap()
        .filter_map(|link| fs::read_link(link.ok()?.path()).ok())
        .filter(|target| *target == path)
        .count()
}

/// Run `work` on a thread and fail if it has not returned within ten
/// seconds, as an open that waits on a FIFO for a writer never does.
#[cfg(unix)]
fn within_seconds<T: Send + 'static>(what: &str, work: impl FnOnce() -> T + Send + 'static) -> T {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(work());
    });
    receiver
        .recv_timeout(Duration::from_secs(10))
        .unwrap_or_else(|_| panic!("{what} waited on the FIFO"))
}

/// A FIFO chosen as the archive, or as a file to split, is refused at
/// once: opening it, saying why it failed, splitting it and checking a
/// stamp do not wait for a writer (#84).
#[cfg(unix)]
#[test]
fn a_fifo_chosen_as_the_archive_is_never_waited_on() {
    let folder = Folder::new();
    let fifo = folder.0.join("archive.zip");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );
    let path = fifo.clone();
    let opened = within_seconds("opening", move || {
        open_archive(
            &path,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
    });
    let error = opened.unwrap_err();
    let path = fifo.clone();
    let diagnosis = within_seconds("the diagnosis", move || {
        crate::archive::diagnose_open(&path, &error)
    });
    assert!(!diagnosis.technical.is_empty());
    let path = fifo.clone();
    let base = folder.0.join("parts");
    let split = within_seconds("splitting", move || {
        crate::archive::split_file(
            &path,
            &base,
            1024,
            &CancellationToken::new(),
            &crate::archive::WorkProgressSink::default(),
        )
    });
    assert!(split.is_err());
    let path = fifo.clone();
    let stamp = within_seconds("the stamp", move || {
        crate::archive::stamp::SourceStamp::of_path(&path)
    });
    assert!(stamp.is_err());
    let path = fifo.clone();
    let identity = within_seconds("the identity", move || super::identity_at(&path));
    // Opened without waiting; never the identity of an opened archive.
    assert!(identity.is_ok());
    assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 1);
}

/// A file of a layout ArcForge does not read is refused with its reason
/// inside another archive too: one volume of a RAR set, which opens only
/// from its own files in a folder, a RAR recovery volume and the first
/// file of a split ZIP. None of them opens as an archive of its own (#84).
#[test]
fn a_volume_a_recovery_volume_or_a_split_zip_file_inside_an_archive_is_refused() {
    let mut builder = rars::Builder::new(rars::ArchiveVersion::Rar50).volume_size(Some(4096));
    // Bytes that do not compress, so the file spans the volumes.
    let mut state = 0x9e37_79b9_u32;
    let noise: Vec<u8> = (0..20_000)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as u8
        })
        .collect();
    builder
        .add_bytes(b"spans.bin".to_vec(), noise, None, None)
        .unwrap();
    let volumes = builder.build_volumes(None).unwrap();
    assert!(volumes.len() > 1);
    let mut recovery = b"Rar!\x1aRev".to_vec();
    recovery.resize(512, 0);
    let mut split = b"PK\x07\x08".to_vec();
    split.extend_from_slice(&zip(&[("notes.txt", b"calm water")])[..40]);
    let folder = Folder::new();
    let path = folder.write(
        "outer.zip",
        &zip(&[
            ("Holiday.part1.rar", &volumes[0]),
            ("Holiday.part1.rev", &recovery),
            ("Notes.z01", &split),
        ]),
    );
    let budget = budget();
    let parent = open(&path, &budget, None).unwrap();
    for (name, layout) in [
        ("Holiday.part1.rar", UnsupportedLayout::EnclosedRarVolume),
        ("Holiday.part1.rev", UnsupportedLayout::RarRecoveryVolume),
        ("Notes.z01", UnsupportedLayout::SplitZip),
    ] {
        let error = nested(&parent, entry(&parent, name), &budget, None).unwrap_err();
        assert!(
            matches!(error, ArchiveError::UnsupportedLayout(found) if found == layout),
            "{name}: {error:?}"
        );
        let failure = crate::archive::diagnose_open(Path::new(name), &error).failure;
        assert_eq!(
            failure,
            crate::archive::OpenFailure::UnsupportedLayout { layout }
        );
        assert_eq!(failure.exit_code(), 7);
    }
}

/// The window offers Open Archive by an entry's name and tries any other
/// file by its content (#54); a folder, an empty file and a missing entry
/// are not offered, with the reason.
#[test]
fn an_entry_is_offered_as_an_archive_by_name_and_tried_by_content_otherwise() {
    use crate::archive::nesting::{NestedOffer, nested_offer};
    let folder = Folder::new();
    let inner = zip(&[("deep.txt", b"deep")]);
    let outer = zip(&[
        ("docs/", b""),
        ("docs/inner.zip", &inner),
        ("Report.ZIP", &inner),
        ("data.tar.gz", b"\x1f\x8b not really"),
        ("notes.txt", b"notes"),
        ("empty.zip", b""),
    ]);
    let path = folder.write("outer.zip", &outer);
    let parent = open(&path, &budget(), None).unwrap();
    let offer = |name: &str| nested_offer(&parent, entry(&parent, name));
    assert_eq!(offer("docs/inner.zip"), NestedOffer::ByName);
    assert_eq!(offer("Report.ZIP"), NestedOffer::ByName);
    // The name only offers the command: the open reads the content.
    assert_eq!(offer("data.tar.gz"), NestedOffer::ByName);
    assert_eq!(offer("notes.txt"), NestedOffer::ByContent);
    assert!(offer("notes.txt").available());
    match offer("empty.zip") {
        NestedOffer::Unavailable(reason) => assert!(reason.contains("empty"), "{reason}"),
        other => panic!("{other:?}"),
    }
    match offer("docs/") {
        NestedOffer::Unavailable(reason) => assert!(reason.contains("not a file"), "{reason}"),
        other => panic!("{other:?}"),
    }
    assert!(!nested_offer(&parent, 99).available());
}

/// What a double-click asks about is decided by the bytes (#1057): an
/// archive under any name, a file with parts that nobody calls an archive,
/// or anything else.
#[test]
fn the_contents_of_a_file_say_whether_it_is_an_archive() {
    use crate::archive::nesting::FileContents;

    fn gzip(data: &[u8]) -> Vec<u8> {
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    let folder = Folder::new();
    let inner = zip(&[("manifest.json", b"{}")]);
    let mut picture = b"\xff\xd8\xff\xe0 a picture".to_vec();
    picture.extend_from_slice(&inner);
    let tar = tar_of("notes.txt", b"notes");
    for (name, bytes, expected) in [
        ("game.xapk", inner.clone(), FileContents::Archive),
        ("game", inner.clone(), FileContents::Archive),
        ("notes.txt", inner, FileContents::Archive),
        ("backup.dat", tar.clone(), FileContents::Archive),
        ("backup.bin", gzip(&tar), FileContents::Archive),
        // One compressed file is a file, not an archive of files.
        ("drawing.svgz", gzip(b"<svg/>"), FileContents::Parts),
        (
            "letter.doc",
            include_bytes!("../../../../../tests/fixtures/compound/storage-v3.cfb").to_vec(),
            FileContents::Parts,
        ),
        (
            "library.dll",
            include_bytes!("../../../../../tests/fixtures/object-views/library32.bin").to_vec(),
            FileContents::Parts,
        ),
        (
            "tool",
            include_bytes!("../../../../../tests/fixtures/object-views/linux.bin").to_vec(),
            FileContents::Parts,
        ),
        (
            "._photo.jpg",
            include_bytes!("../../../../../tests/fixtures/mac-files/appledouble.ad").to_vec(),
            FileContents::Parts,
        ),
        // The name does not make it one.
        ("game.apk", b"not an archive".to_vec(), FileContents::Other),
        ("inner.zip", b"PK, he wrote".to_vec(), FileContents::Other),
        ("photo.jpg", picture, FileContents::Other),
        ("empty.apk", Vec::new(), FileContents::Other),
    ] {
        let path = folder.write(name, &bytes);
        let detection = detect_file(&path, &budget()).unwrap();
        assert_eq!(FileContents::of(&detection), expected, "{name}");
    }
}

/// An entry that was already copied for another program opens as an archive
/// from that copy, not by decoding it again (#1057). A copy that is not the
/// entry's bytes any more is refused.
#[test]
fn a_nested_open_reads_the_copy_that_was_already_made() {
    use crate::archive::temporary::{CopyOrigin, process_session};

    let folder = Folder::new();
    let inner = zip(&[("deep.txt", b"deep"), ("deeper.txt", &[7; 4096])]);
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let deflated = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for name in ["game.xapk", "other.xapk"] {
        writer.start_file(name, deflated).unwrap();
        writer.write_all(&inner).unwrap();
    }
    let path = folder.write("outer.zip", &writer.finish().unwrap().into_inner());
    let parent = open(&path, &budget(), None).unwrap();
    let id = entry(&parent, "game.xapk");
    let session = process_session().unwrap();
    let copy = |id| {
        session
            .copy_entry(
                &parent,
                id,
                CopyOrigin::default(),
                &CancellationToken::new(),
                |_| Ok(()),
            )
            .unwrap()
            .0
    };
    let open_from = |copied: &crate::archive::temporary::TemporaryCopy| {
        let policy = FilenamePolicy::default();
        let limits = ArchiveLimits::default();
        let budget = budget();
        let mut request = OpenRequest::new(&policy, &limits, &budget);
        request.copied = Some(copied);
        builtin_registry().open_nested(&parent, id, &request)
    };

    let made = copy(id);
    let child = open_from(&made).unwrap();
    assert_eq!(
        read_entry(&child, entry(&child, "deep.txt")).unwrap(),
        b"deep"
    );
    // The archive has a copy of its own, so this one can go.
    made.remove().unwrap();
    assert_eq!(
        read_entry(&child, entry(&child, "deep.txt")).unwrap(),
        b"deep"
    );

    // The copy is what is read: other bytes of the same length are found.
    let changed = copy(id);
    let mut bytes = fs::read(changed.path()).unwrap();
    bytes[40] ^= 0xff;
    fs::write(changed.path(), &bytes).unwrap();
    let error = open_from(&changed).unwrap_err();
    assert!(error.to_string().contains("changed"), "{error}");
    changed.remove().unwrap();

    // The copy of another entry is not used.
    let other = copy(entry(&parent, "other.xapk"));
    fs::write(other.path(), b"something else").unwrap();
    assert_eq!(open_from(&other).unwrap().entries.len(), 2);
    other.remove().unwrap();
}

/// A file that its archive has in one piece is looked at where it is, and
/// the answer is the one that its copy gives (#1057). Nothing is written.
/// A file that has to be decoded has no such answer.
#[cfg(not(arcforge_variant = "unpacker-free"))]
#[test]
fn the_contents_of_a_stored_file_are_found_without_a_copy() {
    use crate::archive::EntryKind;
    use crate::archive::nesting::{FileContents, is_disk_part};

    let inner = zip(&[("manifest.json", b"{}")]);
    let mut deflated = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    deflated.start_file("game.xapk", options).unwrap();
    deflated.write_all(&inner).unwrap();
    let deflated = deflated.finish().unwrap().into_inner();
    let stored = zip(&[
        ("game.xapk", &inner),
        ("docs/notes.txt", b"notes"),
        ("damaged.iso", b"no image"),
    ]);
    let archives: [(&str, Vec<u8>, usize, bool); 7] = [
        ("stored.zip", stored, 3, false),
        ("deflated.zip", deflated, 0, false),
        ("plain.tar", tar_of("game.xapk", &inner), 1, false),
        (
            "disk.img",
            include_bytes!("../../../../../tests/fixtures/disk/gpt-512.img").to_vec(),
            2,
            true,
        ),
        (
            "disk.qcow2",
            filesystems::image(include_bytes!(
                "../../../../../tests/fixtures/disk/qcow2-v2.img.gz"
            )),
            1,
            true,
        ),
        (
            "disc.iso",
            filesystems::image(include_bytes!(
                "../../../../../tests/fixtures/disk/optical-plain.iso.gz"
            )),
            1,
            false,
        ),
        (
            "volume.img",
            filesystems::image(include_bytes!(
                "../../../../../tests/fixtures/disk/fat16.img.gz"
            )),
            1,
            false,
        ),
    ];
    let folder = Folder::new();
    let limits = ArchiveLimits::user_started();
    let no_copy = TraversalBudget::new(
        TraversalLimits {
            max_temp_bytes: 0,
            ..TraversalLimits::default()
        },
        &CancellationToken::new(),
    );
    for (name, bytes, expected, disk) in archives {
        let parent = open(&folder.write(name, &bytes), &budget(), None).unwrap();
        let mut found = 0;
        for record in &parent.entries {
            assert_eq!(is_disk_part(&parent, record.id), disk, "{name}");
            if record.is_directory || record.kind != EntryKind::File {
                continue;
            }
            let entry_name = &record.name.display;
            let detection = builtin_registry()
                .detect_entry(&parent, record.id, &no_copy, &limits)
                .unwrap_or_else(|error| panic!("{name}: {entry_name}: {error}"));
            let Some(detection) = detection else {
                continue;
            };
            found += 1;
            let copy = read_entry(&parent, record.id).unwrap();
            let copy = folder.write(entry_name.rsplit('/').next().unwrap(), &copy);
            let expected = detect_file(&copy, &budget()).unwrap();
            assert_eq!(detection.length, expected.length, "{name}: {entry_name}");
            assert_eq!(
                FileContents::of(&detection),
                FileContents::of(&expected),
                "{name}: {entry_name}"
            );
        }
        // The file systems have more files than the one that is asked for.
        assert!(
            found == expected || (expected == 1 && found > 1),
            "{name}: {found}"
        );
    }
    assert_eq!(no_copy.usage().temp_bytes, 0);
}

/// A look at a file in an archive that changed on disk says so.
#[test]
fn a_look_at_a_file_in_a_changed_archive_is_refused() {
    let folder = Folder::new();
    let bytes = zip(&[("game.xapk", &zip(&[("manifest.json", b"{}")]))]);
    let path = folder.write("outer.zip", &bytes);
    let parent = open(&path, &budget(), None).unwrap();
    replace(&path, &bytes);
    let result =
        builtin_registry().detect_entry(&parent, 0, &budget(), &ArchiveLimits::user_started());
    assert!(
        matches!(result, Err(ArchiveError::SourceChanged)),
        "{result:?}"
    );
}

/// One raw block of `data` in a Zstandard frame with a 512 MiB window and
/// no content size: its decoder needs the whole window.
fn zstd_with_large_window(data: &[u8]) -> Vec<u8> {
    let mut frame = vec![0x28, 0xb5, 0x2f, 0xfd, 0x00, 19 << 3];
    frame.extend_from_slice(&(1 | (data.len() as u32) << 3).to_le_bytes()[..3]);
    frame.extend_from_slice(data);
    frame
}

/// The parent's decoders copy the entry with the memory the request gives
/// the copy, and the child opens with its own: an amount agreed for the
/// parent does not cover the child's open, and the reverse (#54).
#[test]
fn a_nested_copy_and_the_child_s_open_take_their_own_memory() {
    use crate::archive::DecoderMemory;
    const SCARCE: DecoderMemory = DecoderMemory::Allowed(64 << 20);
    const AGREED: DecoderMemory = DecoderMemory::Allowed(1 << 30);
    let folder = Folder::new();
    let inner = zip(&[("deep.txt", b"deep")]);
    let policy = FilenamePolicy::default();
    let open_entry = |parent: &ArchiveSnapshot, copy: DecoderMemory, child: DecoderMemory| {
        let budget = budget();
        let mut limits = ArchiveLimits::user_started();
        limits.decoder_memory = child;
        let mut request = OpenRequest::new(&policy, &limits, &budget);
        request.copy_memory = Some(copy);
        builtin_registry().open_nested(parent, 0, &request)
    };
    let needs_memory = |result: Result<ArchiveSnapshot, ArchiveError>| match result {
        Err(ArchiveError::MemoryNeeded { needed, .. }) => needed > 512 << 20,
        Err(error) => panic!("{error:?}"),
        Ok(_) => false,
    };

    // A stored entry that needs nothing to copy, whose own open needs the
    // window.
    let stored = folder.write(
        "stored.zip",
        &zip(&[("notes.zst", &zstd_with_large_window(b"notes"))]),
    );
    let parent = open(&stored, &budget(), None).unwrap();
    assert!(needs_memory(open_entry(&parent, AGREED, SCARCE)));
    assert!(open_entry(&parent, SCARCE, AGREED).is_ok());

    // An entry whose copy needs the window, of a child that needs nothing.
    let compressed = folder.write("inner.zip.zst", &zstd_with_large_window(&inner));
    let budget = budget();
    let mut limits = ArchiveLimits::user_started();
    limits.decoder_memory = AGREED;
    let parent = builtin_registry()
        .open_request(&compressed, &OpenRequest::new(&policy, &limits, &budget))
        .unwrap();
    assert!(needs_memory(open_entry(&parent, SCARCE, AGREED)));
    let child = open_entry(&parent, AGREED, SCARCE).unwrap();
    assert_eq!(child.entries[0].name.display, "deep.txt");
}

/// Forward finds an entry again in a parent read with other metadata, as
/// after Reopen, by its ID and name, and for one of several entries with
/// that name, by its place among them and their number. A ZIP entry's ID
/// is its record's index, so an entry removed before two `inner.zip`
/// moves the second one into the first one's ID (#54).
#[test]
fn an_entry_of_several_with_its_name_is_found_again_only_in_its_place() {
    use crate::archive::nesting::NestedEntry;
    let folder = Folder::new();
    let first = zip(&[("first.txt", b"1")]);
    let second = zip(&[("second.txt", b"2")]);
    let opened = |name: &str, entries: &[(&str, &[u8])]| {
        open(&folder.write(name, &zip(entries)), &budget(), None).unwrap()
    };
    let entered = |parent: &ArchiveSnapshot, id: EntryId| {
        NestedEntry::new(parent, id, None).expect("the parent holds the entry")
    };
    let before = opened(
        "before.zip",
        &[
            ("a.txt", b"a"),
            ("b", b"b"),
            ("c", b"c"),
            ("inner.zip", &first),
            ("inner.zip", &second),
        ],
    );
    let entry = entered(&before, 3);
    assert_eq!(entry.name, "inner.zip");

    // An entry added after both: the same ID is still the first of two.
    let appended = opened(
        "appended.zip",
        &[
            ("a.txt", b"a"),
            ("b", b"b"),
            ("c", b"c"),
            ("inner.zip", &first),
            ("inner.zip", &second),
            ("d.txt", b"d"),
        ],
    );
    assert_ne!(appended.metadata_revision, before.metadata_revision);
    let found = entry.found_in(&appended).expect("the same entry");
    assert_eq!(found.entry_id, 3);
    assert_eq!(found.parent_revision, appended.metadata_revision);
    assert!(entry.same_entry(&found));

    // a.txt removed: ID 3 is now the second inner.zip.
    let shifted = opened(
        "shifted.zip",
        &[
            ("b", b"b"),
            ("c", b"c"),
            ("inner.zip", &first),
            ("inner.zip", &second),
        ],
    );
    assert_eq!(shifted.entry(3).unwrap().name.display, "inner.zip");
    assert_eq!(entry.found_in(&shifted), None);
    assert!(!entry.same_entry(&entered(&shifted, 3)));

    // The entry itself removed: the next one by its name takes its ID.
    let removed = opened(
        "removed.zip",
        &[
            ("a.txt", b"a"),
            ("b", b"b"),
            ("c", b"c"),
            ("inner.zip", &second),
        ],
    );
    assert_eq!(entry.found_in(&removed), None);
    assert!(!entry.same_entry(&entered(&removed, 3)));
}

/// A child that does not open is classified from its private copy as the
/// same bytes in a file are (#54): empty, not an archive, incomplete, or
/// an archive inside other content that needs a choice. A ZIP under another
/// name opens by its signature.
#[test]
fn a_child_that_does_not_open_is_diagnosed_from_its_copy_as_a_file_would_be() {
    use crate::archive::OpenFailure;
    let folder = Folder::new();
    let inner = zip(&[("deep.txt", b"deep")]);
    let mut picture = b"\x89PNG\r\n\x1a\n".to_vec();
    picture.resize(1024, 7);
    picture.extend_from_slice(&inner);
    let outer = zip(&[
        ("empty.zip", b""),
        ("fake.zip", b"plain words, not an archive at all"),
        ("cut.zip", &inner[..inner.len() / 2]),
        ("cover.png", &picture),
        ("zip-named.txt", &inner),
    ]);
    let path = folder.write("children.zip", &outer);
    let budget = budget();
    let parent = open(&path, &budget, None).unwrap();
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::default();
    let open_entry = |name: &str, open_as: Option<&str>| {
        let mut request = OpenRequest::new(&policy, &limits, &budget);
        request.open_as = open_as;
        builtin_registry().open_nested_diagnosed(&parent, entry(&parent, name), &request)
    };
    let failure = |name: &str| {
        let failed = open_entry(name, None).unwrap_err();
        failed
            .diagnosis
            .unwrap_or_else(|| panic!("{name}: no diagnosis for {:?}", failed.error))
            .failure
    };
    assert_eq!(failure("empty.zip"), OpenFailure::Empty);
    assert!(
        matches!(failure("fake.zip"), OpenFailure::NotArchive { .. }),
        "{:?}",
        failure("fake.zip")
    );
    assert_eq!(failure("cut.zip"), OpenFailure::Incomplete);
    match failure("cover.png") {
        OpenFailure::InterpretationRequired {
            interpretations, ..
        } => {
            assert_eq!(interpretations.len(), 1);
            assert_eq!(interpretations[0].id, "zip@1024");
        }
        other => panic!("{other:?}"),
    }
    let chosen = open_entry("cover.png", Some("zip@1024")).unwrap();
    assert_eq!(read_entry(&chosen, 0).unwrap(), b"deep");
    let renamed = open_entry("zip-named.txt", None).unwrap();
    assert_eq!(renamed.entries.len(), 1);
    // Every failed copy was removed: only the two children opened hold one.
    drop((chosen, renamed));
    assert_eq!(budget.usage().temp_bytes, 0);
}

fn open_edited_nested_copy(
    child: ArchiveSnapshot,
    edits: crate::archive::ArchiveEdits<'_>,
    destination: &Path,
    cancel: &CancellationToken,
) -> crate::archive::nesting::SavedNestedArchive {
    use crate::archive::{RewriteReviewDecision, WorkProgressSink};
    crate::archive::nesting::save_nested_archive_copy(
        Arc::new(child),
        edits,
        destination,
        &StreamLimits::user_started(),
        cancel,
        &|_| Ok(RewriteReviewDecision::Proceed),
        &WorkProgressSink::default(),
    )
    .unwrap()
}

#[test]
fn nested_save_stages_only_the_entry_that_was_opened_at_each_level() {
    use crate::archive::nesting::stage_nested_replacement;
    use crate::archive::{
        ArchiveEdits, Renames, StagedFiles, preview_entry_payload, save_archive_copy,
    };

    let folder = Folder::new();
    let first = zip(&[("first.txt", b"first")]);
    let second = zip(&[("second.txt", b"second")]);
    let middle_bytes = zip(&[("child.zip", &first), ("child.zip", &second)]);
    let original = zip(&[("middle.zip", &middle_bytes)]);
    let outer = folder.write("outer.zip", &original);
    let budget = budget();
    let parent = open(&outer, &budget, None).unwrap();
    let middle = nested(&parent, 0, &budget, None).unwrap();
    let child = nested(&middle, 1, &budget, None).unwrap();
    assert!(!child.capabilities().supports(ArchiveCapability::SaveCopy));
    let cancel = CancellationToken::new();
    let edits = ArchiveEdits {
        removed: &Default::default(),
        renamed: &Default::default(),
        utf8: &Default::default(),
        archive_comment: None,
        new_folders: &Default::default(),
        files: &StagedFiles::new(),
    };
    let edited_path = folder.0.join("edited-child.zip");
    let edited = open_edited_nested_copy(
        child,
        ArchiveEdits {
            renamed: &Renames::from([(0, "edited.txt".into())]),
            ..edits
        },
        &edited_path,
        &cancel,
    );
    assert_eq!(
        edited.saved().snapshot.entries[0].name.display,
        "edited.txt"
    );
    let edited_bytes = fs::read(&edited_path).unwrap();

    let files = stage_nested_replacement(&middle, &edited, edits, &cancel).unwrap();
    assert_eq!(files.replaced.keys().copied().collect::<Vec<_>>(), [1]);
    let middle_path = folder.0.join("edited-middle.zip");
    let middle = open_edited_nested_copy(
        middle,
        ArchiveEdits {
            files: &files,
            ..edits
        },
        &middle_path,
        &cancel,
    );

    let files = stage_nested_replacement(&parent, &middle, edits, &cancel).unwrap();
    assert_eq!(files.replaced.keys().copied().collect::<Vec<_>>(), [0]);
    assert_eq!(fs::read(&outer).unwrap(), original);
    let saved = save_archive_copy(
        &parent,
        ArchiveEdits {
            files: &files,
            ..edits
        },
        &folder.0.join("result.zip"),
        &StreamLimits::user_started(),
        &cancel,
    )
    .unwrap();
    let published_middle = nested(&saved.snapshot, 0, &budget, None).unwrap();
    for (id, expected) in [(0, first), (1, edited_bytes.clone())] {
        let payload = preview_entry_payload(
            &published_middle,
            id,
            &ArchiveLimits::user_started(),
            &cancel,
        )
        .unwrap();
        assert!(payload.crc32_verified);
        assert_eq!(*payload.bytes, expected);
    }
    assert_eq!(fs::read(outer).unwrap(), original);
    assert_eq!(fs::read(edited_path).unwrap(), edited_bytes);
}

#[test]
fn nested_save_rejects_parent_conflicts_and_leaves_the_saved_child() {
    use crate::archive::nesting::stage_nested_replacement;
    use crate::archive::{ArchiveEdits, Renames, StagedFiles, StagedInput};

    let folder = Folder::new();
    let inner = zip(&[("old.txt", b"old")]);
    let original = zip(&[("child.zip", &inner)]);
    let outer = folder.write("outer.zip", &original);
    let saved_path = folder.0.join("saved-child.zip");
    let budget = budget();
    let parent = open(&outer, &budget, None).unwrap();
    let same_bytes_other_parent =
        open(&folder.write("another.zip", &original), &budget, None).unwrap();
    let child = nested(&parent, 0, &budget, None).unwrap();
    let cancel = CancellationToken::new();
    let edits = ArchiveEdits {
        removed: &Default::default(),
        renamed: &Default::default(),
        utf8: &Default::default(),
        archive_comment: None,
        new_folders: &Default::default(),
        files: &StagedFiles::new(),
    };
    let saved = open_edited_nested_copy(
        child,
        ArchiveEdits {
            renamed: &Renames::from([(0, "new.txt".into())]),
            ..edits
        },
        &saved_path,
        &cancel,
    );
    let edited = fs::read(&saved_path).unwrap();
    let stopped = CancellationToken::new();
    stopped.cancel();
    assert!(matches!(
        stage_nested_replacement(&parent, &saved, edits, &stopped),
        Err(ArchiveError::Cancelled)
    ));
    assert!(matches!(
        stage_nested_replacement(&same_bytes_other_parent, &saved, edits, &cancel),
        Err(ArchiveError::SourceChanged)
    ));
    let removed = [0].into_iter().collect();
    let renamed = Renames::from([(0, "moved.zip".into())]);
    let mut files = StagedFiles::new();
    files
        .replaced
        .insert(0, StagedInput::new_for_test(saved_path.clone()));
    for conflicting in [
        ArchiveEdits {
            removed: &removed,
            ..edits
        },
        ArchiveEdits {
            renamed: &renamed,
            ..edits
        },
        ArchiveEdits {
            files: &files,
            ..edits
        },
    ] {
        assert!(matches!(
            stage_nested_replacement(&parent, &saved, conflicting, &cancel),
            Err(ArchiveError::Unsupported(_))
        ));
    }
    let staged = stage_nested_replacement(&parent, &saved, edits, &cancel).unwrap();
    let result_path = folder.0.join("result.zip");
    let contents = || {
        fs::read_dir(&folder.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect::<std::collections::BTreeSet<_>>()
    };
    let before = contents();
    let reached_review = std::cell::Cell::new(false);
    let at_review = CancellationToken::new();
    let result = crate::archive::save_archive_reviewed(
        &parent,
        ArchiveEdits {
            files: &staged,
            ..edits
        },
        crate::archive::SaveTarget::NewFile(&result_path),
        &StreamLimits::user_started(),
        &at_review,
        &|review| {
            assert!(review.file_metadata.stage_verified);
            assert!(!reached_review.replace(true));
            assert!(!result_path.try_exists().unwrap());
            assert_ne!(contents(), before);
            at_review.cancel();
            Ok(crate::archive::RewriteReviewDecision::Approved)
        },
    );
    assert!(reached_review.get());
    assert!(matches!(result, Err(ArchiveError::Cancelled)));
    assert_eq!(contents(), before);
    assert!(!result_path.try_exists().unwrap());
    assert_eq!(fs::read(&outer).unwrap(), original);
    assert_eq!(fs::read(&saved_path).unwrap(), edited);
    assert!(matches!(
        crate::archive::save_archive_copy(
            &same_bytes_other_parent,
            ArchiveEdits {
                files: &staged,
                ..edits
            },
            &result_path,
            &StreamLimits::user_started(),
            &cancel,
        ),
        Err(ArchiveError::SourceChanged)
    ));
    assert!(!result_path.exists());
    fs::rename(&outer, folder.0.join("previous.zip")).unwrap();
    fs::write(&outer, &original).unwrap();
    assert!(matches!(
        crate::archive::save_archive_copy(
            &parent,
            ArchiveEdits {
                files: &staged,
                ..edits
            },
            &result_path,
            &StreamLimits::user_started(),
            &cancel,
        ),
        Err(ArchiveError::SourceChanged)
    ));
    assert!(!result_path.exists());
    assert!(matches!(
        stage_nested_replacement(&parent, &saved, edits, &cancel),
        Err(ArchiveError::SourceChanged)
    ));
    assert_eq!(fs::read(outer).unwrap(), original);
    assert_eq!(fs::read(saved_path).unwrap(), edited);
}

#[test]
fn nested_save_refuses_child_bytes_changed_after_staging() {
    use crate::archive::nesting::stage_nested_replacement;
    use crate::archive::{ArchiveEdits, Renames, StagedFiles, save_archive_copy};

    let folder = Folder::new();
    let inner = zip(&[("old.txt", b"old")]);
    let original = zip(&[("child.zip", &inner)]);
    let outer = folder.write("outer.zip", &original);
    let saved_path = folder.0.join("saved-child.zip");
    let result_path = folder.0.join("result.zip");
    let budget = budget();
    let parent = open(&outer, &budget, None).unwrap();
    let child = nested(&parent, 0, &budget, None).unwrap();
    let cancel = CancellationToken::new();
    let edits = ArchiveEdits {
        removed: &Default::default(),
        renamed: &Default::default(),
        utf8: &Default::default(),
        archive_comment: None,
        new_folders: &Default::default(),
        files: &StagedFiles::new(),
    };
    let saved = open_edited_nested_copy(
        child,
        ArchiveEdits {
            renamed: &Renames::from([(0, "new.txt".into())]),
            ..edits
        },
        &saved_path,
        &cancel,
    );
    let mut files = stage_nested_replacement(&parent, &saved, edits, &cancel).unwrap();
    let mut changed = fs::read(&saved_path).unwrap();
    changed[0] ^= 0xff;
    let modified = fs::metadata(&saved_path).unwrap().modified().unwrap();
    fs::write(&saved_path, &changed).unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&saved_path)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    // Model a filesystem that reports the same change stamp for the two
    // writes. The replacement must still match the bytes that were staged.
    let (_, current_stamp) = crate::archive::inputs::InputStamp::read_path(&saved_path).unwrap();
    files.replaced.get_mut(&0).unwrap().stamp = current_stamp;
    let result = save_archive_copy(
        &parent,
        ArchiveEdits {
            files: &files,
            ..edits
        },
        &result_path,
        &StreamLimits::user_started(),
        &cancel,
    );
    let Err(error) = result else {
        panic!("the save accepted changed bytes for the staged child");
    };
    assert!(
        matches!(error, ArchiveError::InputUnavailable { .. }),
        "{error}"
    );
    assert!(!result_path.exists());
    assert_eq!(fs::read(outer).unwrap(), original);
    assert_eq!(fs::read(saved_path).unwrap(), changed);
}
