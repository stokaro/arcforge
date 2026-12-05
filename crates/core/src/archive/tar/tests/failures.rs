//! Writes that must fail without leaving a file: a stage damaged after it
//! was written, which the read-back must find, and a creation canceled
//! while it writes. And an extraction that stops reading a compressed TAR
//! after the last member it needs.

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
                &plan(&[input]),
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
