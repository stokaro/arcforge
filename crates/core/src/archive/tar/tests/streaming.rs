//! Extract All into a new folder, read once (#871): the same tree as an
//! extraction from the opened archive, the same refusals, and a compressed
//! TAR decoded once.

use std::fs;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

use super::super::super::apple_double::build;
use super::super::super::extraction::test_names;
use super::super::super::free_space::test_space;
use super::super::super::members::test_support::{misses_the_rest, test};
use super::super::super::source::{OpenRequest, TraversalBudget, TraversalLimits};
use super::super::super::{
    AppleDoubleChoice, ArchiveError, ArchiveLimits, CancellationToken, ExtractionLimits,
    ExtractionOptions, ExtractionReport, ExtractionSelection, ExtractionStatus, FREE_SPACE_RESERVE,
    FilenamePolicy, NameChoice, Placement, SkipReason, StreamedExtraction, StreamedReport,
    TestOutcome, extract_archive_streaming, extract_archive_with,
};
use super::fixtures::{Folder, Magic, Raw, open};

#[path = "streaming_names.rs"]
mod names;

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
    streamed_within(
        path,
        output,
        options,
        &ExtractionLimits::default(),
        (cancel, progress),
    )
}

fn streamed_within(
    path: &Path,
    output: &Path,
    options: &ExtractionOptions,
    limits: &ExtractionLimits,
    (cancel, progress): (
        &CancellationToken,
        &mut dyn FnMut(super::super::super::ExtractionProgress),
    ),
) -> Result<StreamedExtraction, ArchiveError> {
    let policy = FilenamePolicy::default();
    let archive_limits = ArchiveLimits::default();
    let budget = TraversalBudget::new(TraversalLimits::default(), cancel);
    extract_archive_streaming(
        path,
        &OpenRequest::new(&policy, &archive_limits, &budget),
        output,
        options,
        limits,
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
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt as _;
                    let mode = stat.permissions().mode() & 0o7777;
                    line.push_str(&format!(" mode {mode:o}"));
                }
                // What has no time in the archive has the time it was made.
                let time = stat.modified().unwrap();
                let made = time.elapsed().is_ok_and(|age| age.as_secs() < 3600);
                if !made && (cfg!(unix) || !kind.is_dir()) {
                    line.push_str(&format!(" time {time:?}"));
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
        items(&stream, true),
        items(&index, true),
        "{name}: {streamed:?}"
    );
    assert_eq!(streamed.report.status, indexed.status, "{name}");
    // The names are the same on a disk that can have second names, where the
    // extraction looks at what is there.
    let second = folder.path("second");
    {
        let _names = test_names::second(&["SECOND~1"]);
        self::streamed(&path, &second, options).unwrap();
    }
    assert_eq!(
        items(&second, true),
        items(&index, true),
        "{name} on a disk with second names"
    );
    // The revision is the one an open of the same file has.
    assert_eq!(
        streamed.metadata_revision,
        open(&path).unwrap().metadata_revision,
        "{name}"
    );
    (indexed, streamed)
}

/// The names of the archive, or nothing.
fn strict() -> ExtractionOptions {
    ExtractionOptions {
        names: NameChoice::Stop,
        ..ExtractionOptions::default()
    }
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
fn a_path_out_of_the_destination_is_left_out_as_from_an_opened_archive() {
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "first.txt", b"first\n")
        .file(Magic::Ustar, "../../escape.txt", b"outside\n")
        .file(Magic::Ustar, "last.txt", b"last\n");
    let folder = Folder::new();
    let path = folder.write("unsafe.tar", &raw.end());
    let planned = indexed(
        &path,
        &folder.path("indexed"),
        &ExtractionOptions::default(),
    )
    .unwrap();
    let output = folder.path("streamed");
    let stream = streamed(&path, &output, &ExtractionOptions::default()).unwrap();
    assert_eq!(stream.report.status, ExtractionStatus::Completed);
    assert_eq!(stream.report.left_out(), 1);
    assert_eq!(stream.report.skipped, planned.skipped);
    assert_eq!(stream.report.warnings, planned.warnings);
    // The others are written; nothing leaves the destination.
    assert_eq!(fs::read(output.join("first.txt")).unwrap(), b"first\n");
    assert_eq!(fs::read(output.join("last.txt")).unwrap(), b"last\n");
    assert!(!folder.path("escape.txt").exists());
    assert!(!folder.0.parent().unwrap().join("escape.txt").exists());
}

#[test]
fn a_link_out_of_the_destination_is_not_created() {
    let mut raw = Raw::default();
    raw.link(b'2', "out", "/etc/passwd")
        .link(b'2', "up", "../../x")
        .link(b'2', "inner/after", "a/../../b")
        .file(Magic::Ustar, "out/through", b"written through the link?\n");
    let folder = Folder::new();
    let bytes = raw.end();
    let path = folder.write("links.tar", &bytes);
    // A path below a link collides with it, before anything is written.
    let index = indexed(&path, &folder.path("indexed"), &strict());
    assert!(matches!(index, Err(ArchiveError::PathCollision { .. })));
    assert!(!folder.path("indexed").exists());
    // With a new name for the folder it is written, and not through the link.
    let options = ExtractionOptions::default();
    let (indexed, streamed) = same_tree("links.tar", &bytes, &options);
    assert_eq!(streamed.report.changed_names, indexed.changed_names);
    assert_eq!(streamed.report.changed_names[0].written, "out (1)");
    assert_eq!(streamed.report.links_created, 0);
    // Without the file below it, the refusals are the plan's.
    let mut raw = Raw::default();
    raw.link(b'2', "out", "/etc/passwd")
        .link(b'2', "up", "../../x")
        .link(b'2', "inner/after", "a/../../b");
    let (indexed, streamed) = same_tree("refused.tar", &raw.end(), &ExtractionOptions::default());
    assert_eq!(streamed.report.warnings, indexed.warnings);
    assert_eq!(streamed.report.links_created, 0);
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

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "freebsd"))]
#[test]
fn cancel_after_metadata_keeps_the_written_tar_file_and_cleans_the_stage() {
    let folder = Folder::new();
    let mut raw = Raw::default();
    raw.directory(Magic::Ustar, "folder/")
        .file(Magic::Ustar, "folder/first", b"first")
        .file(Magic::Ustar, "folder/later", b"later");
    let path = folder.write("files.tar", &raw.end());
    let output = folder.path("out");
    let cancel = CancellationToken::new();
    let extraction = streamed_with(&path, &output, &with_metadata(), &cancel, &mut |progress| {
        if progress.current_entry == Some(2) {
            cancel.cancel();
        }
    })
    .unwrap();
    let StreamedExtraction::Extracted(stream) = extraction else {
        panic!("expected streaming extraction");
    };
    assert_eq!(stream.report.status, ExtractionStatus::Cancelled);
    assert_eq!(stream.report.files_written, 1);
    let restored = stream.report.metadata.unwrap();
    assert_eq!(restored.modification_times_restored, 1);
    assert_eq!(restored.permissions_restored, 1);
    assert_eq!(fs::read(output.join("folder/first")).unwrap(), b"first");
    assert_eq!(fs::read_dir(output.join("folder")).unwrap().count(), 1);
    assert_eq!(fs::read_dir(&output).unwrap().count(), 1);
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
        // Nothing may be written before every name is known to be right.
        strict(),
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

fn indexed_within(
    path: &Path,
    output: &Path,
    options: &ExtractionOptions,
    limits: &ExtractionLimits,
) -> Result<ExtractionReport, ArchiveError> {
    extract_archive_with(
        &open(path)?,
        &ExtractionSelection::All,
        output,
        options,
        limits,
        &CancellationToken::new(),
        &mut |_| {},
    )
}

/// Bytes that do not compress, so that a cut in a compressed copy falls
/// where it falls in the TAR.
fn noise(length: usize, seed: u32) -> Vec<u8> {
    (0..length as u32)
        .map(|at| (at.wrapping_add(seed).wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect()
}

#[test]
fn replacing_and_waiting_entries_take_work_in_proportion_to_their_number() {
    let metadata = build([0; 32], &[("com.example.x", b"x")], b"");
    let mut raw = Raw::default();
    // A FIFO named `p` again and again: each replaces the one before.
    let fifo = super::fixtures::Header::new(Magic::Ustar, b"p", b'6', 0);
    let replaced = 2_000;
    for _ in 0..replaced {
        raw.header(&fifo);
    }
    // Members that wait for their items, which come after all of them.
    let waiting = 1_000;
    for index in 0..waiting {
        raw.file(Magic::Ustar, &format!("._w{index}"), &metadata);
    }
    for index in 0..waiting {
        raw.file(Magic::Ustar, &format!("w{index}"), b"w\n");
    }
    let entries = replaced + 2 * waiting;
    let folder = Folder::new();
    let path = folder.write("repeated.tar", &raw.end());
    for &choice in AppleDoubleChoice::AVAILABLE {
        let options = ExtractionOptions {
            apple_double: choice,
            ..ExtractionOptions::default()
        };
        let output = folder.path(&format!("{choice:?}"));
        super::super::super::extraction::take_visits();
        let stream = streamed(&path, &output, &options).unwrap();
        let visits = super::super::super::extraction::take_visits();
        assert_eq!(stream.report.status, ExtractionStatus::Completed);
        // Each record and member is visited a few times, not once for
        // every entry after it.
        assert!(
            visits <= 8 * entries,
            "{choice:?}: {visits} visits for {entries} entries"
        );
    }
}

fn nested_cut_archive(folder: &Folder) -> PathBuf {
    let mut raw = Raw::default();
    raw.directory(Magic::Ustar, "dir/")
        .file(Magic::Ustar, "dir/first", b"first")
        .file(Magic::Ustar, "dir/large", &noise(512 * 1024, 17));
    let bytes = gzip(&raw.end());
    folder.write("damaged.tar.gz", &bytes[..bytes.len() * 3 / 4])
}

#[test]
fn a_damaged_stream_with_metadata_keeps_only_the_complete_file() {
    let folder = Folder::new();
    let output = folder.path("out");
    let stream = streamed(&nested_cut_archive(&folder), &output, &with_metadata()).unwrap();
    let report = &stream.report;
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert!(
        report
            .warnings
            .iter()
            .any(|message| message.contains("damaged"))
    );
    assert_eq!(report.bytes_written, 5);
    assert_eq!(report.files_written, 1);
    assert!(report.incomplete.is_none());
    assert_eq!(fs::read(output.join("dir/first")).unwrap(), b"first");
    assert!(!output.join("dir/large").exists());
    assert_eq!(fs::read_dir(output).unwrap().count(), 1);
}

#[cfg(unix)]
#[test]
fn a_damaged_stream_never_removes_a_replacement_or_follows_its_parent() {
    let folder = Folder::new();
    let path = nested_cut_archive(&folder);
    for replace_parent in [false, true] {
        let output = folder.path(if replace_parent { "parent" } else { "file" });
        let saved = output.join("kept");
        let target = output.join("dir/large");
        let mut changed = false;
        let result = streamed_with(
            &path,
            &output,
            &with_metadata(),
            &CancellationToken::new(),
            &mut |p| {
                if !changed && p.current_entry == Some(2) && p.bytes_written > 5 {
                    if replace_parent {
                        fs::rename(output.join("dir"), &saved).unwrap();
                        let other = folder.path("other");
                        fs::create_dir(&other).unwrap();
                        std::os::unix::fs::symlink(other, output.join("dir")).unwrap();
                    } else {
                        fs::rename(&target, &saved).unwrap();
                    }
                    fs::write(&target, b"replacement").unwrap();
                    changed = true;
                }
            },
        )
        .unwrap();
        assert!(changed);
        let StreamedExtraction::Extracted(stream) = result else {
            panic!("expected streaming extraction");
        };
        assert_eq!(stream.report.status, ExtractionStatus::Failed);
        assert_eq!(fs::read(&target).unwrap(), b"replacement");
    }
}

#[test]
fn damage_inside_the_first_member_leaves_the_file_to_the_open() {
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "deep/er/first.bin", &noise(100_000, 1))
        .file(Magic::Ustar, "second.txt", b"second\n");
    let tar = raw.end();
    let packed = gzip(&tar);
    let folder = Folder::new();
    // Cut inside the first file's data: raw, and where the compressed
    // copy decodes about 40,000 bytes of it.
    for (name, bytes) in [
        ("first.tar", &tar[..512 + 50_000]),
        ("first.tar.gz", &packed[..packed.len() * 4 / 10]),
    ] {
        let path = folder.write(name, bytes);
        not_written(&path, &folder.path(&format!("{name}-out")));
    }
}

#[test]
fn a_refusal_before_anything_is_written_leaves_no_folder() {
    // The first member is larger than the limit, in a folder made for it.
    let small = ExtractionLimits {
        stream: super::super::super::StreamLimits {
            max_entry_bytes: 16,
            ..ExtractionLimits::default().stream
        },
        ..ExtractionLimits::default()
    };
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "dir/large.txt", &[b'x'; 32]);
    let folder = Folder::new();
    let path = folder.write("large.tar", &raw.end());
    let output = folder.path("large-out");
    let refused = streamed_within(
        &path,
        &output,
        &ExtractionOptions::default(),
        &small,
        (&CancellationToken::new(), &mut |_| {}),
    );
    assert!(
        matches!(refused, Err(_) | Ok(StreamedExtraction::NotStreamed(_))),
        "{refused:?}"
    );
    assert!(!output.exists());
}

#[test]
fn a_later_entry_that_is_refused_leaves_the_earlier_one() {
    let small = ExtractionLimits {
        stream: super::super::super::StreamLimits {
            max_entry_bytes: 16,
            ..ExtractionLimits::default().stream
        },
        ..ExtractionLimits::default()
    };
    let mut too_large = Raw::default();
    too_large.file(Magic::Ustar, "a", b"precious");
    too_large.file(Magic::Ustar, "a", &[b'x'; 32]);
    let folder = Folder::new();
    let path = folder.write("too-large.tar", &too_large.end());
    let refused = indexed_within(
        &path,
        &folder.path("indexed"),
        &ExtractionOptions::default(),
        &small,
    )
    .unwrap_err();
    let output = folder.path("out");
    let StreamedExtraction::Extracted(stream) = streamed_within(
        &path,
        &output,
        &ExtractionOptions::default(),
        &small,
        (&CancellationToken::new(), &mut |_| {}),
    )
    .unwrap() else {
        panic!("not streamed");
    };
    let report = stream.report;
    assert_eq!(report.status, ExtractionStatus::Failed);
    assert_eq!(report.error, Some(refused));
    // The earlier entry stays written and reported.
    assert_eq!(fs::read(output.join("a")).unwrap(), b"precious");
    assert_eq!(report.files_written, 1);
    assert_eq!(report.bytes_written, 8);
    assert_eq!(report.completed_entries, vec![0]);
    assert_eq!(report.outputs, vec!["a".to_owned()]);
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
}

/// `skipped`, in one order.
fn sorted_skips(report: &ExtractionReport) -> Vec<String> {
    let mut skips: Vec<String> = report
        .skipped
        .iter()
        .map(|skipped| {
            format!(
                "{:?} {} {:?}",
                skipped.entry_id, skipped.path, skipped.reason
            )
        })
        .collect();
    skips.sort();
    skips
}

#[test]
fn a_replaced_entry_leaves_no_trace_in_the_report() {
    let metadata = |value: &[u8]| build([0; 32], &[("com.example.x", value)], b"");
    let mut raw = Raw::default();
    // A link that is refused, with a warning, then a file in its place.
    raw.link(b'2', "s", "../../outside")
        .file(Magic::Ustar, "s", b"a file now\n")
        .file(Magic::Ustar, "a", b"a longer first copy\n")
        .file(Magic::Ustar, "a", b"a\n")
        // Metadata for `x` twice: only the later member counts.
        .file(Magic::Ustar, "x", b"x\n")
        .file(Magic::Ustar, "._x", &metadata(b"first"))
        .file(Magic::Ustar, "._x", &metadata(b"second"))
        // One that waits for its item, replaced before the item comes.
        .file(Magic::Ustar, "._y", &metadata(b"first"))
        .file(Magic::Ustar, "._y", &metadata(b"second"))
        .file(Magic::Ustar, "y", b"y\n");
    let bytes = raw.end();
    for &choice in AppleDoubleChoice::AVAILABLE {
        for preserve_metadata in [false, true] {
            let options = ExtractionOptions {
                apple_double: choice,
                preserve_metadata,
                ..ExtractionOptions::default()
            };
            let (indexed, streamed) = same_tree("replaced.tar", &bytes, &options);
            let report = &streamed.report;
            let case = format!("{choice:?}, metadata {preserve_metadata}");
            assert_eq!(report.warnings, indexed.warnings, "{case}");
            assert_eq!(report.bytes_written, indexed.bytes_written, "{case}");
            assert_eq!(report.files_written, indexed.files_written, "{case}");
            assert_eq!(report.metadata, indexed.metadata, "{case}");
            assert_eq!(report.apple_double, indexed.apple_double, "{case}");
            assert_eq!(sorted_skips(report), sorted_skips(&indexed), "{case}");
            assert_eq!(
                report.completed_entries.len(),
                indexed.completed_entries.len(),
                "{case}"
            );
        }
    }
}

/// Many programs end a TAR without the two empty blocks, or with one, and
/// tar reads it as a whole archive.
#[test]
fn a_tar_without_its_empty_blocks_is_whole_in_both_extractions() {
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "one.txt", b"one\n")
        .file(Magic::Ustar, "two.txt", b"two\n");
    let tar = raw.end();
    let folder = Folder::new();
    for blocks in [0, 1] {
        let bytes = &tar[..4 * 512 + blocks * 512];
        for (name, bytes) in [
            (format!("end{blocks}.tar"), bytes.to_vec()),
            (format!("end{blocks}.tar.gz"), gzip(bytes)),
        ] {
            let path = folder.write(&name, &bytes);
            let options = ExtractionOptions::default();
            let planned =
                indexed(&path, &folder.path(&format!("{name}-indexed")), &options).unwrap();
            let output = folder.path(&format!("{name}-out"));
            let stream = streamed(&path, &output, &options).unwrap();
            for report in [&planned, &stream.report] {
                assert!(report.is_whole(), "{name}: {report:?}");
                assert_eq!(report.files_written, 2, "{name}");
                // A plain one can be the first volume of a set.
                let noted = report.warnings.len();
                assert_eq!(noted == 1, name == "end0.tar", "{:?}", report.warnings);
            }
            let snapshot = open(&path).unwrap();
            // A plain TAR has no checksums of its data.
            let expected = if name.ends_with(".gz") {
                TestOutcome::Verified
            } else {
                TestOutcome::Unverified
            };
            assert_eq!(test(&snapshot).outcome, expected, "{name}");
        }
    }
}

/// Less than a block of padding is where a header would be. GNU tar takes it
/// for the end too (#1071).
#[test]
fn padding_that_is_shorter_than_a_block_ends_a_tar() {
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "one.txt", b"one\n");
    let members = raw.bytes;
    let folder = Folder::new();
    for (padding, whole) in [
        (vec![0; 100], true),
        (vec![0x1a; 511], true),
        ([vec![0; 100], vec![b'x']].concat(), false),
    ] {
        let tar = [&members[..], &padding].concat();
        for (name, bytes) in [("end.tar", tar.clone()), ("end.tar.gz", gzip(&tar))] {
            let path = folder.write(name, &bytes);
            let options = ExtractionOptions::default();
            let planned = indexed(&path, &folder.path("planned"), &options).unwrap();
            let read_once = streamed(&path, &folder.path("streamed"), &options).unwrap();
            for report in [&planned, &read_once.report] {
                assert_eq!((report.files_written, report.is_whole()), (1, whole));
            }
            assert_eq!(planned.archive_damage, read_once.report.archive_damage);
            fs::remove_dir_all(folder.path("planned")).unwrap();
            fs::remove_dir_all(folder.path("streamed")).unwrap();
            let snapshot = open(&path).unwrap();
            let expected = match (whole, name) {
                (false, _) => TestOutcome::Damaged,
                (true, "end.tar") => TestOutcome::Unverified,
                (true, _) => TestOutcome::Verified,
            };
            assert_eq!(test(&snapshot).outcome, expected, "{name}");
            assert!(snapshot.warnings[0].contains(if whole { "padding" } else { "damaged" }));
        }
    }
}

/// A folder that only the file at the cut needed is not made, as a plan of
/// the opened archive has neither.
#[test]
fn a_cut_leaves_no_folder_that_only_the_last_file_needed() {
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "first.txt", b"first")
        .file(Magic::Ustar, "a/kept.txt", b"kept")
        .file(Magic::Ustar, "a/b/c/large.bin", &noise(64 * 1024, 5));
    let tar = raw.end();
    let folder = Folder::new();
    let path = folder.write("cut.tar", &tar[..tar.len() / 2]);
    let options = ExtractionOptions::default();
    let planned = indexed(&path, &folder.path("planned"), &options).unwrap();
    let report = streamed(&path, &folder.path("streamed"), &options)
        .unwrap()
        .report;
    assert_eq!((report.files_written, report.is_whole()), (2, false));
    assert_eq!(report.directories_created, planned.directories_created);
    for output in ["planned", "streamed"] {
        let folder = folder.path(output);
        assert!(folder.join("a/kept.txt").is_file() && !folder.join("a/b").exists());
    }
}

#[test]
fn damage_after_complete_members_is_reported_by_both_extractions() {
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "one.txt", b"one\n")
        .file(Magic::Ustar, "two.bin", &noise(64 * 1024, 2))
        .file(Magic::Ustar, "three.txt", b"three\n");
    let tar = raw.end();
    let packed = gzip(&tar);
    let mut trailer = packed.clone();
    let at = trailer.len() - 8;
    trailer[at] ^= 0xff;
    let folder = Folder::new();
    // Cut inside the second file's data, raw and compressed, and a damaged
    // gzip trailer after every member.
    for (name, bytes, doubt) in [
        ("cut.tar", &tar[..3 * 512 + 30_000], false),
        ("cut.tar.gz", &packed[..packed.len() / 2], false),
        ("trailer.tar.gz", &trailer[..], true),
    ] {
        // The checksum of the stream covers every file, so a wrong one can
        // be about any of them.
        let said = if doubt {
            ". The entries before it were extracted, but their contents can be wrong."
        } else {
            ". The entries before it were extracted."
        };
        let path = folder.write(name, bytes);
        let planned = indexed(
            &path,
            &folder.path(&format!("{name}-indexed")),
            &ExtractionOptions::default(),
        )
        .unwrap();
        let output = folder.path(&format!("{name}-out"));
        let stream = streamed(&path, &output, &ExtractionOptions::default()).unwrap();
        let report = &stream.report;
        assert_eq!(report.status, ExtractionStatus::Completed, "{name}");
        assert_eq!(planned.status, ExtractionStatus::Completed, "{name}");
        assert!(
            planned.warnings.iter().any(|warning| warning
                .starts_with("The archive is damaged at byte ")
                && warning.ends_with(said)),
            "{name}: {:?}",
            planned.warnings
        );
        assert_eq!(planned.contents_in_doubt, doubt, "{name}");
        assert_eq!(report.contents_in_doubt, doubt, "{name}");
        assert_eq!(report.warnings, planned.warnings, "{name}");
        // The archive can hold more, so neither is a whole one (#1066).
        assert!(!report.is_whole() && !planned.is_whole(), "{name}");
        assert_eq!(report.archive_damage, planned.archive_damage, "{name}");
        assert!(report.archive_damage.is_some(), "{name}");
        let snapshot = open(&path).unwrap();
        if doubt {
            // Also of one file that the user chose.
            let chosen = extract_archive_with(
                &snapshot,
                &ExtractionSelection::Entries(vec![0]),
                &folder.path("chosen"),
                &ExtractionOptions::default(),
                &ExtractionLimits::default(),
                &CancellationToken::new(),
                &mut |_| {},
            )
            .unwrap();
            assert!(chosen.contents_in_doubt && !chosen.is_whole());
            assert_eq!(chosen.warnings, planned.warnings);
        } else {
            misses_the_rest(&snapshot, 0);
        }
        // No byte of the cut file counts.
        assert_eq!(report.bytes_written, planned.bytes_written, "{name}");
        assert_eq!(report.files_written, planned.files_written, "{name}");
    }
}

/// A hard link names its file as the archive spells it, and both ways find it
/// by its place in the destination.
#[test]
fn hard_links_to_unclean_paths_are_found_alike_from_a_stream() {
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "x//c", b"one\n")
        .link(b'1', "same", "x//c")
        .link(b'1', "clean", "x/c")
        .file(Magic::Ustar, "/top", b"two\n")
        .link(b'1', "from-root", "/top")
        .link(b'1', "up-and-down", "x/../top")
        .file(Magic::Ustar, "../evil", b"evil\n")
        .link(b'1', "to-evil", "../evil");
    let folder = Folder::new();
    let path = folder.write("links.tar", &raw.end());
    let opened = folder.path("opened");
    let planned = indexed(&path, &opened, &ExtractionOptions::default()).unwrap();
    let output = folder.path("streamed");
    let stream = streamed(&path, &output, &ExtractionOptions::default()).unwrap();
    for (report, output) in [(&planned, &opened), (&stream.report, &output)] {
        for (name, data) in [
            ("x/c", b"one\n"),
            ("same", b"one\n"),
            ("clean", b"one\n"),
            ("top", b"two\n"),
            ("from-root", b"two\n"),
            ("up-and-down", b"two\n"),
        ] {
            assert_eq!(&fs::read(output.join(name)).unwrap(), data, "{name}");
        }
        let skipped: Vec<_> = (report.skipped.iter())
            .map(|output| (output.path.as_str(), output.reason))
            .collect();
        assert_eq!(
            skipped,
            [
                ("../evil", SkipReason::UnsafePath),
                ("to-evil", SkipReason::LinkUnresolved)
            ]
        );
        assert_eq!(report.left_out(), 2);
    }
    assert!(!folder.path("evil").exists());
}
