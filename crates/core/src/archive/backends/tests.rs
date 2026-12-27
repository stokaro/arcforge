use std::path::{Path, PathBuf};

use super::*;
use crate::archive::support::support_report_with;
use crate::archive::{
    ArchiveLimits, CreateFormat, CreateOptions, FilenamePolicy, InputLimits, StreamLimits,
    create_archive, open_archive, plan_new_archive_inputs,
};

use crate::archive::zip_method_corpus as corpus;

fn corpus_row(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/stream-corpus.txt");
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .find(|line| line.split_whitespace().next() == Some(name))
        .and_then(|line| line.split_whitespace().last())
        .unwrap_or_else(|| panic!("{name} is not in the stream corpus"))
        .to_owned()
}

fn failed(id: &'static str, codecs: &'static [&'static str], reason: &str) -> BackendStatus {
    BackendStatus {
        id,
        codecs,
        state: BackendState::Failed(reason.into()),
    }
}

/// Every backend's statuses as they are here, with `broken` failed.
fn with_failed(broken: BackendStatus) -> Vec<BackendStatus> {
    check_all(BACKENDS)
        .into_iter()
        .map(|status| {
            if status.id == broken.id {
                broken.clone()
            } else {
                status
            }
        })
        .collect()
}

/// A private folder under the system's temporary folder, removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "arcforge-backends-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_failed_block_decoder_only_refuses_the_matching_apple_layers() {
    let scratch = Scratch::new("apple-codecs");
    let test = |name: &str, data: &[u8]| {
        let path = scratch.0.join(name);
        std::fs::write(&path, data).unwrap();
        open_archive(
            &path,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
    };
    let lz4 = include_bytes!("../../../../../tests/fixtures/apple-archive/linked.aar");
    let lzfse = include_bytes!("../../../../../tests/fixtures/apple-archive/short.aar");
    let mut alternate = lzfse.to_vec();
    alternate[..4].copy_from_slice(b"pbzx");
    let xz = include_bytes!("../../../../../tests/fixtures/apple-archive/lzma.aar");
    for (backend, codec, blocked, allowed) in [
        (
            "ferrosys-lzfse",
            &["lzfse"] as &'static [&'static str],
            lzfse.as_slice(),
            lz4.as_slice(),
        ),
        ("lz4_flex", &["lz4"], lz4.as_slice(), lzfse.as_slice()),
        (
            "ferrosys-lzfse",
            &["lzfse"],
            alternate.as_slice(),
            xz.as_slice(),
        ),
        (
            "lzma-rust2",
            &["lzma", "lzma2", "xz"],
            xz.as_slice(),
            alternate.as_slice(),
        ),
    ] {
        let injected = with_failed(failed(backend, codec, "injected"));
        assert!(!crate::diagnostics_with(&injected).ready_for_archive_operations);
        let _guard = inject(injected);
        assert!(
            matches!(test("broken.aar",blocked),Err(ArchiveError::ProviderUnavailable{reason,..}) if reason.contains(backend))
        );
        assert!(test("other.aar", allowed).is_ok());
    }
}

#[test]
fn every_backend_passes_its_check_here() {
    for status in check_all(BACKENDS) {
        assert_eq!(status.state, BackendState::Ok, "{}", status.id);
    }
    assert!(
        backend_status()
            .iter()
            .all(|status| status.state == BackendState::Ok)
    );
    assert!(crate::diagnostics().ready_for_archive_operations);
}

#[test]
fn the_known_answers_are_the_corpus_rows_reference_tools_wrote() {
    for (name, hex) in [
        ("gzip/no-name.gz", GZIP),
        ("bzip2/text.bz2", BZIP2),
        ("xz/crc64.xz", XZ),
        ("lzma/text.lzma", LZMA),
        ("lzip/text.lz", LZIP),
        ("zstd/checksum.zst", ZSTD),
        ("lz4/checksums.lz4", LZ4),
        ("brotli/text.br", BROTLI),
    ] {
        assert_eq!(hex, corpus_row(name), "{name}");
    }
    let corpus = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/stream-corpus.txt"),
    )
    .unwrap();
    assert!(corpus.contains(&format!("# payload text {TEXT_SIZE} {TEXT_SHA256}")));
}

/// The entries of the two methods only ZIP has are 7-Zip's, and every other
/// codec a ZIP entry can have comes from a checked library too.
#[test]
fn every_codec_of_a_zip_has_a_checked_library() {
    let archive = corpus::corpus("7zip-plain.zip");
    for (name, hex, sha256) in [
        ("deflate64.txt", DEFLATE64, DEFLATE64_SHA256),
        ("ppmd.txt", PPMD, PPMD_SHA256),
    ] {
        let data = decode_hex(hex);
        assert!(
            archive.windows(data.len()).any(|window| window == data),
            "{name}"
        );
        assert_eq!(
            format!("{:x}", Sha256::digest(corpus::payload(name))),
            sha256,
            "{name}"
        );
    }
    let zip = crate::archive::support::format_record("zip").unwrap();
    for codec in zip.codecs.iter().filter(|codec| codec.id != "stored") {
        assert!(
            BACKENDS
                .iter()
                .any(|backend| backend.codecs.contains(&codec.id)),
            "{}",
            codec.id
        );
    }
}

/// Each codec a stream or TAR record offers comes from a checked library,
/// except those of Unix compress, lzop and SZDD, which ArcForge decodes itself.
#[test]
fn every_offered_stream_codec_has_a_checked_library() {
    for format in StreamFormat::ALL {
        let codec = format.codec();
        assert!(
            ["lzw", "lzo", "lzss"].contains(&codec)
                || BACKENDS
                    .iter()
                    .any(|backend| backend.codecs.contains(&codec)),
            "{codec}"
        );
    }
}

fn broken_gzip() -> Result<(), String> {
    // One changed byte in the deflate data: the library must notice, or
    // give other bytes than the reference.
    let mut hex = GZIP.to_owned();
    hex.replace_range(200..202, "00");
    known_answer(StreamFormat::Gzip, &hex)
}

#[test]
fn an_absent_broken_or_panicking_backend_fails_its_check() {
    let status = check_all(&[
        Backend {
            id: "absent",
            codecs: &["zstd"],
            check: || Err("not in this build".into()),
        },
        Backend {
            id: "broken",
            codecs: &["deflate"],
            check: broken_gzip,
        },
        Backend {
            id: "panicking",
            codecs: &["brotli"],
            check: || panic!("injected"),
        },
    ]);
    assert_eq!(
        status[0].state,
        BackendState::Failed("not in this build".into())
    );
    assert!(
        matches!(&status[1].state, BackendState::Failed(reason) if reason.contains("gzip")),
        "{status:?}"
    );
    assert_eq!(
        status[2].state,
        BackendState::Failed("its check panicked".into())
    );
    assert_eq!(
        codec_failure(&status, "zstd").as_deref(),
        Some("the absent library for zstd failed its self-check: not in this build")
    );
    assert_eq!(codec_failure(&status, "bzip2"), None);
}

/// A failed library makes each format whose only codec it is unavailable
/// here, by operation, and names the codec in formats that keep another;
/// `doctor` is not ready.
#[test]
fn a_failed_backend_is_reported_per_format_and_by_doctor() {
    let status = with_failed(failed("ruzstd", &["zstd"], "injected"));
    let report = support_report_with(&status);
    let format = |id: &str| {
        report
            .formats
            .iter()
            .find(|format| format.record.id == id)
            .unwrap()
    };
    let zstd = format("zstd");
    let reason = "the ruzstd library for zstd failed its self-check: injected";
    assert!(!zstd.unavailable_here.is_empty());
    for operation in zstd
        .record
        .operations
        .iter()
        .filter(|item| item.status.offered())
    {
        assert!(
            zstd.unavailable_here
                .iter()
                .any(|item| item.operation == operation.operation && item.reason == reason),
            "{:?}",
            operation.operation
        );
    }
    assert!(!zstd.summary.offered(), "{:?}", zstd.summary);
    for tar in ["tar-ustar", "tar-pax", "tar-gnu"] {
        let tar = format(tar);
        assert!(tar.unavailable_here.is_empty(), "raw TAR still works");
        assert_eq!(tar.unavailable_codecs.len(), 1);
        assert_eq!(tar.unavailable_codecs[0].codec, "zstd");
    }
    assert!(format("gzip").unavailable_here.is_empty());
    // ZIP entries can be Zstandard too.
    assert!(format("zip").unavailable_here.is_empty());
    assert_eq!(format("zip").unavailable_codecs.len(), 1);
    assert_eq!(format("zip").unavailable_codecs[0].codec, "zstd");
    let json = serde_json::to_value(&report).unwrap();
    let ruzstd = json["backends"]
        .as_array()
        .unwrap()
        .iter()
        .find(|backend| backend["id"] == "ruzstd")
        .unwrap();
    assert_eq!(ruzstd["state"], "failed");
    assert_eq!(ruzstd["reason"], "injected");

    let doctor = crate::diagnostics_with(&status);
    assert!(!doctor.ready_for_archive_operations);
    assert!(crate::diagnostics_with(&check_all(BACKENDS)).ready_for_archive_operations);
}

/// ZIP keeps Stored entries when Deflate's library fails: the record names
/// the codec instead of withdrawing the format.
#[test]
fn a_format_with_another_codec_left_stays_offered() {
    let status = with_failed(failed("flate2", &["deflate"], "injected"));
    let report = support_report_with(&status);
    let zip = report
        .formats
        .iter()
        .find(|format| format.record.id == "zip")
        .unwrap();
    assert!(zip.unavailable_here.is_empty());
    assert_eq!(zip.unavailable_codecs[0].codec, "deflate");
    for stream in ["gzip", "zlib"] {
        let format = report
            .formats
            .iter()
            .find(|format| format.record.id == stream)
            .unwrap();
        assert!(!format.unavailable_here.is_empty(), "{stream}");
    }
}

/// With the library injected as failed, opening a Zstandard stream or a
/// TAR inside one, and writing either, is refused before any work with
/// the reason, and the source is left as it was.
#[test]
fn opening_and_writing_through_a_failed_backend_is_refused_early() {
    let scratch = Scratch::new("refused");
    let zst = scratch.0.join("text.zst");
    std::fs::write(&zst, decode_hex(ZSTD)).unwrap();
    let tar_zst = scratch.0.join("small.tar.zst");
    {
        let _status = inject(check_all(BACKENDS));
        let input = scratch.0.join("input.txt");
        std::fs::write(&input, b"backend check").unwrap();
        let limits = StreamLimits::user_started();
        let cancel = CancellationToken::new();
        let planned =
            plan_new_archive_inputs(&[input], &InputLimits::from(&limits), &cancel).unwrap();
        let options = CreateOptions {
            format: CreateFormat::Tar(crate::archive::tar::TarWriteOptions {
                variant: crate::archive::tar::TarVariant::Pax,
                compression: Some(StreamWriteOptions {
                    format: StreamFormat::Zstd,
                    level: 1,
                }),
            }),
            ..CreateOptions::default()
        };
        create_archive(&planned, &tar_zst, &options, &limits, &cancel, &mut |_| {}).unwrap();
    }
    let before = std::fs::read(&tar_zst).unwrap();
    let reason = "the ruzstd library for zstd failed its self-check: injected";
    let open = |path: &Path| {
        open_archive(
            path,
            &FilenamePolicy::default(),
            &ArchiveLimits::user_started(),
            &CancellationToken::new(),
        )
    };
    assert!(open(&zst).is_ok());
    let _status = inject(with_failed(failed("ruzstd", &["zstd"], "injected")));
    for path in [&zst, &tar_zst] {
        match open(path) {
            Err(ArchiveError::ProviderUnavailable {
                provider,
                reason: given,
            }) => {
                assert_eq!(provider, "stream-rs");
                assert_eq!(given, reason);
            }
            other => panic!("{}: {:?}", path.display(), other.map(|_| ())),
        }
        let error = open(path).map(|_| ()).unwrap_err();
        let diagnosis = crate::archive::diagnose_open(path, &error);
        assert_eq!(
            serde_json::to_value(&diagnosis.failure).unwrap()["kind"],
            "provider_unavailable"
        );
    }
    assert_eq!(std::fs::read(&tar_zst).unwrap(), before);

    let input = scratch.0.join("again.txt");
    std::fs::write(&input, b"backend check").unwrap();
    let limits = StreamLimits::user_started();
    let cancel = CancellationToken::new();
    let planned = plan_new_archive_inputs(&[input], &InputLimits::from(&limits), &cancel).unwrap();
    for format in [
        CreateFormat::Stream(StreamWriteOptions {
            format: StreamFormat::Zstd,
            level: 1,
        }),
        CreateFormat::Tar(crate::archive::tar::TarWriteOptions {
            variant: crate::archive::tar::TarVariant::Pax,
            compression: Some(StreamWriteOptions {
                format: StreamFormat::Zstd,
                level: 1,
            }),
        }),
    ] {
        let destination = scratch.0.join(format!("refused.{}", format.extension()));
        let options = CreateOptions {
            format,
            ..CreateOptions::default()
        };
        match create_archive(
            &planned,
            &destination,
            &options,
            &limits,
            &cancel,
            &mut |_| {},
        ) {
            Err(ArchiveError::ProviderUnavailable { reason: given, .. }) => {
                assert_eq!(given, reason);
            }
            other => panic!("{:?}", other.map(|_| ())),
        }
        assert!(!destination.exists());
    }
    // Other streams still open and write.
    let gz = scratch.0.join("text.gz");
    std::fs::write(&gz, decode_hex(GZIP)).unwrap();
    assert!(open(&gz).is_ok());
}
