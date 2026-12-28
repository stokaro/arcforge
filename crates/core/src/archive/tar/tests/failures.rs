//! Writes that must fail without leaving a file: a stage damaged after it
//! was written, which the read-back must find, and a creation canceled
//! while it writes. And an extraction that stops reading a compressed TAR
//! after the last member it needs, and one that reads it once although it
//! asks for folders after members that come later.

use std::collections::BTreeSet;
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::super::super::stream::StreamFormat;
use super::super::super::{
    ArchiveEdits, ArchiveError, CancellationToken, CreatePhase, NO_STAGED_FILES, Renames,
    SaveTarget, StreamLimits, Utf8Conversions, begin_stream, create_archive, save_archive,
};
use super::super::TarVariant;
use super::super::write::before_next_verify;
use super::fixtures::{Folder, Magic, Raw, open};
use super::read::noise;
use super::write::{plan, tar_options};

static NO_CONVERSIONS: Utf8Conversions = Utf8Conversions::new();

/// How a test damages a written stage.
#[derive(Clone, Copy, Debug)]
enum Damage {
    /// One byte of the first file's data, or of the compressed stream,
    /// changed.
    Byte,
    /// The stage cut short: inside the first file's data, or before the
    /// compressed stream's end.
    Truncated,
}

impl Damage {
    fn apply(self, compressed: bool, stage: &fs::File) {
        let length = stage.metadata().unwrap().len();
        match self {
            Self::Byte => {
                // Raw: the first member's data starts after its header. The
                // byte is inverted: a compressed stream differs from run to
                // run, and a fixed value is sometimes the one already there.
                let at = if compressed { length / 2 } else { 600 };
                let mut handle = stage;
                let mut byte = [0];
                handle.seek(SeekFrom::Start(at)).unwrap();
                handle.read_exact(&mut byte).unwrap();
                handle.seek(SeekFrom::Start(at)).unwrap();
                handle.write_all(&[!byte[0]]).unwrap();
                handle.flush().unwrap();
            }
            Self::Truncated => stage
                .set_len(if compressed { length - 8 } else { 1024 })
                .unwrap(),
        }
    }
}

/// Nothing but `kept` is in `folder`: no published file, no stage.
fn only(folder: &Path, kept: &[&str]) {
    let mut names: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|item| item.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let mut kept: Vec<_> = kept.iter().map(|name| (*name).to_owned()).collect();
    kept.sort();
    assert_eq!(names, kept);
}

fn input(folder: &Folder) -> PathBuf {
    let input = folder.path("notes.txt");
    fs::write(&input, b"field notes\n".repeat(200)).unwrap();
    input
}

fn creation_with_progress(
    options: &crate::archive::CreateOptions,
    inputs: &[PathBuf],
    target: &Path,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(crate::archive::CreateProgress),
) -> Result<(), ArchiveError> {
    let limits = StreamLimits::default();
    if let crate::archive::CreateFormat::Tar(tar) = &options.format {
        crate::archive::inputs::tape::with_small_pages(|| {
            super::super::create_tar_report(inputs, target, tar, false, &limits, cancel, progress)
        })?;
    } else {
        create_archive(&plan(inputs), target, options, &limits, cancel, progress)?;
    }
    Ok(())
}

#[derive(Clone, Copy, Debug)]
enum Failure {
    ShortWrite,
    Sync,
    CancelWhileChecking,
    DestinationTaken,
}

#[test]
fn failed_creation_never_publishes_a_partial_archive_or_replaces_a_competitor() {
    use crate::archive::free_space::test_space::WRITE_LEFT;
    use crate::durable::FAIL_NEXT_SYNC;

    for options in [
        tar_options(TarVariant::Pax, None),
        tar_options(TarVariant::Pax, Some(StreamFormat::Gzip)),
        crate::archive::CreateOptions::default(),
    ] {
        for failure in [
            Failure::ShortWrite,
            Failure::Sync,
            Failure::CancelWhileChecking,
            Failure::DestinationTaken,
        ] {
            let source = Folder::new();
            let inputs = [input(&source), source.write("other.txt", b"second")];
            let output = Folder::new();
            let name = format!("package.{}", options.format.extension());
            let target = output.path(&name);
            let cancel = CancellationToken::new();
            let mut fired = false;
            let result = creation_with_progress(&options, &inputs, &target, &cancel, &mut |p| {
                if fired {
                    return;
                }
                match (failure, p.phase) {
                    (Failure::ShortWrite, CreatePhase::Writing) => WRITE_LEFT.set(Some(17)),
                    (Failure::Sync, CreatePhase::Writing) => FAIL_NEXT_SYNC.set(true),
                    (Failure::CancelWhileChecking, CreatePhase::Verifying)
                        if p.entries_done > 0 =>
                    {
                        cancel.cancel();
                    }
                    (Failure::DestinationTaken, CreatePhase::Publishing) => {
                        fs::write(&target, b"keep").unwrap();
                    }
                    _ => return,
                }
                fired = true;
            });
            assert!(fired, "{name} {failure:?}");
            let error = result.unwrap_err();
            assert!(WRITE_LEFT.take().is_none(), "{name} {failure:?}");
            assert!(!FAIL_NEXT_SYNC.take(), "{name} {failure:?}");
            if matches!(failure, Failure::CancelWhileChecking) {
                assert_eq!(error, ArchiveError::Cancelled, "{name}");
            }
            if matches!(failure, Failure::DestinationTaken) {
                assert_eq!(fs::read(&target).unwrap(), b"keep");
                only(&output.0, &[&name]);
            } else {
                only(&output.0, &[]);
            }
            assert_eq!(fs::read(&inputs[0]).unwrap(), b"field notes\n".repeat(200));
            assert_eq!(fs::read(&inputs[1]).unwrap(), b"second");
        }
    }
}

#[test]
fn a_changed_or_replaced_disk_input_of_a_spilled_plan_is_packed_as_it_is() {
    for replace in [false, true] {
        let source = Folder::new();
        let inputs = [input(&source), source.write("z.txt", b"second")];
        let output = Folder::new();
        let mut changed = false;
        creation_with_progress(
            &tar_options(TarVariant::Pax, None),
            &inputs,
            &output.path("notes.tar"),
            &CancellationToken::new(),
            &mut |p| {
                if p.phase == CreatePhase::Writing && !changed {
                    if replace {
                        fs::rename(&inputs[0], source.path("moved")).unwrap();
                        fs::write(&inputs[0], b"x".repeat(2400)).unwrap();
                    } else {
                        fs::write(&inputs[0], b"changed").unwrap();
                    }
                    changed = true;
                }
            },
        )
        .unwrap();
        assert!(changed);
        only(&output.0, &["notes.tar"]);
        let snapshot = open(&output.path("notes.tar")).unwrap();
        let wanted = if replace { 2400 } else { 7 };
        assert_eq!(snapshot.entries[0].size, wanted);
    }
}

#[test]
fn the_read_back_refuses_a_damaged_created_stage() {
    for compression in [None, Some(StreamFormat::Gzip), Some(StreamFormat::Xz)] {
        for damage in [Damage::Byte, Damage::Truncated] {
            let source = Folder::new();
            let input = input(&source);
            let output = Folder::new();
            let options = tar_options(TarVariant::Ustar, compression);
            let target = output.path(&format!("notes.{}", options.format.extension()));
            before_next_verify(move |stage| damage.apply(compression.is_some(), stage));
            let error = create_archive(
                &plan(std::slice::from_ref(&input)),
                &target,
                &options,
                &StreamLimits::default(),
                &CancellationToken::new(),
                &mut |_| {},
            )
            .unwrap_err();
            assert!(
                matches!(error, ArchiveError::InvalidArchive(_)),
                "{compression:?} {damage:?}: read-back must refuse the damaged stage"
            );
            only(&output.0, &[]);

            before_next_verify(move |stage| damage.apply(compression.is_some(), stage));
            let error = creation_with_progress(
                &options,
                &[input],
                &target,
                &CancellationToken::new(),
                &mut |_| {},
            )
            .unwrap_err();
            assert!(
                matches!(error, ArchiveError::InvalidArchive(_)),
                "{error:?}"
            );
            only(&output.0, &[]);
        }
    }
}

#[test]
fn the_read_back_refuses_a_damaged_saved_stage() {
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "notes.txt", &b"field notes\n".repeat(200))
        .file(Magic::Ustar, "other.txt", b"other\n");
    let tar = raw.end();
    for compression in [None, Some(StreamFormat::Gzip), Some(StreamFormat::Zstd)] {
        for damage in [Damage::Byte, Damage::Truncated] {
            let folder = Folder::new();
            let (name, bytes) = match compression {
                None => ("source.tar".to_owned(), tar.clone()),
                Some(format) => {
                    use super::super::super::stream::{CompressWriter, StreamWriteOptions};
                    let mut writer = CompressWriter::new(
                        &StreamWriteOptions {
                            format,
                            level: format.default_level().unwrap(),
                        },
                        Vec::new(),
                        None,
                    )
                    .unwrap();
                    writer.write_all(&tar).unwrap();
                    (
                        format!("source.tar.{}", format.extension()),
                        writer.finish().unwrap(),
                    )
                }
            };
            let path = folder.write(&name, &bytes);
            let source = open(&path).unwrap();
            let renamed = Renames::from([(source.entries[1].id, Arc::<str>::from("renamed.txt"))]);
            for target in [
                SaveTarget::NewFile(&folder.path("saved.tar")),
                SaveTarget::ReplaceSource,
            ] {
                before_next_verify(move |stage| damage.apply(compression.is_some(), stage));
                let error = save_archive(
                    &source,
                    ArchiveEdits {
                        removed: &BTreeSet::new(),
                        renamed: &renamed,
                        utf8: &NO_CONVERSIONS,
                        archive_comment: None,
                        new_folders: &super::super::super::editing::NO_NEW_FOLDERS,
                        files: &NO_STAGED_FILES,
                    },
                    target,
                    &StreamLimits::default(),
                    &CancellationToken::new(),
                )
                .unwrap_err();
                assert!(
                    matches!(error, ArchiveError::InvalidArchive(_)),
                    "{compression:?} {damage:?} {target:?}: {error:?}"
                );
                assert_eq!(fs::read(&path).unwrap(), bytes);
                only(&folder.0, &[&name]);
            }
        }
    }
}

#[test]
fn canceling_a_creation_while_it_writes_leaves_no_file() {
    for compression in [None, Some(StreamFormat::Gzip)] {
        let source = Folder::new();
        let inputs: Vec<_> = (0..4)
            .map(|index| {
                let path = source.path(&format!("part{index}.bin"));
                fs::write(&path, noise(2 << 20, index + 1)).unwrap();
                path
            })
            .collect();
        let output = Folder::new();
        let options = tar_options(TarVariant::Pax, compression);
        let target = output.path(&format!("parts.{}", options.format.extension()));
        let cancel = CancellationToken::new();
        let mut written_when_canceled = None;
        let error = create_archive(
            &plan(&inputs),
            &target,
            &options,
            &StreamLimits::default(),
            &cancel,
            &mut |progress| {
                if progress.phase == CreatePhase::Writing
                    && progress.bytes_done > 0
                    && written_when_canceled.is_none()
                {
                    written_when_canceled = Some(progress.bytes_done);
                    cancel.cancel();
                }
            },
        )
        .unwrap_err();
        assert_eq!(error, ArchiveError::Cancelled, "{compression:?}");
        let written = written_when_canceled.expect("canceled while writing");
        assert!(written < 8 << 20, "{compression:?}: {written}");
        only(&output.0, &[]);
    }
}

#[test]
fn an_extraction_stops_reading_after_its_last_member() {
    use super::super::super::stream::{CompressWriter, StreamWriteOptions};

    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "first.txt", b"first\n")
        .file(Magic::Ustar, "second.txt", b"second\n")
        .file(Magic::Ustar, "large.bin", &noise(16 << 20, 7));
    let mut writer = CompressWriter::new(
        &StreamWriteOptions {
            format: StreamFormat::Gzip,
            level: 1,
        },
        Vec::new(),
        None,
    )
    .unwrap();
    writer.write_all(&raw.end()).unwrap();
    let bytes = writer.finish().unwrap();
    let folder = Folder::new();
    let snapshot = open(&folder.write("large.tar.gz", &bytes)).unwrap();

    let read = |ids: &[u64]| {
        let mut stream = begin_stream(
            &snapshot,
            &StreamLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap();
        for &id in ids {
            let mut sink = Vec::new();
            stream.copy_entry(id, &mut sink, &mut |_| {}).unwrap();
        }
        stream.finish().unwrap().bytes_read
    };
    let length = bytes.len() as u64;
    // The first two members are in the first compressed blocks; the
    // decoder reads ahead a little, not the 16 MiB after them.
    let first = read(&[snapshot.entries[0].id, snapshot.entries[1].id]);
    assert!(first < length / 4, "read {first} of {length} bytes");
    // Reading the last member decodes to it.
    let last = read(&[snapshot.entries[2].id]);
    assert!(last > length / 2, "read {last} of {length} bytes");
}

/// A TAR.GZ laid out as tar on macOS writes it: the folders of a folder
/// first, then the contents of the last of them. `top/a`'s header gets
/// modification time `time`.
fn folders_first(time: u64, compression: flate2::Compression) -> Vec<u8> {
    use super::fixtures::Header;

    let mut raw = Raw::default();
    raw.directory(Magic::Ustar, "top/")
        .header(&Header::new(Magic::Ustar, b"top/a/", b'5', 0).octal(136, 12, time))
        .directory(Magic::Ustar, "top/b/")
        .file(Magic::Ustar, "top/b/y.bin", &noise(4 << 20, 1))
        .file(Magic::Ustar, "top/a/x.bin", &noise(4 << 20, 2));
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), compression);
    gzip.write_all(&raw.end()).unwrap();
    gzip.finish().unwrap()
}

/// The ids of `paths` in `snapshot`, in that order.
fn ids_of(snapshot: &super::super::super::ArchiveSnapshot, paths: &[&str]) -> Vec<u64> {
    paths
        .iter()
        .map(|path| {
            snapshot
                .entries
                .iter()
                .find(|entry| entry.name.display.trim_end_matches('/') == *path)
                .unwrap_or_else(|| panic!("{path} is listed"))
                .id
        })
        .collect()
}

/// An extraction that restores folder metadata asks for each folder just
/// before its contents, when the folder's header is behind the stream.
const SUBTREE_ORDER: [&str; 5] = ["top", "top/b", "top/b/y.bin", "top/a", "top/a/x.bin"];

#[test]
fn folders_asked_for_after_later_members_are_read_in_one_pass() {
    let bytes = folders_first(1_700_000_000, flate2::Compression::fast());
    let folder = Folder::new();
    let snapshot = open(&folder.write("folders-first.tar.gz", &bytes)).unwrap();
    let ids = ids_of(&snapshot, &SUBTREE_ORDER);
    let mut stream = begin_stream(
        &snapshot,
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    stream.preflight_entries(&mut ids.iter().copied()).unwrap();
    for &id in &ids {
        stream
            .copy_entry(id, &mut std::io::sink(), &mut |_| {})
            .unwrap();
    }
    let read = stream.finish().unwrap().bytes_read;
    // Decoding again from the start for "top/a" would read about 12 MiB.
    let length = bytes.len() as u64;
    assert!(read <= length, "read {read} of {length} bytes");
}

#[test]
fn a_folder_header_checked_in_passing_still_finds_a_change() {
    // Stored deflate blocks keep the length when one header byte changes,
    // and the time is set back, so only the header records show it.
    let bytes = folders_first(1_700_000_000, flate2::Compression::none());
    let changed = folders_first(1_700_000_001, flate2::Compression::none());
    assert_eq!(bytes.len(), changed.len());
    let folder = Folder::new();
    let path = folder.write("changed.tar.gz", &bytes);
    let snapshot = open(&path).unwrap();
    let ids = ids_of(&snapshot, &SUBTREE_ORDER);
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    let mut file = fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.write_all(&changed).unwrap();
    file.set_modified(modified).unwrap();
    drop(file);
    let mut stream = begin_stream(
        &snapshot,
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    stream.preflight_entries(&mut ids.iter().copied()).unwrap();
    let error = ids
        .iter()
        .find_map(|&id| {
            stream
                .copy_entry(id, &mut std::io::sink(), &mut |_| {})
                .err()
        })
        .expect("the changed header fails a read");
    assert_eq!(error, ArchiveError::SourceChanged);
}

#[test]
fn a_raw_tar_read_in_one_pass_still_finds_a_changed_header() {
    use super::fixtures::Header;

    // Eight small members, each read with its data in one read. The sixth
    // gets another time in place before the extraction starts: the length
    // stays and the file's time is set back, so only its header records
    // show it.
    let archive = |sixth_time: u64| {
        let mut raw = Raw::default();
        for index in 0..8_u64 {
            let name = format!("file-{index}.txt");
            let data = format!("data {index}\n");
            let time = if index == 5 {
                sixth_time
            } else {
                1_700_000_000
            };
            let header = Header::new(Magic::Ustar, name.as_bytes(), b'0', data.len() as u64)
                .octal(136, 12, time);
            raw.header(&header).data(data.as_bytes());
        }
        raw.end()
    };
    let bytes = archive(1_700_000_000);
    let changed = archive(1_700_000_001);
    assert_eq!(bytes.len(), changed.len());
    let folder = Folder::new();
    let path = folder.write("changed.tar", &bytes);
    let snapshot = open(&path).unwrap();
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    let mut file = fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.write_all(&changed).unwrap();
    file.set_modified(modified).unwrap();
    drop(file);
    let ids: Vec<u64> = snapshot.entries.iter().map(|entry| entry.id).collect();
    let mut stream = begin_stream(
        &snapshot,
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    stream.preflight_entries(&mut ids.iter().copied()).unwrap();
    for &id in &ids[..5] {
        let mut data = Vec::new();
        stream.copy_entry(id, &mut data, &mut |_| {}).unwrap();
        assert_eq!(data, format!("data {id}\n").into_bytes());
    }
    let error = stream
        .copy_entry(ids[5], &mut std::io::sink(), &mut |_| {})
        .unwrap_err();
    assert_eq!(error, ArchiveError::SourceChanged);
}

#[test]
fn a_raw_tar_header_changed_while_it_is_extracted_is_found() {
    use super::fixtures::Header;

    // Eight small members that fit in one read. The sixth header gets
    // another time in place after the first member was extracted, the
    // file's time set back: the header must be read again when its member
    // comes up, not taken from what an earlier read held.
    let archive = |sixth_time: u64| {
        let mut raw = Raw::default();
        for index in 0..8_u64 {
            let name = format!("file-{index}.txt");
            let data = format!("data {index}\n");
            let time = if index == 5 {
                sixth_time
            } else {
                1_700_000_000
            };
            let header = Header::new(Magic::Ustar, name.as_bytes(), b'0', data.len() as u64)
                .octal(136, 12, time);
            raw.header(&header).data(data.as_bytes());
        }
        raw.end()
    };
    let bytes = archive(1_700_000_000);
    let changed = archive(1_700_000_001);
    assert_eq!(bytes.len(), changed.len());
    let folder = Folder::new();
    let path = folder.write("changed.tar", &bytes);
    let snapshot = open(&path).unwrap();
    let ids: Vec<u64> = snapshot.entries.iter().map(|entry| entry.id).collect();
    let mut stream = begin_stream(
        &snapshot,
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    stream.preflight_entries(&mut ids.iter().copied()).unwrap();
    let mut data = Vec::new();
    stream.copy_entry(ids[0], &mut data, &mut |_| {}).unwrap();
    assert_eq!(data, b"data 0\n");
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    let mut file = fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.write_all(&changed).unwrap();
    file.set_modified(modified).unwrap();
    drop(file);
    for &id in &ids[1..5] {
        let mut data = Vec::new();
        stream.copy_entry(id, &mut data, &mut |_| {}).unwrap();
        assert_eq!(data, format!("data {id}\n").into_bytes());
    }
    let error = stream
        .copy_entry(ids[5], &mut std::io::sink(), &mut |_| {})
        .unwrap_err();
    assert_eq!(error, ArchiveError::SourceChanged);
}
