//! What a save of a compressed TAR keeps of its stream, what its review
//! lists before the save, and the streams whose TAR cannot be edited.

use std::collections::BTreeSet;
use std::fs;
use std::io::{Cursor, Write};
use std::sync::Arc;

use super::super::super::stream::{
    CompressWriter, DecodeBudget, GzipFields, KeptHeader, StreamFacts, StreamFormat,
    StreamWriteOptions, decode, lz4_tests, read_facts, write_gzip_header,
};
use super::super::super::{
    ArchiveCapability, ArchiveEdits, ArchiveSnapshot, CancellationToken, NO_STAGED_FILES,
    Publication, Renames, RewriteMetadataPreview, SaveTarget, StreamLimits, Utf8Conversions,
    preview_archive_rewrite, save_archive,
};
use super::super::recompress::{StreamPlan, written_header};
use super::super::session::Outer;
use super::fixtures::{Folder, Magic, Raw, open};

static NO_CONVERSIONS: Utf8Conversions = Utf8Conversions::new();

fn tar() -> Vec<u8> {
    let mut raw = Raw::default();
    raw.directory(Magic::Ustar, "docs/");
    raw.file(Magic::Ustar, "docs/readme.txt", b"hello tar\n");
    raw.file(Magic::Ustar, "docs/drop.txt", b"to be deleted\n");
    raw.end()
}

#[test]
fn a_tar_in_concatenated_lzip_opens_and_extracts_under_the_member_limit() {
    assert_tar_uses_concatenated_window_limit(StreamFormat::Lzip, "lz");
}

#[test]
fn a_tar_in_concatenated_xz_opens_and_extracts_under_the_block_limit() {
    assert_tar_uses_concatenated_window_limit(StreamFormat::Xz, "xz");
}

fn assert_tar_uses_concatenated_window_limit(format: StreamFormat, extension: &str) {
    use super::super::super::{
        ArchiveLimits, DecoderMemory, ExtractionLimits, ExtractionSelection, ExtractionStatus,
        FilenamePolicy, extract_archive, open_archive,
    };

    let folder = Folder::new();
    let data = b"long member with a small dictionary\n".repeat(70_000);
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "notes.txt", &data);
    let bytes = raw.end();
    let (header, contents) = bytes.split_at(512);
    let member = |dictionary, bytes: &[u8]| match format {
        StreamFormat::Lzip => {
            let mut options = lzma_rust2::LzipOptions::with_preset(1);
            options.lzma_options.dict_size = dictionary;
            let mut writer = lzma_rust2::LzipWriter::new(Vec::new(), options);
            writer.write_all(bytes).unwrap();
            writer.finish().unwrap()
        }
        StreamFormat::Xz => {
            let mut options = lzma_rust2::XzOptions::with_preset(1);
            options.lzma_options.dict_size = dictionary;
            let mut writer = lzma_rust2::XzWriter::new(Vec::new(), options).unwrap();
            writer.write_all(bytes).unwrap();
            writer.finish().unwrap()
        }
        _ => unreachable!("only XZ and lzip"),
    };
    let path = folder.path(&format!("notes.tar.{extension}"));
    fs::write(
        &path,
        [member(8 << 20, header), member(4 << 10, contents)].concat(),
    )
    .unwrap();
    let memory = DecoderMemory::Allowed(512 << 10);
    let cancel = CancellationToken::new();
    let snapshot = open_archive(
        &path,
        &FilenamePolicy::default(),
        &ArchiveLimits {
            decoder_memory: memory,
            ..ArchiveLimits::user_started()
        },
        &cancel,
    )
    .unwrap();
    let destination = folder.path("out");
    let report = extract_archive(
        &snapshot,
        &ExtractionSelection::All,
        &destination,
        &ExtractionLimits {
            stream: StreamLimits {
                decoder_memory: memory,
                ..StreamLimits::user_started()
            },
            ..ExtractionLimits::default()
        },
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(fs::read(destination.join("notes.txt")).unwrap(), data);
}

fn facts(format: StreamFormat, bytes: &[u8]) -> StreamFacts {
    let cancel = CancellationToken::new();
    read_facts(
        format,
        &mut Cursor::new(bytes),
        &DecodeBudget {
            max_output: u64::MAX,
            output_limit: "test output",
            max_input: bytes.len() as u64,
            input_limit: "test input",
            deadline: None,
            time_limit: "test time",
            cancel: &cancel,
            memory: crate::archive::DecoderMemory::Available,
            recorded_size: None,
        },
        &mut |_| {},
    )
    .unwrap()
}

/// The members, streams or frames `bytes` decode as.
fn members(format: StreamFormat, bytes: &[u8]) -> u64 {
    let cancel = CancellationToken::new();
    decode(
        format,
        &mut Cursor::new(bytes),
        &mut std::io::sink(),
        &DecodeBudget {
            max_output: u64::MAX,
            output_limit: "test output",
            max_input: bytes.len() as u64,
            input_limit: "test input",
            deadline: None,
            time_limit: "test time",
            cancel: &cancel,
            memory: crate::archive::DecoderMemory::Available,
            recorded_size: None,
        },
        &mut |_| {},
    )
    .unwrap()
    .members
}

fn compress(format: StreamFormat, level: u32, kept: Option<&KeptHeader>, data: &[u8]) -> Vec<u8> {
    // A kept gzip header's name and comment are copied from the stream
    // the open read them in, as a save copies them from its source.
    let mut sink = Vec::new();
    if let Some(gzip) = kept.and_then(|kept| kept.gzip.as_ref()) {
        write_gzip_header(
            &mut sink,
            gzip,
            level,
            &mut Cursor::new(gzip_source()),
            &CancellationToken::new(),
        )
        .unwrap();
    }
    let mut writer =
        CompressWriter::new(&StreamWriteOptions { format, level }, sink, kept).unwrap();
    writer.write_all(data).unwrap();
    writer.finish().unwrap()
}

fn rename_readme(snapshot: &ArchiveSnapshot) -> Renames {
    let id = snapshot
        .entries
        .iter()
        .find(|entry| entry.name.display == "docs/readme.txt")
        .unwrap()
        .id;
    Renames::from([(id, Arc::<str>::from("docs/read me.txt"))])
}

fn edits<'a>(renamed: &'a Renames) -> ArchiveEdits<'a> {
    static NONE: BTreeSet<u64> = BTreeSet::new();
    ArchiveEdits {
        removed: &NONE,
        renamed,
        utf8: &NO_CONVERSIONS,
        archive_comment: None,
        new_folders: &super::super::super::editing::NO_NEW_FOLDERS,
        files: &NO_STAGED_FILES,
    }
}

/// The review of renaming `docs/readme.txt` in `bytes` into a new file,
/// then the saved file, read back.
fn review_and_save(name: &str, bytes: &[u8]) -> (RewriteMetadataPreview, Vec<u8>) {
    let folder = Folder::new();
    let path = folder.write(name, bytes);
    let snapshot = open(&path).unwrap();
    let renamed = rename_readme(&snapshot);
    let target = folder.path(&format!("saved-{name}"));
    let review = preview_archive_rewrite(
        &snapshot,
        edits(&renamed),
        SaveTarget::NewFile(&target),
        &StreamLimits::user_started(),
        &CancellationToken::new(),
    )
    .unwrap();
    let saved = save_archive(
        &snapshot,
        edits(&renamed),
        SaveTarget::NewFile(&target),
        &StreamLimits::user_started(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert!(
        saved
            .snapshot
            .entries
            .iter()
            .any(|entry| entry.name.display == "docs/read me.txt")
    );
    (review, fs::read(&target).unwrap())
}

fn changes(review: &RewriteMetadataPreview) -> Vec<&str> {
    review
        .stream
        .as_ref()
        .unwrap()
        .changes
        .iter()
        .map(|change| change.property.as_str())
        .collect()
}

/// A gzip member of the test TAR with a file name, a comment, a time, an
/// extra field and an operating system in its header, as flate2 writes it.
fn gzip_source() -> Vec<u8> {
    let mut encoder = flate2::GzBuilder::new()
        .filename(b"notes.tar".to_vec())
        .comment(b"field notes, \xe9t\xe9".to_vec())
        .mtime(1_700_000_000)
        .extra(b"AF\x04\x00kept".to_vec())
        .operating_system(3)
        .write(Vec::new(), flate2::Compression::best());
    encoder.write_all(&tar()).unwrap();
    encoder.finish().unwrap()
}

/// The header of [`gzip_source`], as an open reads it.
fn gzip_header() -> GzipFields {
    facts(StreamFormat::Gzip, &gzip_source())
        .header
        .gzip
        .unwrap()
}

/// The review's account of what a save writes is the header the writer
/// writes: each case is encoded and its header read back. A save writes
/// Zstandard at level 1, whose header does not depend on the input.
#[test]
fn the_planned_stream_header_is_the_one_written() {
    let data: Vec<u8> = (0..65_536_u32).map(|i| (i * 7 % 251) as u8).collect();
    for format in [
        StreamFormat::Gzip,
        StreamFormat::Zlib,
        StreamFormat::Bzip2,
        StreamFormat::Xz,
        StreamFormat::Lzip,
        StreamFormat::Zstd,
    ] {
        for level in format.levels().unwrap() {
            if format == StreamFormat::Zstd && level > 1 {
                continue;
            }
            let mut cases = vec![KeptHeader::default()];
            match format {
                StreamFormat::Gzip => cases.push(KeptHeader {
                    gzip: Some(gzip_header()),
                    ..KeptHeader::default()
                }),
                StreamFormat::Xz if level == 0 || level == 6 => {
                    for check in [1, 4, 10] {
                        for dictionary in [Some(64 << 10), Some(3 << 20), Some(64 << 20), None] {
                            cases.push(KeptHeader {
                                xz_check: Some(check),
                                dictionary,
                                ..KeptHeader::default()
                            });
                        }
                    }
                }
                StreamFormat::Lzip if level == 0 || level == 6 => {
                    for dictionary in [64 << 10, 3 << 20, 64 << 20] {
                        cases.push(KeptHeader {
                            dictionary: Some(dictionary),
                            ..KeptHeader::default()
                        });
                    }
                }
                _ => {}
            }
            for kept in cases {
                let bytes = compress(format, level, Some(&kept), &data);
                let mut read = facts(format, &bytes).header;
                if let Some(gzip) = &mut read.gzip
                    && kept.gzip.is_none()
                {
                    // The writer's own header: no name, no time.
                    assert_eq!((&gzip.name, gzip.modified), (&None, 0));
                }
                assert_eq!(
                    read,
                    written_header(format, level, &kept),
                    "{format:?} level {level} keeping {kept:?}"
                );
            }
        }
    }
}

#[test]
fn a_gzip_save_keeps_the_whole_header_and_asks_nothing() {
    let source = gzip_source();
    let header = gzip_header();
    assert_eq!(header.name.as_ref().unwrap().shown, b"notes.tar");
    assert_eq!(
        header.comment.as_ref().unwrap().shown,
        b"field notes, \xe9t\xe9"
    );

    let (review, saved) = review_and_save("notes.tar.gz", &source);
    let stream = review.stream.as_ref().unwrap();
    assert_eq!((stream.format, stream.level), (StreamFormat::Gzip, 9));
    assert!(stream.changes.is_empty(), "{:?}", stream.changes);
    for field in [
        "file name",
        "modification time",
        "comment",
        "extra field",
        "operating system 3",
        "extra flags 2",
    ] {
        assert!(stream.kept.iter().any(|kept| kept == field), "{field}");
    }
    assert_eq!(review.publication, Publication::NewFile);
    assert!(!review.needs_confirmation());
    assert_eq!(
        facts(StreamFormat::Gzip, &saved).header.gzip,
        facts(StreamFormat::Gzip, &source).header.gzip
    );
}

/// A gzip member whose name and comment are longer than the 1,024 bytes a
/// save kept before, with a full 64 KiB extra field: a header of about
/// 160 KB, more than the 70 KB a facts read took before.
fn gzip_with_long_header() -> Vec<u8> {
    let mut encoder = flate2::GzBuilder::new()
        .filename(long_text(b'n', 40_000))
        .comment(long_text(b'c', 50_000))
        .mtime(1_700_000_000)
        .extra(
            (0..65_535_u32)
                .map(|i| (i % 251) as u8 + 1)
                .collect::<Vec<_>>(),
        )
        .operating_system(3)
        .write(Vec::new(), flate2::Compression::best());
    encoder.write_all(&tar()).unwrap();
    encoder.finish().unwrap()
}

/// `length` bytes of text that are not all alike, without a zero byte.
fn long_text(first: u8, length: usize) -> Vec<u8> {
    (0..length)
        .map(|i| {
            if i % 97 == 0 {
                first
            } else {
                b'a' + (i % 26) as u8
            }
        })
        .collect()
}

/// The bytes of the gzip header that starts `member`: up to the zero byte
/// after its comment, the last field these tests write.
fn header_bytes(member: &[u8]) -> &[u8] {
    let header = facts(StreamFormat::Gzip, member).header.gzip.unwrap();
    let comment = header.comment.unwrap();
    &member[..(comment.offset + comment.length + 1) as usize]
}

#[test]
fn a_gzip_save_keeps_a_long_name_and_comment_byte_for_byte() {
    let source = gzip_with_long_header();
    let header = facts(StreamFormat::Gzip, &source).header.gzip.unwrap();
    let (name, comment) = (header.name.unwrap(), header.comment.unwrap());
    assert_eq!((name.length, comment.length), (40_000, 50_000));
    // Info shows the first 1,024 bytes of each.
    assert_eq!((name.shown.len(), comment.shown.len()), (1024, 1024));
    let shown = facts(StreamFormat::Gzip, &source).stored_name.unwrap();
    assert!(shown.ends_with('…') && shown.chars().count() == 1025);

    let (review, saved) = review_and_save("long.tar.gz", &source);
    assert!(changes(&review).is_empty(), "{:?}", changes(&review));
    assert!(!review.needs_confirmation());
    let stream = review.stream.as_ref().unwrap();
    for field in ["file name", "modification time", "comment", "extra field"] {
        assert!(stream.kept.iter().any(|kept| kept == field), "{field}");
    }
    assert!(header_bytes(&source).len() > 150_000);
    assert_eq!(header_bytes(&saved), header_bytes(&source));
    assert_eq!(
        facts(StreamFormat::Gzip, &saved).header.gzip,
        facts(StreamFormat::Gzip, &source).header.gzip
    );
    python_reads_gzip(&saved, header_bytes(&source), &tar_after_rename(&saved));
}

/// The TAR a saved gzip member holds, decoded by ArcForge, for Python to
/// compare its own decoding with.
fn tar_after_rename(saved: &[u8]) -> Vec<u8> {
    let cancel = CancellationToken::new();
    let mut tar = Vec::new();
    decode(
        StreamFormat::Gzip,
        &mut Cursor::new(saved),
        &mut tar,
        &DecodeBudget {
            max_output: u64::MAX,
            output_limit: "test output",
            max_input: saved.len() as u64,
            input_limit: "test input",
            deadline: None,
            time_limit: "test time",
            cancel: &cancel,
            memory: crate::archive::DecoderMemory::Available,
            recorded_size: None,
        },
        &mut |_| {},
    )
    .unwrap();
    tar
}

/// Python's gzip module reads `member` whole, passing the header and
/// checking the CRC-32 and size, and finds `tar` in it; and `member` starts
/// with `header`. Skipped with a message when Python 3 is not installed.
fn python_reads_gzip(member: &[u8], header: &[u8], tar: &[u8]) {
    let folder = Folder::new();
    let saved = folder.write("saved.tar.gz", member);
    let expected = folder.write("expected.tar", tar);
    let script = "import gzip, sys\n\
        data = open(sys.argv[1], 'rb').read()\n\
        expected = open(sys.argv[2], 'rb').read()\n\
        assert gzip.decompress(data) == expected\n\
        assert data[:int(sys.argv[3])] == open(sys.argv[4], 'rb').read()\n\
        print('ok')\n";
    let header_file = folder.write("header.bin", header);
    let output = match std::process::Command::new("python3")
        .arg("-I")
        .arg("-c")
        .arg(script)
        .arg(&saved)
        .arg(&expected)
        .arg(header.len().to_string())
        .arg(&header_file)
        .output()
    {
        Ok(output) => output,
        Err(error) => {
            eprintln!("skipping the Python gzip check: python3 did not start: {error}");
            return;
        }
    };
    assert!(
        // Python writes "ok\r\n" on Windows.
        output.status.success() && output.stdout.trim_ascii_end() == b"ok",
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn reading_a_long_gzip_header_reports_progress_and_stops_when_canceled() {
    let source = gzip_with_long_header();
    let budget = |cancel| DecodeBudget {
        max_output: 0,
        output_limit: "test output",
        max_input: u64::MAX,
        input_limit: "test input",
        deadline: None,
        time_limit: "test time",
        cancel,
        memory: crate::archive::DecoderMemory::Available,
        recorded_size: None,
    };
    let cancel = CancellationToken::new();
    let mut reported = Vec::new();
    let read = read_facts(
        StreamFormat::Gzip,
        &mut Cursor::new(&source),
        &budget(&cancel),
        &mut |bytes| reported.push(bytes),
    )
    .unwrap();
    assert_eq!(read.header.gzip.unwrap().comment.unwrap().length, 50_000);
    assert!(reported.len() > 2, "{reported:?}");
    assert!(reported.windows(2).all(|pair| pair[0] <= pair[1]));
    assert!(reported.last().copied().unwrap() > 150_000);

    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    let result = read_facts(
        StreamFormat::Gzip,
        &mut Cursor::new(&source),
        &budget(&cancel),
        &mut |bytes| {
            if bytes > 70_000 {
                stop.cancel();
            }
        },
    );
    assert_eq!(
        result.err(),
        Some(super::super::super::stream::StreamFailure::Cancelled)
    );
}

#[test]
fn xz_and_zstd_headers_the_open_could_not_read_are_reviewed() {
    let tar = tar();
    // An empty first stream: the first block header is in the second.
    let mut source = compress(StreamFormat::Xz, 6, None, b"");
    source.extend_from_slice(&compress(StreamFormat::Xz, 6, None, &tar));
    assert_eq!(facts(StreamFormat::Xz, &source).header.xz_filters, None);
    let (review, _) = review_and_save("empty-first.tar.xz", &source);
    assert_eq!(changes(&review), ["xz_block_header_unread", "members"]);
    assert_eq!(
        review.stream.as_ref().unwrap().changes[0].detail,
        "The first XZ block header could not be read before the save, so its filters and dictionary are not known. The save writes LZMA2 with a 8 MiB dictionary."
    );

    // An index larger than a facts read takes, as a stream of very many
    // blocks has, leaves the blocks unknown.
    let source = compress(StreamFormat::Xz, 6, None, &tar);
    let mut unknown = facts(StreamFormat::Xz, &source);
    unknown.header.xz_blocks = None;
    let plan = StreamPlan::new(&Outer {
        format: StreamFormat::Xz,
        facts: unknown,
        decoded: None,
        trailing: None,
        points: Default::default(),
    });
    assert_eq!(
        plan.review
            .changes
            .iter()
            .map(|change| change.property.as_str())
            .collect::<Vec<_>>(),
        ["xz_index_unread"]
    );

    // pzstd puts a skippable frame before each frame.
    let mut source = vec![0x50, 0x2a, 0x4d, 0x18, 4, 0, 0, 0, 1, 2, 3, 4];
    source.extend_from_slice(&zstd_declaring_size(&tar, 0x48));
    assert_eq!(facts(StreamFormat::Zstd, &source).header.zstd, None);
    let (review, _) = review_and_save("pzstd.tar.zst", &source);
    assert_eq!(
        changes(&review),
        ["zstd_header_unread", "zstd_skippable_frames"]
    );
}

/// A gzip member whose header has the FTEXT flag and a CRC-16, neither of
/// which flate2 writes.
fn gzip_with_header_crc(data: &[u8]) -> Vec<u8> {
    let mut header = vec![0x1f, 0x8b, 8, 0x03, 0, 0, 0, 0, 0, 3];
    let crc = crc32fast::hash(&header);
    header.extend_from_slice(&(crc as u16).to_le_bytes());
    let mut body = flate2::write::DeflateEncoder::new(header, flate2::Compression::default());
    body.write_all(data).unwrap();
    let mut member = body.finish().unwrap();
    member.extend_from_slice(&crc32fast::hash(data).to_le_bytes());
    member.extend_from_slice(&(data.len() as u32).to_le_bytes());
    member
}

#[test]
fn what_a_gzip_save_cannot_keep_is_reviewed_first() {
    let tar = tar();
    let (first, second) = tar.split_at(1024);
    let mut source = gzip_with_header_crc(first);
    source.extend_from_slice(&compress(StreamFormat::Gzip, 6, None, second));

    let (review, saved) = review_and_save("crc.tar.gz", &source);
    assert_eq!(
        changes(&review),
        ["gzip_text_flag", "gzip_header_crc", "members"]
    );
    assert!(review.needs_confirmation());
    let detail = &review.stream.as_ref().unwrap().changes[2].detail;
    assert!(detail.contains("The 2 gzip members become one"), "{detail}");
    assert_eq!(members(StreamFormat::Gzip, &saved), 1);
    assert!(
        !facts(StreamFormat::Gzip, &saved)
            .header
            .gzip
            .unwrap()
            .header_crc
    );
}

#[test]
fn an_xz_save_keeps_its_check_and_dictionary() {
    for (check, id, name) in [
        (lzma_rust2::CheckType::Crc32, 1, "check CRC-32"),
        (lzma_rust2::CheckType::Sha256, 10, "check SHA-256"),
    ] {
        let mut options = lzma_rust2::XzOptions::with_preset(6);
        options.set_check_sum_type(check);
        options.lzma_options.dict_size = 1 << 20;
        let mut writer = lzma_rust2::XzWriter::new(Vec::new(), options).unwrap();
        writer.write_all(&tar()).unwrap();
        let source = writer.finish().unwrap();
        let (review, saved) = review_and_save("notes.tar.xz", &source);
        let stream = review.stream.as_ref().unwrap();
        assert!(stream.changes.is_empty(), "{:?}", stream.changes);
        assert!(stream.kept.iter().any(|kept| kept == name), "{name}");
        assert!(stream.kept.iter().any(|kept| kept == "dictionary 1 MiB"));
        let written = facts(StreamFormat::Xz, &saved).header;
        assert_eq!(
            (written.xz_check, written.dictionary),
            (Some(id), Some(1 << 20))
        );
    }
}

/// Set the LZMA2 dictionary byte of the first XZ block to `byte`, and the
/// block header's CRC-32 to match.
fn set_xz_dictionary(bytes: &mut [u8], byte: u8) {
    let size = (usize::from(bytes[12]) + 1) * 4;
    let header = &mut bytes[12..12 + size];
    // Flags 0 (one filter, no sizes), filter 0x21, one property byte.
    assert_eq!(&header[1..4], [0, 0x21, 1]);
    header[4] = byte;
    let crc = crc32fast::hash(&header[..size - 4]);
    header[size - 4..].copy_from_slice(&crc.to_le_bytes());
}

#[test]
fn xz_filters_and_a_larger_dictionary_are_reviewed_first() {
    let mut options = lzma_rust2::XzOptions::with_preset(6);
    options.filters = vec![lzma_rust2::FilterConfig::new_bcj_x86(0)];
    let mut writer = lzma_rust2::XzWriter::new(Vec::new(), options).unwrap();
    writer.write_all(&tar()).unwrap();
    let (review, saved) = review_and_save("x86.tar.xz", &writer.finish().unwrap());
    assert_eq!(changes(&review), ["xz_filters"]);
    let detail = &review.stream.as_ref().unwrap().changes[0].detail;
    assert_eq!(
        detail,
        "The XZ filters change from x86 BCJ, LZMA2 to LZMA2."
    );
    assert_eq!(
        facts(StreamFormat::Xz, &saved).header.xz_filters,
        Some(vec![0x21])
    );

    // xz -9's 64 MiB dictionary, recorded in a stream written with a small
    // one: the save writes the largest dictionary the writer uses.
    let mut options = lzma_rust2::XzOptions::with_preset(6);
    options.lzma_options.dict_size = 1 << 20;
    let mut writer = lzma_rust2::XzWriter::new(Vec::new(), options).unwrap();
    writer.write_all(&tar()).unwrap();
    let mut source = writer.finish().unwrap();
    set_xz_dictionary(&mut source, 28);
    assert_eq!(
        facts(StreamFormat::Xz, &source).header.dictionary,
        Some(64 << 20)
    );
    let (review, saved) = review_and_save("x9.tar.xz", &source);
    assert_eq!(changes(&review), ["dictionary"]);
    assert!(review.needs_confirmation());
    assert_eq!(
        review.stream.as_ref().unwrap().changes[0].detail,
        "The dictionary changes from 64 MiB to 8 MiB, the largest the writer uses."
    );
    assert_eq!(
        facts(StreamFormat::Xz, &saved).header.dictionary,
        Some(8 << 20)
    );

    // Blocks of a set size, as xz -T writes them, become one block.
    let mut raw = Raw::default();
    raw.directory(Magic::Ustar, "docs/");
    raw.file(
        Magic::Ustar,
        "docs/readme.txt",
        b"hello tar
",
    );
    raw.file(Magic::Ustar, "docs/big.bin", &vec![7; 64 << 10]);
    let mut options = lzma_rust2::XzOptions::with_preset(1);
    options.lzma_options.dict_size = 4096;
    options.block_size = std::num::NonZeroU64::new(16 << 10);
    let mut writer = lzma_rust2::XzWriter::new(Vec::new(), options).unwrap();
    writer.write_all(&raw.end()).unwrap();
    let source = writer.finish().unwrap();
    let blocks = facts(StreamFormat::Xz, &source).header.xz_blocks.unwrap();
    assert!(blocks > 1, "{blocks}");
    let (review, saved) = review_and_save("blocks.tar.xz", &source);
    assert_eq!(changes(&review), ["xz_blocks"]);
    assert_eq!(
        review.stream.as_ref().unwrap().changes[0].detail,
        format!(
            "The {blocks} XZ blocks become one, which xz cannot split between threads to decode."
        )
    );
    assert_eq!(facts(StreamFormat::Xz, &saved).header.xz_blocks, Some(1));
}

#[test]
fn bzip2_and_zlib_saves_keep_their_level() {
    let source = compress(StreamFormat::Bzip2, 1, None, &tar());
    let (review, saved) = review_and_save("notes.tar.bz2", &source);
    let stream = review.stream.as_ref().unwrap();
    assert!(stream.changes.is_empty(), "{:?}", stream.changes);
    assert_eq!(stream.level, 1);
    assert_eq!(&saved[..4], b"BZh1");

    for (level, flg) in [(1, 0x01), (2, 0x5e), (6, 0x9c), (9, 0xda)] {
        let source = compress(StreamFormat::Zlib, level, None, &tar());
        assert_eq!(&source[..2], [0x78, flg]);
        let (review, saved) = review_and_save("notes.tar.zz", &source);
        assert!(review.stream.as_ref().unwrap().changes.is_empty());
        assert_eq!(&saved[..2], [0x78, flg], "level {level}");
    }
}

/// A Zstandard frame from the writer, with the content size `tar_len`
/// declared in its header and its window descriptor set to `window`.
fn zstd_declaring_size(tar: &[u8], window: u8) -> Vec<u8> {
    let frame = compress(StreamFormat::Zstd, 1, None, tar);
    assert_eq!(&frame[4..6], [0x04, 0x38], "the writer's header changed");
    let mut bytes = frame[..4].to_vec();
    // Frame_Content_Size_flag 2: a 4-byte size after the window byte.
    bytes.extend_from_slice(&[0x84, window]);
    bytes.extend_from_slice(&(tar.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&frame[6..]);
    bytes
}

#[test]
fn zstd_saves_review_the_content_size_window_and_skippable_frames() {
    let tar = tar();
    let own = compress(StreamFormat::Zstd, 1, None, &tar);
    let (review, _) = review_and_save("own.tar.zst", &own);
    assert!(changes(&review).is_empty());
    assert!(!review.needs_confirmation());

    // A seek table or index another tool keeps in a skippable frame.
    let mut source = zstd_declaring_size(&tar, 0x48);
    source.extend_from_slice(&[0x5e, 0x2a, 0x4d, 0x18, 3, 0, 0, 0, 1, 2, 3]);
    assert_eq!(
        facts(StreamFormat::Zstd, &source).header.zstd,
        Some((0x84, Some(0x48)))
    );
    let (review, saved) = review_and_save("cli.tar.zst", &source);
    assert_eq!(
        changes(&review),
        ["zstd_content_size", "zstd_window", "zstd_skippable_frames"]
    );
    let details: Vec<_> = review
        .stream
        .as_ref()
        .unwrap()
        .changes
        .iter()
        .map(|change| change.detail.as_str())
        .collect();
    assert_eq!(
        details[1],
        "The Zstandard window changes from 512 KiB to 128 KiB."
    );
    assert_eq!(
        details[2],
        "1 Zstandard skippable frame with data outside the TAR is not written again."
    );
    assert_eq!(
        facts(StreamFormat::Zstd, &saved).header.zstd,
        Some((0x04, Some(0x38)))
    );
}

/// The source is opened, its delete, rename and save are off with the
/// reason, and a save is refused without writing.
fn editing_is_off(name: &str, bytes: &[u8], reason: &str) {
    let folder = Folder::new();
    let path = folder.write(name, bytes);
    let snapshot = open(&path).unwrap();
    assert_eq!(snapshot.entries.len(), 3, "{name}");
    let capabilities = snapshot.capabilities();
    for capability in [
        ArchiveCapability::Delete,
        ArchiveCapability::Rename,
        ArchiveCapability::SaveCopy,
    ] {
        assert!(!capabilities.supports(capability), "{name}: {capability:?}");
    }
    assert!(
        snapshot
            .warnings
            .iter()
            .any(|warning| warning.starts_with("Editing is turned off") && warning.contains(reason)),
        "{name}: the warning must explain why editing is disabled"
    );
    let renamed = rename_readme(&snapshot);
    let target = folder.path("saved.tar");
    assert!(
        save_archive(
            &snapshot,
            edits(&renamed),
            SaveTarget::NewFile(&target),
            &StreamLimits::user_started(),
            &CancellationToken::new(),
        )
        .is_err(),
        "{name}"
    );
    assert!(!target.exists(), "{name}");
    assert_eq!(fs::read(&path).unwrap(), bytes, "{name}");
}

#[test]
fn compress_lzma_and_data_after_the_stream_turn_editing_off() {
    let tar = tar();
    editing_is_off(
        "notes.tar.Z",
        &super::read::unix_compress(&tar),
        "does not write Unix compress (.Z) streams",
    );
    editing_is_off(
        "notes.tar.lz4",
        &lz4_tests::Writer::default().frame(&tar),
        "does not write LZ4 streams",
    );
    // A long skippable frame hides from the detection which format follows it.
    let mut skippable = 0x184d_2a50_u32.to_le_bytes().to_vec();
    skippable.extend(700_u32.to_le_bytes());
    skippable.resize(708, 0);
    skippable.extend(lz4_tests::Writer::default().frame(&tar));
    for name in ["notes.tar.zst", "notes.bin"] {
        editing_is_off(name, &skippable, "does not write LZ4 streams");
    }
    let mut lzma = Vec::new();
    let mut writer = lzma_rust2::LzmaWriter::new(
        &mut lzma,
        &lzma_rust2::LzmaOptions::with_preset(6),
        true,
        false,
        Some(tar.len() as u64),
    )
    .unwrap();
    writer.write_all(&tar).unwrap();
    writer.finish().unwrap();
    editing_is_off(
        "notes.tar.lzma",
        &lzma,
        "does not write LZMA (.lzma) streams",
    );
    for format in [StreamFormat::Gzip, StreamFormat::Xz, StreamFormat::Zstd] {
        let mut bytes = compress(format, format.default_level().unwrap(), None, &tar);
        bytes.extend_from_slice(b"appended by another tool");
        editing_is_off(
            &format!("trailing.tar.{}", format.extension()),
            &bytes,
            "follows it, and a save would lose it",
        );
    }
}
