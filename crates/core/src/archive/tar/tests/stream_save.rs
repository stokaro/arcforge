//! What a save of a compressed TAR keeps of its stream, what its review
//! lists before the save, and the streams whose TAR cannot be edited.

use std::collections::BTreeSet;
use std::fs;
use std::io::{Cursor, Write};
use std::sync::Arc;

use super::super::super::stream::{
    CompressWriter, DecodeBudget, GzipFields, KeptHeader, StreamFacts, StreamFormat,
    StreamWriteOptions, decode, read_facts,
};
use super::super::super::{
    ArchiveCapability, ArchiveEdits, ArchiveSnapshot, CancellationToken, NO_STAGED_FILES,
    Publication, Renames, RewriteMetadataPreview, SaveTarget, StreamLimits, Utf8Conversions,
    preview_archive_rewrite, save_archive,
};
use super::super::recompress::written_header;
use super::fixtures::{Folder, Magic, Raw, open};

static NO_CONVERSIONS: Utf8Conversions = Utf8Conversions::new();

fn tar() -> Vec<u8> {
    let mut raw = Raw::default();
    raw.directory(Magic::Ustar, "docs/");
    raw.file(Magic::Ustar, "docs/readme.txt", b"hello tar\n");
    raw.file(Magic::Ustar, "docs/drop.txt", b"to be deleted\n");
    raw.end()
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
        },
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
        },
        &mut |_| {},
    )
    .unwrap()
    .members
}

fn compress(format: StreamFormat, level: u32, kept: Option<&KeptHeader>, data: &[u8]) -> Vec<u8> {
    let mut writer =
        CompressWriter::new(&StreamWriteOptions { format, level }, Vec::new(), kept).unwrap();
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

fn gzip_header() -> GzipFields {
    GzipFields {
        name: Some(b"notes.tar".to_vec()),
        comment: Some(b"field notes, \xe9t\xe9".to_vec()),
        modified: 1_700_000_000,
        extra: Some(b"AF\x04\x00kept".to_vec()),
        os: 3,
        xfl: 2,
        text: false,
        header_crc: false,
        complete: true,
    }
}

/// The review's account of what a save writes is the header the writer
/// writes: each case is encoded and its header read back.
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
    let header = gzip_header();
    let mut encoder = flate2::GzBuilder::new()
        .filename(header.name.clone().unwrap())
        .comment(header.comment.clone().unwrap())
        .mtime(header.modified)
        .extra(header.extra.clone().unwrap())
        .operating_system(header.os)
        .write(Vec::new(), flate2::Compression::best());
    encoder.write_all(&tar()).unwrap();
    let source = encoder.finish().unwrap();
    assert_eq!(facts(StreamFormat::Gzip, &source).header.gzip, Some(header));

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

/// A gzip member with a header CRC-16 (FLG.FHCRC), which flate2 does not
/// write.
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
        "{name}: {:?}",
        snapshot.warnings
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
