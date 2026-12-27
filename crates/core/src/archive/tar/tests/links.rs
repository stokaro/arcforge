//! Hard links in every order GNU tar and others store them, members of
//! types that have nothing to create, and names that `tar -r` appended
//! again: Extract All writes what `tar -x` would and reports the rest.

use std::fs;
use std::io::Write as _;
use std::path::Path;

use super::super::super::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, EntryKind, EntryLink,
    ExtractionLimits, ExtractionOptions, ExtractionReport, ExtractionSelection, SkipReason,
    StreamLimits, export_entry, extract_archive, extract_archive_with, write_archive_inventory,
};
use super::fixtures::{Folder, Header, Magic, Raw, open};

fn extract(
    snapshot: &ArchiveSnapshot,
    selection: ExtractionSelection,
    output: &Path,
) -> Result<ExtractionReport, ArchiveError> {
    extract_archive(
        snapshot,
        &selection,
        output,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
}

fn skipped(report: &ExtractionReport, path: &str) -> Option<SkipReason> {
    report
        .skipped
        .iter()
        .find(|skipped| skipped.path == path)
        .map(|skipped| skipped.reason)
}

#[cfg(unix)]
fn same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    let (a, b) = (fs::metadata(a).unwrap(), fs::metadata(b).unwrap());
    a.dev() == b.dev() && a.ino() == b.ino()
}

#[test]
fn a_hard_link_to_a_symbolic_link_is_the_same_link() {
    // `ln sym hard` on Linux links the symbolic link itself, and GNU tar
    // stores the second name as a hard link to the first.
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "a.txt", b"payload\n")
        .link(b'2', "sym", "a.txt")
        .link(b'1', "dir/hard", "sym")
        .file(Magic::Ustar, "b.txt", b"other\n");
    let folder = Folder::new();
    let snapshot = open(&folder.write("hardsym.tar", &raw.end())).unwrap();
    let hard = &snapshot.entries[2];
    assert_eq!(hard.kind, EntryKind::Symlink);
    assert!(matches!(
        &hard.link,
        Some(EntryLink::Symbolic { target: Some(target), .. }) if target == "a.txt"
    ));
    let output = folder.path("out");
    let report = extract(&snapshot, ExtractionSelection::All, &output).unwrap();
    assert_eq!(fs::read(output.join("b.txt")).unwrap(), b"other\n");
    #[cfg(unix)]
    {
        assert_eq!(report.links_created, 2);
        // The target is read from the link's own folder, as the hard link
        // of a symbolic link reads it.
        assert_eq!(
            fs::read_link(output.join("dir/hard")).unwrap(),
            Path::new("a.txt")
        );
    }
    #[cfg(not(unix))]
    let _ = report;
}

#[test]
fn a_hard_link_stored_before_its_file_is_written_after_it() {
    let mut raw = Raw::default();
    raw.link(b'1', "early", "late")
        .file(Magic::Ustar, "late", b"late\n");
    let folder = Folder::new();
    let path = folder.write("forward.tar", &raw.end());
    let snapshot = open(&path).unwrap();
    assert!(matches!(
        snapshot.entries[0].link,
        Some(EntryLink::HardLink { source: 1 })
    ));
    let output = folder.path("all");
    extract(&snapshot, ExtractionSelection::All, &output).unwrap();
    assert_eq!(fs::read(output.join("early")).unwrap(), b"late\n");
    assert_eq!(fs::read(output.join("late")).unwrap(), b"late\n");
    #[cfg(unix)]
    assert!(same_file(&output.join("early"), &output.join("late")));
    // Alone, the link is the file's data under its own name.
    let output = folder.path("alone");
    extract(&snapshot, ExtractionSelection::Entries(vec![0]), &output).unwrap();
    assert_eq!(fs::read(output.join("early")).unwrap(), b"late\n");
    assert!(!output.join("late").exists());
    // The same through gzip, read in one pass.
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(&fs::read(&path).unwrap()).unwrap();
    let snapshot = open(&folder.write("forward.tar.gz", &encoder.finish().unwrap())).unwrap();
    let output = folder.path("gzip");
    extract(&snapshot, ExtractionSelection::All, &output).unwrap();
    assert_eq!(fs::read(output.join("early")).unwrap(), b"late\n");
}

/// FAT and exFAT have no hard links (#1000).
#[test]
fn a_disk_without_hard_links_gets_a_copy_of_the_file() {
    use super::super::super::Placement;
    use super::super::super::provider::test_file_system::{self, Lacks};
    let data = vec![b'x'; 700_000];
    let mut raw = Raw::default();
    raw.link(b'1', "early", "data")
        .file(Magic::Ustar, "data", &data)
        .link(b'1', "sub/second", "data")
        .link(b'1', "third", "sub/second")
        .file(Magic::Ustar, "last", b"after the links\n");
    let folder = Folder::new();
    let snapshot = open(&folder.write("links.tar", &raw.end())).unwrap();
    let _lacking = test_file_system::lack(Lacks::HardLinks);
    for placement in [Placement::NewDirectory, Placement::ExistingDirectory] {
        let output = folder.path(&format!("{placement:?}"));
        if placement == Placement::ExistingDirectory {
            fs::create_dir(&output).unwrap();
        }
        let report = extract_archive_with(
            &snapshot,
            &ExtractionSelection::All,
            &output,
            &ExtractionOptions {
                placement,
                ..ExtractionOptions::default()
            },
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(report.error, None);
        assert_eq!((report.files_written, report.links_created), (5, 0));
        for name in ["early", "data", "sub/second", "third"] {
            assert_eq!(fs::read(output.join(name)).unwrap(), data, "{name}");
        }
        assert_eq!(fs::read(output.join("last")).unwrap(), b"after the links\n");
        assert_eq!(report.warnings.len(), 3, "{:?}", report.warnings);
        #[cfg(unix)]
        assert!(!same_file(&output.join("early"), &output.join("data")));
    }
}

/// Linux gives a file on FAT another inode number after it was closed. A hard
/// link or a copy still names the file that was written.
#[test]
fn a_file_that_got_another_identity_is_still_the_one_a_link_names() {
    use super::super::super::provider::test_file_system::{self, Lacks};
    use super::super::super::stamp::{Forgetting, Identities};
    use super::super::super::{
        FilenamePolicy, Placement, StreamedExtraction, extract_archive_streaming,
    };
    use crate::archive::source::{OpenRequest, TraversalBudget, TraversalLimits};
    let data = vec![b'x'; 700_000];
    let mut raw = Raw::default();
    raw.directory(Magic::Ustar, "sub/")
        .link(b'1', "early", "data")
        .file(Magic::Ustar, "data", &data)
        .link(b'1', "sub/second", "data")
        .link(b'2', "symbolic", "data")
        .file(Magic::Ustar, "sub/middle", &data)
        .link(b'1', "third", "sub/second")
        .file(Magic::Ustar, "last", b"after the links\n");
    let folder = Folder::new();
    let path = folder.write("links.tar", &raw.end());
    let snapshot = open(&path).unwrap();
    let check = |report: &ExtractionReport, output: &Path, case: &str| {
        assert_eq!(report.error, None, "{case}");
        for name in ["early", "data", "sub/second", "sub/middle", "third"] {
            assert_eq!(fs::read(output.join(name)).unwrap(), data, "{case}: {name}");
        }
        assert_eq!(fs::read(output.join("last")).unwrap(), b"after the links\n");
        #[cfg(unix)]
        assert_eq!(fs::read_dir(output).unwrap().count(), 6, "{case}");
    };
    for (lacks, identities) in [
        (false, Identities::MadeUp),
        (true, Identities::MadeUp),
        // A hard link moves the change time of the file.
        (false, Identities::Unsure),
        (true, Identities::Unsure),
    ] {
        let _volume = Forgetting::on(identities);
        let _lacking = lacks.then(|| test_file_system::lack(Lacks::HardLinks));
        for placement in [Placement::NewDirectory, Placement::ExistingDirectory] {
            let case = format!("{identities:?} {placement:?} without hard links {lacks}");
            let output = folder.path(&case);
            if placement == Placement::ExistingDirectory {
                fs::create_dir(&output).unwrap();
            }
            let report = extract_archive_with(
                &snapshot,
                &ExtractionSelection::All,
                &output,
                &ExtractionOptions {
                    placement,
                    ..ExtractionOptions::default()
                },
                &ExtractionLimits::default(),
                &CancellationToken::new(),
                &mut |_| Forgetting::forget(),
            )
            .unwrap_or_else(|error| panic!("{case}: {error}"));
            check(&report, &output, &case);
        }
        let output = folder.path(&format!(
            "{identities:?} streamed without hard links {lacks}"
        ));
        let budget = TraversalBudget::new(TraversalLimits::default(), &CancellationToken::new());
        let (policy, limits) = (FilenamePolicy::default(), ArchiveLimits::default());
        let streamed = extract_archive_streaming(
            &path,
            &OpenRequest::new(&policy, &limits, &budget),
            &output,
            &ExtractionOptions::default(),
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| Forgetting::forget(),
        );
        let StreamedExtraction::Extracted(streamed) = streamed.unwrap() else {
            panic!("not streamed");
        };
        check(&streamed.report, &output, "streamed");
    }
}

#[test]
fn chains_of_hard_links_and_links_to_nothing() {
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "a.txt", b"first\n")
        .link(b'1', "b", "a.txt")
        .link(b'1', "c", "b")
        // A link to itself, to a folder and to nothing in the archive.
        .link(b'1', "self", "self")
        .directory(Magic::Ustar, "folder/")
        .link(b'1', "to-folder", "folder/")
        .link(b'1', "missing", "gone.txt");
    let folder = Folder::new();
    let snapshot = open(&folder.write("chain.tar", &raw.end())).unwrap();
    let output = folder.path("out");
    let report = extract(&snapshot, ExtractionSelection::All, &output).unwrap();
    for name in ["a.txt", "b", "c"] {
        assert_eq!(fs::read(output.join(name)).unwrap(), b"first\n", "{name}");
    }
    #[cfg(unix)]
    assert!(same_file(&output.join("a.txt"), &output.join("c")));
    for name in ["self", "to-folder", "missing"] {
        assert_eq!(
            skipped(&report, name),
            Some(SkipReason::LinkUnresolved),
            "{name}"
        );
        assert!(!output.join(name).exists(), "{name}");
    }
}

#[test]
fn members_with_nothing_to_create_are_skipped_and_reported() {
    let mut raw = Raw::default();
    // A Solaris ACL member before its file, as Solaris tar writes it.
    raw.header(&Header::new(Magic::Ustar, b"c.txt", b'A', 8))
        .data(b"acl data")
        .file(Magic::Ustar, "c.txt", b"content\n")
        // A GNU multi-volume continuation, an old GNU names member, a
        // vendor type.
        .header(&Header::new(Magic::Gnu, b"part.bin", b'M', 3))
        .data(b"end")
        .header(&Header::new(Magic::Gnu, b"names", b'N', 0))
        .header(&Header::new(Magic::Ustar, b"vendor", b'Q', 0))
        .file(Magic::Ustar, "d.txt", b"d\n");
    let folder = Folder::new();
    let snapshot = open(&folder.write("types.tar", &raw.end())).unwrap();
    let output = folder.path("out");
    let report = extract(&snapshot, ExtractionSelection::All, &output).unwrap();
    assert_eq!(fs::read(output.join("c.txt")).unwrap(), b"content\n");
    assert_eq!(fs::read(output.join("d.txt")).unwrap(), b"d\n");
    for name in ["part.bin", "names", "vendor"] {
        assert_eq!(
            skipped(&report, name),
            Some(SkipReason::UnknownType),
            "{name}"
        );
    }
    // Alone, the ACL member is skipped as what it is.
    let output = folder.path("acl");
    let report = extract(&snapshot, ExtractionSelection::Entries(vec![0]), &output).unwrap();
    assert_eq!(skipped(&report, "c.txt"), Some(SkipReason::UnknownType));
    assert!(!output.join("c.txt").exists());
}

#[test]
fn a_name_appended_again_extracts_its_latest_member() {
    // `tar -rf` appends a new copy; `tar -x` writes each copy in turn, so
    // the last one stays.
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "notes.txt", b"first\n")
        .file(Magic::Ustar, "other.txt", b"other\n")
        .directory(Magic::Ustar, "docs/")
        .file(Magic::Ustar, "notes.txt", b"second\n")
        .directory(Magic::Ustar, "docs/");
    let folder = Folder::new();
    let snapshot = open(&folder.write("appended.tar", &raw.end())).unwrap();
    let output = folder.path("all");
    let report = extract(&snapshot, ExtractionSelection::All, &output).unwrap();
    assert_eq!(fs::read(output.join("notes.txt")).unwrap(), b"second\n");
    assert_eq!(fs::read(output.join("other.txt")).unwrap(), b"other\n");
    assert!(output.join("docs").is_dir());
    let superseded: Vec<_> = report
        .skipped
        .iter()
        .filter(|skipped| skipped.reason == SkipReason::Superseded)
        .map(|skipped| skipped.entry_id)
        .collect();
    // The folder comes again, so nothing of it is left out.
    assert_eq!(superseded, [Some(0)]);
    // A copy chosen on its own is that copy.
    let output = folder.path("first");
    extract(&snapshot, ExtractionSelection::Entries(vec![0]), &output).unwrap();
    assert_eq!(fs::read(output.join("notes.txt")).unwrap(), b"first\n");
}

#[test]
fn links_to_a_file_left_out_read_its_data_once() {
    // Three hard links to a file that is not selected: the first is read
    // from the archive and the others link to it, rather than decoding the
    // compressed stream again for each.
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "data.bin", &vec![7_u8; 256 * 1024])
        .link(b'1', "one", "data.bin")
        .link(b'1', "two", "data.bin")
        .link(b'1', "three", "data.bin");
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(&raw.end()).unwrap();
    let folder = Folder::new();
    let snapshot = open(&folder.write("links.tar.gz", &encoder.finish().unwrap())).unwrap();
    let output = folder.path("out");
    let report = extract(
        &snapshot,
        ExtractionSelection::Entries(vec![1, 2, 3]),
        &output,
    )
    .unwrap();
    for name in ["one", "two", "three"] {
        assert_eq!(fs::read(output.join(name)).unwrap().len(), 256 * 1024);
    }
    assert!(!output.join("data.bin").exists());
    assert_eq!(report.files_written + report.links_created, 3);
    #[cfg(unix)]
    {
        assert_eq!((report.files_written, report.links_created), (1, 2));
        assert!(same_file(&output.join("one"), &output.join("three")));
    }
}

#[test]
fn links_to_a_file_left_out_are_read_in_the_one_pass() {
    // 4 MiB of bytes gzip cannot shrink, so decoding the stream a second
    // time reads 4 MiB of the file again. The links to `src/data.bin`,
    // which is not selected, are stored before it (as some writers store
    // them) and after it (as GNU tar does), with selected files on either
    // side.
    let filler: Vec<u8> = (0..4 * 1024 * 1024_u32)
        .map(|value| (value.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect();
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "out/first.txt", b"first\n")
        .link(b'1', "out/early", "src/data.bin")
        .file(Magic::Ustar, "out/second.txt", b"second\n")
        .file(Magic::Ustar, "filler.bin", &filler)
        .file(Magic::Ustar, "src/data.bin", b"data\n")
        .file(Magic::Ustar, "out/third.txt", b"third\n")
        .link(b'1', "out/late", "src/data.bin")
        .file(Magic::Ustar, "out/fourth.txt", b"fourth\n");
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(&raw.end()).unwrap();
    let compressed = encoder.finish().unwrap();
    let folder = Folder::new();
    let snapshot = open(&folder.write("links.tar.gz", &compressed)).unwrap();
    let selected: Vec<_> = snapshot
        .entries
        .iter()
        .filter(|entry| entry.name.display.starts_with("out/"))
        .map(|entry| entry.id)
        .collect();
    // A read budget a little over the file: one pass fits, a second does
    // not.
    let mut limits = ExtractionLimits::default();
    limits.stream.max_read_bytes = compressed.len() as u64 + 64 * 1024;
    for preserve_metadata in [false, true] {
        let output = folder.path(&format!("out-{preserve_metadata}"));
        let options = ExtractionOptions {
            preserve_metadata,
            ..ExtractionOptions::default()
        };
        let report = extract_archive_with(
            &snapshot,
            &ExtractionSelection::Entries(selected.clone()),
            &output,
            &options,
            &limits,
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert!(report.error.is_none(), "{preserve_metadata}: {report:?}");
        for (name, data) in [
            ("first.txt", &b"first\n"[..]),
            ("second.txt", b"second\n"),
            ("third.txt", b"third\n"),
            ("fourth.txt", b"fourth\n"),
            ("early", b"data\n"),
            ("late", b"data\n"),
        ] {
            assert_eq!(
                fs::read(output.join("out").join(name)).unwrap(),
                data,
                "{preserve_metadata}: {name}"
            );
        }
        assert!(!output.join("src").exists());
        #[cfg(unix)]
        assert!(same_file(
            &output.join("out/early"),
            &output.join("out/late")
        ));
    }
}

/// A hard link records no size, and its data is the file's.
#[test]
fn a_hard_link_exports_the_data_of_its_file() {
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "a.txt", b"payload\n")
        .link(b'1', "hard", "a.txt");
    let folder = Folder::new();
    let snapshot = open(&folder.write("hard.tar", &raw.end())).unwrap();
    assert_eq!(snapshot.entries[1].recorded_size(), Some(0));
    let mut inventory = Vec::new();
    write_archive_inventory(
        &snapshot,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
        &mut inventory,
    )
    .unwrap();
    let inventory: serde_json::Value = serde_json::from_slice(&inventory).unwrap();
    let output = folder.path("exported");
    export_entry(
        &snapshot,
        1,
        inventory["view_revision"].as_str().unwrap(),
        &output,
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(fs::read(&output).unwrap(), b"payload\n");
}

#[test]
fn decoded_cache_needs_the_target_ordinal_before_evicting_any_file() {
    use crate::archive::{CacheLimits, DecodedCache};
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "a.txt", b"payload\n")
        .link(b'1', "hard", "a.txt");
    let folder = Folder::new();
    let snapshot = open(&folder.write("aliases.tar", &raw.end())).unwrap();
    let cancel = CancellationToken::new();
    let stream = StreamLimits::default();
    let mut cache = DecodedCache::new(
        std::sync::Arc::new(snapshot),
        CacheLimits {
            max_files: 1,
            max_bytes: 8,
        },
        &ArchiveLimits::default(),
        &cancel,
    )
    .unwrap();
    cache.prepare(&[0], &stream, &cancel, &mut |_| {}).unwrap();
    let refused = cache.prepare(&[1], &stream, &cancel, &mut |_| {});
    assert_eq!((cache.files(), cache.bytes()), (1, 8));
    assert!(matches!(refused, Err(ArchiveError::Unsupported(_))));
    assert_eq!(
        cache
            .prepare(&[0], &stream, &cancel, &mut |_| {})
            .unwrap()
            .entries,
        0
    );
}
