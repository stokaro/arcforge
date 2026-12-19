//! Extract All into a new folder, read once (#871): the same tree as an
//! extraction from the opened archive, the same refusals, and a compressed
//! TAR decoded once.

use std::fs;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

use super::super::super::apple_double::build;
use super::super::super::free_space::test_space;
use super::super::super::source::{OpenRequest, TraversalBudget, TraversalLimits};
use super::super::super::{
    AppleDoubleChoice, ArchiveError, ArchiveLimits, CancellationToken, ExtractionLimits,
    ExtractionOptions, ExtractionReport, ExtractionSelection, ExtractionStatus, FREE_SPACE_RESERVE,
    FilenamePolicy, Placement, SkipReason, StreamedExtraction, StreamedReport,
    extract_archive_streaming, extract_archive_with,
};
use super::fixtures::{Folder, Magic, Raw, open};

const CORPUS: &str = include_str!("../../../../../../tests/fixtures/tar-reference-corpus.txt");
const MACOS_TAR_GZ: &str =
    include_str!("../../../../../../tests/fixtures/bsdtar-3.5.3-macos-appledouble.hex");

fn unhex(text: &str) -> Vec<u8> {
    let digits: Vec<u8> = text.bytes().filter(u8::is_ascii_hexdigit).collect();
    digits
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

/// A member of the reference corpus of the conformance checks.
fn corpus(name: &str) -> Vec<u8> {
    let line = CORPUS
        .lines()
        .filter(|line| !line.starts_with('#'))
        .find(|line| line.split(' ').next() == Some(name))
        .unwrap_or_else(|| panic!("no {name} in the corpus"));
    unhex(line.rsplit(' ').next().unwrap())
}

fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

fn streamed_with(
    path: &Path,
    output: &Path,
    options: &ExtractionOptions,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(super::super::super::ExtractionProgress),
) -> Result<StreamedExtraction, ArchiveError> {
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::default();
    let budget = TraversalBudget::new(TraversalLimits::default(), cancel);
    extract_archive_streaming(
        path,
        &OpenRequest::new(&policy, &limits, &budget),
        output,
        options,
        &ExtractionLimits::default(),
        cancel,
        progress,
    )
}

/// Extract `path` into `output` as it is read; it must stream.
fn streamed(
    path: &Path,
    output: &Path,
    options: &ExtractionOptions,
) -> Result<StreamedReport, ArchiveError> {
    match streamed_with(
        path,
        output,
        options,
        &CancellationToken::new(),
        &mut |_| {},
    )? {
        StreamedExtraction::Extracted(report) => Ok(*report),
        StreamedExtraction::NotStreamed(reason) => panic!("not streamed: {reason}"),
    }
}

fn indexed(
    path: &Path,
    output: &Path,
    options: &ExtractionOptions,
) -> Result<ExtractionReport, ArchiveError> {
    extract_archive_with(
        &open(path)?,
        &ExtractionSelection::All,
        output,
        options,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
}

/// Every item under `root`: files with their bytes, links with their
/// targets, folders; with `metadata`, the permissions and modification
/// times of files and folders, and on macOS the extended attributes.
fn items(root: &Path, metadata: bool) -> Vec<String> {
    let mut found = Vec::new();
    let mut stack = vec![PathBuf::new()];
    while let Some(relative) = stack.pop() {
        for item in fs::read_dir(root.join(&relative)).unwrap() {
            let item = item.unwrap();
            let path = relative.join(item.file_name());
            let full = root.join(&path);
            let name = path.to_string_lossy().replace('\\', "/");
            let kind = item.file_type().unwrap();
            let mut line = if kind.is_symlink() {
                format!("{name} -> {}", fs::read_link(&full).unwrap().display())
            } else if kind.is_dir() {
                stack.push(path.clone());
                format!("{name}/")
            } else {
                format!("{name} {:?}", fs::read(&full).unwrap())
            };
            if metadata && !kind.is_symlink() {
                let stat = fs::metadata(&full).unwrap();
                // A folder without an entry, or whose entry has no time,
                // has the time it was made, and its mode stays private.
                #[cfg(unix)]
                let restored = {
                    use std::os::unix::fs::PermissionsExt as _;
                    let mode = stat.permissions().mode() & 0o7777;
                    line.push_str(&format!(" mode {mode:o}"));
                    !kind.is_dir() || mode != 0o700
                };
                #[cfg(not(unix))]
                let restored = !kind.is_dir();
                if restored {
                    line.push_str(&format!(" time {:?}", stat.modified().unwrap()));
                }
                #[cfg(target_os = "macos")]
                line.push_str(&format!(" attributes {:?}", attributes(&full)));
            }
            found.push(line);
        }
    }
    found.sort();
    found
}

#[cfg(target_os = "macos")]
fn attributes(path: &Path) -> Vec<(String, Vec<u8>)> {
    let mut names = vec![0_u8; 64 * 1024];
    let length = rustix::fs::listxattr(path, &mut names[..]).unwrap();
    let mut found: Vec<(String, Vec<u8>)> = names[..length]
        .split(|byte| *byte == 0)
        .filter(|name| !name.is_empty())
        .map(|name| {
            let name = String::from_utf8_lossy(name).into_owned();
            let mut value = vec![0_u8; 1 << 20];
            let length = rustix::fs::getxattr(path, name.as_str(), &mut value[..]).unwrap();
            value.truncate(length);
            (name, value)
        })
        // macOS adds this to what a process writes.
        .filter(|(name, _)| name != "com.apple.provenance")
        .collect();
    found.sort();
    found
}

/// Extract `bytes`, saved as `name`, both ways with `options`: the trees
/// must be the same. Returns both reports.
fn same_tree(
    name: &str,
    bytes: &[u8],
    options: &ExtractionOptions,
) -> (ExtractionReport, StreamedReport) {
    let folder = Folder::new();
    let path = folder.write(name, bytes);
    let (index, stream) = (folder.path("indexed"), folder.path("streamed"));
    let indexed = indexed(&path, &index, options).unwrap();
    let streamed = streamed(&path, &stream, options).unwrap();
    assert_eq!(
        items(&stream, options.preserve_metadata),
        items(&index, options.preserve_metadata),
        "{name}: {streamed:?}"
    );
    assert_eq!(streamed.report.status, indexed.status, "{name}");
    // The revision is the one an open of the same file has.
    assert_eq!(
        streamed.metadata_revision,
        open(&path).unwrap().metadata_revision,
        "{name}"
    );
    (indexed, streamed)
}

fn with_metadata() -> ExtractionOptions {
    ExtractionOptions {
        preserve_metadata: true,
        ..ExtractionOptions::default()
    }
}

#[test]
fn streaming_writes_the_tree_of_an_opened_archive_for_the_conformance_tars() {
    for name in ["gnu.tar", "ustar.tar", "pax.tar", "gnu.tar.xz"] {
        let bytes = corpus(name);
        for options in [ExtractionOptions::default(), with_metadata()] {
            let mut both = vec![same_tree(name, &bytes, &options)];
            if !name.ends_with(".xz") {
                both.push(same_tree(&format!("{name}.gz"), &gzip(&bytes), &options));
            }
            for (indexed, streamed) in both {
                let report = &streamed.report;
                assert_eq!(report.entries_planned, indexed.entries_planned);
                assert_eq!(
                    report.completed_entries.len(),
                    indexed.completed_entries.len()
                );
                assert_eq!(report.files_written, indexed.files_written);
                assert_eq!(report.links_created, indexed.links_created);
                assert_eq!(report.directories_created, indexed.directories_created);
                assert_eq!(report.bytes_written, indexed.bytes_written);
                assert_eq!(report.metadata, indexed.metadata);
                assert_eq!(report.skipped, indexed.skipped);
                assert_eq!(report.warnings, indexed.warnings);
            }
        }
    }
}

#[test]
fn streaming_pairs_macos_metadata_as_an_opened_archive_does() {
    let tar_gz = unhex(MACOS_TAR_GZ);
    let mut tar = Vec::new();
    flate2::read::GzDecoder::new(&tar_gz[..])
        .read_to_end(&mut tar)
        .unwrap();
    for &choice in AppleDoubleChoice::AVAILABLE {
        for preserve in [false, true] {
            let options = ExtractionOptions {
                apple_double: choice,
                preserve_metadata: preserve,
                ..ExtractionOptions::default()
            };
            let (indexed, streamed) = same_tree("appledouble.tar.gz", &tar_gz, &options);
            assert_eq!(
                streamed.report.apple_double, indexed.apple_double,
                "{choice:?}"
            );
            same_tree("appledouble.tar", &tar, &options);
        }
    }
}

#[test]
fn members_under_macosx_and_members_without_their_item_are_settled_as_planned() {
    let metadata = build([0; 32], &[("com.example.x", b"x")], b"");
    let mut raw = Raw::default();
    raw.directory(Magic::Ustar, "__MACOSX/")
        .directory(Magic::Ustar, "__MACOSX/docs/")
        .file(Magic::Ustar, "__MACOSX/docs/._a.txt", &metadata)
        .directory(Magic::Ustar, "docs/")
        .file(Magic::Ustar, "docs/a.txt", b"a\n")
        // After its file, and for a file that is not in the archive.
        .file(Magic::Ustar, "docs/._b.txt", b"not metadata")
        .file(Magic::Ustar, "docs/b.txt", b"b\n")
        .file(Magic::Ustar, "docs/._c.txt", &metadata)
        .file(Magic::Ustar, "docs/._missing", &metadata)
        .file(Magic::Ustar, "docs/c.txt", b"c\n")
        // Two members for one file: neither is paired.
        .file(Magic::Ustar, "two/._d", &metadata)
        .file(Magic::Ustar, "__MACOSX/two/._d", &metadata)
        .file(Magic::Ustar, "two/d", b"d\n");
    let bytes = raw.end();
    for &choice in AppleDoubleChoice::AVAILABLE {
        let options = ExtractionOptions {
            apple_double: choice,
            ..ExtractionOptions::default()
        };
        let (indexed, streamed) = same_tree("sequestered.tar", &bytes, &options);
        assert_eq!(
            streamed.report.apple_double, indexed.apple_double,
            "{choice:?}"
        );
    }
}

#[test]
fn links_in_every_order_are_written_as_an_opened_archive_writes_them() {
    let mut raw = Raw::default();
    raw.link(b'1', "early", "late")
        .file(Magic::Ustar, "late", b"late\n")
        .file(Magic::Ustar, "a.txt", b"first\n")
        .link(b'1', "b", "a.txt")
        .link(b'1', "c", "b")
        .link(b'1', "self", "self")
        .directory(Magic::Ustar, "folder/")
        .link(b'1', "to-folder", "folder")
        .link(b'1', "to-nothing", "nowhere")
        .link(b'2', "sym", "a.txt")
        .link(b'1', "dir/hard", "sym")
        .link(b'2', "up", "../outside")
        .link(b'1', "hard-up", "up")
        .link(b'2', "dot", ".")
        .link(b'1', "forward-to-sym", "late-sym")
        .link(b'2', "late-sym", "late")
        .file(Magic::Ustar, "z.txt", b"last\n");
    let bytes = raw.end();
    let (indexed, streamed) = same_tree("links.tar", &bytes, &ExtractionOptions::default());
    for reason in [
        SkipReason::LinkUnresolved,
        SkipReason::LinkTargetOutside,
        SkipReason::Superseded,
    ] {
        let count = |report: &ExtractionReport| {
            let mut paths: Vec<_> = report
                .skipped
                .iter()
                .filter(|skipped| skipped.reason == reason)
                .map(|skipped| skipped.path.clone())
                .collect();
            paths.sort();
            paths
        };
        assert_eq!(count(&streamed.report), count(&indexed), "{reason:?}");
    }
    same_tree("links.tar.gz", &gzip(&bytes), &with_metadata());
}

#[test]
fn a_later_entry_with_the_same_name_replaces_the_earlier_one() {
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "a.txt", b"first\n")
        .link(b'1', "keep", "a.txt")
        .file(Magic::Ustar, "a.txt", b"second\n")
        .directory(Magic::Ustar, "d/")
        .file(Magic::Ustar, "d", b"now a file\n")
        .file(Magic::Ustar, "e", b"a file first\n")
        .directory(Magic::Ustar, "e/")
        .directory(Magic::Ustar, "f/")
        .file(Magic::Ustar, "f/inside", b"inside\n")
        .directory(Magic::Ustar, "f/")
        .link(b'2', "s", "a.txt")
        .file(Magic::Ustar, "s", b"no longer a link\n")
        .file(Magic::Ustar, "h", b"linked to itself\n")
        .link(b'1', "h", "h");
    let bytes = raw.end();
    let (indexed, streamed) = same_tree("appended.tar", &bytes, &with_metadata());
    let superseded = |report: &ExtractionReport| {
        report
            .skipped
            .iter()
            .filter(|skipped| skipped.reason == SkipReason::Superseded)
            .count()
    };
    assert_eq!(superseded(&streamed.report), superseded(&indexed));
}

#[test]
fn an_unsafe_path_stops_the_stream_with_the_refusal_of_an_opened_archive() {
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "first.txt", b"first\n")
        .file(Magic::Ustar, "../../escape.txt", b"outside\n")
        .file(Magic::Ustar, "last.txt", b"last\n");
    let folder = Folder::new();
    let path = folder.write("unsafe.tar", &raw.end());
    let refused = indexed(
        &path,
        &folder.path("indexed"),
        &ExtractionOptions::default(),
    )
    .unwrap_err();
    assert!(
        matches!(refused, ArchiveError::UnsafeEntryPath { .. }),
        "{refused:?}"
    );
    let output = folder.path("streamed");
    let stream = streamed(&path, &output, &ExtractionOptions::default()).unwrap();
    assert_eq!(stream.report.status, ExtractionStatus::Failed);
    assert_eq!(stream.report.error, Some(refused));
    // What came before is written; nothing leaves the destination.
    assert_eq!(fs::read(output.join("first.txt")).unwrap(), b"first\n");
    assert!(!output.join("last.txt").exists());
    assert!(!folder.path("escape.txt").exists());
    assert!(!folder.0.parent().unwrap().join("escape.txt").exists());
    assert!(stream.metadata_revision.is_empty());
}

#[test]
fn a_link_out_of_the_destination_is_not_created() {
    let mut raw = Raw::default();
    raw.link(b'2', "out", "/etc/passwd")
        .link(b'2', "up", "../../x")
        .link(b'2', "inner/after", "a/../../b")
        .file(Magic::Ustar, "out/through", b"written through the link?\n");
    let folder = Folder::new();
    let path = folder.write("links.tar", &raw.end());
    let index = indexed(
        &path,
        &folder.path("indexed"),
        &ExtractionOptions::default(),
    );
    let output = folder.path("streamed");
    let stream = streamed(&path, &output, &ExtractionOptions::default()).unwrap();
    // A path below a link collides with it, before anything is written in
    // an opened archive, and when it arrives here.
    let ArchiveError::PathCollision { path: collided, .. } = index.unwrap_err() else {
        panic!("a collision");
    };
    assert!(matches!(
        &stream.report.error,
        Some(ArchiveError::PathCollision { path, .. }) if *path == collided
    ));
    assert!(fs::symlink_metadata(output.join("out")).is_err());
    // Without the file below it, the refusals are the plan's.
    let mut raw = Raw::default();
    raw.link(b'2', "out", "/etc/passwd")
        .link(b'2', "up", "../../x")
        .link(b'2', "inner/after", "a/../../b");
    let (indexed, streamed) = same_tree("refused.tar", &raw.end(), &ExtractionOptions::default());
    assert_eq!(streamed.report.warnings, indexed.warnings);
    assert_eq!(streamed.report.links_created, 0);
}

#[test]
fn two_spellings_of_one_path_collide_as_in_a_plan() {
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "Readme.txt", b"one\n")
        .file(Magic::Ustar, "README.txt", b"two\n");
    let folder = Folder::new();
    let path = folder.write("case.tar", &raw.end());
    let index = indexed(
        &path,
        &folder.path("indexed"),
        &ExtractionOptions::default(),
    );
    let stream = streamed(
        &path,
        &folder.path("streamed"),
        &ExtractionOptions::default(),
    )
    .unwrap();
    assert_eq!(stream.report.error, Some(index.unwrap_err()));
    assert_eq!(stream.report.status, ExtractionStatus::Failed);
}

/// A TAR of three files, the second one large enough to cut in half.
fn three_files() -> Vec<u8> {
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "one.txt", b"one\n")
        .file(Magic::Ustar, "two.bin", &[7; 64 * 1024])
        .file(Magic::Ustar, "three.txt", b"three\n");
    raw.end()
}

#[test]
fn a_truncated_gzip_ends_the_stream_after_the_complete_entries() {
    let tar = three_files();
    let packed = gzip(&tar);
    // Cut inside the second file's data.
    let mut cut = packed.clone();
    cut.truncate(packed.len() / 2);
    let folder = Folder::new();
    let path = folder.write("cut.tar.gz", &cut);
    let index = folder.path("indexed");
    let planned = indexed(&path, &index, &ExtractionOptions::default()).unwrap();
    let output = folder.path("streamed");
    let stream = streamed(&path, &output, &ExtractionOptions::default()).unwrap();
    assert_eq!(items(&output, false), items(&index, false));
    assert_eq!(stream.report.status, planned.status);
    assert_eq!(stream.report.status, ExtractionStatus::Completed);
    assert_eq!(fs::read(output.join("one.txt")).unwrap(), b"one\n");
    // No part of the cut file is left.
    assert!(!output.join("two.bin").exists());
    assert!(stream.report.incomplete.is_none());
    assert!(
        stream
            .report
            .warnings
            .iter()
            .any(|warning| warning.contains("damaged")),
        "{:?}",
        stream.report.warnings
    );

    // A damaged gzip trailer after every member.
    let mut trailer = packed.clone();
    let at = trailer.len() - 8;
    trailer[at] ^= 0xff;
    let path = folder.write("trailer.tar.gz", &trailer);
    let index = folder.path("indexed-trailer");
    let planned = indexed(&path, &index, &ExtractionOptions::default()).unwrap();
    let output = folder.path("trailer");
    let stream = streamed(&path, &output, &ExtractionOptions::default()).unwrap();
    assert_eq!(stream.report.status, planned.status);
    assert_eq!(fs::read(output.join("three.txt")).unwrap(), b"three\n");
    assert_eq!(items(&output, false), items(&index, false));

    // Damage before the first complete entry fails as an open fails, or is
    // left to the open, with nothing written.
    for (name, bytes) in [
        ("head.tar.gz", &packed[..20]),
        ("member.tar.gz", &packed[..60]),
    ] {
        let path = folder.write(name, bytes);
        not_written(&path, &folder.path(&format!("{name}-out")));
    }
}

/// Streaming writes nothing of `path`: it fails with the error an open
/// gives, or leaves the file to an open, which then decides.
fn not_written(path: &Path, output: &Path) {
    let options = ExtractionOptions::default();
    let cancel = CancellationToken::new();
    match streamed_with(path, output, &options, &cancel, &mut |_| {}) {
        Err(error) => assert_eq!(error, open(path).unwrap_err()),
        Ok(StreamedExtraction::NotStreamed(_)) => {}
        Ok(StreamedExtraction::Extracted(report)) => panic!("extracted: {report:?}"),
    }
    assert!(!output.exists());
}

#[test]
fn a_cancel_stops_the_stream_with_the_entries_before_it_written() {
    let folder = Folder::new();
    let path = folder.write("three.tar.gz", &gzip(&three_files()));
    let output = folder.path("out");
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    let extracted = streamed_with(
        &path,
        &output,
        &ExtractionOptions::default(),
        &cancel,
        &mut |sample| {
            if sample.current_entry == Some(1) {
                stop.cancel();
            }
        },
    )
    .unwrap();
    let StreamedExtraction::Extracted(stream) = extracted else {
        panic!("streamed");
    };
    assert_eq!(stream.report.status, ExtractionStatus::Cancelled);
    assert_eq!(stream.report.error, Some(ArchiveError::Cancelled));
    assert_eq!(stream.report.completed_entries, vec![0]);
    assert_eq!(fs::read(output.join("one.txt")).unwrap(), b"one\n");
    assert!(!output.join("three.txt").exists());
}

#[test]
fn the_free_space_reserve_stops_a_streamed_write() {
    let folder = Folder::new();
    let path = folder.write("three.tar", &three_files());
    let output = folder.path("out");
    let _space = test_space::set(FREE_SPACE_RESERVE + 1024 * 1024);
    let extracted = streamed_with(
        &path,
        &output,
        &ExtractionOptions::default(),
        &CancellationToken::new(),
        &mut |sample| {
            if sample.current_entry == Some(1) && sample.bytes_written == 4 {
                test_space::replace(FREE_SPACE_RESERVE - 1);
            }
        },
    )
    .unwrap();
    let StreamedExtraction::Extracted(stream) = extracted else {
        panic!("streamed");
    };
    let report = stream.report;
    assert_eq!(report.status, ExtractionStatus::Failed);
    assert!(
        matches!(
            report.error,
            Some(ArchiveError::InsufficientSpace { needed: None, .. })
        ),
        "{report:?}"
    );
    assert_eq!(report.incomplete.map(|entry| entry.entry_id), Some(1));
    assert_eq!(fs::read(output.join("one.txt")).unwrap(), b"one\n");
    assert!(!output.join("three.txt").exists());
}

#[test]
fn a_compressed_tar_is_read_once() {
    let mut raw = Raw::default();
    for index in 0..40 {
        // Data that does not compress, so that a second read would show.
        let data: Vec<u8> = (0..8192_u32)
            .map(|at| (at.wrapping_mul(2_654_435_761).wrapping_add(index) >> 13) as u8)
            .collect();
        raw.file(Magic::Ustar, &format!("dir/file-{index}.bin"), &data);
    }
    let tar = raw.end();
    let packed = gzip(&tar);
    let folder = Folder::new();
    let path = folder.write("big.tar.gz", &packed);
    let stream = streamed(&path, &folder.path("out"), &ExtractionOptions::default()).unwrap();
    assert_eq!(stream.report.status, ExtractionStatus::Completed);
    assert_eq!(stream.report.files_written, 40);
    // Every byte of the TAR is decoded once, and the file is read once,
    // with the first block read once more to recognize it.
    assert_eq!(stream.tar_bytes, tar.len() as u64);
    assert!(
        stream.bytes_read <= packed.len() as u64 + 512,
        "{} bytes read of {}",
        stream.bytes_read,
        packed.len()
    );
    assert!(stream.bytes_read >= packed.len() as u64);

    // A raw TAR is read once too.
    let path = folder.write("big.tar", &tar);
    let stream = streamed(&path, &folder.path("raw"), &ExtractionOptions::default()).unwrap();
    assert_eq!(stream.tar_bytes, tar.len() as u64);
    assert!(stream.bytes_read <= tar.len() as u64 + 512);
}

#[test]
fn only_a_whole_tar_into_a_new_folder_streams() {
    let folder = Folder::new();
    let tar = folder.write("three.tar", &three_files());
    let refused = |path: &Path, options: &ExtractionOptions| {
        matches!(
            streamed_with(
                path,
                &folder.path("never"),
                options,
                &CancellationToken::new(),
                &mut |_| {}
            )
            .unwrap(),
            StreamedExtraction::NotStreamed(_)
        )
    };
    fs::create_dir(folder.path("existing")).unwrap();
    for options in [
        ExtractionOptions {
            placement: Placement::ExistingDirectory,
            ..ExtractionOptions::default()
        },
        ExtractionOptions {
            flatten: true,
            ..ExtractionOptions::default()
        },
        ExtractionOptions {
            skip_empty_folders: true,
            ..ExtractionOptions::default()
        },
    ] {
        assert!(refused(&tar, &options));
    }
    // A ZIP, and a TAR after other bytes, are opened as usual.
    let zip = folder.write("not.zip", b"PK\x05\x06\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0");
    assert!(refused(&zip, &ExtractionOptions::default()));
    assert!(!folder.path("never").exists());
}

#[test]
fn a_damaged_first_header_writes_nothing() {
    let mut bytes = three_files();
    // The checksum no longer matches the header.
    bytes[0] = b'x';
    let folder = Folder::new();
    for (name, bytes) in [("bad.tar", bytes.clone()), ("bad.tar.gz", gzip(&bytes))] {
        let path = folder.write(name, &bytes);
        not_written(&path, &folder.path(&format!("{name}-out")));
    }
}
