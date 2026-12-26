//! TAR among the interpretations detection offers (#53): a compressed TAR
//! opens as a TAR with its stream as the alternative, and a TAR inside
//! another archive opens through a private copy that the chain counts.

use std::io::Write;

use super::super::super::registry::builtin_registry;
use super::super::super::source::{Confidence, OpenRequest, TraversalBudget, TraversalLimits};
use super::super::super::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, EntryId, FilenamePolicy,
    preview_entry,
};
use super::fixtures::{Folder, Header, Magic, Raw};

fn two_files() -> Vec<u8> {
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "a.txt", b"alpha\n")
        .file(Magic::Ustar, "b.txt", b"beta\n");
    raw.end()
}

fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

/// A ZIP of stored files.
fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, data) in entries {
        writer.start_file(*name, options).unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn budget() -> TraversalBudget {
    TraversalBudget::new(TraversalLimits::default(), &CancellationToken::new())
}

fn open(
    path: &std::path::Path,
    budget: &TraversalBudget,
    choice: Option<&str>,
) -> Result<ArchiveSnapshot, ArchiveError> {
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::default();
    let mut request = OpenRequest::new(&policy, &limits, budget);
    request.open_as = choice;
    builtin_registry().open_request(path, &request)
}

fn nested(
    parent: &ArchiveSnapshot,
    entry: EntryId,
    budget: &TraversalBudget,
    choice: Option<&str>,
) -> Result<ArchiveSnapshot, ArchiveError> {
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::default();
    let mut request = OpenRequest::new(&policy, &limits, budget);
    request.open_as = choice;
    builtin_registry().open_nested(parent, entry, &request)
}

fn names(snapshot: &ArchiveSnapshot) -> Vec<&str> {
    snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.as_str())
        .collect()
}

fn id(snapshot: &ArchiveSnapshot, name: &str) -> EntryId {
    snapshot
        .entries
        .iter()
        .find(|entry| entry.name.display == name)
        .unwrap_or_else(|| panic!("{name} is listed"))
        .id
}

fn preview(snapshot: &ArchiveSnapshot, name: &str) -> Vec<u8> {
    preview_entry(
        snapshot,
        id(snapshot, name),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap()
    .bytes
}

#[test]
fn a_compressed_tar_is_a_tar_by_default_and_its_stream_the_alternative() {
    let folder = Folder::new();
    let compressed = gzip(&two_files());
    // The name plays no part: the gzip signature and the TAR header in
    // its first block decide.
    for name in ["notes.tar.gz", "notes.bin"] {
        let path = folder.write(name, &compressed);
        let detection = builtin_registry()
            .detect(&path, &budget(), &ArchiveLimits::default())
            .unwrap();
        let ids: Vec<_> = detection
            .interpretations
            .iter()
            .map(|interpretation| interpretation.id.as_str())
            .collect();
        assert_eq!(ids, ["gzip@0", "tar-ustar@0"], "{name}");
        let default = &detection.interpretations[detection.default.unwrap()];
        assert_eq!(default.provider, "tar-rs", "{name}");
        assert_eq!(default.confidence, Confidence::Payload, "{name}");
        assert_eq!(
            default.evidence,
            "Recognized by the first block its gzip stream decodes to."
        );

        let snapshot = open(&path, &budget(), None).unwrap();
        assert_eq!(snapshot.capabilities().format.id, "tar-ustar", "{name}");
        assert_eq!(names(&snapshot), ["a.txt", "b.txt"], "{name}");
        // The whole file is the TAR, so it stays writable.
        assert!(snapshot.capabilities().read_only.is_none(), "{name}");
        let layer = snapshot.location.as_ref().unwrap().current().unwrap();
        assert_eq!(layer.interpretation.id, "tar-ustar@0");
        let alternatives: Vec<_> = layer
            .alternatives
            .iter()
            .map(|interpretation| interpretation.id.as_str())
            .collect();
        assert_eq!(alternatives, ["gzip@0"], "{name}");

        // Open As the stream gives the one compressed file.
        for choice in ["gzip", "gzip@0"] {
            let stream = open(&path, &budget(), Some(choice)).unwrap();
            assert_eq!(stream.capabilities().format.id, "gzip", "{name} {choice}");
            assert_eq!(stream.entries.len(), 1, "{name} {choice}");
        }
        for choice in [
            "tar-ustar",
            "tar-ustar@0",
            "TAR (USTAR)",
            "tar-rs",
            "tar",
            "Tar",
        ] {
            let tar = open(&path, &budget(), Some(choice)).unwrap();
            assert_eq!(tar.capabilities().format.id, "tar-ustar", "{name} {choice}");
        }
    }

    // A stream that holds something else is only the stream.
    let path = folder.write("words.txt.gz", &gzip(b"plain words\n"));
    let detection = builtin_registry()
        .detect(&path, &budget(), &ArchiveLimits::default())
        .unwrap();
    let ids: Vec<_> = detection
        .interpretations
        .iter()
        .map(|interpretation| interpretation.id.as_str())
        .collect();
    assert_eq!(ids, ["gzip@0"]);
    for choice in ["tar-ustar", "tar"] {
        assert!(
            matches!(
                open(&path, &budget(), Some(choice)),
                Err(ArchiveError::InterpretationRequired { .. })
            ),
            "{choice}"
        );
    }
}

/// A stream whose first block is a TAR header but which cannot be read as
/// a TAR, here a first member cut short, opens as the stream it is, and
/// says why.
#[test]
fn a_stream_that_only_starts_like_a_tar_opens_as_the_stream() {
    let folder = Folder::new();
    let mut raw = Raw::default();
    raw.header(&Header::new(Magic::Ustar, b"big.bin", b'0', 100_000))
        .data(b"short");
    let mut bytes = raw.end();
    bytes.truncate(1024);
    let path = folder.write("cut.tar.gz", &gzip(&bytes));
    let detection = builtin_registry()
        .detect(&path, &budget(), &ArchiveLimits::default())
        .unwrap();
    let default = &detection.interpretations[detection.default.unwrap()];
    assert_eq!(default.id, "tar-ustar@0");
    let snapshot = open(&path, &budget(), None).unwrap();
    assert_eq!(snapshot.capabilities().format.id, "gzip");
    assert!(
        snapshot
            .warnings
            .iter()
            .any(|warning| warning.contains("starts like a TAR (USTAR) archive")),
        "{:?}",
        snapshot.warnings
    );
    // Asking for the TAR reports why it cannot be read.
    let error = open(&path, &budget(), Some("tar-ustar")).unwrap_err();
    assert!(
        matches!(error, ArchiveError::InvalidArchive(_)),
        "explicit TAR interpretation must refuse an invalid TAR header"
    );
}

#[test]
fn a_tar_inside_another_archive_opens_through_a_copy_the_chain_counts() {
    let folder = Folder::new();
    let tar = two_files();
    let compressed = gzip(&tar);
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "inner.tar.gz", &compressed);
    let outer_tar = raw.end();
    let outer_zip = zip(&[("inner.tar", &tar), ("inner.tar.gz", &compressed)]);
    let cases = [
        ("outer.zip", &outer_zip, "inner.tar", None, "tar-ustar"),
        ("outer.zip", &outer_zip, "inner.tar.gz", None, "tar-ustar"),
        (
            "outer.zip",
            &outer_zip,
            "inner.tar.gz",
            Some("gzip"),
            "gzip",
        ),
        (
            "outer.zip",
            &outer_zip,
            "inner.tar.gz",
            Some("tar"),
            "tar-ustar",
        ),
        ("outer.tar", &outer_tar, "inner.tar.gz", None, "tar-ustar"),
    ];
    for (outer, bytes, inner, choice, format) in cases {
        let path = folder.write(outer, bytes);
        let budget = budget();
        let parent = open(&path, &budget, None).unwrap();
        let entry = id(&parent, inner);
        let before = budget.usage().read_bytes;
        let child = nested(&parent, entry, &budget, choice).unwrap();
        let case = format!("{outer} › {inner} as {choice:?}");
        assert_eq!(child.capabilities().format.id, format, "{case}");
        let location = child.location.as_ref().unwrap();
        assert!(location.is_nested(), "{case}");
        assert!(child.capabilities().read_only.is_some(), "{case}");
        if format == "tar-ustar" {
            assert_eq!(names(&child), ["a.txt", "b.txt"], "{case}");
            assert_eq!(preview(&child, "b.txt"), b"beta\n", "{case}");
        }

        // The child's open counts the parent's open, the copy of the
        // entry and its own open: detection and the TAR's headers.
        let parent_read = parent.bytes_read_opening().unwrap();
        let chain = budget.usage().read_bytes - before;
        let copied = parent.entries[entry as usize].compressed_size;
        assert_eq!(
            child.bytes_read_opening(),
            Some(parent_read + chain),
            "{case}"
        );
        assert!(chain > copied, "{case}: {chain} <= {copied}");
    }
}
