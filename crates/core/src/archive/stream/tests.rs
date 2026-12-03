//! Single-file streams against the independent corpus in
//! `tests/fixtures/stream-corpus.txt`, which the reference tools wrote.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use super::super::{
    ArchiveError, ArchiveLimits, CancellationToken, CreateFormat, CreateOptions, ExtractionLimits,
    ExtractionSelection, ExtractionStatus, FilenamePolicy, InputLimits, IntegrityMode,
    NameProvenance, StreamLimits, TestOutcome, create_archive, extract_archive, open_archive,
    plan_new_archive_inputs, preview_entry, test_archive,
};
use super::{
    DecodeBudget, Decoded, MAX_DECODER_MEMORY, StreamFailure, StreamFormat, StreamWriteOptions,
    decode,
};

const CORPUS: &str = include_str!("../../../../../tests/fixtures/stream-corpus.txt");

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
    let mut payloads = BTreeMap::new();
    let mut fixtures = Vec::new();
    for line in CORPUS.lines() {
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
        "compress" => StreamFormat::Compress,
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
    deadline: Instant,
    cancel: CancellationToken,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_output: 64 * 1024 * 1024,
            max_input: 64 * 1024 * 1024,
            deadline: Instant::now() + Duration::from_secs(60),
            cancel: CancellationToken::new(),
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
                    id: Some(id.parse().unwrap())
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
    ] {
        let (decoded, _) = decode_all(format_of(name), &corpus.get(name).bytes).unwrap();
        assert_eq!(decoded.members, 2, "{name}");
        assert!(decoded.checked, "{name}");
    }
    // A skippable frame is not a member.
    let (decoded, _) =
        decode_all(StreamFormat::Zstd, &corpus.get("zstd/skippable.zst").bytes).unwrap();
    assert_eq!(decoded.members, 1);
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
    assert_eq!(name(StreamFormat::Gzip, "/tmp/download"), "download.out");
    assert_eq!(
        name(StreamFormat::Gzip, "/tmp/report.pdf"),
        "report.pdf.out"
    );
    assert_eq!(name(StreamFormat::Gzip, "/tmp/.gz"), "payload");
    let long = format!("/tmp/{}.gz", "é".repeat(200));
    let bounded = name(StreamFormat::Gzip, &long);
    assert!(bounded.len() <= 255 && bounded.chars().all(|character| character == 'é'));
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
    xz.extend_from_slice(b"garbage!");
    assert_eq!(
        decode_all(StreamFormat::Xz, &xz).unwrap_err(),
        StreamFailure::TrailingData { offset: None }
    );
    assert!(decode_all(StreamFormat::Xz, &corpus.get("xz/padded.xz").bytes).is_ok());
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
        deadline: Instant::now(),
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

#[test]
fn declared_dictionaries_and_windows_past_the_memory_budget_are_refused() {
    let corpus = corpus();
    let memory = StreamFailure::limit("decoder memory");
    // An lzip header coding a 512 MiB dictionary.
    let mut lzip = corpus.get("lzip/text.lz").bytes.clone();
    lzip[5] = 29;
    assert!(u64::from(1_u32 << 29) > MAX_DECODER_MEMORY);
    assert_eq!(decode_all(StreamFormat::Lzip, &lzip).unwrap_err(), memory);
    // An .lzma header declaring a 1 GiB dictionary.
    let mut lzma = corpus.get("lzma/text.lzma").bytes.clone();
    lzma[1..5].copy_from_slice(&(1_u32 << 30).to_le_bytes());
    assert_eq!(
        decode_all(StreamFormat::LzmaAlone, &lzma).unwrap_err(),
        memory
    );
    // A Zstandard frame declaring a 2 GiB window, then one empty raw block.
    let zstd = [0x28, 0xb5, 0x2f, 0xfd, 0x00, 0xa8, 0x01, 0x00, 0x00];
    assert_eq!(decode_all(StreamFormat::Zstd, &zstd).unwrap_err(), memory);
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
            "Check: CRC-32 and size of each member"
        ]
    );
    // lzip shrinks the dictionary to the smallest size that covers the
    // 10440-byte input: 2^14 - 5 * 2^10 bytes.
    assert_eq!(
        details("lzip/two-members.lz", "b.lz"),
        [
            "Check: CRC-32 and sizes of each member",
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
            deadline: Instant::now() + Duration::from_secs(60),
            time_limit: "",
            cancel: &CancellationToken::new(),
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
        let mut chosen = vec![*levels.start(), *levels.end()];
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
            level: 3,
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
