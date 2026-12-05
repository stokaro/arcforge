//! The stream a compressed TAR's save writes in place of the source's.
//!
//! The save compresses the TAR again in the source's format and keeps what
//! the source's first header records wherever the writer can write it: the
//! gzip header (name, time, comment, extra field, operating system and the
//! level its extra flags name), the zlib and bzip2 levels, the XZ check
//! type, and the LZMA2 or lzip dictionary up to the writer's largest. Every
//! other recorded property the save changes is listed in the review, which
//! then asks before the save: a gzip text flag or header CRC, a header text
//! cut short,
//! several members, streams or frames written as one, Zstandard skippable
//! frames, XZ blocks written as one, XZ filters, a larger dictionary, a
//! zlib window, and a Zstandard window or content size. A header the open
//! could not read is a change too, since the save cannot keep what it does
//! not know.

use super::super::stream::{
    GzipFields, KeptHeader, MAX_KEPT_DICTIONARY, StreamFormat, StreamHeader, StreamWriteOptions,
};
use super::super::{RewriteStream, RewriteStreamChange};
use super::session::Outer;

/// The stream options a save writes with, and its review.
pub(super) struct StreamPlan {
    pub options: StreamWriteOptions,
    pub kept: KeptHeader,
    pub review: RewriteStream,
}

impl StreamPlan {
    pub(super) fn new(outer: &Outer) -> Self {
        let format = outer.format;
        let source = &outer.facts.header;
        let level = level(format, source);
        let kept = KeptHeader {
            gzip: source.gzip.clone(),
            xz_check: source.xz_check,
            dictionary: source.dictionary,
        };
        let written = written_header(format, level, &kept);
        let mut review = Review::default();
        unknown(format, source, &written, &mut review);
        compare(source, &written, outer.facts.window_bytes, &mut review);
        if let Some(decoded) = outer.decoded {
            if decoded.members > 1 {
                review.change(
                    "members",
                    format!(
                        "The {} {} {} become one{}.",
                        decoded.members,
                        format.name(),
                        members(format),
                        if format == StreamFormat::Gzip {
                            ", and the headers after the first are not kept"
                        } else {
                            ""
                        }
                    ),
                );
            }
            if decoded.skipped > 0 {
                review.change(
                    "zstd_skippable_frames",
                    format!(
                        "{} Zstandard skippable frame{} with data outside the TAR {} not written again.",
                        decoded.skipped,
                        if decoded.skipped == 1 { "" } else { "s" },
                        if decoded.skipped == 1 { "is" } else { "are" },
                    ),
                );
            }
        }
        Self {
            options: StreamWriteOptions { format, level },
            kept,
            review: RewriteStream {
                format,
                level,
                kept: review.kept,
                changes: review.changes,
            },
        }
    }
}

fn members(format: StreamFormat) -> &'static str {
    match format {
        StreamFormat::Gzip | StreamFormat::Lzip => "members",
        StreamFormat::Zstd => "frames",
        _ => "streams",
    }
}

#[derive(Default)]
struct Review {
    kept: Vec<String>,
    changes: Vec<RewriteStreamChange>,
}

impl Review {
    fn keep(&mut self, field: impl Into<String>) {
        self.kept.push(field.into());
    }

    fn change(&mut self, property: &str, detail: String) {
        self.changes.push(RewriteStreamChange {
            property: property.into(),
            detail,
        });
    }
}

/// The level the source records, or the format's default: gzip's extra
/// flags name level 9 or 1, zlib's FLEVEL a range, bzip2's block size the
/// level itself. XZ, lzip and Zstandard record no level.
fn level(format: StreamFormat, source: &StreamHeader) -> u32 {
    let default = format.default_level().unwrap_or(0);
    match format {
        StreamFormat::Gzip => match source.gzip.as_ref().map(|gzip| gzip.xfl) {
            Some(2) => 9,
            Some(4) => 1,
            _ => default,
        },
        StreamFormat::Zlib => match source.zlib.map(|[_, flg]| flg >> 6) {
            Some(0) => 1,
            Some(1) => 2,
            Some(3) => 9,
            _ => default,
        },
        StreamFormat::Bzip2 => source.bzip2_level.map_or(default, u32::from),
        _ => default,
    }
}

/// The dictionary of the LZMA presets the writer offers.
const fn preset_dictionary(level: u32) -> u32 {
    match level {
        0 => 256 << 10,
        1 => 1 << 20,
        2 => 2 << 20,
        3 | 4 => 4 << 20,
        _ => 8 << 20,
    }
}

/// The zlib FLEVEL miniz_oxide writes for `level`.
const fn zlib_flevel(level: u32) -> u8 {
    match level {
        0 | 1 => 0,
        2 | 3 => 1,
        4..=8 => 2,
        _ => 3,
    }
}

/// The first header the writer writes for `format` at `level`, keeping
/// `kept`: what a decoder of the written stage reads back.
pub(super) fn written_header(format: StreamFormat, level: u32, kept: &KeptHeader) -> StreamHeader {
    let dictionary = kept
        .dictionary
        .filter(|size| (4096..=MAX_KEPT_DICTIONARY).contains(size))
        .unwrap_or_else(|| preset_dictionary(level));
    match format {
        StreamFormat::Gzip => {
            let source = kept.gzip.clone().unwrap_or_default();
            StreamHeader {
                gzip: Some(GzipFields {
                    name: source.name,
                    comment: source.comment,
                    modified: source.modified,
                    extra: source.extra,
                    os: if kept.gzip.is_some() { source.os } else { 255 },
                    xfl: match level {
                        9.. => 2,
                        0 | 1 => 4,
                        _ => 0,
                    },
                    // flate2 writes no FTEXT flag.
                    text: false,
                    header_crc: false,
                    complete: true,
                    unread: false,
                }),
                ..StreamHeader::default()
            }
        }
        StreamFormat::Zlib => {
            let cmf = 0x78_u8;
            let flg = zlib_flevel(level) << 6;
            let remainder = ((u16::from(cmf) << 8) + u16::from(flg)) % 31;
            StreamHeader {
                zlib: Some([cmf, flg + (31 - remainder as u8)]),
                ..StreamHeader::default()
            }
        }
        StreamFormat::Bzip2 => StreamHeader {
            bzip2_level: u8::try_from(level.clamp(1, 9)).ok(),
            ..StreamHeader::default()
        },
        StreamFormat::Xz => StreamHeader {
            xz_check: Some(
                kept.xz_check
                    .filter(|id| super::super::stream::xz_check_type(*id).is_some())
                    .unwrap_or(4),
            ),
            xz_filters: Some(vec![0x21]),
            dictionary: Some(dictionary),
            // lzma-rust2 writes one block, without sizes in its header.
            xz_blocks: Some(1),
            ..StreamHeader::default()
        },
        StreamFormat::Lzip => StreamHeader {
            dictionary: Some(dictionary),
            ..StreamHeader::default()
        },
        // ruzstd's fastest level: a content checksum, no content size, a
        // window descriptor of 2^17 bytes.
        StreamFormat::Zstd => StreamHeader {
            zstd: Some((0x04, Some(0x38))),
            ..StreamHeader::default()
        },
        StreamFormat::Brotli | StreamFormat::LzmaAlone | StreamFormat::Compress => {
            StreamHeader::default()
        }
    }
}

fn size(bytes: u64) -> String {
    match bytes {
        bytes if bytes >= 1 << 20 && bytes % (1 << 20) == 0 => format!("{} MiB", bytes >> 20),
        bytes if bytes >= 1 << 10 && bytes % (1 << 10) == 0 => format!("{} KiB", bytes >> 10),
        bytes => format!("{bytes} bytes"),
    }
}

fn xz_check_name(id: u8) -> String {
    match id {
        0 => "none".into(),
        1 => "CRC-32".into(),
        4 => "CRC-64".into(),
        10 => "SHA-256".into(),
        id => format!("check {id}"),
    }
}

fn xz_filter_name(id: u64) -> String {
    match id {
        0x03 => "Delta".into(),
        0x04 => "x86 BCJ".into(),
        0x05 => "PowerPC BCJ".into(),
        0x06 => "IA-64 BCJ".into(),
        0x07 => "ARM BCJ".into(),
        0x08 => "ARM-Thumb BCJ".into(),
        0x09 => "SPARC BCJ".into(),
        0x0a => "ARM64 BCJ".into(),
        0x0b => "RISC-V BCJ".into(),
        0x21 => "LZMA2".into(),
        id => format!("filter {id:#x}"),
    }
}

/// The Zstandard window a window descriptor names.
fn zstd_window(descriptor: u8) -> u64 {
    let base = 1_u64 << (10 + u32::from(descriptor >> 3));
    base + (base / 8) * u64::from(descriptor & 7)
}

/// List as changes what the open could not read of the source's headers:
/// a gzip header with no fields read, the first XZ block header or the XZ
/// index, the first Zstandard frame header (after skippable frames, as
/// pzstd writes them). The save writes its own instead.
fn unknown(
    format: StreamFormat,
    source: &StreamHeader,
    written: &StreamHeader,
    review: &mut Review,
) {
    match format {
        StreamFormat::Gzip if source.gzip.is_none() => review.change(
            "gzip_header_unread",
            "The gzip header could not be read before the save, so none of its fields are kept."
                .into(),
        ),
        StreamFormat::Xz => {
            if source.xz_filters.is_none() {
                review.change(
                    "xz_block_header_unread",
                    format!(
                        "The first XZ block header could not be read before the save, so its filters and dictionary are not known. The save writes LZMA2 with a {} dictionary.",
                        size(written.dictionary.map_or(0, u64::from))
                    ),
                );
            }
            if source.xz_blocks.is_none() {
                review.change(
                    "xz_index_unread",
                    "The XZ index could not be read before the save, so the blocks it records are not known. The save writes one block.".into(),
                );
            }
        }
        StreamFormat::Zstd if source.zstd.is_none() => review.change(
            "zstd_header_unread",
            "The first Zstandard frame header could not be read before the save, so its window, content size and checksum flag are not known.".into(),
        ),
        _ => {}
    }
}

/// List what `written` keeps of `source` and what it changes.
fn compare(
    source: &StreamHeader,
    written: &StreamHeader,
    source_window: Option<u64>,
    review: &mut Review,
) {
    if let (Some(source), Some(written)) = (&source.gzip, &written.gzip) {
        for (field, present) in [
            ("file name", source.name.is_some()),
            ("modification time", source.modified != 0),
            ("comment", source.comment.is_some()),
            ("extra field", source.extra.is_some()),
        ] {
            if present {
                review.keep(field);
            }
        }
        review.keep(format!("operating system {}", source.os));
        if source.xfl == written.xfl {
            review.keep(format!("extra flags {}", source.xfl));
        } else {
            review.change(
                "gzip_extra_flags",
                format!(
                    "The gzip extra flags byte changes from {} to {}.",
                    source.xfl, written.xfl
                ),
            );
        }
        if source.text {
            review.change(
                "gzip_text_flag",
                "The gzip header's text flag (FTEXT) is not written again.".into(),
            );
        }
        if source.header_crc {
            review.change(
                "gzip_header_crc",
                "The gzip header's CRC-16 is not written again.".into(),
            );
        }
        if source.unread {
            review.change(
                "gzip_header_unread",
                "The gzip header is too long to read before the save, so its file name, comment and extra field are not kept.".into(),
            );
        } else if !source.complete {
            review.change(
                "gzip_header_text",
                "The gzip file name or comment is longer than 1024 bytes and is cut to its first 1024 bytes.".into(),
            );
        }
    }
    if let (Some([source_cmf, source_flg]), Some([written_cmf, written_flg])) =
        (source.zlib, written.zlib)
    {
        let window = |cmf: u8| 1_u64 << (u32::from(cmf >> 4) + 8);
        if source_cmf >> 4 == written_cmf >> 4 {
            review.keep(format!("window {}", size(window(source_cmf))));
        } else {
            review.change(
                "zlib_window",
                format!(
                    "The zlib window changes from {} to {}.",
                    size(window(source_cmf)),
                    size(window(written_cmf))
                ),
            );
        }
        if source_flg >> 6 == written_flg >> 6 {
            review.keep(format!("level flag {}", source_flg >> 6));
        } else {
            review.change(
                "zlib_level",
                format!(
                    "The zlib level flag changes from {} to {}.",
                    source_flg >> 6,
                    written_flg >> 6
                ),
            );
        }
    }
    if let Some(level) = source.bzip2_level {
        if Some(level) == written.bzip2_level {
            review.keep(format!("block size {level}00 kB"));
        } else {
            review.change(
                "bzip2_block_size",
                format!(
                    "The bzip2 block size changes from {level}00 kB to {}00 kB.",
                    written.bzip2_level.unwrap_or(9)
                ),
            );
        }
    }
    if let Some(check) = source.xz_check {
        if Some(check) == written.xz_check {
            review.keep(format!("check {}", xz_check_name(check)));
        } else {
            review.change(
                "xz_check",
                format!(
                    "The XZ check changes from {} to {}.",
                    xz_check_name(check),
                    xz_check_name(written.xz_check.unwrap_or(4))
                ),
            );
        }
    }
    if let (Some(source), Some(written)) = (&source.xz_filters, &written.xz_filters)
        && source != written
    {
        let names = |filters: &[u64]| {
            filters
                .iter()
                .map(|id| xz_filter_name(*id))
                .collect::<Vec<_>>()
                .join(", ")
        };
        review.change(
            "xz_filters",
            format!(
                "The XZ filters change from {} to {}.",
                names(source),
                names(written)
            ),
        );
    }
    if let (Some(blocks), Some(1)) = (source.xz_blocks, written.xz_blocks)
        && blocks > 1
    {
        review.change(
            "xz_blocks",
            format!(
                "The {blocks} XZ blocks become one, which xz cannot split between threads to decode."
            ),
        );
    }
    if let (Some(source), Some(written)) = (source.dictionary, written.dictionary) {
        if source == written {
            review.keep(format!("dictionary {}", size(source.into())));
        } else {
            review.change(
                "dictionary",
                format!(
                    "The dictionary changes from {} to {}, the largest the writer uses.",
                    size(source.into()),
                    size(written.into())
                ),
            );
        }
    }
    if let (Some((source_descriptor, source_window_byte)), Some((_, written_window_byte))) =
        (source.zstd, written.zstd)
    {
        review.keep("content checksum");
        let single_segment = source_descriptor & 0x20 != 0;
        if single_segment || source_descriptor >> 6 != 0 {
            review.change(
                "zstd_content_size",
                "The Zstandard frame no longer records the size of the TAR it holds.".into(),
            );
        }
        let written_window = written_window_byte.map(zstd_window);
        let source_window = source_window_byte.map(zstd_window).or(source_window);
        if !single_segment
            && let (Some(source_window), Some(written_window)) = (source_window, written_window)
        {
            if source_window == written_window {
                review.keep(format!("window {}", size(source_window)));
            } else {
                review.change(
                    "zstd_window",
                    format!(
                        "The Zstandard window changes from {} to {}.",
                        size(source_window),
                        size(written_window)
                    ),
                );
            }
        }
    }
}
