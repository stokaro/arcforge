//! The codec libraries the providers decode and encode with, each checked
//! once per process before it is relied on (#43).
//!
//! A backend is checked by decoding streams that reference tools wrote
//! (rows of `tests/fixtures/stream-corpus.txt`, compared by the payload's
//! SHA-256) and, where ArcForge writes with it, by encoding a payload and
//! decoding it again. The two that only ZIP entries use decode an entry of
//! `tests/fixtures/zip-method-corpus.hex`. `formats` and `doctor` name a backend that fails and
//! the reason, and `doctor` is not ready for archive operations, so a
//! packaged build with a broken codec library fails its first `doctor`
//! check instead of failing on a user's archive.
//!
//! Streams, the archives inside them, and the compressed parts of packages
//! are also refused before any work when their backend failed
//! ([`require_stream`]). ZIP, 7z and RAR are not:
//! they open, read and write without asking, and a broken library shows
//! there as a failed entry or a failed check of the written archive.

use std::sync::OnceLock;

use serde::Serialize;
use sha2::{Digest as _, Sha256};

use super::stream::{CompressWriter, DecodeBudget, StreamFormat, StreamWriteOptions, decode};
use super::{ArchiveError, CancellationToken, DecoderMemory};
use crate::{BuildVariant, EditionFeature};

/// A codec library and how to tell that it works here.
#[derive(Clone, Copy, Debug)]
pub struct Backend {
    /// The library, as in the provider records' dependencies.
    pub id: &'static str,
    /// The codec IDs of the support records it implements.
    pub codecs: &'static [&'static str],
    pub check: fn() -> Result<(), String>,
}

/// Whether a backend passed its check here.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct BackendStatus {
    pub id: &'static str,
    pub codecs: &'static [&'static str],
    #[serde(flatten)]
    pub state: BackendState,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "state", content = "reason", rename_all = "snake_case")]
pub enum BackendState {
    Ok,
    /// Absent from this build, or present and giving wrong results.
    Failed(String),
}

pub const BACKENDS: &[Backend] = &[
    #[cfg(not(arcforge_variant = "unpacker-free"))]
    Backend {
        id: "ferrosys-lzfse",
        codecs: &["lzfse"],
        check: || {
            let block = decode_hex(concat!(
                "6276786e8a0100003c000000e00141413031110054595031445041545000000811561b4e46e00104006e6f",
                "7465444154415e01546f6e652e3805f0fff02fe12e060000000000000062767824",
            ));
            let mut out = [0; 394];
            let used =
                ferrosys_lzfse::decompress_lzfse(&block, &mut out).map_err(|e| e.to_string())?;
            apple_answer(&out[..used])
        },
    },
    #[cfg(not(arcforge_variant = "unpacker-free"))]
    Backend {
        id: "lz4_flex",
        codecs: &["lz4"],
        check: || {
            known_answer(StreamFormat::Lz4, LZ4)?;
            let block = decode_hex(concat!(
                "f00241413031110054595031445041545000001100111b110010461100ff0204006e6f7465444154415e01",
                "546f6e652e0500c9f06e546f6e652e546f6e652e546f6e652e546f6e652e546f6e652e546f6e652e546f6e",
                "652e546f6e652e546f6e652e546f6e652e546f6e652e546f6e652e546f6e652e546f6e652e546f6e652e54",
                "6f6e652e546f6e652e546f6e652e546f6e652e546f6e652e546f6e652e546f6e652e546f6e652e546f6e65",
                "2e546f6e652e",
            ));
            let mut out = [0; 394];
            let used = lz4_flex::block::decompress_into_with_dict(&block, &mut out, &[])
                .map_err(|e| e.to_string())?;
            apple_answer(&out[..used])
        },
    },
    Backend {
        id: "flate2",
        codecs: &["deflate"],
        check: || {
            known_answer(StreamFormat::Gzip, GZIP)?;
            if !BuildVariant::CURRENT.has(EditionFeature::Creating) {
                return Ok(());
            }
            round_trip(StreamFormat::Gzip)?;
            round_trip(StreamFormat::Zlib)
        },
    },
    #[cfg(not(arcforge_variant = "unpacker-free"))]
    Backend {
        id: "bzip2",
        codecs: &["bzip2"],
        check: || {
            known_answer(StreamFormat::Bzip2, BZIP2)?;
            round_trip(StreamFormat::Bzip2)
        },
    },
    #[cfg(not(arcforge_variant = "unpacker-free"))]
    Backend {
        id: "lzma-rust2",
        codecs: &["lzma", "lzma2", "xz"],
        check: || {
            known_answer(StreamFormat::Xz, XZ)?;
            known_answer(StreamFormat::LzmaAlone, LZMA)?;
            known_answer(StreamFormat::Lzip, LZIP)?;
            round_trip(StreamFormat::Xz)?;
            round_trip(StreamFormat::Lzip)
        },
    },
    #[cfg(not(arcforge_variant = "unpacker-free"))]
    Backend {
        id: "ruzstd",
        codecs: &["zstd"],
        check: || {
            known_answer(StreamFormat::Zstd, ZSTD)?;
            round_trip(StreamFormat::Zstd)
        },
    },
    #[cfg(not(arcforge_variant = "unpacker-free"))]
    Backend {
        id: "brotli",
        codecs: &["brotli"],
        check: || {
            known_answer(StreamFormat::Brotli, BROTLI)?;
            round_trip(StreamFormat::Brotli)
        },
    },
    #[cfg(not(arcforge_variant = "unpacker-free"))]
    Backend {
        id: "deflate64",
        codecs: &["deflate64"],
        check: || {
            let data = decode_hex(DEFLATE64);
            zip_entry(
                "Deflate64",
                deflate64::Deflate64Decoder::new(&data[..]),
                731,
                DEFLATE64_SHA256,
            )
        },
    },
    #[cfg(not(arcforge_variant = "unpacker-free"))]
    Backend {
        id: "ppmd-rust",
        codecs: &["ppmd"],
        check: || {
            // An order of 8, 1 MiB of memory, and the model started again.
            let data = decode_hex(PPMD);
            let decoder = ppmd_rust::Ppmd8Decoder::new(
                &data[2..],
                8,
                1 << 20,
                ppmd_rust::RestoreMethod::Restart,
            )
            .map_err(|error| format!("PPMd decoder: {error}"))?;
            zip_entry("PPMd", decoder, 646, PPMD_SHA256)
        },
    },
];

/// Every backend's status, checked on first use.
pub fn backend_status() -> &'static [BackendStatus] {
    static STATUS: OnceLock<Vec<BackendStatus>> = OnceLock::new();
    STATUS.get_or_init(|| check_all(BACKENDS))
}

/// Run each backend's check; a check that panics fails.
pub fn check_all(backends: &[Backend]) -> Vec<BackendStatus> {
    backends
        .iter()
        .map(|backend| BackendStatus {
            id: backend.id,
            codecs: backend.codecs,
            state: match std::panic::catch_unwind(backend.check) {
                Ok(Ok(())) => BackendState::Ok,
                Ok(Err(reason)) => BackendState::Failed(reason),
                Err(_) => BackendState::Failed("its check panicked".into()),
            },
        })
        .collect()
}

/// Why `codec` cannot be used here, if a backend for it failed.
pub fn codec_failure(status: &[BackendStatus], codec: &str) -> Option<String> {
    status.iter().find_map(|backend| match &backend.state {
        BackendState::Failed(reason) if backend.codecs.contains(&codec) => Some(format!(
            "the {} library for {codec} failed its self-check: {reason}",
            backend.id
        )),
        _ => None,
    })
}

#[cfg(test)]
thread_local! {
    /// A test's injected statuses, used by this thread's gates instead of
    /// [`backend_status`].
    static INJECTED: std::cell::RefCell<Option<Vec<BackendStatus>>> =
        const { std::cell::RefCell::new(None) };
}

/// Use `status` in this thread's gates until the guard is dropped.
#[cfg(test)]
pub(crate) fn inject(status: Vec<BackendStatus>) -> impl Drop {
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            INJECTED.with(|injected| injected.borrow_mut().take());
        }
    }
    INJECTED.with(|injected| *injected.borrow_mut() = Some(status));
    Restore
}

pub(super) fn codec_failure_here(codec: &str) -> Option<String> {
    #[cfg(test)]
    if let Some(failure) = INJECTED.with(|injected| {
        injected
            .borrow()
            .as_deref()
            .map(|status| codec_failure(status, codec))
    }) {
        return failure;
    }
    codec_failure(backend_status(), codec)
}

/// Refuse to read or write a stream whose codec failed its check here.
pub(crate) fn require_stream(format: StreamFormat) -> Result<(), ArchiveError> {
    match codec_failure_here(format.codec()) {
        Some(reason) => Err(ArchiveError::ProviderUnavailable {
            provider: super::stream::STREAM_PROVIDER.into(),
            reason,
        }),
        None => Ok(()),
    }
}

/// Refuse to open `chosen` when it is a stream, or a payload inside one,
/// whose codec failed its check. Other formats open without running the
/// checks.
pub(crate) fn require_opened(
    detection: &super::source::Detection,
    chosen: &super::source::Interpretation,
) -> Result<(), ArchiveError> {
    let payload = chosen.confidence == super::source::Confidence::Payload;
    let around = detection
        .interpretations
        .iter()
        .filter(|item| payload && item.confidence != super::source::Confidence::Payload);
    for item in std::iter::once(chosen).chain(around) {
        if let Some(format) = StreamFormat::ALL
            .iter()
            .find(|format| format.id() == item.format)
        {
            require_stream(*format)?;
        }
    }
    Ok(())
}

/// Reference payload from macOS aa: a directory with one file called
/// note containing 70 copies of "Tone.", no attributes, xattrs or ACLs.
/// The test vectors omit the outer pbze and pbz4 frame headers.
#[cfg(not(arcforge_variant = "unpacker-free"))]
fn apple_answer(actual: &[u8]) -> Result<(), String> {
    if format!("{:x}", Sha256::digest(actual))
        == "85aca5ca97f7ec4f84d0997102022b7ea908a45308accd3e8788b6ea3fd6c340"
    {
        Ok(())
    } else {
        Err("Apple Archive sample differs".into())
    }
}

/// The SHA-256 and size of the corpus payload `text` the vectors hold.
const TEXT_SHA256: &str = "5603597045091c8f91c7bad965f73d35071d94d358c83fd4e19247fb6f9df079";
const TEXT_SIZE: u64 = 10_440;

fn budget(cancel: &CancellationToken, size: u64) -> DecodeBudget<'_> {
    DecodeBudget {
        max_output: size.saturating_add(1),
        output_limit: "backend check output bytes",
        max_input: 1 << 20,
        input_limit: "backend check input bytes",
        deadline: None,
        time_limit: "backend check time",
        cancel,
        memory: DecoderMemory::Available,
        recorded_size: None,
    }
}

/// Decode `input`; `checked` requires the format's own data check to have
/// covered it, as it does in each reference vector that has one.
fn decoded(
    format: StreamFormat,
    input: &[u8],
    size: u64,
    checked: bool,
) -> Result<Vec<u8>, String> {
    let cancel = CancellationToken::new();
    let mut output = Vec::new();
    let result = decode(
        format,
        &mut &input[..],
        &mut output,
        &budget(&cancel, size),
        &mut |_| {},
    )
    .map_err(|failure| format!("{} decoding failed: {failure}", format.name()))?;
    if checked && !result.checked {
        return Err(format!(
            "{} decoding skipped the format's check",
            format.name()
        ));
    }
    Ok(output)
}

/// Decode a stream a reference tool wrote and compare it with the payload.
fn known_answer(format: StreamFormat, hex: &str) -> Result<(), String> {
    let input = decode_hex(hex);
    let checked = !matches!(format, StreamFormat::Brotli | StreamFormat::LzmaAlone);
    let output = decoded(format, &input, TEXT_SIZE, checked)?;
    if output.len() as u64 != TEXT_SIZE || format!("{:x}", Sha256::digest(&output)) != TEXT_SHA256 {
        return Err(format!(
            "{} decoding of a reference stream gave other bytes",
            format.name()
        ));
    }
    Ok(())
}

/// Read the data of a ZIP entry 7-Zip wrote and compare it with the file's.
#[cfg(not(arcforge_variant = "unpacker-free"))]
fn zip_entry(
    name: &str,
    decoder: impl std::io::Read,
    size: u64,
    sha256: &str,
) -> Result<(), String> {
    let mut output = Vec::new();
    std::io::Read::read_to_end(&mut decoder.take(size), &mut output)
        .map_err(|error| format!("{name} decoding failed: {error}"))?;
    if output.len() as u64 != size || format!("{:x}", Sha256::digest(&output)) != sha256 {
        return Err(format!(
            "{name} decoding of a reference entry gave other bytes"
        ));
    }
    Ok(())
}

/// Encode a payload at the format's default level and decode it again.
fn round_trip(format: StreamFormat) -> Result<(), String> {
    let payload: Vec<u8> = (0..4096u32)
        .flat_map(|index| (index % 251).to_le_bytes())
        .collect();
    // The lowest level: XZ's default preset needs about 94 MiB to encode.
    let options = StreamWriteOptions {
        format,
        level: format.levels().map_or(1, |levels| *levels.start()),
    };
    let mut writer = CompressWriter::new(&options, Vec::new(), None)
        .map_err(|error| format!("{} encoder: {error}", format.name()))?;
    std::io::Write::write_all(&mut writer, &payload)
        .map_err(|error| format!("{} encoding failed: {error}", format.name()))?;
    let stream = writer
        .finish()
        .map_err(|error| format!("{} encoding failed: {error}", format.name()))?;
    if decoded(format, &stream, payload.len() as u64, false)? != payload {
        return Err(format!(
            "{} decoding of its own stream gave other bytes",
            format.name()
        ));
    }
    Ok(())
}

fn decode_hex(hex: &str) -> Vec<u8> {
    hex.as_bytes()
        .chunks(2)
        .map(|pair| {
            let digit = |byte: u8| (byte as char).to_digit(16).unwrap_or(0) as u8;
            digit(pair[0]) << 4 | digit(pair[1])
        })
        .collect()
}

/// `gzip/no-name.gz` of the stream corpus.
const GZIP: &str = concat!(
    "1f8b0800000000000003b5da4d6e13511085d139abe80d10b9deff63c6847d24a16d0c4e3a746c08ac9e883d",
    "9c594925ddd9997d87c3e1b07cde1fbf6cfb695d5ecfcfa7cbfaf178bebcdfd77dbd7f5a8ee7b7eb6d5f3f2d",
    "d76febf2f3767efcb13cecdbefe7e5b8bd2ddf6f4f2fafcbf66bddffbf2ff77fff2c5fb7d3dd87f7d530b3c9",
    "cc66335bcc6c35b3cdcc76333bccec24b361948551164659186561948551164659186561948551968cb26494",
    "25a32c1965c9284b465932ca9251968cb2649465a32c1b65d928cb465936cab251968db26c9465a32c1b65c5",
    "282b465931ca8a51568cb2629415a3ac1865c5282b465935caaa51568db26a9455a3ac1a65d528ab465935ca",
    "aa51d68cb2669435a3ac1965cd286b465933ca9a51d68cb2669475a3ac1b65dd28eb465937caba51d68db26e",
    "9475a3ac1b65c3281b46d930ca8651368cb261940da36c1865c3281b46d934caa651368db269944da36c1a65",
    "d3289b46d934ca265116a6fd08d37e84693fc2b41f61da8f30ed4798f6234cfb11a6fd08d37e84693fc2b41f",
    "61da8f30ed4798f6234cfb11a6fd08d37e84693f82b41fff000ecd7955c8280000",
);
/// `bzip2/text.bz2` of the stream corpus.
const BZIP2: &str = concat!(
    "425a683931415926535902d27de60003c85d80401040037ff021003ffffff0400271d02018c68d1a019321a3",
    "11a681a603154a343fffd55289a1faa000d0000c68d1a019321a311a681a6014aa8993d46834d1a00d069a7a",
    "4c8eaea925b7b7bde1f138ebecf1f6bac000000000000000000000000003e124b6ff6496dee925b7e62ae22a",
    "f515622ac8253115788aba492dbdd24b6f3cf3cf3cf3cf3e736dea966d2cda59b4b36966d2cda59b4b36966d",
    "2cdd374966d2cd64e9ad9b5b36b66d6cdad9b5b36b66d6cdc71c71c71c706dad9b5b36db6db6db4d3001ad98",
    "00d6cc006b660035b3001ad9800d6cc006966d8016cec925b7d62ad82aca2afb15720ab50ab68ab28ab6855d",
    "a2ace15670ab80ab60ab942afc156615798abf42ae02ac455ea2ac82ac055a4559055d62aea156e15602ae22",
    "acc2ade2ac45580aba855a055f42ae4156b15622ad02ad22ad42ade2ae02ac015768ab70ab88ab88ab9855cc",
    "25350abf855ac55117724538509002d27de6",
);
/// `xz/crc64.xz` of the stream corpus.
const XZ: &str = concat!(
    "fd377a585a000004e6d6b44604c0e701c851210116000000000000009177abe9e028c700df5d001868840827",
    "231922263837d3971ffab94a4ae64ad51e972deeacf74b0cc99e0bd83b43aee51e362049a4d8e03aefc8cd3e",
    "7cdbd5cd098d3e3799ff30fca6457d96e4d22d1e89c7bef3d150f625bca74d916afe117ba0ed6f37045ba2d6",
    "f7cd3ff1c8a478537175ef915b82a68c3614ea3f520f68d6f17765c9aefb147637bf1d0e34f178cdc1d70e33",
    "e74c3537b5a7e1f07f29b781835f7ab3dd1331972d625b2659e1dd25e24b5e073586a56576ebfa5a9e895212",
    "e9334ce71a8023ac81855310ad797b9f2a64b8342123230e9b050af08523f629cf03833d206611f7d7770000",
    "a61a809db9ff9d4900018302c8510000a56336ffb1c467fb020000000004595a",
);
/// `lzma/text.lzma` of the stream corpus.
const LZMA: &str = concat!(
    "5d00008000ffffffffffffffff001868840827231922263837d3971ffab94a4ae64ad51e972deeacf74b0cc9",
    "9e0bd83b43aee51e362049a4d8e03aefc8cd3e7cdbd5cd098d3e3799ff30fca6457d96e4d22d1e89c7bef3d1",
    "50f625bca74d916afe117ba0ed6f37045ba2d6f7cd3ff1c8a478537175ef915b82a68c3614ea3f520f68d6f1",
    "7765c9aefb147637bf1d0e34f178cdc1d70e33e74c3537b5a7e1f07f29b781835f7ab3dd1331972d625b2659",
    "e1dd25e24b5e073586a56576ebfa5a9e895212e9334ce71a8023ac81855310ad797b9f2a64b8342123230e9b",
    "050af08523f629cf03833d2066132548ce76ffd6e75b20",
);
/// `lzip/text.lz` of the stream corpus.
const LZIP: &str = concat!(
    "4c5a495001ae001868840827231922263837d3971ffab94a4ae64ad51e972deeacf74b0cc99e0bd83b43a75f",
    "dc0c399ec0d3c3146b82ce72abb6be76ed2e8a7495c167485c779c5a3abc00267b8c1bb5aeddeae2f64dace4",
    "b2d3fb64ca9ca9e65db99fe5cb68fd3aafd7c698c7272a448e933ee07620e657fbc129629a38a6344eeeae34",
    "6707c7840fb96d36a24bf1e00d62c79e638ecf2f2f1f18dde6c04b2bb746d778ca9752830648dbdf6a0e7a7b",
    "672b5ba9bad40b076a252ca64e6fc06e08d0bbfc062eb791d3d312953a92cb9a1cdc518d4f200d2f4a155516",
    "5799b493af4127a733bfffdbab2c800ecd7955c828000000000000ff00000000000000",
);
/// `zstd/checksum.zst` of the stream corpus.
const ZSTD: &str = concat!(
    "28b52ffd04581d0800528d271f604bd306db986f660cfbb7c6c29ae45f104cc2e790c8eeee9de1378b220630",
    "ffffffffffffff7f9a5713ef764ef36ae2ddfa34af26de8d4ff36ae2ddf634af26de4d4ff36ae2ddf234af26",
    "de0d4ff36ae2ddee34af26deeda77935f16e660002c8725010110925a186a598854523a11e96a3180e4b3228",
    "0545d2602884d0d4004a8de621396a9140a9610a29c91180148491308590b41428124199990578a811a0bb3f",
    "fb19e035da0e124810f8ffffef1f32333363cccc8c1933336afe8398193366c653e6cccc991123336766ccf8",
    "c88c3133333f32c69c99193f326366c6cc8fcc183333f32363ccccccf891193333667e64c6989951e368b2ad",
    "2202b0ab136c4edb",
);
/// `lz4/checksums.lz4` of the stream corpus.
#[cfg(not(arcforge_variant = "unpacker-free"))]
const LZ4: &str = concat!(
    "04224d187c40c82800000000000067b9020000f1393030303020417263466f7267652073696e676c652d6669",
    "6c652073747265616d20666978747572653a2074686520717569636b2062726f776e20666f78206a756d7073",
    "206f7665721f00ef6c617a7920646f672e0a303030315700431f325700431f335700431f345700431f355700",
    "431f365700431f375700431f385700431f395700421f316603431f316603431f316603431f316603431f3166",
    "03431f316603431f316603431f316603431f316603431f316603431f326603431f326603431f326603431f32",
    "6603431f326603431f326603431f326603431f326603431f326603431f326603431f336603431f336603431f",
    "336603431f336603431f336603431f336603431f336603431f336603431f336603431f336603431f34660343",
    "1f346603431f346603431f346603431f346603431f346603431f346603431f346603431f346603431f346603",
    "431f356603431f356603431f356603431f356603431f356603431f356603431f356603431f356603431f3566",
    "03431f356603431f366603431f366603431f366603431f366603431f366603431f366603431f366603431f36",
    "6603431f366603431f366603431f376603431f376603431f376603431f376603431f376603431f376603431f",
    "376603431f376603431f376603431f376603431f386603431f386603431f386603431f386603431f38660343",
    "1f386603431f386603431f386603431f386603431f386603431f396603431f396603431f396603431f396603",
    "431f396603431f396603431f396603431f396603431f396603431f396603421f31fc21431f31fc21432f3130",
    "6603422f31306603422f31306603422f31306603422f31306603422f31306603422f31306603422f31306603",
    "430ffc21431f31fc21431f31fc21431f31fc21431f31fc21431f31fc21431f31fc21431f31fc21431f31fc21",
    "431f31fc213d50646f672e0a158a279a00000000a85ac23e",
);
/// `brotli/text.br` of the stream corpus.
const BROTLI: &str = concat!(
    "1fc728e01d09d959ccad5cd0c62f11490787a401eef5cc763ea10759e7591249ed27d15777abb437fa276ea4",
    "0f3fa0371368de241680060a2b786078c8267b6b4c9a910f00a8a1352b03d51ea73343e845f5bea22f913c3e",
    "a69b0b15af8b03ce2dab7f20f66c0680598993398553731a4ecbe938bd660427721227730aa7e6349c96d371",
    "7acd044ee4244ee6144ecd69382da7e3f49a199cc8499ccc299c9ad3705a4ec7e9350b3891933899533835a7",
    "e1b49c8ed36bd6e0444ee2644ee1d49c86d3723a4eafd98013398993398553731a4ecbe938bd660b4ee4244e",
    "e6144ecd69382da7e3f49a1d3891933899533835a7e1b49c8ed36bf6e0444ee2644ee1d49c86d3723a4e8ff9",
    "410222277132a7706a4ec369391da7d78ce0444ee2644ee1d49c86d3723a4e6f01",
);

/// The data of `deflate64.txt` in `7zip-plain.zip` of the ZIP method corpus.
#[cfg(not(arcforge_variant = "unpacker-free"))]
const DEFLATE64: &str = concat!(
    "8dd2bd0e82301486e19dab385760a02d2db0b998b839bb29b442fc696c0eb1976f7a98d8befdc949f3bd9d7c",
    "78ddd85b73e0cc031dd3788ae9e1e97abed0dbf31c270a4be635f9aaa618a81e88674fdf75199f744ff1f7a1",
    "1033edce544d910d224d910a917d911a918d2dd42054b585b608d572d522d4c85b1d42ad0cd021b493557b84",
    "6ad91f4aa58c582c96130be5724a2c146ca35030bd7d2da8d81f",
);
#[cfg(not(arcforge_variant = "unpacker-free"))]
const DEFLATE64_SHA256: &str = "574af087697f635ce22977b188027ca6cd04a2d60ac63e44c611371ac5af231b";
/// The data of `ppmd.txt` there: two bytes of parameters, then the stream.
#[cfg(not(arcforge_variant = "unpacker-free"))]
const PPMD: &str = concat!(
    "07007000e93a37c1e4bfe5755dec206cfa82f9fef384dbb206f1d31574deaaac25399b234e5d7f287f3c75b1",
    "a10608e77be427e6719ee4f6097f36a1c8dfc005dfeed098ff992d0a8575f59b044ef0342cd706be72882501",
    "28d4b48c1aae56cb0add2e1b0825cbdcbc571e272ddb17b5efc08cd24639e864302ac02de7301a388894a900",
);
#[cfg(not(arcforge_variant = "unpacker-free"))]
const PPMD_SHA256: &str = "b9bb243041f0f1a8fdeef8260b0234a368cfbcca7b94736b0ac6cef9a0ae6e1c";

#[cfg(test)]
mod tests;
