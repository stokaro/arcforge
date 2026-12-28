//! The support records of ArcForge Unpacker: ZIP, and TAR inside gzip,
//! to read only. `records.rs` has those of every other build, with their
//! evidence, which covers the same readers.

use super::{
    CodecRecord, Dependency, Distribution, FeatureRecord, FormatRecord, OperationRecord,
    PreviewHostRecord, ProviderRecord, ProviderRoute, SharedExtensions, SupportFeature as F,
    SupportOperation as O, SupportStatus as S, ZIP_PACKAGES, owned,
};
use crate::archive::stream::{STREAM_PROVIDER, StreamFormat};
use crate::archive::tar::{TAR_PROVIDER, TarVariant};
use crate::level::Level;

pub(super) const SIX_TARGETS: &[&str] = &["x86_64-apple-darwin", "aarch64-apple-darwin"];

pub const MATRIX_SOURCE: &str = "docs/formats.md";

pub const MATRIX_ROWS: &[&str] = &["ZIP", "TAR in gzip"];

const DEFLATE: &[Dependency] = &[
    Dependency {
        name: "flate2",
        version: "1.1.11",
        features: &["zlib-rs", "runtime_detection"],
    },
    Dependency {
        name: "zlib-rs",
        version: "0.6.9",
        features: &[],
    },
    Dependency {
        name: "crc32fast",
        version: "1.5.6",
        features: &[],
    },
];

const fn provider(
    id: &'static str,
    version: &'static str,
    dependencies: &'static [Dependency],
    entry_point: &'static str,
) -> ProviderRecord {
    ProviderRecord {
        id,
        version,
        route: ProviderRoute::NativeRust,
        distribution: Distribution::Bundled,
        dependencies,
        targets: SIX_TARGETS,
        entry_point,
    }
}

pub const PROVIDERS: &[ProviderRecord] = &[
    provider(
        "zip-rs",
        "9.10.1",
        DEFLATE,
        "registered: opening a file whose first bytes are a ZIP signature",
    ),
    provider(
        "zip-scan",
        env!("CARGO_PKG_VERSION"),
        DEFLATE,
        "explicit: Scan for Entries on a ZIP whose directory is missing or damaged",
    ),
    provider(
        STREAM_PROVIDER,
        env!("CARGO_PKG_VERSION"),
        DEFLATE,
        "registered: decoding the gzip stream around a TAR",
    ),
    provider(
        TAR_PROVIDER,
        env!("CARGO_PKG_VERSION"),
        DEFLATE,
        "registered: opening a gzip stream whose first 512 decoded bytes are a TAR header with a valid checksum",
    ),
];

const fn reads(operation: O, provider: &'static str) -> OperationRecord {
    OperationRecord {
        operation,
        status: S::Partial,
        provider: Some(provider),
        evidence: None,
        pending: &[],
        note: "",
    }
}

const fn left_out(operation: O, note: &'static str) -> OperationRecord {
    OperationRecord {
        operation,
        status: S::Unsupported,
        provider: None,
        evidence: None,
        pending: &[],
        note,
    }
}

const READ_ONLY: &str = "This edition of ArcForge opens and extracts archives. It writes none.";

const fn operations(provider: &'static str) -> [OperationRecord; 10] {
    [
        reads(O::Detect, provider),
        reads(O::List, provider),
        reads(O::Metadata, provider),
        reads(O::ReadStream, provider),
        reads(O::RawExtract, provider),
        left_out(O::TransformedExport, ""),
        reads(O::Test, provider),
        left_out(O::Create, READ_ONLY),
        left_out(O::Rewrite, READ_ONLY),
        left_out(O::Repair, READ_ONLY),
    ]
}

const fn feature(feature: F, status: S, note: &'static str) -> FeatureRecord {
    FeatureRecord {
        feature,
        status,
        evidence: None,
        pending: &[],
        note,
    }
}

const fn codec(id: &'static str) -> CodecRecord {
    CodecRecord {
        id,
        decode: S::Partial,
        encode: S::Unsupported,
        evidence: None,
        pending: &[],
        note: "",
    }
}

const ZIP_FEATURES: &[FeatureRecord] = &[
    feature(
        F::ContentEncryption,
        S::Unsupported,
        "A ZIP with an encrypted entry is refused.",
    ),
    feature(
        F::HeaderEncryption,
        S::Unsupported,
        "A ZIP with an encrypted directory is refused.",
    ),
    feature(
        F::SolidStreams,
        S::Unsupported,
        "ZIP compresses every entry on its own.",
    ),
    feature(
        F::Volumes,
        S::Partial,
        "A split ZIP opens from any of its files.",
    ),
    feature(F::Comments, S::Partial, "Comments are read."),
    feature(
        F::MetadataPreservation,
        S::Partial,
        "The metadata policies in docs/zip-browser.md list what extraction keeps.",
    ),
];

const TAR_FEATURES: &[FeatureRecord] = &[
    feature(
        F::ContentEncryption,
        S::Unsupported,
        "TAR has no encryption.",
    ),
    feature(
        F::HeaderEncryption,
        S::Unsupported,
        "TAR has no encryption.",
    ),
    feature(
        F::SolidStreams,
        S::Partial,
        "The gzip stream is one stream.",
    ),
    feature(
        F::Volumes,
        S::Unsupported,
        "GNU multivolume continuations are listed and not read.",
    ),
    feature(F::Comments, S::Unsupported, "TAR has no comments."),
    feature(
        F::MetadataPreservation,
        S::Partial,
        "The TAR policies in docs/tar.md list what extraction applies.",
    ),
];

const ZIP_CODECS: &[CodecRecord] = &[codec("stored"), codec("deflate")];
const TAR_CODECS: &[CodecRecord] = &[codec(StreamFormat::Gzip.codec())];
const TAR_OPERATIONS: &[OperationRecord] = &operations(TAR_PROVIDER);

const fn zip(
    id: &'static str,
    label: &'static str,
    extensions: &'static [&'static str],
    provider: &'static str,
    operations: &'static [OperationRecord],
    boundary: &'static str,
) -> FormatRecord {
    FormatRecord {
        id,
        label,
        level: Level::Free,
        matrix_row: MATRIX_ROWS[0],
        further_matrix_rows: &[],
        aliases: &[],
        extensions,
        provider: Some(provider),
        operations,
        features: ZIP_FEATURES,
        codecs: ZIP_CODECS,
        pending: &[],
        boundary,
    }
}

const fn tar(variant: TarVariant, extensions: &'static [&'static str]) -> FormatRecord {
    FormatRecord {
        id: variant.id(),
        label: variant.label(),
        level: Level::Free,
        matrix_row: MATRIX_ROWS[1],
        further_matrix_rows: &[],
        aliases: &[],
        extensions,
        provider: Some(TAR_PROVIDER),
        operations: TAR_OPERATIONS,
        features: TAR_FEATURES,
        codecs: TAR_CODECS,
        pending: &[],
        boundary: "A TAR compressed with gzip. A raw TAR, a TAR in another stream and a single file compressed with gzip are refused.",
    }
}

pub const RECORDS: &[FormatRecord] = &[
    zip(
        "zip",
        "ZIP",
        &["zip"],
        "zip-rs",
        &operations("zip-rs"),
        "Stored and Deflate entries of a ZIP without a password.",
    ),
    zip(
        "zip64",
        "ZIP64",
        &[],
        "zip-rs",
        &operations("zip-rs"),
        "The variant an opened ZIP gets when any record or the footer uses ZIP64 fields.",
    ),
    zip(
        "zip-recovered",
        "ZIP (recovered entries)",
        &[],
        "zip-scan",
        &operations("zip-scan"),
        "A read-only listing of a damaged ZIP.",
    ),
    tar(TarVariant::Ustar, &[]),
    tar(TarVariant::Pax, &["tgz"]),
    tar(TarVariant::Gnu, &[]),
];

pub const PREVIEW_HOSTS: &[PreviewHostRecord] = &[];

/// Packages that are ZIP files. CBR, CB7 and CBT comics are in formats that
/// this build does not open.
pub(super) const SHARED_EXTENSIONS: &[SharedExtensions] = &[owned("zip", ZIP_PACKAGES)];
