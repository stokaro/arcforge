//! Every fixture against what its generator hashed before it made the image,
//! and the metadata wimlib and DISM record.

use std::fs;

use super::super::super::{
    ArchiveError, ArchiveLimits, CancellationToken, EntryKind, EntryLink, ExtractionLimits,
    ExtractionOptions, ExtractionSelection, FilenamePolicy, IntegrityMode, SkipReason, TestOutcome,
    builtin_registry, extract_archive_with, preview_entry,
};
use super::fixtures::{Files, Folder, detail, entry, found, inside, open, test, tree};

fn check(name: &str, wanted: &Files, codec: &str) {
    let folder = Folder::new();
    let snapshot = open(&folder.fixture(name)).unwrap_or_else(|error| panic!("{name}: {error}"));
    assert_eq!(snapshot.capabilities().format.id, "wim", "{name}");
    assert_eq!(snapshot.warnings, Vec::<String>::new(), "{name}");
    assert_eq!(&found(&snapshot), wanted, "{name}");
    let report = test(&snapshot, IntegrityMode::Test);
    assert_eq!(report.outcome, TestOutcome::Verified, "{name}: {report:?}");
    let long = snapshot
        .entries
        .iter()
        .find(|entry| entry.name.display.ends_with("long.txt"))
        .unwrap();
    assert_eq!(long.container.codec.as_deref(), Some(codec), "{name}");
}

#[test]
fn every_codec_reads_what_wimlib_stored() {
    let notes = tree("notes");
    for (name, codec) in [
        ("none.wim", "stored"),
        ("xpress-4k.wim", "xpress"),
        ("xpress-32k.wim", "xpress"),
        ("xpress-64k.wim", "xpress"),
        ("lzx-32k.wim", "lzx"),
        ("lzx-64k.wim", "lzx"),
        ("lzx-2m.wim", "lzx"),
        ("lzms-128k.wim", "lzms"),
        ("solid-lzx.wim", "lzx"),
        ("solid-lzms.esd", "lzms"),
        ("solid-lzms-64m.esd", "lzms"),
    ] {
        check(name, &notes, codec);
    }
}

#[test]
fn images_of_dism_read_in_every_codec_it_writes() {
    let notes = tree("dism notes");
    check("dism-xpress.wim", &notes, "xpress");
    check("dism-recovery.esd", &notes, "lzms");
    let mut both = inside("Image 1 - Notes", notes);
    both.extend(inside("Image 2 - Drafts", tree("dism drafts")));
    check("dism-lzx.wim", &both, "lzx");
}

/// Several images list as a folder each, named by number and name, and share
/// the data they have in common.
#[test]
fn several_images_are_a_folder_each() {
    let folder = Folder::new();
    let snapshot = open(&folder.fixture("two-images.wim")).unwrap();
    let mut wanted = inside("Image 1 - Notes", tree("notes"));
    wanted.extend(inside("Image 2 - Черновики", tree("drafts")));
    assert_eq!(found(&snapshot), wanted);
    let first = entry(&snapshot, "Image 1 - Notes/Notes/First.txt");
    let again = entry(&snapshot, "Image 2 - Черновики/Notes/First.txt");
    assert_eq!(first.container.checksums, again.container.checksums);
    assert_ne!(first.id, again.id);
    assert_eq!(
        detail(&snapshot, Some("Image 2 - Черновики/Draft.txt"), "Image"),
        "2, Черновики"
    );
    assert_eq!(
        detail(&snapshot, None, "Images"),
        "1: Notes (A small tree of notes); 2: Черновики (Drafts of the notes)"
    );
    assert_eq!(detail(&snapshot, None, "Integrity table"), "Present");
    assert!(entry(&snapshot, "Image 1 - Notes/").is_directory);
    assert!(entry(&snapshot, "Image 1 - Notes/Empty folder/").is_directory);
}

/// An image without files lists nothing.
#[test]
fn an_empty_image_opens() {
    let folder = Folder::new();
    let snapshot = open(&folder.fixture("empty.wim")).unwrap();
    assert!(snapshot.entries.is_empty(), "{:?}", snapshot.entries);
    assert_eq!(
        test(&snapshot, IntegrityMode::Test).outcome,
        TestOutcome::Verified
    );
}

#[test]
fn names_times_and_windows_metadata_are_shown() {
    let folder = Folder::new();
    let snapshot = open(&folder.fixture("ntfs.wim")).unwrap();
    let field = entry(&snapshot, "Documents/Field notes.txt");
    assert_eq!(field.kind, EntryKind::File);
    let same = entry(&snapshot, "Documents/Same notes.txt");
    let (first, second) = if field.id < same.id {
        (field, same)
    } else {
        (same, field)
    };
    assert_eq!(first.link, None);
    assert_eq!(
        second.link,
        Some(EntryLink::HardLink { source: first.id }),
        "{second:?}"
    );
    assert_eq!(
        detail(&snapshot, Some("Documents/Same notes.txt"), "Hard links"),
        "2 names of this file in the image"
    );
    let read_only = Some("Documents/Read only.txt");
    assert_eq!(
        detail(&snapshot, read_only, "Attributes"),
        "Read-only, Hidden, Archive"
    );
    let security = detail(&snapshot, read_only, "Security descriptor");
    assert!(security.contains("owner S-1-5-"), "{security}");
    assert!(security.contains("access rules"), "{security}");
    let streams = Some("Documents/With stream.txt");
    assert_eq!(detail(&snapshot, streams, "Short name"), "WITHST~1.TXT");
    assert!(detail(&snapshot, streams, "Alternate data streams").starts_with("Zone.Identifier, "),);
    assert!(
        entry(&snapshot, "Documents/With stream.txt")
            .warnings
            .iter()
            .any(|warning| warning == "1 alternate data stream is left out by extraction.")
    );
    for (path, target, directory, junction) in [
        ("Link.txt", "Documents/Field notes.txt", false, false),
        ("Outside.txt", "../../Outside.txt", false, false),
        ("Junction", "C:/Documents", true, true),
    ] {
        let link = entry(&snapshot, path);
        assert_eq!(link.kind, EntryKind::Symlink, "{path}");
        assert_eq!(
            link.link,
            Some(EntryLink::Symbolic {
                target: Some(target.into()),
                directory: Some(directory),
                junction,
            }),
            "{path}"
        );
    }
    let report = test(&snapshot, IntegrityMode::Test);
    assert_eq!(report.outcome, TestOutcome::Verified, "{report:?}");
}

/// The modification time is the one the generator set, in UTC.
#[test]
fn modification_times_are_utc() {
    let folder = Folder::new();
    for name in ["xpress-32k.wim", "solid-lzms.esd", "dism-xpress.wim"] {
        let snapshot = open(&folder.fixture(name)).unwrap();
        let entry = entry(&snapshot, "Notes/First.txt");
        assert_eq!(
            entry.modified_time.utc_seconds,
            Some(1_768_566_600),
            "{name}"
        );
        assert_eq!(entry.modified.as_deref(), Some("2026-01-16 12:30:00"));
    }
}

/// Files in solid data are listed in the order of their data, after the
/// folders, so extraction decodes each chunk once.
#[test]
fn solid_data_is_listed_in_its_order() {
    let folder = Folder::new();
    let snapshot = open(&folder.fixture("solid-lzms.esd")).unwrap();
    let folders = snapshot
        .entries
        .iter()
        .take_while(|entry| entry.is_directory)
        .count();
    assert_eq!(folders, 3);
    assert!(
        snapshot.entries[folders..]
            .iter()
            .all(|entry| !entry.is_directory)
    );
    let length = snapshot.compressed_size;
    let report = test(&snapshot, IntegrityMode::Test);
    assert!(
        report.bytes_read <= length,
        "{} of {length}",
        report.bytes_read
    );
}

fn extract(
    path: &std::path::Path,
    destination: &std::path::Path,
    preserve_metadata: bool,
) -> super::super::super::ExtractionReport {
    let snapshot = open(path).unwrap();
    extract_archive_with(
        &snapshot,
        &ExtractionSelection::All,
        destination,
        &ExtractionOptions {
            preserve_metadata,
            ..ExtractionOptions::default()
        },
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap()
}

/// Links whose target leaves the destination are left out and reported, as
/// are streams and security descriptors; nothing is applied from them.
#[test]
fn extraction_keeps_links_inside_the_destination() {
    let folder = Folder::new();
    let path = folder.fixture("ntfs.wim");
    let destination = folder.0.join("out");
    let report = extract(&path, &destination, false);
    let skipped: Vec<_> = report
        .skipped
        .iter()
        .map(|item| (item.path.as_str(), item.reason))
        .collect();
    assert!(
        skipped.contains(&("Outside.txt", SkipReason::LinkTargetOutside)),
        "{skipped:?}"
    );
    assert!(
        skipped.contains(&("Junction", SkipReason::LinkTargetOutside)),
        "{skipped:?}"
    );
    assert!(fs::symlink_metadata(destination.join("Outside.txt")).is_err());
    assert!(fs::symlink_metadata(destination.join("Junction")).is_err());
    let notes = fs::read(destination.join("Documents/Field notes.txt")).unwrap();
    assert_eq!(
        fs::read(destination.join("Documents/Same notes.txt")).unwrap(),
        notes
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        assert_eq!(
            fs::read_link(destination.join("Link.txt")).unwrap(),
            std::path::Path::new("Documents/Field notes.txt")
        );
        let inode = |name: &str| fs::metadata(destination.join(name)).unwrap().ino();
        assert_eq!(
            inode("Documents/Field notes.txt"),
            inode("Documents/Same notes.txt")
        );
        // The read-only attribute is shown, not applied.
        let mode = fs::metadata(destination.join("Documents/Read only.txt"))
            .unwrap()
            .mode();
        assert_ne!(mode & 0o200, 0, "{mode:o}");
    }
}

/// A link in solid data reads its target when it is extracted.
#[cfg(unix)]
#[test]
fn links_in_solid_data_are_made() {
    let folder = Folder::new();
    let path = folder.fixture("dism-recovery.esd");
    let snapshot = open(&path).unwrap();
    assert_eq!(
        entry(&snapshot, "Link.txt").link,
        Some(EntryLink::Symbolic {
            target: None,
            directory: Some(false),
            junction: false,
        })
    );
    let destination = folder.0.join("out");
    extract(&path, &destination, false);
    assert_eq!(
        fs::read_link(destination.join("Link.txt")).unwrap(),
        std::path::Path::new("Notes/First.txt")
    );
}

#[test]
fn extraction_restores_times_when_asked() {
    let folder = Folder::new();
    let path = folder.fixture("two-images.wim");
    let destination = folder.0.join("out");
    extract(&path, &destination, true);
    for name in [
        "Image 1 - Notes/Notes/First.txt",
        "Image 2 - Черновики/Draft.txt",
    ] {
        let modified = fs::metadata(destination.join(name))
            .unwrap()
            .modified()
            .unwrap();
        assert_eq!(
            modified
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs(),
            1_768_566_600,
            "{name}"
        );
    }
}

/// One image of several can be extracted alone, by its folder.
#[test]
fn one_image_extracts_alone() {
    let folder = Folder::new();
    let snapshot = open(&folder.fixture("two-images.wim")).unwrap();
    let ids: Vec<_> = snapshot
        .entries
        .iter()
        .filter(|entry| entry.name.display.starts_with("Image 2 - "))
        .map(|entry| entry.id)
        .collect();
    let destination = folder.0.join("out");
    extract_archive_with(
        &snapshot,
        &ExtractionSelection::Entries(ids),
        &destination,
        &ExtractionOptions::default(),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    let roots: Vec<_> = fs::read_dir(&destination)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(roots, ["Image 2 - Черновики"]);
}

#[test]
fn previews_compare_the_hash_and_keep_their_limits() {
    let folder = Folder::new();
    for name in ["lzx-32k.wim", "solid-lzms.esd"] {
        let path = folder.fixture(name);
        let snapshot = open(&path).unwrap();
        let first = entry(&snapshot, "Notes/First.txt").id;
        let cancel = CancellationToken::new();
        let limits = ArchiveLimits::default();
        let bytes = preview_entry(&snapshot, first, &limits, &cancel)
            .unwrap()
            .bytes;
        assert_eq!(bytes.len(), 1260, "{name}");
        assert!(bytes.starts_with(b"Paper"), "{name}");
        let small = ArchiveLimits {
            max_preview_bytes: 100,
            ..ArchiveLimits::default()
        };
        assert!(matches!(
            preview_entry(&snapshot, first, &small, &cancel),
            Err(ArchiveError::LimitExceeded(_))
        ));
    }
}

/// An archive inside another is read where it is: here a WIM stored in a ZIP.
#[test]
fn an_image_inside_an_archive_is_read_in_place() {
    use std::io::Write;
    let folder = Folder::new();
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for name in ["two-images.wim", "split.swm", "split2.swm"] {
        zip.start_file(name, stored).unwrap();
        zip.write_all(&super::fixtures::fixture(name)).unwrap();
    }
    let path = folder.write("outer.zip", &zip.finish().unwrap().into_inner());
    let outer = open(&path).unwrap();
    let nested = |name: &str| {
        let limits = ArchiveLimits::default();
        let cancel = CancellationToken::new();
        let budget = super::super::super::TraversalBudget::new(
            super::super::super::TraversalLimits::default(),
            &cancel,
        );
        let policy = FilenamePolicy::default();
        let request = super::super::super::OpenRequest::new(&policy, &limits, &budget);
        builtin_registry().open_nested(&outer, entry(&outer, name).id, &request)
    };
    let inner = nested("two-images.wim").unwrap();
    let mut wanted = inside("Image 1 - Notes", tree("notes"));
    wanted.extend(inside("Image 2 - Черновики", tree("drafts")));
    assert_eq!(found(&inner), wanted);
    // Part 1 of a split image holds the list, and says what is not here.
    let first = nested("split.swm").unwrap();
    assert_eq!(first.entries.len(), inner.entries.len());
    assert!(
        first.warnings[0].contains("split into 3 parts"),
        "{:?}",
        first.warnings
    );
    let error = nested("split2.swm").unwrap_err().to_string();
    assert!(error.contains("part 2 of 3"), "{error}");
}
