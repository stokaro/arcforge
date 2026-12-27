//! Single-file streams against the independent corpus in
//! `tests/fixtures/stream-corpus.txt`, which the reference tools wrote.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use super::super::memory::test_memory;
use super::super::source::{
    OpenRequest, SidecarPolicy, SidecarReference, TraversalBudget, TraversalLimits,
};
use super::super::{
    ArchiveError, ArchiveLimits, CancellationToken, CreateFormat, CreateOptions, DecoderMemory,
    ExtractionLimits, ExtractionSelection, ExtractionStatus, FilenamePolicy, InputLimits,
    IntegrityMode, MemoryLimit, NameProvenance, StreamLimits, TestOutcome, builtin_registry,
    create_archive, extract_archive, open_archive, plan_new_archive_inputs, preview_entry,
    test_archive,
};
use super::decode::{ZstdDictionary, ZstdFrame, decode_with};
use super::{
    DecodeBudget, Decoded, StreamFailure, StreamFormat, StreamWriteOptions, decode, read_facts,
};

const CORPUS: &str = include_str!("../../../../../tests/fixtures/stream-corpus.txt");
/// The dictionary the corpus's `zstd/dictionary.zst` names, another one,
/// and a frame compressed with the first, from the reference tool (#380).
const DICTIONARIES: &str = include_str!("../../../../../tests/fixtures/zstd-dictionary.txt");

struct Fixture {
    name: &'static str,
    payload: &'static str,
    expected: &'static str,
    bytes: Vec<u8>,
}

struct Corpus {
    payloads: BTreeMap<&'static str, (u64, &'static str)>,
    fixtures: Vec<Fixture>,
}

fn corpus() -> Corpus {
    read_corpus(CORPUS)
}

fn read_corpus(text: &'static str) -> Corpus {
    let mut payloads = BTreeMap::new();
    let mut fixtures = Vec::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("# payload ") {
            let mut fields = rest.split(' ');
            let name = fields.next().unwrap();
            let size = fields.next().unwrap().parse().unwrap();
            payloads.insert(name, (size, fields.next().unwrap()));
        } else if !line.starts_with('#') && !line.is_empty() {
            let mut fields = line.split(' ');
            let name = fields.next().unwrap();
            let payload = fields.next().unwrap();
            let expected = fields.next().unwrap();
            let hex = fields.next().unwrap_or("");
            let bytes = (0..hex.len())
                .step_by(2)
                .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
                .collect();
            fixtures.push(Fixture {
                name,
                payload,
                expected,
                bytes,
            });
        }
    }
    Corpus { payloads, fixtures }
}

impl Corpus {
    fn get(&self, name: &str) -> &Fixture {
        self.fixtures
            .iter()
            .find(|fixture| fixture.name == name)
            .unwrap_or_else(|| panic!("no fixture {name}"))
    }
}

fn format_of(name: &str) -> StreamFormat {
    match name.split('/').next().unwrap() {
        "gzip" => StreamFormat::Gzip,
        "zlib" => StreamFormat::Zlib,
        "bzip2" => StreamFormat::Bzip2,
        "xz" => StreamFormat::Xz,
        "lzma" => StreamFormat::LzmaAlone,
        "zstd" => StreamFormat::Zstd,
        "brotli" => StreamFormat::Brotli,
        "lzip" => StreamFormat::Lzip,
        "lz4" => StreamFormat::Lz4,
        "lzop" => StreamFormat::Lzop,
        "szdd" => StreamFormat::Szdd,
        "compress" => StreamFormat::Compress,
        "deflate-raw" => StreamFormat::DeflateRaw,
        "lzma2-raw" => StreamFormat::Lzma2Raw,
        other => panic!("unknown family {other}"),
    }
}

struct Digest256 {
    sha: Sha256,
    size: u64,
}

impl std::io::Write for Digest256 {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        self.sha.update(buffer);
        self.size += buffer.len() as u64;
        Ok(buffer.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct Limits {
    max_output: u64,
    max_input: u64,
    deadline: Option<Instant>,
    cancel: CancellationToken,
    memory: DecoderMemory,
    recorded_size: Option<u64>,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_output: 64 * 1024 * 1024,
            max_input: 64 * 1024 * 1024,
            deadline: Some(Instant::now() + Duration::from_secs(60)),
            cancel: CancellationToken::new(),
            memory: DecoderMemory::Available,
            recorded_size: None,
        }
    }
}

fn run(
    format: StreamFormat,
    bytes: &[u8],
    limits: &Limits,
) -> Result<(Decoded, String), StreamFailure> {
    let mut sink = Digest256 {
        sha: Sha256::new(),
        size: 0,
    };
    let decoded = decode(
        format,
        &mut &bytes[..],
        &mut sink,
        &DecodeBudget {
            max_output: limits.max_output,
            output_limit: "test output",
            max_input: limits.max_input,
            input_limit: "test input",
            deadline: limits.deadline,
            time_limit: "test time",
            cancel: &limits.cancel,
            memory: limits.memory,
            recorded_size: limits.recorded_size,
        },
        &mut |_| {},
    )?;
    assert_eq!(decoded.bytes, sink.size);
    Ok((decoded, hex(&sink.sha.finalize())))
}

fn decode_all(format: StreamFormat, bytes: &[u8]) -> Result<(Decoded, String), StreamFailure> {
    run(format, bytes, &Limits::default())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[test]
fn every_independent_fixture_decodes_to_its_payload_or_its_typed_failure() {
    let corpus = corpus();
    assert!(corpus.fixtures.len() >= 40);
    let mut families = BTreeSet::new();
    for fixture in &corpus.fixtures {
        let format = format_of(fixture.name);
        families.insert(format);
        let result = decode_all(format, &fixture.bytes);
        if let Some(id) = fixture.expected.strip_prefix("needs_dictionary:") {
            assert_eq!(
                result.unwrap_err(),
                StreamFailure::NeedsDictionary {
                    id: (id != "none").then(|| id.parse().unwrap())
                },
                "{}",
                fixture.name
            );
            continue;
        }
        assert_eq!(fixture.expected, "ok");
        let (decoded, sha) = result.unwrap_or_else(|error| panic!("{}: {error:?}", fixture.name));
        let (size, expected) = corpus.payloads[fixture.payload];
        assert_eq!(
            (decoded.bytes, sha.as_str()),
            (size, expected),
            "{}",
            fixture.name
        );
        assert_eq!(
            decoded.input_bytes,
            fixture.bytes.len() as u64,
            "{}",
            fixture.name
        );
    }
    assert_eq!(families.len(), StreamFormat::ALL.len());
}

#[test]
fn concatenated_members_and_frames_all_decode_and_are_counted() {
    let corpus = corpus();
    for name in [
        "gzip/two-members.gz",
        "bzip2/two-streams.bz2",
        "lzip/two-members.lz",
        "zstd/two-frames.zst",
        "lz4/two-frames.lz4",
        "lzop/two-files.lzo",
    ] {
        let (decoded, _) = decode_all(format_of(name), &corpus.get(name).bytes).unwrap();
        assert_eq!(decoded.members, 2, "{name}");
        assert!(decoded.checked, "{name}");
    }
    // A skippable frame is not a member.
    for (name, skipped) in [("zstd/skippable.zst", 1), ("lz4/skippable.lz4", 2)] {
        let (decoded, _) = decode_all(format_of(name), &corpus.get(name).bytes).unwrap();
        assert_eq!((decoded.members, decoded.skipped), (1, skipped), "{name}");
    }
}

#[test]
fn checked_says_whether_a_format_check_covered_the_data() {
    let corpus = corpus();
    for (name, checked) in [
        ("gzip/no-name.gz", true),
        ("zlib/text.zz", true),
        ("bzip2/text.bz2", true),
        ("xz/crc64.xz", true),
        ("xz/no-check.xz", false),
        ("lzip/text.lz", true),
        ("zstd/checksum.zst", true),
        ("zstd/no-checksum.zst", false),
        ("lz4/checksums.lz4", true),
        ("lz4/text.lz4", true),
        ("lz4/no-checks.lz4", false),
        // The bit that says how to read a block has no check.
        ("lz4/block-checks.lz4", false),
        ("lz4/legacy.lz4", false),
        ("lz4/legacy-and-frame.lz4", false),
        ("lzop/named.lzo", true),
        ("lzop/crc32.lzo", true),
        ("lzop/no-checks.lzo", false),
        ("szdd/text.tx_", false),
        ("lzma/text.lzma", false),
        ("brotli/text.br", false),
        ("compress/text.Z", false),
    ] {
        let (decoded, _) = decode_all(format_of(name), &corpus.get(name).bytes).unwrap();
        assert_eq!(decoded.checked, checked, "{name}");
    }
}

#[test]
fn signatures_choose_formats_and_suffixes_choose_only_unsigned_ones() {
    let corpus = corpus();
    for fixture in &corpus.fixtures {
        let format = format_of(fixture.name);
        let by_signature = StreamFormat::from_signature(&fixture.bytes);
        match format {
            StreamFormat::DeflateRaw | StreamFormat::Lzma2Raw => {
                assert_eq!(by_signature, None, "{}", fixture.name);
                assert_eq!(StreamFormat::from_name(fixture.name, &fixture.bytes), None);
            }
            StreamFormat::Brotli | StreamFormat::Zlib | StreamFormat::LzmaAlone => {
                assert_eq!(by_signature, None, "{}", fixture.name);
                let name = format!("file.{}", format.extension());
                assert_eq!(
                    StreamFormat::from_name(&name, &fixture.bytes),
                    Some(format),
                    "{}",
                    fixture.name
                );
                assert_eq!(StreamFormat::from_name("file.bin", &fixture.bytes), None);
            }
            _ => assert_eq!(by_signature, Some(format), "{}", fixture.name),
        }
    }
    // A suffix never chooses a format that has a signature.
    assert_eq!(StreamFormat::from_name("file.gz", &[0; 16]), None);
    // A zlib suffix needs a valid zlib header.
    assert_eq!(StreamFormat::from_name("file.zz", b"not zlib"), None);
}

#[test]
fn payload_names_drop_the_suffix_and_never_take_a_path() {
    let name = |format: StreamFormat, file: &str| format.payload_name(Path::new(file));
    assert_eq!(name(StreamFormat::Gzip, "/tmp/notes.txt.gz"), "notes.txt");
    assert_eq!(name(StreamFormat::Gzip, "/tmp/NOTES.TXT.GZ"), "NOTES.TXT");
    assert_eq!(name(StreamFormat::Gzip, "/tmp/backup.tgz"), "backup.tar");
    assert_eq!(name(StreamFormat::Xz, "/tmp/backup.txz"), "backup.tar");
    assert_eq!(name(StreamFormat::Zstd, "/tmp/log.zst"), "log");
    assert_eq!(name(StreamFormat::Compress, "/tmp/old.Z"), "old");
    assert_eq!(name(StreamFormat::Lz4, "/tmp/log.LZ4"), "log");
    assert_eq!(name(StreamFormat::Lz4, "/tmp/backup.tlz4"), "backup.tar");
    assert_eq!(name(StreamFormat::Gzip, "/tmp/logo.svgz"), "logo.svg");
    assert_eq!(name(StreamFormat::Gzip, "/tmp/logo.EMZ"), "logo.emf");
    assert_eq!(name(StreamFormat::LzmaAlone, "/tmp/old.tlz"), "old.tar");
    assert_eq!(name(StreamFormat::Lzip, "/tmp/old.tlz"), "old.tar");
    assert_eq!(name(StreamFormat::Gzip, "/tmp/download"), "download.out");
    assert_eq!(
        name(StreamFormat::Gzip, "/tmp/report.pdf"),
        "report.pdf.out"
    );
    assert_eq!(name(StreamFormat::Gzip, "/tmp/.gz"), "payload");
    // Every system can extract the name: reserved characters become `_`,
    // trailing dots and spaces go, and a device name gets a leading `_`.
    assert_eq!(
        name(StreamFormat::Gzip, "/tmp/backup-10:15.sql.gz"),
        "backup-10_15.sql"
    );
    assert_eq!(
        name(StreamFormat::Gzip, "/tmp/a<b>c|d?e*f\"g.gz"),
        "a_b_c_d_e_f_g"
    );
    assert_eq!(name(StreamFormat::Gzip, "/tmp/con.txt.gz"), "_con.txt");
    assert_eq!(name(StreamFormat::Gzip, "/tmp/LPT1.gz"), "_LPT1");
    assert_eq!(name(StreamFormat::Gzip, "/tmp/name. .gz"), "name");
    assert_eq!(name(StreamFormat::Gzip, "/tmp/...gz"), "payload");
    let long = format!("/tmp/{}.gz", "é".repeat(200));
    let bounded = name(StreamFormat::Gzip, &long);
    assert!(bounded.len() <= 255 && bounded.chars().all(|character| character == 'é'));
}

/// COMPRESS.EXE keeps the letter that the underscore stands for, and
/// mscompress puts the underscore behind the whole name.
#[test]
fn an_szdd_file_gets_its_last_letter_back() {
    let corpus = corpus();
    let packed = &corpus.get("szdd/text.tx_").bytes;
    let folder = Folder::new();
    for (name, letter, wanted) in [
        ("README.TX_", b'T', "README.TXT"),
        ("readme.tx_", b'T', "readme.txt"),
        ("setup.ex_", b'e', "setup.exe"),
        ("notes.txt_", 0, "notes.txt"),
        ("odd.tx_", b'/', "odd.tx_"),
        ("notes.txt", b'T', "notes.txt.out"),
    ] {
        let mut packed = packed.clone();
        packed[9] = letter;
        let doc = open(&folder.write(name, &packed)).unwrap();
        assert_eq!(doc.capabilities().format.id, "szdd");
        assert_eq!(doc.entries[0].name.display, wanted);
        assert_eq!(doc.entries[0].container.size, Some(10_440));
    }
}

/// Flip one byte at `offset` from the end.
fn flipped(bytes: &[u8], from_end: usize) -> Vec<u8> {
    let mut bytes = bytes.to_vec();
    let at = bytes.len() - from_end;
    bytes[at] ^= 0xff;
    bytes
}

#[test]
fn damaged_checks_name_the_check_that_failed() {
    let corpus = corpus();
    let check = |name: &str, from_end: usize| {
        decode_all(format_of(name), &flipped(&corpus.get(name).bytes, from_end)).unwrap_err()
    };
    let mismatch = |check: &'static str| StreamFailure::CheckMismatch { check };
    assert_eq!(check("gzip/no-name.gz", 8), mismatch("gzip CRC-32"));
    assert_eq!(check("gzip/no-name.gz", 4), mismatch("gzip size (ISIZE)"));
    assert_eq!(check("zlib/text.zz", 1), mismatch("zlib Adler-32"));
    assert_eq!(check("lzip/text.lz", 20), mismatch("lzip CRC-32"));
    assert_eq!(check("lzip/text.lz", 16), mismatch("lzip data size"));
    assert_eq!(check("lzip/text.lz", 8), mismatch("lzip member size"));
    assert_eq!(
        check("zstd/checksum.zst", 1),
        mismatch("Zstandard content checksum")
    );
    assert_eq!(
        check("lz4/checksums.lz4", 1),
        mismatch("LZ4 content checksum")
    );
    assert_eq!(
        check("lz4/checksums.lz4", 9),
        mismatch("LZ4 block checksum")
    );
    for name in ["lzop/crc32.lzo", "lzop/stored.lzo"] {
        assert_eq!(check(name, 6), mismatch("lzop block checksum"), "{name}");
    }
    // The header has 46 bytes, and the block its size twice before the check.
    for (at, check) in [(30, "lzop header checksum"), (54, "lzop block checksum")] {
        let mut changed = corpus.get("lzop/named.lzo").bytes.clone();
        changed[at] ^= 1;
        assert_eq!(
            decode_all(StreamFormat::Lzop, &changed).unwrap_err(),
            mismatch(check)
        );
    }
    // libbzip2 reports a bad stream CRC like bad data.
    assert!(matches!(
        check("bzip2/text.bz2", 3),
        StreamFailure::Damaged { .. }
    ));
}

#[test]
fn a_cut_short_stream_is_truncated() {
    let corpus = corpus();
    for name in [
        "gzip/no-name.gz",
        "zlib/text.zz",
        "bzip2/text.bz2",
        "xz/crc64.xz",
        "lzma/text.lzma",
        "lzip/text.lz",
        "zstd/checksum.zst",
        "lz4/checksums.lz4",
        "lz4/linked.lz4",
        "lz4/legacy.lz4",
        "lzop/named.lzo",
        "lzop/crc32.lzo",
        "szdd/text.tx_",
        "brotli/text.br",
    ] {
        let bytes = &corpus.get(name).bytes;
        for keep in [bytes.len() - 1, bytes.len() / 2, 3] {
            assert_eq!(
                decode_all(format_of(name), &bytes[..keep]).unwrap_err(),
                StreamFailure::Truncated,
                "{name} cut to {keep} bytes"
            );
        }
    }
    // compress records no size or check: a shorter file is a shorter payload.
    let bytes = &corpus.get("compress/text.Z").bytes;
    let (decoded, _) = decode_all(StreamFormat::Compress, &bytes[..bytes.len() / 2]).unwrap();
    assert!(decoded.bytes > 0 && decoded.bytes < 10_440);
}

#[test]
fn bytes_after_the_last_member_are_trailing_data() {
    let corpus = corpus();
    for name in [
        "gzip/no-name.gz",
        "zlib/text.zz",
        "bzip2/text.bz2",
        "lzma/text.lzma",
        "lzip/text.lz",
        "zstd/checksum.zst",
        "lz4/checksums.lz4",
        "lz4/legacy.lz4",
        "lzop/named.lzo",
        "szdd/text.tx_",
        "brotli/text.br",
    ] {
        let mut bytes = corpus.get(name).bytes.clone();
        let end = bytes.len() as u64;
        bytes.extend_from_slice(b"garbage!");
        assert_eq!(
            decode_all(format_of(name), &bytes).unwrap_err(),
            StreamFailure::TrailingData { offset: Some(end) },
            "{name}"
        );
    }
    // Zero bytes are trailing data too; only XZ defines padding.
    let mut gzip = corpus.get("gzip/no-name.gz").bytes.clone();
    gzip.extend_from_slice(&[0; 512]);
    assert!(matches!(
        decode_all(StreamFormat::Gzip, &gzip).unwrap_err(),
        StreamFailure::TrailingData { .. }
    ));
    let mut xz = corpus.get("xz/crc64.xz").bytes.clone();
    let end = xz.len() as u64;
    xz.extend_from_slice(b"garbage!");
    assert_eq!(
        decode_all(StreamFormat::Xz, &xz).unwrap_err(),
        StreamFailure::TrailingData { offset: Some(end) }
    );
    assert!(decode_all(StreamFormat::Xz, &corpus.get("xz/padded.xz").bytes).is_ok());
    // XZ padding comes in groups of four zero bytes; anything else is not
    // part of the stream.
    for zeros in [1, 2, 3, 5] {
        let mut xz = corpus.get("xz/crc64.xz").bytes.clone();
        xz.extend(std::iter::repeat_n(0, zeros));
        assert_eq!(
            decode_all(StreamFormat::Xz, &xz).unwrap_err(),
            StreamFailure::TrailingData { offset: Some(end) },
            "{zeros} zero bytes"
        );
    }
}

/// An XZ stream with one block of `arcforge`, whose header has `fields` after the
/// flags `flags`, and zeros for padding.
fn xz_with_header(flags: u8, fields: &[u8]) -> Vec<u8> {
    let with_crc = |bytes: &[u8]| [bytes, &crc32fast::hash(bytes).to_le_bytes()].concat();
    let mut header = vec![0, flags];
    header.extend_from_slice(fields);
    header.resize(header.len().next_multiple_of(4), 0);
    header[0] = (header.len() / 4) as u8;
    let mut block = with_crc(&header);
    // One chunk of LZMA2 that is stored, and its end.
    let data = [&[1, 0, 7][..], b"arcforge", &[0]].concat();
    block.extend_from_slice(&data);
    let unpadded = block.len() + 4;
    block.resize(block.len().next_multiple_of(4), 0);
    block.extend_from_slice(&crc32fast::hash(b"arcforge").to_le_bytes());
    let index = with_crc(&[0, 1, unpadded as u8, 8]);
    let mut footer = (index.len() as u32 / 4 - 1).to_le_bytes().to_vec();
    footer.extend_from_slice(&[0, 1]);
    let mut stream = b"\xfd7zXZ\0".to_vec();
    stream.extend_from_slice(&with_crc(&[0, 1]));
    for part in [
        &block,
        &index,
        &crc32fast::hash(&footer).to_le_bytes().to_vec(),
        &footer,
    ] {
        stream.extend_from_slice(part);
    }
    stream.extend_from_slice(b"YZ");
    stream
}

/// Headers that xz refuses, although the data behind them is good (#1116).
#[test]
fn an_xz_block_with_an_invalid_header_is_refused() {
    // LZMA2 with a dictionary of 4 KiB.
    const LZMA2: [u8; 3] = [0x21, 1, 0];
    let read = |flags, sizes: &[u8], rest: &[u8]| {
        let fields = [sizes, &LZMA2, rest].concat();
        decode_all(StreamFormat::Xz, &xz_with_header(flags, &fields))
            .map(|(decoded, _)| decoded.bytes)
    };
    for (flags, sizes) in [(0, &[][..]), (0x40, &[12]), (0x80, &[8]), (0xc0, &[12, 8])] {
        assert_eq!(read(flags, sizes, &[]), Ok(8), "{flags:x} {sizes:?}");
    }
    let huge = [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f];
    let ten = [0x88, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0];
    for (flags, sizes) in [
        // The packed size: zero, too large, and another one.
        (0x40, &[0][..]),
        (0x40, &huge),
        (0x40, &[13]),
        // The size of the data: another one, and numbers with too many bytes.
        (0x80, &[9]),
        (0x80, &[0x88, 0]),
        (0x80, &ten),
    ] {
        let failure = read(flags, sizes, &[]).unwrap_err();
        assert!(
            matches!(failure, StreamFailure::Damaged { .. }),
            "{sizes:?}: {failure:?}"
        );
    }
    // A field and a filter that a later xz can add are no damage.
    let field = read(0, &[], &[1]).unwrap_err();
    let filter = xz_with_header(0, &[0x7f, 0, 0]);
    for failure in [field, decode_all(StreamFormat::Xz, &filter).unwrap_err()] {
        assert!(
            matches!(failure, StreamFailure::Unsupported { .. }),
            "{failure:?}"
        );
    }
}

#[test]
fn every_decoder_stops_a_highly_compressed_input_at_the_output_budget() {
    let corpus = corpus();
    for fixture in corpus
        .fixtures
        .iter()
        .filter(|fixture| fixture.payload == "zeros")
    {
        // 8 MiB of zeros from at most a few KiB of input.
        assert!(fixture.bytes.len() < 64 * 1024, "{}", fixture.name);
        let limits = Limits {
            max_output: 1024 * 1024,
            ..Limits::default()
        };
        assert_eq!(
            run(format_of(fixture.name), &fixture.bytes, &limits).unwrap_err(),
            StreamFailure::limit("test output"),
            "{}",
            fixture.name
        );
    }
}

#[test]
fn raw_readers_retry_interrupted_input_including_the_final_probe() {
    struct Interrupted<'a> {
        bytes: &'a [u8],
        interrupt: bool,
    }

    impl std::io::Read for Interrupted<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.interrupt = !self.interrupt;
            if self.interrupt {
                return Err(std::io::ErrorKind::Interrupted.into());
            }
            let len = buf.len().min(7);
            self.bytes.read(&mut buf[..len])
        }
    }

    let corpus = corpus();
    for name in ["deflate-raw/text.deflate", "lzma2-raw/text.lzma2"] {
        let bytes = &corpus.get(name).bytes;
        let mut reader = Interrupted {
            bytes,
            interrupt: false,
        };
        let mut result = Vec::new();
        let decoded = decode(
            format_of(name),
            &mut reader,
            &mut result,
            &DecodeBudget {
                max_input: bytes.len() as u64,
                input_limit: "input",
                max_output: 10_440,
                output_limit: "output",
                deadline: None,
                time_limit: "time",
                cancel: &CancellationToken::new(),
                memory: DecoderMemory::Allowed(16 * 1024 * 1024),
                recorded_size: None,
            },
            &mut |_| {},
        )
        .unwrap_or_else(|error| panic!("{name}: {error:?}"));
        assert_eq!(decoded.input_bytes, bytes.len() as u64);
        assert_eq!(hex(&Sha256::digest(result)), corpus.payloads["text"].1);
    }
}

#[test]
fn raw_streams_end_exactly_once_and_honor_every_decode_budget() {
    let corpus = corpus();
    for name in ["deflate-raw/text.deflate", "lzma2-raw/text.lzma2"] {
        let bytes = &corpus.get(name).bytes;
        let format = format_of(name);
        assert!(StreamFormat::from_signature(bytes).is_none());
        assert!(StreamFormat::from_name(name, bytes).is_none());
        assert!(StreamFormat::of_suffix(format.extension()).is_none());
        assert!(!format.writes());
        let exact = Limits {
            max_input: bytes.len() as u64,
            max_output: 10_440,
            ..Limits::default()
        };
        let (decoded, _) = run(format, bytes, &exact).unwrap();
        assert!(!decoded.checked);
        assert_eq!(decoded.members, 1);
        for keep in [0, bytes.len() / 2, bytes.len() - 1] {
            assert_eq!(
                decode_all(format, &bytes[..keep]).unwrap_err(),
                StreamFailure::Truncated,
                "{name} at {keep}"
            );
        }
        assert_eq!(
            decode_all(format, &[bytes.as_slice(), &[0]].concat()).unwrap_err(),
            StreamFailure::TrailingData {
                offset: Some(bytes.len() as u64)
            }
        );
        let mut limits = Limits {
            max_input: exact.max_input - 1,
            ..Limits::default()
        };
        assert_eq!(
            run(format, bytes, &limits).unwrap_err(),
            StreamFailure::limit("test input")
        );
        limits.max_input = exact.max_input;
        limits.max_output = 10_439;
        assert_eq!(
            run(format, bytes, &limits).unwrap_err(),
            StreamFailure::limit("test output")
        );
        limits.max_output = exact.max_output;
        limits.memory = DecoderMemory::Allowed(1024);
        assert!(matches!(
            run(format, bytes, &limits),
            Err(StreamFailure::Memory { .. })
        ));
        limits.memory = DecoderMemory::Available;
        limits.deadline = Some(Instant::now());
        assert_eq!(
            run(format, bytes, &limits).unwrap_err(),
            StreamFailure::limit("test time")
        );
        limits.deadline = None;
        limits.cancel.cancel();
        assert_eq!(
            run(format, bytes, &limits).unwrap_err(),
            StreamFailure::Cancelled
        );
    }
}

#[test]
fn input_time_and_cancellation_budgets_stop_decoding() {
    let corpus = corpus();
    let zeros = &corpus.get("gzip/zeros.gz").bytes;
    let small_input = Limits {
        max_input: 100,
        ..Limits::default()
    };
    assert_eq!(
        run(StreamFormat::Gzip, zeros, &small_input).unwrap_err(),
        StreamFailure::limit("test input")
    );
    let late = Limits {
        deadline: Some(Instant::now()),
        ..Limits::default()
    };
    assert_eq!(
        run(StreamFormat::Gzip, zeros, &late).unwrap_err(),
        StreamFailure::limit("test time")
    );
    let canceled = Limits::default();
    canceled.cancel.cancel();
    for name in [
        "gzip/zeros.gz",
        "xz/zeros.xz",
        "zstd/zeros.zst",
        "lz4/zeros.lz4",
        "brotli/zeros.br",
        "compress/zeros.Z",
    ] {
        assert_eq!(
            run(format_of(name), &corpus.get(name).bytes, &canceled).unwrap_err(),
            StreamFailure::Cancelled,
            "{name}"
        );
    }
    // An exact input budget is enough.
    let text = &corpus.get("gzip/no-name.gz").bytes;
    let exact = Limits {
        max_input: text.len() as u64,
        ..Limits::default()
    };
    assert!(run(StreamFormat::Gzip, text, &exact).is_ok());
}

const KIB: u64 = 1024;
const MIB: u64 = 1024 * KIB;
const GIB: u64 = 1024 * MIB;

/// What the stream's headers and trailers record, as an open reads them.
/// `lzop one two` marks each header, and `cat` does not.
#[test]
fn several_files_in_one_of_lzop_are_mentioned() {
    let folder = Folder::new();
    let file = |flags: u32| {
        let writer = super::lzop_tests::Writer {
            block: 1000,
            flags,
            ..Default::default()
        };
        writer.file(&[b'a'; 2500])
    };
    let warnings = |bytes: &[u8]| {
        let snapshot = open(&folder.write("a.lzo", bytes)).unwrap();
        assert_eq!(snapshot.entries.len(), 1);
        snapshot.warnings.clone()
    };
    for flags in [0x400, 0x401, 0x703] {
        let three = file(flags).repeat(3);
        let facts = facts_of(StreamFormat::Lzop, &three);
        assert_eq!(facts.members, Some(3), "{flags:#x}");
        assert!(warnings(&three)[0].contains("lzop put 3 files"));
        // One that is cut has no number.
        assert!(warnings(&three[..three.len() - 5])[0].contains("several files"));
    }
    assert!(warnings(&file(1)).is_empty());
    assert!(warnings(&file(1).repeat(2)).is_empty());
}

fn facts_of(format: StreamFormat, bytes: &[u8]) -> super::StreamFacts {
    facts_from(format, &mut std::io::Cursor::new(bytes)).unwrap()
}

fn facts_from(
    format: StreamFormat,
    file: &mut (impl Read + Seek),
) -> Result<super::StreamFacts, StreamFailure> {
    let cancel = CancellationToken::new();
    read_facts(
        format,
        file,
        &DecodeBudget {
            max_output: 0,
            output_limit: "test output",
            max_input: u64::MAX,
            input_limit: "test input",
            deadline: None,
            time_limit: "test time",
            cancel: &cancel,
            memory: DecoderMemory::Available,
            recorded_size: None,
        },
        &mut |_| {},
    )
}

/// A file whose reads fail after the first `left`.
struct FailingFile<'a> {
    bytes: std::io::Cursor<&'a [u8]>,
    left: usize,
}

impl Read for FailingFile<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.left =
            (self.left.checked_sub(1)).ok_or_else(|| io::Error::other("the disk failed"))?;
        self.bytes.read(buffer)
    }
}

impl Seek for FailingFile<'_> {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.bytes.seek(to)
    }
}

/// A trailer that cannot be read is not one that is absent.
#[test]
fn facts_that_cannot_be_read_are_not_left_out() {
    for fixture in corpus().fixtures {
        let (format, bytes) = (format_of(fixture.name), fixture.bytes);
        let whole = facts_of(format, &bytes);
        for left in 0.. {
            let mut file = FailingFile {
                bytes: std::io::Cursor::new(&bytes),
                left,
            };
            match facts_from(format, &mut file) {
                Err(StreamFailure::Io { detail }) => assert_eq!(detail, "the disk failed"),
                Ok(facts) => {
                    assert_eq!(
                        format!("{facts:?}"),
                        format!("{whole:?}"),
                        "{format:?} {left}"
                    );
                    break;
                }
                Err(other) => panic!("{format:?} {left}: {other:?}"),
            }
        }
    }
}

/// Decode `bytes` with decoders held to `memory`, knowing the payload's
/// size where the stream records it, as a session does.
fn decode_within(
    format: StreamFormat,
    bytes: &[u8],
    memory: DecoderMemory,
) -> Result<(Decoded, String), StreamFailure> {
    let limits = Limits {
        memory,
        recorded_size: facts_of(format, bytes).size,
        ..Limits::default()
    };
    run(format, bytes, &limits)
}

/// `xz` with its first block's LZMA2 dictionary declared as `property`
/// codes it, the block header's CRC-32 written again.
fn xz_with_dictionary(xz: &[u8], property: u8) -> Vec<u8> {
    let mut xz = xz.to_vec();
    let size = (usize::from(xz[12]) + 1) * 4;
    let header = 12..12 + size;
    // Filter flags: the LZMA2 ID, one byte of properties, then the code.
    let at = xz[header.clone()]
        .windows(2)
        .position(|pair| pair == [0x21, 0x01])
        .unwrap()
        + 12
        + 2;
    xz[at] = property;
    let crc = crc32fast::hash(&xz[header.start..header.end - 4]);
    xz[header.end - 4..header.end].copy_from_slice(&crc.to_le_bytes());
    xz
}

/// A Zstandard frame of `frame`'s blocks whose header declares a window of
/// 2^`window_log` bytes, and `content_size` when given.
fn zstd_with_window(frame: &[u8], window_log: u8, content_size: Option<u64>) -> Vec<u8> {
    let parsed = ZstdFrame::parse(frame).unwrap();
    let checksum = frame[4] & 0x04;
    let mut bytes = 0xfd2f_b528_u32.to_le_bytes().to_vec();
    if let Some(size) = content_size {
        bytes.push(0x80 | checksum);
        bytes.push((window_log - 10) << 3);
        bytes.extend_from_slice(&u32::try_from(size).unwrap().to_le_bytes());
    } else {
        bytes.push(checksum);
        bytes.push((window_log - 10) << 3);
    }
    bytes.extend_from_slice(&frame[parsed.length..]);
    bytes
}

/// What ruzstd takes for a frame with a 2 GiB window: the window and
/// 256 KiB for two blocks in one ring buffer, and its tables.
const LONG_31: u64 = 2 * GIB + 256 * KIB + 1 + 2 * MIB;

#[test]
fn a_large_declared_dictionary_takes_only_the_memory_its_data_needs() {
    let corpus = corpus();
    let small = DecoderMemory::Allowed(256 * KIB);
    // XZ with a 1536 MiB LZMA2 dictionary for 10,440 bytes: the index
    // records the size, so the window never grows past it.
    let xz = xz_with_dictionary(&corpus.get("xz/crc64.xz").bytes, 37);
    assert_eq!(
        facts_of(StreamFormat::Xz, &xz).header.dictionary,
        Some(1536 << 20)
    );
    let digest = |name: &str| corpus.payloads[corpus.get(name).payload].1;
    assert_eq!(
        decode_within(StreamFormat::Xz, &xz, small).unwrap().1,
        digest("xz/crc64.xz")
    );
    assert!(facts_of(StreamFormat::Xz, &xz).decoder_memory.unwrap() <= 256 * KIB);
    // lzip with a 512 MiB dictionary: its trailer records the size, so
    // it takes a window of 10,440 bytes, the literal tables of its
    // lc + lp = 3 and the decoder's state.
    let mut lzip = corpus.get("lzip/text.lz").bytes.clone();
    lzip[5] = 29;
    assert_eq!(
        facts_of(StreamFormat::Lzip, &lzip).decoder_memory,
        Some(10_448 + 12 * KIB + 40 * KIB)
    );
    assert_eq!(
        decode_within(StreamFormat::Lzip, &lzip, small).unwrap().1,
        digest("lzip/text.lz")
    );
    // An .lzma file from a pipe records no size, but a preview stops at
    // its 256 KiB, so its 1 GiB dictionary takes a window of that much.
    let mut lzma = corpus.get("lzma/text.lzma").bytes.clone();
    lzma[1..5].copy_from_slice(&(1_u32 << 30).to_le_bytes());
    let preview = Limits {
        max_output: 256 * KIB,
        memory: DecoderMemory::Allowed(MIB),
        ..Limits::default()
    };
    assert_eq!(
        run(StreamFormat::LzmaAlone, &lzma, &preview).unwrap().1,
        digest("lzma/text.lzma")
    );
    // Zstandard with a 2 GiB window and a recorded content size: the
    // decoder keeps a window of the content size. Its ring buffer starts
    // at 16 KiB and grows once to 256 KiB for a block and a chunk of
    // output; its tables take 2 MiB.
    let frame = &corpus.get("zstd/checksum.zst").bytes;
    let zstd = zstd_with_window(frame, 31, Some(corpus.payloads["text"].0));
    assert_eq!(
        ZstdFrame::parse(&zstd).map(|frame| (frame.window, frame.window_kept(), frame.memory())),
        Some((2 * GIB, 10_440, 16 * KIB + 1 + 256 * KIB + 1 + 2 * MIB))
    );
    assert_eq!(
        decode_within(StreamFormat::Zstd, &zstd, DecoderMemory::Allowed(3 * MIB))
            .unwrap()
            .1,
        digest("zstd/checksum.zst")
    );
}

#[test]
fn a_declared_window_past_what_the_work_may_take_is_refused_with_the_amount() {
    let corpus = corpus();
    let refused = |format, bytes: &[u8], memory, recorded_size| {
        // No output bound, as for an extraction: a window is bounded only
        // by the size the stream records.
        let limits = Limits {
            memory,
            recorded_size,
            max_output: u64::MAX,
            ..Limits::default()
        };
        run(format, bytes, &limits).unwrap_err()
    };
    // Without a recorded size the whole declared dictionary is needed.
    let mut lzip = corpus.get("lzip/text.lz").bytes.clone();
    lzip[5] = 29;
    assert_eq!(
        refused(StreamFormat::Lzip, &lzip, DecoderMemory::Allowed(MIB), None),
        StreamFailure::Memory {
            needed: 512 * MIB + 12 * KIB + 40 * KIB,
            limit: MemoryLimit::Allowed { bytes: MIB },
        }
    );
    // An .lzma file written from a pipe records no size: its 1 GiB
    // dictionary is needed whole, with the decoder's literal tables and
    // state.
    let mut lzma = corpus.get("lzma/text.lzma").bytes.clone();
    lzma[1..5].copy_from_slice(&(1_u32 << 30).to_le_bytes());
    let lzma_needed = GIB + 12 * KIB + 40 * KIB;
    assert_eq!(
        facts_of(StreamFormat::LzmaAlone, &lzma).decoder_memory,
        Some(lzma_needed)
    );
    assert_eq!(
        refused(
            StreamFormat::LzmaAlone,
            &lzma,
            DecoderMemory::Allowed(MIB),
            None
        ),
        StreamFailure::Memory {
            needed: lzma_needed,
            limit: MemoryLimit::Allowed { bytes: MIB },
        }
    );
    let xz = xz_with_dictionary(&corpus.get("xz/crc64.xz").bytes, 37);
    assert_eq!(
        refused(StreamFormat::Xz, &xz, DecoderMemory::Allowed(MIB), None),
        StreamFailure::Memory {
            needed: 1536 * MIB + 40 * KIB,
            limit: MemoryLimit::Allowed { bytes: MIB },
        }
    );
    // A Zstandard frame with a 2 GiB window and no content size, as zstd
    // --long=31 writes from a pipe, past the memory available: the work
    // the user started is refused with both amounts, before anything is
    // allocated; background work keeps its own bound. ruzstd reserves
    // the window and 256 KiB for two blocks at once, and its tables take
    // 2 MiB.
    let zstd = zstd_with_window(&corpus.get("zstd/checksum.zst").bytes, 31, None);
    let _available = test_memory::set(GIB);
    assert_eq!(
        refused(StreamFormat::Zstd, &zstd, DecoderMemory::Available, None),
        StreamFailure::Memory {
            needed: LONG_31,
            limit: MemoryLimit::Available { bytes: GIB },
        }
    );
    assert_eq!(
        refused(
            StreamFormat::Zstd,
            &zstd,
            DecoderMemory::Background(256 * MIB),
            None
        ),
        StreamFailure::Memory {
            needed: LONG_31,
            limit: MemoryLimit::Background { bytes: 256 * MIB },
        }
    );
    assert_eq!(
        ArchiveError::from(refused(
            StreamFormat::Zstd,
            &zstd,
            DecoderMemory::Available,
            None
        ))
        .to_string(),
        "decoding needs 2 GiB of memory, and 1 GiB is available now"
    );
}

#[test]
fn extracting_a_stream_past_available_memory_names_the_amount_and_writes_nothing() {
    let corpus = corpus();
    let zstd = zstd_with_window(&corpus.get("zstd/checksum.zst").bytes, 31, None);
    let folder = Folder::new();
    let path = folder.write("long.txt.zst", &zstd);
    let _available = test_memory::set(GIB);
    // An open the user starts looks into the stream for a TAR, which
    // needs the window too; background work opens it as a stream.
    assert_eq!(
        open_archive(
            &path,
            &FilenamePolicy::default(),
            &ArchiveLimits::user_started(),
            &CancellationToken::new(),
        )
        .unwrap_err(),
        ArchiveError::MemoryNeeded {
            needed: LONG_31,
            limit: MemoryLimit::Available { bytes: GIB },
        }
    );
    let snapshot = open(&path).unwrap();
    let destination = folder.0.join("out");
    let error = extract_archive(
        &snapshot,
        &ExtractionSelection::All,
        &destination,
        &ExtractionLimits {
            stream: StreamLimits::user_started(),
            ..ExtractionLimits::default()
        },
        &CancellationToken::new(),
        &mut |_| {},
    )
    .map(|report| report.error)
    .unwrap_or_else(Some)
    .unwrap();
    assert_eq!(
        error,
        ArchiveError::MemoryNeeded {
            needed: LONG_31,
            limit: MemoryLimit::Available { bytes: GIB },
        }
    );
    assert!(!destination.join("long.txt").exists());
}

/// An XZ stream or lzip member of `data` whose dictionary is `dictionary`
/// bytes.
fn lzma_part(format: StreamFormat, dictionary: u32, data: &[u8]) -> Vec<u8> {
    use std::io::Write as _;
    match format {
        StreamFormat::Xz => {
            let mut options = lzma_rust2::XzOptions::with_preset(1);
            options.lzma_options.dict_size = dictionary;
            let mut writer = lzma_rust2::XzWriter::new(Vec::new(), options).unwrap();
            writer.write_all(data).unwrap();
            writer.finish().unwrap()
        }
        StreamFormat::Lzip => {
            let mut options = lzma_rust2::LzipOptions::with_preset(1);
            options.lzma_options.dict_size = dictionary;
            let mut writer = lzma_rust2::LzipWriter::new(Vec::new(), options);
            writer.write_all(data).unwrap();
            writer.finish().unwrap()
        }
        _ => unreachable!("only XZ and lzip"),
    }
}

fn assert_concatenated_lzma_parts_fit(format: StreamFormat, extension: &str) {
    let folder = Folder::new();
    let short = b"short part with a large dictionary\n".repeat(128);
    let long = b"long part with a small dictionary\n".repeat(70_000);
    let first = lzma_part(format, 8 << 20, &short);
    let second = lzma_part(format, 4 << 10, &long);
    let archive = |name, bytes: &[u8], expected: &[u8]| {
        let path = folder.write(&format!("{name}.txt.{extension}"), bytes);
        let memory = DecoderMemory::Allowed(512 * KIB);
        let cancel = CancellationToken::new();
        let preview = preview_entry(
            &open(&path).unwrap(),
            0,
            &ArchiveLimits {
                decoder_memory: memory,
                max_preview_bytes: 3 * MIB,
                ..ArchiveLimits::default()
            },
            &cancel,
        )
        .unwrap_or_else(|error| panic!("{format:?} {name} preview: {error}"));
        assert_eq!(preview.bytes, expected);

        let snapshot = open(&path).unwrap();
        let destination = folder.0.join(format!("{name}.out"));
        let limits = ExtractionLimits {
            stream: StreamLimits {
                decoder_memory: memory,
                ..StreamLimits::user_started()
            },
            ..ExtractionLimits::default()
        };
        let report = extract_archive(
            &snapshot,
            &ExtractionSelection::All,
            &destination,
            &limits,
            &cancel,
            &mut |_| {},
        )
        .unwrap_or_else(|error| panic!("{format:?} {name}: {error}"));
        assert_eq!(report.status, ExtractionStatus::Completed);
        assert_eq!(
            fs::read(destination.join(format!("{name}.txt"))).unwrap(),
            expected
        );
    };
    archive("short", &first, &short);
    archive("long", &second, &long);
    archive(
        "combined",
        &[first, second].concat(),
        &[short, long].concat(),
    );
}

#[test]
fn concatenated_xz_uses_the_largest_per_stream_memory_need() {
    assert_concatenated_lzma_parts_fit(StreamFormat::Xz, "xz");
}

#[test]
fn concatenated_lzip_uses_the_largest_per_member_memory_need() {
    assert_concatenated_lzma_parts_fit(StreamFormat::Lzip, "lz");
}

#[test]
fn an_xz_stream_uses_the_largest_individual_block_window() {
    use std::io::Write as _;
    use std::num::NonZeroU64;

    let data = b"small window in multiple blocks\n".repeat(80_000);
    let mut options = lzma_rust2::XzOptions::with_preset(1);
    options.lzma_options.dict_size = 4096;
    options.set_block_size(NonZeroU64::new(64 * KIB));
    let mut writer = lzma_rust2::XzWriter::new(Vec::new(), options).unwrap();
    writer.write_all(&data).unwrap();
    // The first block can validly declare an 8 MiB dictionary for a
    // 64 KiB payload. Every other block still declares 4 KiB.
    let bytes = xz_with_dictionary(&writer.finish().unwrap(), 22);
    let folder = Folder::new();
    let snapshot = open(&folder.write("blocks.xz", &bytes)).unwrap();
    let report = test_archive(
        &snapshot,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &StreamLimits {
            decoder_memory: DecoderMemory::Allowed(512 * KIB),
            ..StreamLimits::user_started()
        },
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.outcome, TestOutcome::Verified);
    assert_eq!(report.bytes_verified, data.len() as u64);
}

/// A later XZ stream, lzip member or Zstandard frame that needs more
/// memory than the first is found before an extraction creates anything:
/// the walk over every one's headers names the largest need. Nothing is
/// written, so the desktop may ask, and its alert's promise holds.
#[test]
fn a_later_part_that_needs_more_memory_is_refused_before_anything_is_written() {
    let corpus = corpus();
    let folder = Folder::new();
    let first = b"a first part that needs little memory\n".repeat(64);
    let later = b"a later part that needs more memory than the first\n".repeat(40_000);
    let joined = |parts: &[Vec<u8>]| parts.concat();
    let cases = [
        // The second stream declares 8 MiB. Its decoder keeps the data
        // its block records, rounded up to KiB, and the decoder's state.
        (
            "parts.txt.xz",
            joined(&[
                lzma_part(StreamFormat::Xz, 64 * 1024, &first),
                lzma_part(StreamFormat::Xz, 8 << 20, &later),
            ]),
            (later.len() as u64).next_multiple_of(KIB) + 40 * KIB,
            MIB,
        ),
        // lzip cuts the second member's 8 MiB dictionary to the data its
        // trailer records, independently of the size of the first member.
        (
            "parts.txt.lz",
            joined(&[
                lzma_part(StreamFormat::Lzip, 64 * 1024, &first),
                lzma_part(StreamFormat::Lzip, 8 << 20, &later),
            ]),
            (later.len() as u64).next_multiple_of(16) + 12 * KIB + 40 * KIB,
            MIB,
        ),
        // A small frame, then one with a 2 GiB window and no content size.
        (
            "parts.txt.zst",
            joined(&[
                corpus.get("zstd/checksum.zst").bytes.clone(),
                zstd_with_window(&corpus.get("zstd/checksum.zst").bytes, 31, None),
            ]),
            LONG_31,
            3 * MIB,
        ),
    ];
    for (name, bytes, needed, allowed) in cases {
        let path = folder.write(name, &bytes);
        let snapshot = open(&path).unwrap();
        let destination = folder.0.join(format!("{name}.out"));
        let limits = ExtractionLimits {
            stream: StreamLimits {
                decoder_memory: DecoderMemory::Allowed(allowed),
                ..StreamLimits::user_started()
            },
            ..ExtractionLimits::default()
        };
        let result = extract_archive(
            &snapshot,
            &ExtractionSelection::All,
            &destination,
            &limits,
            &CancellationToken::new(),
            &mut |_| {},
        );
        assert_eq!(
            result.map(|report| report.bytes_written).unwrap_err(),
            ArchiveError::MemoryNeeded {
                needed,
                limit: MemoryLimit::Allowed { bytes: allowed },
            },
            "{name}"
        );
        assert!(!destination.exists(), "{name}");
    }
}

/// zstd --long=31 reading a pipe writes a frame that declares a 2 GiB
/// window and no content size. It decodes when the work may take that
/// much. Skipped when the zstd program is not installed, or less than
/// 4 GiB of memory is available for the decoder's window.
#[test]
fn a_zstd_long_31_frame_from_a_pipe_decodes() {
    if super::super::memory::available_memory().is_some_and(|bytes| bytes < 4 * GIB) {
        eprintln!("skipping: less than 4 GiB of memory is available for a 2 GiB window");
        return;
    }
    let payload = b"long distance matching, window log 31\n".repeat(4096);
    let child = std::process::Command::new("zstd")
        .args(["--long=31", "-q", "-c", "-"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn();
    let Ok(mut child) = child else {
        eprintln!("skipping: the zstd program is not installed");
        return;
    };
    let mut stdin = child.stdin.take().unwrap();
    let writer = {
        let payload = payload.clone();
        std::thread::spawn(move || std::io::Write::write_all(&mut stdin, &payload))
    };
    let output = child.wait_with_output().unwrap();
    writer.join().unwrap().unwrap();
    assert!(output.status.success());
    let frame = ZstdFrame::parse(&output.stdout).unwrap();
    assert_eq!((frame.window, frame.content_size), (2 * GIB, None));
    let expected = hex(&Sha256::digest(&payload));
    let limits = Limits {
        memory: DecoderMemory::Allowed(3 * GIB),
        ..Limits::default()
    };
    assert_eq!(
        run(StreamFormat::Zstd, &output.stdout, &limits).unwrap().1,
        expected
    );
}

#[test]
fn unix_compress_follows_width_growth_and_table_clears() {
    let corpus = corpus();
    let (size, sha) = corpus.payloads["varied"];
    for name in [
        "compress/varied-10.Z",
        "compress/varied-12.Z",
        "compress/varied-16.Z",
    ] {
        let bytes = &corpus.get(name).bytes;
        assert_eq!(bytes[2] & 0x80, 0x80, "{name} uses block mode");
        let (decoded, digest) = decode_all(StreamFormat::Compress, bytes).unwrap();
        assert_eq!((decoded.bytes, digest.as_str()), (size, sha), "{name}");
    }
    // A code that names an entry not yet defined is damage.
    let mut bad = vec![0x1f, 0x9d, 0x90];
    bad.extend_from_slice(&[0x41, 0xfe, 0x03]);
    assert!(matches!(
        decode_all(StreamFormat::Compress, &bad).unwrap_err(),
        StreamFailure::Damaged { .. }
    ));
}

// Opening, previewing, extracting and testing through the registry. -------

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "arcforge-stream-{}-{}",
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

fn open(path: &Path) -> Result<super::super::ArchiveSnapshot, ArchiveError> {
    open_archive(
        path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
}

#[test]
fn a_stream_open_says_how_many_bytes_it_read() {
    let corpus = corpus();
    let folder = Folder::new();
    let bytes = &corpus.get("xz/two-streams.xz").bytes;
    let snapshot = open(&folder.write("data.xz", bytes)).unwrap();
    // The head, the start decoded once to see whether it holds a TAR, and
    // the index walked back from the end, not the data again.
    let read = snapshot.bytes_read_opening().unwrap();
    assert!(
        read > 0 && read <= bytes.len() as u64 * 3,
        "{read} of {}",
        bytes.len()
    );
}

#[test]
fn a_stream_opens_as_one_file_named_after_the_compressed_file() {
    let corpus = corpus();
    let folder = Folder::new();
    // The gzip header stores "text.txt"; the entry follows the file's name.
    let path = folder.write("renamed.txt.gz", &corpus.get("gzip/named.gz").bytes);
    let snapshot = open(&path).unwrap();
    assert_eq!(snapshot.capabilities().provider, super::STREAM_PROVIDER);
    assert_eq!(snapshot.capabilities().format.id, "gzip");
    assert_eq!(snapshot.entries.len(), 1);
    let entry = &snapshot.entries[0];
    assert_eq!(entry.name.display, "renamed.txt");
    assert_eq!(entry.name.provenance, NameProvenance::SourceName);
    assert_eq!(entry.recorded_size(), None, "gzip records no reliable size");
    assert_eq!(
        entry.recorded_packed_size(),
        Some(corpus.get("gzip/named.gz").bytes.len() as u64)
    );
    assert_eq!(entry.container.codec.as_deref(), Some("deflate"));
    assert_eq!(entry.modified_time.utc_seconds, Some(1_700_000_000));

    // XZ and lzip record the size for the whole stream.
    let xz = open(&folder.write("data.xz", &corpus.get("xz/two-streams.xz").bytes)).unwrap();
    assert_eq!(xz.entries[0].recorded_size(), Some(20_880));
    let lzip = open(&folder.write("data.lz", &corpus.get("lzip/text.lz").bytes)).unwrap();
    assert_eq!(lzip.entries[0].recorded_size(), Some(10_440));
    assert!(lzip.entries[0].recorded_crc32().is_some());
    let lzip2 = open(&folder.write("two.lz", &corpus.get("lzip/two-members.lz").bytes)).unwrap();
    assert_eq!(lzip2.entries[0].recorded_size(), Some(20_880));
    assert_eq!(
        lzip2.entries[0].recorded_crc32(),
        None,
        "no whole-payload CRC for two members"
    );

    // Brotli opens by its suffix only.
    let brotli = corpus.get("brotli/text.br").bytes.clone();
    assert_eq!(
        open(&folder.write("page.html.br", &brotli))
            .unwrap()
            .entries[0]
            .name
            .display,
        "page.html"
    );
    assert!(matches!(
        open(&folder.write("page.bin", &brotli)),
        Err(ArchiveError::Unsupported(_))
    ));
}

#[test]
fn info_shows_the_facts_each_format_records() {
    let corpus = corpus();
    let folder = Folder::new();
    let details = |name: &str, file: &str| {
        let snapshot = open(&folder.write(file, &corpus.get(name).bytes)).unwrap();
        let properties = super::super::archive_properties(
            &snapshot,
            &BTreeSet::new(),
            &BTreeSet::new(),
            &CancellationToken::new(),
        )
        .unwrap();
        assert_eq!(properties.volume_count, Some(1));
        assert_eq!(properties.header_encrypted, Some(false));
        properties
            .format_details
            .into_iter()
            .map(|detail| format!("{}: {}", detail.label, detail.value))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        details("gzip/named.gz", "a.gz"),
        [
            "Stored name: text.txt",
            "Stored time: 2023-11-14 22:13:20 UTC",
            "Check: CRC-32 and size of each gzip member"
        ]
    );
    // lzip shrinks the dictionary to the smallest size that covers the
    // 10440-byte input: 2^14 - 5 * 2^10 bytes.
    assert_eq!(
        details("lzip/two-members.lz", "b.lz"),
        [
            "Check: CRC-32 and sizes of each lzip member",
            "Dictionary: 11 KiB",
            "Members: 2"
        ]
    );
    assert_eq!(details("xz/no-check.xz", "c.xz"), ["Check: None"]);
    assert_eq!(
        details("compress/varied-12.Z", "d.Z"),
        ["Check: None", "Largest code: 12 bits"]
    );
    assert_eq!(
        details("bzip2/text.bz2", "e.bz2"),
        [
            "Check: CRC of each block and of the stream",
            "Block size: 900000 bytes"
        ]
    );
    let stored = [
        "Stored name: text.txt",
        "Stored time: 2023-11-14 22:13:20 UTC",
    ];
    for (name, check) in [
        ("lzop/named.lzo", "Adler-32 of each block"),
        ("lzop/crc32.lzo", "CRC-32 of each block"),
        ("lzop/no-checks.lzo", "None"),
    ] {
        let check = format!("Check: {check}");
        // The one block has all of the data.
        let wanted = [stored[0], stored[1], &check, "Block size: 10440 bytes"];
        assert_eq!(details(name, "l.lzo"), wanted, "{name}");
    }
    // The frame after the skippable one is what Info describes.
    for (name, file, check, block) in [
        (
            "lz4/checksums.lz4",
            "f.lz4",
            "XXH32 content checksum of each frame and XXH32 of each block",
            "64 KiB",
        ),
        (
            "lz4/skippable.lz4",
            "g.lz4",
            "XXH32 content checksum of each frame",
            "64 KiB",
        ),
        (
            "lz4/block-checks.lz4",
            "h.lz4",
            "XXH32 of each block, none of the whole content",
            "64 KiB",
        ),
        (
            "lz4/block-1m.lz4",
            "i.lz4",
            "XXH32 content checksum of each frame",
            "1 MiB",
        ),
        ("lz4/no-checks.lz4", "j.lz4", "None", "64 KiB"),
        ("lz4/legacy.lz4", "k.lz4", "None", "8 MiB"),
    ] {
        assert_eq!(
            details(name, file),
            [format!("Check: {check}"), format!("Block size: {block}")],
            "{name}"
        );
    }
}

#[test]
fn a_gzip_preview_can_retry_while_the_canceled_decoder_is_held() {
    use std::io::Write as _;
    use std::sync::{Mutex, mpsc};

    use super::super::{OpenProgressSink, PreviewRangeIntegrity, prepare_entry_preview_range};

    let folder = Folder::new();
    let payload = b"A page of checked preview text.\n".repeat(16_384);
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(&payload).unwrap();
    let compressed = encoder.finish().unwrap();
    let path = folder.write("notes.txt.gz", &compressed);
    let snapshot = open(&path).unwrap();
    let cancel = CancellationToken::new();
    let (held, reached_hold) = mpsc::channel();
    let (release, gate) = mpsc::channel();
    let gate = Mutex::new(Some(gate));
    let progress = OpenProgressSink::every_report(move |sample| {
        if sample.bytes != 0
            && let Some(gate) = gate.lock().unwrap().take()
        {
            held.send(sample.bytes).unwrap();
            // Hold the decoder in the running job after the spool has data.
            // This wait deliberately ignores Stop, as a file read can.
            gate.recv_timeout(Duration::from_secs(15)).unwrap();
        }
    });
    let (finished, first_result) = mpsc::channel();
    let first = {
        let snapshot = snapshot.clone();
        let cancel = cancel.clone();
        std::thread::spawn(move || {
            let result = prepare_entry_preview_range(
                &snapshot,
                0,
                &StreamLimits::user_started(),
                &cancel,
                &progress,
            );
            finished.send(result).unwrap();
        })
    };
    let written = reached_hold.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!((1..payload.len() as u64).contains(&written));
    cancel.cancel();

    let (finished, retry_result) = mpsc::channel();
    let retry = std::thread::spawn(move || {
        let result = prepare_entry_preview_range(
            &snapshot,
            0,
            &StreamLimits::user_started(),
            &CancellationToken::new(),
            &OpenProgressSink::default(),
        );
        let _ = finished.send(result);
    });
    let result = retry_result.recv_timeout(Duration::from_secs(5));
    let first_still_held = matches!(first_result.try_recv(), Err(mpsc::TryRecvError::Empty));
    release.send(()).unwrap();
    first.join().unwrap();
    retry.join().unwrap();
    assert!(
        first_still_held,
        "the first decoder returned before release"
    );
    assert!(matches!(
        first_result.recv().unwrap(),
        Err(ArchiveError::Cancelled)
    ));
    let page = result
        .expect("the retry waited for the canceled gzip decoder")
        .unwrap();
    assert_eq!(page.integrity(), PreviewRangeIntegrity::Verified);
    assert_eq!(page.size(), payload.len() as u64);
    let limits = ArchiveLimits::default();
    let cancel = CancellationToken::new();
    for offset in [0, super::super::PREVIEW_WINDOW_BYTES as u64] {
        let page = page.read(offset, &limits, &cancel).unwrap();
        let start = offset as usize;
        assert_eq!(
            page.bytes,
            payload[start..start + super::super::PREVIEW_WINDOW_BYTES]
        );
    }
    assert_eq!(fs::read(path).unwrap(), compressed);
}

#[test]
fn a_stream_reader_rejects_an_identical_replacement_of_the_open_file() {
    let corpus = corpus();
    let folder = Folder::new();
    let bytes = &corpus.get("gzip/named.gz").bytes;
    let path = folder.write("source.gz", bytes);
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    let snapshot = open(&path).unwrap();
    fs::rename(&path, folder.0.join("original.gz")).unwrap();
    folder.write("source.gz", bytes);
    fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), modified);

    // Call the provider directly so this also exercises its own identity
    // check independently of the archive traversal's backing check.
    assert!(matches!(
        snapshot.session.preview(
            0,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        ),
        Err(ArchiveError::SourceChanged)
    ));
}

#[test]
fn preview_extract_and_test_read_the_whole_stream_with_its_checks() {
    let corpus = corpus();
    let folder = Folder::new();
    let cancel = CancellationToken::new();
    let path = folder.write("notes.txt.zst", &corpus.get("zstd/two-frames.zst").bytes);
    let snapshot = open(&path).unwrap();
    let preview = preview_entry(&snapshot, 0, &ArchiveLimits::default(), &cancel).unwrap();
    assert_eq!(preview.bytes.len(), 20_880);

    let small = ArchiveLimits {
        max_preview_bytes: 1000,
        ..ArchiveLimits::default()
    };
    assert!(matches!(
        preview_entry(&snapshot, 0, &small, &cancel),
        Err(ArchiveError::LimitExceeded(_))
    ));

    let output = folder.0.join("out");
    let report = extract_archive(
        &snapshot,
        &ExtractionSelection::All,
        &output,
        &ExtractionLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    let written = fs::read(output.join("notes.txt")).unwrap();
    assert_eq!(hex(&Sha256::digest(&written)), corpus.payloads["text2"].1);

    let test = |snapshot| {
        test_archive(
            snapshot,
            &BTreeSet::new(),
            IntegrityMode::Test,
            &StreamLimits::default(),
            &cancel,
            &mut |_| {},
        )
        .unwrap()
    };
    assert_eq!(test(&snapshot).outcome, TestOutcome::Verified);
    // Brotli has no check: decoding succeeds, but nothing vouches for it.
    let brotli = open(&folder.write("page.br", &corpus.get("brotli/text.br").bytes)).unwrap();
    assert_eq!(test(&brotli).outcome, TestOutcome::Unverified);
    // A damaged check is reported as damage.
    let bad =
        open(&folder.write("bad.gz", &flipped(&corpus.get("gzip/no-name.gz").bytes, 8))).unwrap();
    assert_eq!(test(&bad).outcome, TestOutcome::Damaged);
}

#[test]
fn extraction_stops_a_bomb_at_the_entry_limit_and_keeps_the_destination_clean() {
    let corpus = corpus();
    let folder = Folder::new();
    let path = folder.write("zeros.bin.xz", &corpus.get("xz/zeros.xz").bytes);
    let snapshot = open(&path).unwrap();
    // The XZ index declares 8 MiB, so a 1 MiB limit refuses before writing.
    let output = folder.0.join("out");
    let limits = ExtractionLimits {
        stream: StreamLimits {
            max_entry_bytes: 1024 * 1024,
            ..StreamLimits::default()
        },
        ..ExtractionLimits::default()
    };
    let result = extract_archive(
        &snapshot,
        &ExtractionSelection::All,
        &output,
        &limits,
        &CancellationToken::new(),
        &mut |_| {},
    );
    assert!(
        matches!(result, Err(ArchiveError::LimitExceeded(_))),
        "{result:?}"
    );
    assert!(!output.join("zeros.bin").exists());

    // gzip declares nothing: the decoder stops at the limit while writing.
    let path = folder.write("zeros.bin.gz", &corpus.get("gzip/zeros.gz").bytes);
    let snapshot = open(&path).unwrap();
    let result = extract_archive(
        &snapshot,
        &ExtractionSelection::All,
        &output,
        &limits,
        &CancellationToken::new(),
        &mut |_| {},
    );
    // As for any entry, the partial output stays and the report names it.
    let report = result.unwrap();
    assert_eq!(report.status, ExtractionStatus::Failed);
    assert!(
        matches!(report.error, Some(ArchiveError::LimitExceeded(_))),
        "{report:?}"
    );
    let incomplete = report.incomplete.expect("the stopped entry is reported");
    assert_eq!(incomplete.entry_id, 0);
    assert!(incomplete.bytes_written <= 1024 * 1024);
    assert!(fs::metadata(output.join("zeros.bin")).unwrap().len() <= 1024 * 1024);
}

#[test]
fn a_stream_without_a_recorded_size_extracts_until_the_disk_reserve() {
    use super::super::FREE_SPACE_RESERVE;
    use super::super::free_space::test_space;

    let corpus = corpus();
    let folder = Folder::new();
    let cancel = CancellationToken::new();
    let extract = |snapshot: &super::super::ArchiveSnapshot, output: &Path| {
        extract_archive(
            snapshot,
            &ExtractionSelection::All,
            output,
            &ExtractionLimits::default(),
            &cancel,
            &mut |_| {},
        )
    };
    // XZ records 8 MiB, which would leave less than the reserve: refused
    // before the output folder exists.
    let xz = open(&folder.write("zeros.bin.xz", &corpus.get("xz/zeros.xz").bytes)).unwrap();
    let output = folder.0.join("xz");
    {
        let _space = test_space::set(FREE_SPACE_RESERVE + 1024);
        let result = extract(&xz, &output);
        assert!(
            matches!(
                result,
                Err(ArchiveError::InsufficientSpace {
                    needed: Some(8_388_608),
                    ..
                })
            ),
            "{result:?}"
        );
        assert!(!output.exists());
    }

    // gzip records no size, so nothing is refused up front; the write that
    // finds the reserve reached stops it, and the file is reported. The
    // free-space unit tests cover the check every 32 MiB within a file.
    let gzip = open(&folder.write("zeros.bin.gz", &corpus.get("gzip/zeros.gz").bytes)).unwrap();
    let output = folder.0.join("gzip");
    {
        let _space = test_space::set(FREE_SPACE_RESERVE - 1);
        let report = extract(&gzip, &output).unwrap();
        assert_eq!(report.status, ExtractionStatus::Failed);
        assert!(
            matches!(
                report.error,
                Some(ArchiveError::InsufficientSpace { needed: None, .. })
            ),
            "{report:?}"
        );
        assert_eq!(report.incomplete.map(|entry| entry.entry_id), Some(0));
    }

    // With room on the disk, the whole stream extracts: no size limit.
    let output = folder.0.join("complete");
    let report = extract(&gzip, &output).unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(
        fs::metadata(output.join("zeros.bin")).unwrap().len(),
        8_388_608
    );
}

// Writing. ------------------------------------------------------------------

fn create(
    folder: &Folder,
    input: &Path,
    name: &str,
    format: CreateFormat,
) -> Result<PathBuf, ArchiveError> {
    let cancel = CancellationToken::new();
    let limits = StreamLimits::default();
    let inputs =
        plan_new_archive_inputs(&[input.to_owned()], &InputLimits::from(&limits), &cancel)?;
    let destination = folder.0.join(name);
    create_archive(
        &inputs,
        &destination,
        &CreateOptions {
            format,
            ..CreateOptions::default()
        },
        &limits,
        &cancel,
        &mut |_| {},
    )?;
    Ok(destination)
}

#[test]
fn every_writer_round_trips_deterministically_through_the_independent_decoders_contract() {
    let corpus = corpus();
    let folder = Folder::new();
    let payload = corpus.get("gzip/no-name.gz");
    let mut source = Vec::new();
    decode(
        StreamFormat::Gzip,
        &mut &payload.bytes[..],
        &mut source,
        &DecodeBudget {
            max_output: u64::MAX,
            output_limit: "",
            max_input: u64::MAX,
            input_limit: "",
            deadline: Some(Instant::now() + Duration::from_secs(60)),
            time_limit: "",
            cancel: &CancellationToken::new(),
            memory: crate::archive::DecoderMemory::Available,
            recorded_size: None,
        },
        &mut |_| {},
    )
    .unwrap();
    let input = folder.write("input.txt", &source);
    for format in StreamFormat::ALL
        .into_iter()
        .filter(|format| format.writes())
    {
        let levels = format.levels().unwrap();
        // Every level of a format with three or fewer, such as Zstandard.
        let mut chosen = if levels.clone().count() <= 3 {
            levels.clone().collect()
        } else {
            vec![*levels.start(), *levels.end()]
        };
        chosen.dedup();
        for level in chosen {
            let options = CreateFormat::Stream(StreamWriteOptions { format, level });
            let name = format!("{level}.{}", format.extension());
            let first = create(&folder, &input, &name, options).unwrap();
            let bytes = fs::read(&first).unwrap();
            let (decoded, sha) = decode_all(format, &bytes).unwrap();
            assert_eq!(
                (decoded.bytes, sha.as_str()),
                (10_440, corpus.payloads["text"].1),
                "{format:?} {level}"
            );
            let again = create(&folder, &input, &format!("again-{name}"), options).unwrap();
            assert_eq!(
                fs::read(again).unwrap(),
                bytes,
                "{format:?} {level} is deterministic"
            );
            if format == StreamFormat::Gzip {
                // No name and no time: `gzip -n` output.
                assert_eq!(bytes[3], 0, "no optional gzip fields");
                assert_eq!(&bytes[4..8], &[0; 4], "no time");
            }
            let snapshot = open(&first).unwrap();
            assert_eq!(snapshot.capabilities().format.id, format.id());
        }
    }
}

#[test]
fn writing_a_stream_refuses_what_it_cannot_write_faithfully() {
    let folder = Folder::new();
    let input = folder.write("input.txt", b"hello");
    let other = folder.write("other.txt", b"world");
    let gzip = CreateFormat::stream(StreamFormat::Gzip).unwrap();
    let unsupported = |result: Result<PathBuf, ArchiveError>| {
        assert!(
            matches!(result, Err(ArchiveError::Unsupported(_))),
            "{result:?}"
        );
    };
    // Levels outside the validated range.
    unsupported(create(
        &folder,
        &input,
        "a.gz",
        CreateFormat::Stream(StreamWriteOptions {
            format: StreamFormat::Gzip,
            level: 0,
        }),
    ));
    unsupported(create(
        &folder,
        &input,
        "a.xz",
        CreateFormat::Stream(StreamWriteOptions {
            format: StreamFormat::Xz,
            level: 9,
        }),
    ));
    unsupported(create(
        &folder,
        &input,
        "a.zst",
        CreateFormat::Stream(StreamWriteOptions {
            format: StreamFormat::Zstd,
            level: 4,
        }),
    ));
    // Formats that are read only.
    assert_eq!(CreateFormat::stream(StreamFormat::Compress), None);
    unsupported(create(
        &folder,
        &input,
        "a.Z",
        CreateFormat::Stream(StreamWriteOptions {
            format: StreamFormat::Compress,
            level: 1,
        }),
    ));
    assert_eq!(CreateFormat::stream(StreamFormat::Lz4), None);
    unsupported(create(
        &folder,
        &input,
        "a.lz4",
        CreateFormat::Stream(StreamWriteOptions {
            format: StreamFormat::Lz4,
            level: 1,
        }),
    ));
    // A stream holds one file.
    let cancel = CancellationToken::new();
    let limits = StreamLimits::default();
    let two = plan_new_archive_inputs(
        &[input.clone(), other],
        &InputLimits::from(&limits),
        &cancel,
    )
    .unwrap();
    let result = create_archive(
        &two,
        &folder.0.join("two.gz"),
        &CreateOptions {
            format: gzip,
            ..CreateOptions::default()
        },
        &limits,
        &cancel,
        &mut |_| {},
    );
    assert!(
        matches!(result, Err(ArchiveError::Unsupported(_))),
        "{result:?}"
    );
    let directory = folder.0.join("folder");
    fs::create_dir(&directory).unwrap();
    unsupported(create(&folder, &directory, "folder.gz", gzip));
    // An existing name is never replaced.
    let taken = folder.write("taken.gz", b"keep");
    assert!(create(&folder, &input, "taken.gz", gzip).is_err());
    assert_eq!(fs::read(taken).unwrap(), b"keep");
    assert!(!folder.0.join("two.gz").exists());
}

// Damage the review found, built from the independent corpus. ---------------

/// The offset of an XZ file's last index and its length, from the footer.
fn xz_index(bytes: &[u8]) -> (usize, usize) {
    let footer = &bytes[bytes.len() - 12..];
    let backward = u32::from_le_bytes(footer[4..8].try_into().unwrap()) as usize;
    let size = (backward + 1) * 4;
    (bytes.len() - 12 - size, size)
}

/// Change the uncompressed size of the only index record by one and fix the
/// index CRC, so only the record disagrees with the block it describes.
fn xz_with_wrong_record(bytes: &[u8]) -> Vec<u8> {
    let mut bytes = bytes.to_vec();
    let (start, size) = xz_index(&bytes);
    let index = &mut bytes[start..start + size];
    assert_eq!(&index[..2], &[0, 1], "one record");
    // Skip the unpadded size; the next integer is the uncompressed size.
    let unpadded = index[2..].iter().position(|byte| byte & 0x80 == 0).unwrap() + 1;
    let field = 2 + unpadded;
    assert_ne!(index[field] & 0x7f, 0x7f);
    index[field] += 1;
    let crc = crc32fast::hash(&index[..size - 4]);
    index[size - 4..].copy_from_slice(&crc.to_le_bytes());
    bytes
}

#[test]
fn xz_checks_every_stream_and_every_index_record() {
    let corpus = corpus();
    let crc64 = &corpus.get("xz/crc64.xz").bytes;
    let none = &corpus.get("xz/no-check.xz").bytes;
    // A file is checked only when every stream in it has a check.
    for (first, second) in [(crc64, none), (none, crc64)] {
        let mut joined = first.clone();
        joined.extend_from_slice(second);
        let (decoded, _) = decode_all(StreamFormat::Xz, &joined).unwrap();
        assert_eq!(decoded.members, 2);
        assert!(!decoded.checked);
    }
    let mut both = crc64.clone();
    both.extend_from_slice(&corpus.get("xz/crc32.xz").bytes);
    assert!(decode_all(StreamFormat::Xz, &both).unwrap().0.checked);

    // An index record that disagrees with its block is damage, even with a
    // valid index CRC; the listed size comes from that index until then.
    let wrong = xz_with_wrong_record(crc64);
    assert_eq!(
        decode_all(StreamFormat::Xz, &wrong).unwrap_err(),
        StreamFailure::CheckMismatch { check: "XZ index" }
    );
    let folder = Folder::new();
    let snapshot = open(&folder.write("wrong.xz", &wrong)).unwrap();
    assert_eq!(snapshot.entries[0].recorded_size(), Some(10_441));
    let report = test_archive(
        &snapshot,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.outcome, TestOutcome::Damaged);
}

/// The footer says how long the index is (#1137). One of 4 bytes has no room for any of
/// its fields and ended the program. `xz -t` refuses all of these.
#[test]
fn xz_footers_with_a_wrong_size_of_the_index_are_damage() {
    let corpus = corpus();
    let healthy = &corpus.get("xz/crc64.xz").bytes;
    let with_size = |backward: u32| {
        let mut bytes = healthy.clone();
        let footer = bytes.len() - 12;
        bytes[footer + 4..footer + 8].copy_from_slice(&backward.to_le_bytes());
        let crc = crc32fast::hash(&bytes[footer + 4..footer + 10]);
        bytes[footer..footer + 4].copy_from_slice(&crc.to_le_bytes());
        bytes
    };
    let right = (xz_index(healthy).1 / 4 - 1) as u32;
    assert_eq!(&with_size(right), healthy);
    let short = b"\xfd7zXZ\0\0\x04\xe6\xd6\xb4\x46\0\0\0\0\xba\x65\xaf\xb6\0\0\0\0\0\x04YZ";
    let mut files = vec![short.to_vec(), [&healthy[..], short].concat()];
    files.extend([right + 1, right - 1, 0, 1, u32::MAX].map(with_size));
    let folder = Folder::new();
    for (at, bytes) in files.iter().enumerate() {
        assert_eq!(facts_of(StreamFormat::Xz, bytes).size, None, "{at}");
        assert!(decode_all(StreamFormat::Xz, bytes).is_err(), "{at}");
        let snapshot = open(&folder.write(&format!("{at}.xz"), bytes)).unwrap();
        let report = test_archive(
            &snapshot,
            &BTreeSet::new(),
            IntegrityMode::Test,
            &StreamLimits::user_started(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(report.outcome, TestOutcome::Damaged, "{at}");
    }
}

#[test]
fn xz_sizes_come_from_a_bounded_walk_back_through_the_indexes() {
    let corpus = corpus();
    let folder = Folder::new();
    let size = |name: &str, bytes: &[u8]| {
        open(&folder.write(name, bytes)).unwrap().entries[0].recorded_size()
    };
    assert_eq!(
        size("padded.xz", &corpus.get("xz/padded.xz").bytes),
        Some(10_440)
    );
    let empty = &corpus.get("xz/empty.xz").bytes;
    assert_eq!(size("ten.xz", &empty.repeat(10)), Some(0));

    // Padding that is not a multiple of four leaves the size unknown, and
    // decoding names the bytes that follow the stream.
    let mut odd = corpus.get("xz/crc64.xz").bytes.clone();
    odd.extend_from_slice(&[0; 3]);
    assert_eq!(size("odd.xz", &odd), None);

    // A broken footer leaves the size unknown instead of failing the open.
    let mut footer = corpus.get("xz/crc64.xz").bytes.clone();
    let at = footer.len() - 12;
    footer[at] ^= 1;
    assert_eq!(size("footer.xz", &footer), None);

    // Past MAX_TRAILERS streams the walk stops, so a file of many tiny
    // streams opens quickly; decoding still reads every stream.
    let many = empty.repeat(4097);
    assert_eq!(size("many.xz", &many), None);
    let (decoded, _) = decode_all(StreamFormat::Xz, &many).unwrap();
    assert_eq!((decoded.members, decoded.bytes), (4097, 0));

    // The walk spends the read budget and honors cancellation.
    let limits = ArchiveLimits {
        max_read_bytes: 64,
        ..ArchiveLimits::default()
    };
    let path = folder.write("budget.xz", &empty.repeat(10));
    assert!(matches!(
        open_archive(
            &path,
            &FilenamePolicy::default(),
            &limits,
            &CancellationToken::new()
        ),
        Err(ArchiveError::LimitExceeded(_))
    ));
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert!(matches!(
        open_archive(
            &path,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &cancel
        ),
        Err(ArchiveError::Cancelled)
    ));
}

/// Where a Zstandard frame header stores the content size, and its length.
fn zstd_content_size_field(bytes: &[u8]) -> (usize, usize) {
    let descriptor = bytes[4];
    let single_segment = descriptor & 0x20 != 0;
    let window = usize::from(!single_segment);
    let dictionary = [0, 1, 2, 4][usize::from(descriptor & 3)];
    let length = match descriptor >> 6 {
        0 => usize::from(single_segment),
        1 => 2,
        2 => 4,
        _ => 8,
    };
    (5 + window + dictionary, length)
}

#[test]
fn zstandard_checks_each_frames_content_size_and_reports_a_cut_header() {
    let corpus = corpus();
    // zstd records the content size of an empty input, here 0 in one byte.
    let empty = &corpus.get("zstd/empty.zst").bytes;
    let (offset, length) = zstd_content_size_field(empty);
    assert_eq!((length, empty[offset]), (1, 0));
    let mut wrong = empty.clone();
    wrong[offset] = 1;
    assert_eq!(
        decode_all(StreamFormat::Zstd, &wrong).unwrap_err(),
        StreamFailure::CheckMismatch {
            check: "Zstandard frame content size"
        }
    );
    // A cut inside the first block header is a truncation, not damage.
    let original = &corpus.get("zstd/checksum.zst").bytes;
    let (offset, length) = zstd_content_size_field(original);
    let header = offset + length;
    for cut in header..header + 3 {
        assert_eq!(
            decode_all(StreamFormat::Zstd, &original[..cut]).unwrap_err(),
            StreamFailure::Truncated,
            "cut at {cut}"
        );
    }
}

#[test]
fn lzma_accepts_an_end_marker_after_a_declared_size() {
    use std::io::Write as _;

    // liblzma accepts this form; `xz --format=lzma -t` passed the review's
    // probe. Only lzma-rust2 writes it here, so this checks the boundary.
    let payload = b"a declared size and an end marker\n".repeat(64);
    for end_marker in [true, false] {
        let mut bytes = Vec::new();
        let mut writer = lzma_rust2::LzmaWriter::new(
            &mut bytes,
            &lzma_rust2::LzmaOptions::with_preset(6),
            true,
            end_marker,
            Some(payload.len() as u64),
        )
        .unwrap();
        writer.write_all(&payload).unwrap();
        writer.finish().unwrap();
        let (decoded, _) = decode_all(StreamFormat::LzmaAlone, &bytes).unwrap();
        assert_eq!(
            decoded.bytes,
            payload.len() as u64,
            "end marker {end_marker}"
        );
        let mut extra = bytes.clone();
        extra.push(0);
        assert!(matches!(
            decode_all(StreamFormat::LzmaAlone, &extra).unwrap_err(),
            StreamFailure::TrailingData { .. }
        ));
    }
}

#[test]
fn a_gzip_header_of_any_length_opens_and_info_shows_its_comment() {
    let corpus = corpus();
    let mut gzip = corpus.get("gzip/no-name.gz").bytes.clone();
    assert_eq!(gzip[3], 0, "no optional header fields");
    // RFC 1952 sets no length for the comment; an open read about 70 KB
    // of the header before and showed nothing of a longer one.
    gzip[3] = 0x10;
    let mut comment = vec![b'c'; 80_000];
    comment.push(0);
    gzip.splice(10..10, comment);
    assert_eq!(
        decode_all(StreamFormat::Gzip, &gzip).unwrap().0.bytes,
        10_440
    );
    let folder = Folder::new();
    let snapshot = open(&folder.write("long.txt.gz", &gzip)).unwrap();
    assert_eq!(snapshot.entries.len(), 1);
    let properties = super::super::archive_properties(
        &snapshot,
        &BTreeSet::new(),
        &BTreeSet::new(),
        &CancellationToken::new(),
    )
    .unwrap();
    let comment = properties
        .format_details
        .iter()
        .find(|detail| detail.label == "Header comment")
        .unwrap();
    // Info shows the first 1,024 bytes, and says there is more.
    assert_eq!(comment.value, format!("{}…", "c".repeat(1024)));
}

#[test]
fn detection_and_headers_match_what_the_records_say() {
    // lzip: another version is refused as unsupported, not as damage.
    let corpus = corpus();
    let mut lzip = corpus.get("lzip/text.lz").bytes.clone();
    lzip[4] = 0;
    assert!(matches!(
        decode_all(StreamFormat::Lzip, &lzip).unwrap_err(),
        StreamFailure::Unsupported { .. }
    ));
    // LZMA has no signature, so the name has to say it, also for a TAR.
    let lzma = &corpus.get("lzma/text.lzma").bytes;
    for file in ["text.lzma", "backup.TLZ"] {
        let found = StreamFormat::detect(file, lzma);
        assert_eq!(found, Some(StreamFormat::LzmaAlone), "{file}");
    }
    assert_eq!(StreamFormat::detect("backup.dat", lzma), None);
    // Brotli: the large-window code is the one invalid first byte.
    assert_eq!(StreamFormat::from_name("page.br", &[0x11]), None);
    assert_eq!(StreamFormat::from_name("page.br", &[0x91]), None);
    assert_eq!(
        StreamFormat::from_name("page.br", &corpus.get("brotli/text.br").bytes),
        Some(StreamFormat::Brotli)
    );
}

#[test]
fn a_skippable_frame_hides_neither_lz4_nor_zstandard() {
    let corpus = corpus();
    let folder = Folder::new();
    let skippable = |size: u32| {
        let mut frame = 0x184d_2a50_u32.to_le_bytes().to_vec();
        frame.extend(size.to_le_bytes());
        frame.resize(8 + size as usize, 0x28);
        frame
    };
    let zstd = &corpus.get("zstd/checksum.zst").bytes;
    for (size, small) in [
        (0, true),
        (100, true),
        (400, true),
        (600, false),
        (100_000, false),
    ] {
        for (start, frame, format) in [
            (skippable(size), &corpus.get("lz4/text.lz4").bytes, "lz4"),
            (
                [skippable(size), skippable(3)].concat(),
                &corpus.get("lz4/legacy.lz4").bytes,
                "lz4",
            ),
            (skippable(size), zstd, "zstd"),
        ] {
            let file = [&start, frame].map(Vec::as_slice).concat();
            // Detection reads only the start, and opening finds the frame.
            let start = &file[..file.len().min(512)];
            let expected = if small { format } else { "zstd" };
            assert_eq!(StreamFormat::detect("a.bin", start).unwrap().id(), expected);
            for name in ["a.lz4", "a.zst", "a.bin"] {
                let snapshot = open(&folder.write(name, &file)).unwrap();
                assert_eq!(snapshot.capabilities().format.id, format, "{size} {name}");
                let limits = ArchiveLimits::default();
                let bytes = preview_entry(&snapshot, 0, &limits, &CancellationToken::new())
                    .unwrap()
                    .bytes;
                assert_eq!(hex(&Sha256::digest(&bytes)), corpus.payloads["text"].1);
            }
        }
    }
    // The start of a skippable frame alone names no other format.
    let start = skippable(9);
    for keep in 0..start.len() {
        let expected = (keep >= 4).then_some(StreamFormat::Zstd);
        assert_eq!(StreamFormat::from_signature(&start[..keep]), expected);
    }
    // The magic number of a legacy frame needs the size of a block after it.
    let legacy = |size: u32| {
        let start = [0x184c_2102_u32.to_le_bytes(), size.to_le_bytes()].concat();
        StreamFormat::from_signature(&start)
    };
    assert_eq!(legacy(700), Some(StreamFormat::Lz4));
    assert_eq!(legacy(0x184d_2204), Some(StreamFormat::Lz4));
    for size in [0, 9 << 20, u32::MAX] {
        assert_eq!(legacy(size), None);
    }
}

#[test]
fn creating_a_stream_has_no_time_or_size_limit_and_stops_when_cancelled() {
    let folder = Folder::new();
    let input = folder.write("input.txt", &b"no limit\n".repeat(1000));
    let cancel = CancellationToken::new();
    // The ZIP write limits do not apply to one compressed file.
    let limits = StreamLimits {
        max_entry_bytes: 1,
        max_total_bytes: 1,
        operation_timeout: Duration::ZERO,
        ..StreamLimits::default()
    };
    let inputs = plan_new_archive_inputs(
        std::slice::from_ref(&input),
        &InputLimits::from(&StreamLimits::default()),
        &cancel,
    )
    .unwrap();
    let options = CreateOptions {
        format: CreateFormat::stream(StreamFormat::Xz).unwrap(),
        ..CreateOptions::default()
    };
    let mut phases = Vec::new();
    let created = create_archive(
        &inputs,
        &folder.0.join("input.txt.xz"),
        &options,
        &limits,
        &cancel,
        &mut |sample| phases.push(sample.phase),
    )
    .unwrap();
    assert_eq!(created.snapshot.entries.len(), 1);
    assert!(phases.contains(&super::super::CreatePhase::Verifying));

    // A cancel in any phase before publication leaves no output.
    for stop in [
        super::super::CreatePhase::Writing,
        super::super::CreatePhase::Verifying,
        super::super::CreatePhase::Publishing,
    ] {
        let cancel = CancellationToken::new();
        let destination = folder.0.join(format!("{stop:?}.xz"));
        let result = create_archive(
            &inputs,
            &destination,
            &options,
            &limits,
            &cancel,
            &mut |sample| {
                if sample.phase == stop {
                    cancel.cancel();
                }
            },
        );
        assert!(
            matches!(result, Err(ArchiveError::Cancelled)),
            "{stop:?}: {result:?}"
        );
        assert!(!destination.exists(), "{stop:?}");
    }
    assert_eq!(
        fs::read_dir(&folder.0).unwrap().count(),
        2,
        "only the input and the stream remain"
    );
}

// Separate Outputs: one stream per selected file (#379). -------------------

fn plan_streams(sources: &[PathBuf], format: StreamFormat) -> super::super::CreateBatchPlan {
    super::super::plan_create_batch(
        sources,
        super::super::BatchOutput::Stream(format),
        None,
        &InputLimits::from(&StreamLimits::user_started()),
        &CancellationToken::new(),
    )
    .unwrap()
}

fn stream_options(format: StreamFormat, skip_problems: bool) -> CreateOptions {
    CreateOptions {
        format: CreateFormat::stream(format).unwrap(),
        skip_problems,
        ..CreateOptions::default()
    }
}

fn decoded_file(format: StreamFormat, path: &Path) -> Vec<u8> {
    let mut bytes = Vec::new();
    decode(
        format,
        &mut fs::File::open(path).unwrap(),
        &mut bytes,
        &DecodeBudget {
            max_output: u64::MAX,
            output_limit: "",
            max_input: u64::MAX,
            input_limit: "",
            deadline: None,
            time_limit: "",
            cancel: &CancellationToken::new(),
            memory: crate::archive::DecoderMemory::Available,
            recorded_size: None,
        },
        &mut |_| {},
    )
    .unwrap();
    bytes
}

fn names_in(folder: &Path) -> BTreeSet<String> {
    fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

#[test]
fn separate_outputs_write_one_verified_stream_per_selected_file() {
    use super::super::{BatchOutput, InputAction, InputSkip, create_archive_batch};

    let folder = Folder::new();
    let notes = folder.write("notes.txt", b"meeting notes\n");
    let data = folder.write("data.csv", &b"time,depth\n".repeat(500));
    let other = folder.0.join("other");
    fs::create_dir(&other).unwrap();
    let twin = other.join("notes.txt");
    fs::write(&twin, b"the other notes\n").unwrap();
    let photos = folder.0.join("Photos");
    fs::create_dir(&photos).unwrap();
    fs::write(photos.join("beach.jpg"), b"jpeg").unwrap();
    let destination = folder.0.join("out");
    fs::create_dir(&destination).unwrap();

    let plan = plan_streams(
        &[notes.clone(), data.clone(), twin.clone(), photos.clone()],
        StreamFormat::Gzip,
    );
    assert_eq!(plan.output(), BatchOutput::Stream(StreamFormat::Gzip));
    // Named after each file with the format's suffix; a second notes.txt is
    // numbered, as a second ZIP of one name is.
    let names: Vec<_> = plan
        .archives()
        .iter()
        .map(|planned| planned.filename.as_deref())
        .collect();
    assert_eq!(
        names,
        [
            None,
            Some("data.csv.gz"),
            Some("notes.txt.gz"),
            Some("notes.txt (2).gz"),
        ]
    );
    // The folder is listed as skipped, without reading what it holds.
    let skipped = &plan.archives()[0].inputs.preview().items;
    assert_eq!(skipped.len(), 1, "{skipped:?}");
    assert_eq!(skipped[0].path, "Photos/");
    assert_eq!(
        skipped[0].action,
        InputAction::Skip {
            reason: InputSkip::FolderInStream
        }
    );
    assert_eq!(plan.archives()[0].summary.problems, 1);

    // Without Skip Problems the folder refuses the batch before anything
    // is written, and names it.
    let cancel = CancellationToken::new();
    let limits = StreamLimits::user_started();
    let refused = create_archive_batch(
        &plan,
        &destination,
        &stream_options(StreamFormat::Gzip, false),
        &limits,
        &cancel,
        &mut |_| {},
    )
    .unwrap_err();
    match &refused {
        ArchiveError::InputUnavailable { path, reason } => {
            assert_eq!(Path::new(path), photos);
            assert_eq!(reason, "is a folder, and a compressed file holds one file");
        }
        other => panic!("{other:?}"),
    }
    assert!(names_in(&destination).is_empty());

    // With it, each file becomes its own verified stream.
    let mut outputs = BTreeSet::new();
    let batch = create_archive_batch(
        &plan,
        &destination,
        &stream_options(StreamFormat::Gzip, true),
        &limits,
        &cancel,
        &mut |sample| {
            outputs.insert(sample.archive);
            assert_eq!(sample.total, 3);
        },
    )
    .unwrap();
    assert_eq!(outputs, BTreeSet::from([1, 2, 3]));
    assert_eq!(batch.output, BatchOutput::Stream(StreamFormat::Gzip));
    assert_eq!(batch.skipped, 1);
    assert!(batch.destination_verified);
    assert_eq!(
        batch.metadata_policy.summary,
        super::STREAM_CREATE_POLICY.summary
    );
    let written: Vec<_> = batch
        .archives
        .iter()
        .map(|report| (PathBuf::from(&report.destination), report.format.as_str()))
        .collect();
    assert_eq!(
        written,
        [
            (destination.join("data.csv.gz"), "gzip"),
            (destination.join("notes.txt.gz"), "gzip"),
            (destination.join("notes.txt (2).gz"), "gzip"),
        ]
    );
    assert_eq!(
        names_in(&destination),
        BTreeSet::from([
            "data.csv.gz".into(),
            "notes.txt.gz".into(),
            "notes.txt (2).gz".into()
        ]),
        "no stage is left"
    );
    for (input, name) in [
        (&data, "data.csv.gz"),
        (&notes, "notes.txt.gz"),
        (&twin, "notes.txt (2).gz"),
    ] {
        assert_eq!(
            decoded_file(StreamFormat::Gzip, &destination.join(name)),
            fs::read(input).unwrap(),
            "{name}"
        );
    }
    // Each opens as one file named after it.
    let opened = open(&destination.join("notes.txt.gz")).unwrap();
    assert_eq!(opened.entries.len(), 1);
    assert_eq!(opened.entries[0].name.display, "notes.txt");
    // The inputs are as they were.
    assert_eq!(fs::read(&notes).unwrap(), b"meeting notes\n");
    assert_eq!(fs::read(photos.join("beach.jpg")).unwrap(), b"jpeg");
}

#[test]
fn separate_streams_keep_the_finished_outputs_when_one_stops() {
    use super::super::{CreatePhase, create_archive_batch};

    let folder = Folder::new();
    let a = folder.write("a.txt", b"first");
    let b = folder.write("b.txt", b"second");
    let c = folder.write("c.txt", b"third");
    let plan = plan_streams(&[a.clone(), b.clone(), c.clone()], StreamFormat::Xz);
    let options = stream_options(StreamFormat::Xz, false);
    let limits = StreamLimits::user_started();

    // A name that exists is refused before any output is written, and the
    // file there keeps its bytes.
    let destination = folder.0.join("taken");
    fs::create_dir(&destination).unwrap();
    fs::write(destination.join("c.txt.xz"), b"occupied").unwrap();
    let blocked = create_archive_batch(
        &plan,
        &destination,
        &options,
        &limits,
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(
        matches!(blocked, ArchiveError::DestinationExists(_)),
        "{blocked:?}"
    );
    assert_eq!(names_in(&destination), BTreeSet::from(["c.txt.xz".into()]));
    assert_eq!(fs::read(destination.join("c.txt.xz")).unwrap(), b"occupied");

    // A cancel in any phase of the second output keeps the first, which is
    // reported, and leaves no part of the second.
    for stop in [
        CreatePhase::Writing,
        CreatePhase::Verifying,
        CreatePhase::Publishing,
    ] {
        let destination = folder.0.join(format!("{stop:?}"));
        fs::create_dir(&destination).unwrap();
        let cancel = CancellationToken::new();
        let stopped = create_archive_batch(
            &plan,
            &destination,
            &options,
            &limits,
            &cancel,
            &mut |sample| {
                if sample.archive == 2 && sample.current.phase == stop {
                    cancel.cancel();
                }
            },
        )
        .unwrap_err();
        assert!(
            stopped
                .to_string()
                .starts_with("saved 1 XZ file before stopping. "),
            "{stopped}"
        );
        let ArchiveError::CreateBatchIncomplete {
            published,
            destination_verified,
            cause,
        } = stopped
        else {
            panic!("{stop:?}: {stopped:?}")
        };
        assert_eq!(*cause, ArchiveError::Cancelled, "{stop:?}");
        assert!(destination_verified);
        assert_eq!(published.len(), 1);
        assert_eq!(
            Path::new(&published[0].destination),
            destination.join("a.txt.xz")
        );
        assert_eq!(
            names_in(&destination),
            BTreeSet::from(["a.txt.xz".into()]),
            "{stop:?}"
        );
        assert_eq!(
            decoded_file(StreamFormat::Xz, &destination.join("a.txt.xz")),
            b"first"
        );
    }

    // A file that changed after the review stops the batch at its output;
    // the outputs before it stay, and no input is touched.
    fs::write(&b, b"changed after the review").unwrap();
    let destination = folder.0.join("changed");
    fs::create_dir(&destination).unwrap();
    let stopped = create_archive_batch(
        &plan,
        &destination,
        &options,
        &limits,
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    let ArchiveError::CreateBatchIncomplete {
        published, cause, ..
    } = stopped
    else {
        panic!("{stopped:?}")
    };
    assert!(
        matches!(*cause, ArchiveError::InputUnavailable { .. }),
        "{cause:?}"
    );
    assert_eq!(published.len(), 1);
    assert_eq!(names_in(&destination), BTreeSet::from(["a.txt.xz".into()]));
    assert_eq!(fs::read(&a).unwrap(), b"first");
    assert_eq!(fs::read(&b).unwrap(), b"changed after the review");
    assert_eq!(fs::read(&c).unwrap(), b"third");
}

#[test]
fn separate_streams_have_no_write_limits_and_match_their_plan() {
    use super::super::sevenz::SevenZipWriteOptions;
    use super::super::{check_create_batch_options, create_archive_batch};

    let folder = Folder::new();
    let input = folder.write("input.txt", &b"no limit\n".repeat(1000));
    let destination = folder.0.join("out");
    fs::create_dir(&destination).unwrap();
    let plan = plan_streams(std::slice::from_ref(&input), StreamFormat::Gzip);
    let cancel = CancellationToken::new();
    // The ZIP write limits do not apply to compressed files.
    let zip_limits = StreamLimits {
        max_entries: 0,
        max_entry_bytes: 1,
        max_total_bytes: 1,
        max_read_bytes: 1,
        operation_timeout: Duration::ZERO,
        decoder_memory: crate::archive::DecoderMemory::Available,
    };
    let batch = create_archive_batch(
        &plan,
        &destination,
        &stream_options(StreamFormat::Gzip, false),
        &zip_limits,
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(batch.archives.len(), 1);

    // The plan's names and skips are for gzip: another format, ZIP or a
    // format not written per item needs a plan of its own.
    for options in [
        stream_options(StreamFormat::Xz, false),
        CreateOptions::default(),
        CreateOptions {
            format: CreateFormat::SevenZip(SevenZipWriteOptions::level(5)),
            ..CreateOptions::default()
        },
    ] {
        let result = check_create_batch_options(&plan, &options, false, &zip_limits, &cancel);
        assert!(
            matches!(result, Err(ArchiveError::Unsupported(_))),
            "options from a different format should be rejected"
        );
    }
    // Only a folder leaves nothing to write.
    let only = folder.0.join("Only");
    fs::create_dir(&only).unwrap();
    let folders = plan_streams(&[only], StreamFormat::Gzip);
    let result = check_create_batch_options(
        &folders,
        &stream_options(StreamFormat::Gzip, true),
        false,
        &StreamLimits::user_started(),
        &cancel,
    );
    assert!(
        matches!(
            result,
            Err(ArchiveError::Unsupported(text)) if text.starts_with("choose at least one file")
        ),
        "a folders-only selection should be rejected as having no files"
    );
}

#[test]
fn writing_a_stream_keeps_the_free_space_reserve() {
    use super::super::FREE_SPACE_RESERVE;
    use super::super::free_space::test_space;

    let folder = Folder::new();
    let input = folder.write("input.txt", b"kept on a full disk");
    let gzip = CreateFormat::stream(StreamFormat::Gzip).unwrap();
    {
        let _space = test_space::set(FREE_SPACE_RESERVE);
        let result = create(&folder, &input, "input.txt.gz", gzip);
        assert!(
            matches!(
                result,
                Err(ArchiveError::InsufficientSpace { needed: None, .. })
            ),
            "{result:?}"
        );
    }
    assert_eq!(
        names_in(&folder.0),
        BTreeSet::from(["input.txt".into()]),
        "no stage or output is left"
    );
    // With room, the same file is written.
    create(&folder, &input, "input.txt.gz", gzip).unwrap();
}

// Zstandard dictionaries (#380). -----------------------------------------

/// The dictionary fixtures, with the ID `zstd/dictionary.dict` has.
fn dictionaries() -> (Corpus, u32) {
    let corpus = read_corpus(DICTIONARIES);
    let id = corpus
        .get("zstd/dictionary.dict")
        .expected
        .strip_prefix("dictionary:")
        .unwrap()
        .parse()
        .unwrap();
    (corpus, id)
}

/// Open `path`, using `chosen` for the dictionary `id` when given.
fn open_with_dictionary(
    path: &Path,
    id: u32,
    chosen: Option<&Path>,
) -> Result<super::super::ArchiveSnapshot, ArchiveError> {
    let mut policy = SidecarPolicy::siblings_of(path);
    if let Some(file) = chosen {
        policy.approve(
            &SidecarReference::Stored(format!("dictionary {id}")),
            file.to_path_buf(),
        );
    }
    let limits = ArchiveLimits::default();
    let cancel = CancellationToken::new();
    let budget = TraversalBudget::new(TraversalLimits::default(), &cancel);
    let filenames = FilenamePolicy::default();
    let mut request = OpenRequest::new(&filenames, &limits, &budget);
    request.sidecars = Some(&policy);
    builtin_registry().open_request(path, &request)
}

fn budget(cancel: &CancellationToken) -> DecodeBudget<'_> {
    DecodeBudget {
        max_output: u64::MAX,
        output_limit: "",
        max_input: u64::MAX,
        input_limit: "",
        deadline: None,
        time_limit: "",
        cancel,
        memory: DecoderMemory::Available,
        recorded_size: None,
    }
}

#[test]
fn a_zstd_frame_names_its_dictionary() {
    let corpus = corpus();
    let (dictionaries, id) = dictionaries();
    let named = |name: &str, corpus: &Corpus| {
        ZstdFrame::parse(&corpus.get(name).bytes)
            .unwrap()
            .dictionary_id
    };
    assert_eq!(named("zstd/dictionary.zst", &corpus), Some(id));
    assert_eq!(named("zstd/with-dictionary.zst", &dictionaries), Some(id));
    assert_eq!(named("zstd/checksum.zst", &corpus), None);
    // The regenerated frame is the corpus's, byte for byte.
    assert_eq!(
        corpus.get("zstd/dictionary.zst").bytes,
        dictionaries.get("zstd/with-dictionary.zst").bytes
    );
    // A one-byte ID field, and an ID field of zero, which names none.
    let mut frame = vec![0x28, 0xb5, 0x2f, 0xfd, 0x01, 0x00, 0x07];
    assert_eq!(ZstdFrame::parse(&frame).unwrap().dictionary_id, Some(7));
    frame[6] = 0;
    assert_eq!(ZstdFrame::parse(&frame).unwrap().dictionary_id, None);
}

#[test]
fn a_chosen_zstd_dictionary_is_checked_before_it_is_used() {
    let (dictionaries, id) = dictionaries();
    let bytes = |name: &str| dictionaries.get(name).bytes.clone();
    let dictionary = ZstdDictionary::check(bytes("zstd/dictionary.dict"), id).unwrap();
    assert_eq!(dictionary.id(), id);
    let other = dictionaries.get("zstd/other.dict").expected;
    assert_eq!(
        ZstdDictionary::check(bytes("zstd/other.dict"), id).unwrap_err(),
        format!(
            "is dictionary {}, and the frame needs dictionary {id}",
            other.strip_prefix("dictionary:").unwrap()
        )
    );
    for not_one in [Vec::new(), b"plain text".to_vec(), vec![0x37, 0xa4, 0x30]] {
        assert_eq!(
            ZstdDictionary::check(not_one, id).unwrap_err(),
            "is not a Zstandard dictionary"
        );
    }
    // The right magic number and ID, with its tables cut short.
    let mut cut = bytes("zstd/dictionary.dict");
    cut.truncate(40);
    let problem = ZstdDictionary::check(cut, id).unwrap_err();
    assert!(
        problem.starts_with("is a damaged Zstandard dictionary: "),
        "{problem}"
    );
}

#[test]
fn a_zstd_frame_decodes_with_its_dictionary_and_fails_without_it() {
    let corpus = corpus();
    let (dictionaries, id) = dictionaries();
    let frame = &dictionaries.get("zstd/with-dictionary.zst").bytes;
    let dictionary =
        ZstdDictionary::check(dictionaries.get("zstd/dictionary.dict").bytes.clone(), id).unwrap();
    let cancel = CancellationToken::new();
    let decode_given = |dictionary: Option<&ZstdDictionary>| {
        let mut sink = Vec::new();
        decode_with(
            StreamFormat::Zstd,
            &mut frame.as_slice(),
            &mut sink,
            &budget(&cancel),
            None,
            dictionary,
            &mut |_| {},
        )
        .map(|decoded| (decoded, sink))
    };
    let (decoded, sink) = decode_given(Some(&dictionary)).unwrap();
    assert!(decoded.checked, "the frame's checksum covered it");
    assert_eq!(
        (sink.len() as u64, hex(&Sha256::digest(&sink))),
        (
            corpus.payloads["text"].0,
            corpus.payloads["text"].1.to_owned()
        )
    );
    assert!(matches!(
        decode_given(None),
        Err(StreamFailure::NeedsDictionary { id: Some(named) }) if named == id
    ));
    // A dictionary for another ID is not given to the frame.
    let other_id = dictionaries.get("zstd/other.dict").expected["dictionary:".len()..]
        .parse()
        .unwrap();
    let other =
        ZstdDictionary::check(dictionaries.get("zstd/other.dict").bytes.clone(), other_id).unwrap();
    assert!(matches!(
        decode_given(Some(&other)),
        Err(StreamFailure::NeedsDictionary { id: Some(named) }) if named == id
    ));
}

#[test]
fn zstd_frames_share_the_chosen_dictionary_within_the_memory_limit() {
    let corpus = corpus();
    let (dictionaries, id) = dictionaries();
    let frame = dictionaries.get("zstd/with-dictionary.zst").bytes.clone();
    let dictionary =
        ZstdDictionary::check(dictionaries.get("zstd/dictionary.dict").bytes.clone(), id).unwrap();
    let cancel = CancellationToken::new();
    let decode = |input: &[u8], memory: DecoderMemory| {
        let mut sink = Vec::new();
        decode_with(
            StreamFormat::Zstd,
            &mut &input[..],
            &mut sink,
            &DecodeBudget {
                memory,
                ..budget(&cancel)
            },
            None,
            Some(&dictionary),
            &mut |_| {},
        )
        .map(|decoded| (decoded, sink))
    };
    // Three frames that name the dictionary: one parse serves them all.
    let (decoded, sink) = decode(&frame.repeat(3), DecoderMemory::Available).unwrap();
    assert!(decoded.checked);
    let (size, hash) = corpus.payloads["text"];
    assert_eq!(sink.len() as u64, 3 * size);
    for part in sink.chunks(size as usize) {
        assert_eq!(hex(&Sha256::digest(part)), hash);
    }
    // A later frame that names another dictionary needs that one.
    let descriptor = frame[4];
    assert_ne!(descriptor & 3, 0, "the frame has a dictionary ID field");
    let field = 5 + usize::from(descriptor & 0x20 == 0);
    let mut other = frame.clone();
    other[field] ^= 1;
    let named = ZstdFrame::parse(&other).unwrap().dictionary_id.unwrap();
    assert_ne!(named, id);
    assert!(matches!(
        decode(&[frame.clone(), other].concat(), DecoderMemory::Available),
        Err(StreamFailure::NeedsDictionary { id: Some(asked) }) if asked == named
    ));
    // The parsed dictionary and the copy a frame starts from count against
    // the limit with the frame's window.
    let needed = ZstdFrame::parse(&frame).unwrap().memory() + dictionary.memory();
    assert!(matches!(
        decode(&frame, DecoderMemory::Allowed(needed - 1)),
        Err(StreamFailure::Memory { needed: asked, .. }) if asked == needed
    ));
    assert!(decode(&frame, DecoderMemory::Allowed(needed)).is_ok());
}

#[test]
fn a_chosen_zstd_dictionary_over_32_mib_is_refused_unread() {
    let (dictionaries, id) = dictionaries();
    let folder = Folder::new();
    let path = folder.write(
        "notes.txt.zst",
        &dictionaries.get("zstd/with-dictionary.zst").bytes,
    );
    let large = folder.write(
        "large.dict",
        &vec![0; ZstdDictionary::MAX_BYTES as usize + 1],
    );
    match open_with_dictionary(&path, id, Some(&large)) {
        Err(ArchiveError::SidecarDenied {
            reason, selectable, ..
        }) => {
            assert!(selectable, "another file can be chosen");
            assert!(
                reason.ends_with("is larger than the 32 MiB a dictionary may have"),
                "{reason}"
            );
        }
        other => panic!("{:?}", other.map(|snapshot| snapshot.entries.len())),
    }
}

#[test]
fn a_zstd_file_naming_a_dictionary_asks_for_it_and_reads_with_the_one_chosen() {
    let corpus = corpus();
    let (dictionaries, id) = dictionaries();
    let folder = Folder::new();
    let path = folder.write(
        "notes.txt.zst",
        &dictionaries.get("zstd/with-dictionary.zst").bytes,
    );
    let dictionary = folder.write(
        "trained.dict",
        &dictionaries.get("zstd/dictionary.dict").bytes,
    );
    let other = folder.write("other.dict", &dictionaries.get("zstd/other.dict").bytes);
    let plain = folder.write("plain.txt", b"not a dictionary");
    let refused = |result: Result<super::super::ArchiveSnapshot, ArchiveError>| match result {
        Err(ArchiveError::SidecarDenied {
            kind,
            reference,
            reason,
            selectable,
            native,
        }) => {
            assert_eq!(kind, "Zstandard dictionary");
            assert_eq!(reference, format!("dictionary {id}"));
            assert_eq!(*native, std::ffi::OsString::from(&reference));
            assert!(selectable, "the user chooses the file");
            reason
        }
        other => panic!("{other:?}"),
    };
    // Nothing chosen, even with a dictionary beside the file: a frame names
    // its dictionary by number, never by a name to look for.
    assert_eq!(
        refused(open_with_dictionary(&path, id, None)),
        "a Zstandard dictionary is opened only after you choose it"
    );
    assert!(matches!(
        open(&path),
        Err(ArchiveError::SidecarDenied { .. })
    ));
    // A chosen file that is not that dictionary is refused, so another
    // can be chosen.
    let reason = refused(open_with_dictionary(&path, id, Some(&other)));
    assert!(
        reason.contains("the chosen file") && reason.contains("is dictionary"),
        "{reason}"
    );
    let reason = refused(open_with_dictionary(&path, id, Some(&plain)));
    assert!(
        reason.ends_with("is not a Zstandard dictionary"),
        "{reason}"
    );
    // The right one opens the file, reads, tests and extracts it.
    let snapshot = open_with_dictionary(&path, id, Some(&dictionary)).unwrap();
    let details = super::super::archive_properties(
        &snapshot,
        &BTreeSet::new(),
        &BTreeSet::new(),
        &CancellationToken::new(),
    )
    .unwrap()
    .format_details;
    assert!(
        details
            .iter()
            .any(|detail| detail.label == "Dictionary ID" && detail.value == id.to_string()),
        "{details:?}"
    );
    let report = test_archive(
        &snapshot,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.outcome, TestOutcome::Verified, "{report:?}");
    let destination = folder.0.join("out");
    let extracted = extract_archive(
        &snapshot,
        &ExtractionSelection::All,
        &destination,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(extracted.status, ExtractionStatus::Completed);
    let written = fs::read(destination.join("notes.txt")).unwrap();
    assert_eq!(
        hex(&Sha256::digest(&written)),
        corpus.payloads["text"].1.to_owned()
    );
}
