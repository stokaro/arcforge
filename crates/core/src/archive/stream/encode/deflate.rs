//! The Deflate encoder behind each level ArcForge offers (#875).
//!
//! zlib-rs writes the middle and high levels faster than miniz_oxide, and
//! within a fraction of a percent of its size. Its low levels are another
//! matter. Its level 1 codes every block with the fixed Huffman code and
//! never falls back to stored blocks, so text grows by about a tenth and
//! data that does not compress by 5.5 percent, and it takes two to two and
//! a half times miniz_oxide's time on such data; its levels 2 and 3 stay
//! over a percent larger than miniz_oxide's. [`LEVELS`] therefore keeps miniz_oxide,
//! called directly, where zlib-rs would be larger or slower, and uses
//! zlib-rs, through flate2, elsewhere. zlib-rs reads every stream either one
//! writes.
//!
//! This file uses only the standard library and miniz_oxide, so the
//! measurement program in `research/deflate-backends` compiles the same
//! code.

use std::io::{self, Write};

use miniz_oxide::DataFormat;
use miniz_oxide::deflate::core::{CompressorOxide, TDEFLFlush, TDEFLStatus, compress_to_output};

/// A Deflate encoder ArcForge writes with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Backend {
    /// miniz_oxide's compressor, called directly: flate2 builds one backend
    /// for the whole program, and that is zlib-rs.
    MinizOxide,
    /// zlib-rs, through flate2.
    ZlibRs,
}

/// An encoder and the level it is run at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Way {
    pub(crate) backend: Backend,
    pub(crate) level: u8,
}

/// The encoder and level for each Deflate level, 1 to 9, ArcForge offers:
/// for ZIP entries, where each file is a stream of its own, and for gzip and
/// zlib streams, where the parallel writer compresses a TAR in blocks.
///
/// A level keeps miniz_oxide at its own level, which is what ArcForge wrote
/// before (#875), unless a zlib-rs level is faster on both hosts of the
/// [ouch comparison page](https://github.com/stokaro/arcforge/blob/main/docs/verification/ouch-comparison.md#each-levels-encoder)
/// and at most 1 percent larger on the `compiler` tree and on the
/// compression corpus; then the one with the lowest time relative to
/// miniz_oxide's, averaged over the hosts. A level never gets a lower zlib-rs
/// level than its own number, nor a lower one than the level below it, so
/// asking for more compression never gives less.
const LEVELS: [(Way, Way); 9] = [
    // zlib-rs's level 1 writes 5 to 11 percent more and its level 2 is
    // slower on both hosts.
    (miniz(1), miniz(1)),
    // zlib-rs's level 3 is faster on the laptop but slower on the Mac for
    // ZIP entries; it is faster on both for a TAR.
    (miniz(2), zlib_rs(3)),
    (zlib_rs(5), zlib_rs(4)),
    (zlib_rs(5), zlib_rs(4)),
    (zlib_rs(5), zlib_rs(5)),
    (zlib_rs(6), zlib_rs(6)),
    (zlib_rs(7), zlib_rs(7)),
    // zlib-rs's level 9 is faster than its level 8 and as small.
    (zlib_rs(9), zlib_rs(9)),
    (zlib_rs(9), zlib_rs(9)),
];

const fn miniz(level: u8) -> Way {
    Way {
        backend: Backend::MinizOxide,
        level,
    }
}

const fn zlib_rs(level: u8) -> Way {
    Way {
        backend: Backend::ZlibRs,
        level,
    }
}

/// How a ZIP entry is compressed at Deflate `level`, clamped to 1 to 9.
pub(crate) const fn zip_way(level: u32) -> Way {
    LEVELS[index(level)].0
}

/// How a gzip or zlib stream is compressed at `level`, clamped to 1 to 9.
pub(crate) const fn way(level: u32) -> Way {
    LEVELS[index(level)].1
}

const fn index(level: u32) -> usize {
    match level {
        0 | 1 => 0,
        2..=9 => level as usize - 1,
        _ => 8,
    }
}

/// The FLEVEL of the zlib header written at `level`: miniz_oxide's and
/// zlib-rs's each follow from their own level, as their writers set it.
pub(crate) const fn zlib_flevel(level: u32) -> u8 {
    let way = way(level);
    match (way.backend, way.level) {
        (Backend::MinizOxide, 0 | 1) | (Backend::ZlibRs, 0 | 1) => 0,
        (Backend::MinizOxide, 2 | 3) | (Backend::ZlibRs, 2..=5) => 1,
        (Backend::MinizOxide, 4..=8) | (Backend::ZlibRs, 6) => 2,
        _ => 3,
    }
}

/// A miniz_oxide compressor for `format` at `level`, set up as flate2 sets
/// one up, so it writes what flate2's miniz_oxide backend wrote.
fn compressor(format: DataFormat, level: u8) -> Box<CompressorOxide> {
    let mut compressor = Box::<CompressorOxide>::default();
    compressor.set_format_and_level(format, level);
    compressor
}

/// Compress all of `input`, ending as `flush` asks, and add the output to
/// `output`.
fn compress(
    compressor: &mut CompressorOxide,
    input: &[u8],
    flush: TDEFLFlush,
    output: &mut Vec<u8>,
) -> io::Result<()> {
    let (status, consumed) = compress_to_output(compressor, input, flush, |bytes| {
        output.extend_from_slice(bytes);
        true
    });
    match status {
        TDEFLStatus::Okay | TDEFLStatus::Done if consumed == input.len() => Ok(()),
        _ => Err(io::Error::other("miniz_oxide could not compress the data")),
    }
}

/// One block of the parallel writer, compressed by miniz_oxide at `level`:
/// with `dictionary` as the data before it, ending with a sync flush, or
/// with the end of the stream when `last`.
///
/// miniz_oxide takes no preset dictionary, so the dictionary is compressed
/// first, up to a sync flush, and that output is dropped. The compressor
/// then holds the dictionary in its window, the block starts on a whole
/// byte, and its matches reach back into the dictionary as they would in
/// one stream.
pub(crate) fn miniz_block(
    level: u8,
    dictionary: Option<&[u8]>,
    data: &[u8],
    last: bool,
) -> io::Result<Vec<u8>> {
    let mut compressor = compressor(DataFormat::Raw, level);
    // Stored blocks add 5 bytes per 16 KiB at worst.
    let mut output = Vec::with_capacity(data.len() + data.len() / 1024 + 64);
    if let Some(dictionary) = dictionary {
        compress(&mut compressor, dictionary, TDEFLFlush::Sync, &mut output)?;
        output.clear();
    }
    let flush = if last {
        TDEFLFlush::Finish
    } else {
        TDEFLFlush::Sync
    };
    compress(&mut compressor, data, flush, &mut output)?;
    Ok(output)
}

/// A raw Deflate or zlib stream written by miniz_oxide. Its bytes do not
/// depend on how the input arrives in writes.
pub(crate) struct MinizWriter<W: Write> {
    compressor: Box<CompressorOxide>,
    sink: W,
    output: Vec<u8>,
}

impl<W: Write> MinizWriter<W> {
    pub(crate) fn new(sink: W, format: DataFormat, level: u8) -> Self {
        Self {
            compressor: compressor(format, level),
            sink,
            output: Vec::new(),
        }
    }

    /// End the stream and return the sink.
    pub(crate) fn finish(mut self) -> io::Result<W> {
        compress(
            &mut self.compressor,
            &[],
            TDEFLFlush::Finish,
            &mut self.output,
        )?;
        self.sink.write_all(&self.output)?;
        Ok(self.sink)
    }
}

impl<W: Write> Write for MinizWriter<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        compress(
            &mut self.compressor,
            bytes,
            TDEFLFlush::None,
            &mut self.output,
        )?;
        self.sink.write_all(&self.output)?;
        self.output.clear();
        Ok(bytes.len())
    }

    /// Flush the sink. Data the compressor holds stays there: a sync flush
    /// would change the output.
    fn flush(&mut self) -> io::Result<()> {
        self.sink.flush()
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read as _;

    use super::*;

    fn sample() -> Vec<u8> {
        let mut state = 0x1234_5678_u32;
        (0..300_000)
            .map(|index| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                if index % 3000 < 1000 {
                    state as u8
                } else {
                    b"the quick brown fox "[index % 20]
                }
            })
            .collect()
    }

    #[test]
    fn each_level_has_its_encoder() {
        use Backend::{MinizOxide, ZlibRs};
        let pair = |way: Way| (way.backend, way.level);
        let table: Vec<_> = (1..=9)
            .map(|level| (pair(zip_way(level)), pair(way(level))))
            .collect();
        assert_eq!(
            table,
            [
                ((MinizOxide, 1), (MinizOxide, 1)),
                ((MinizOxide, 2), (ZlibRs, 3)),
                ((ZlibRs, 5), (ZlibRs, 4)),
                ((ZlibRs, 5), (ZlibRs, 4)),
                ((ZlibRs, 5), (ZlibRs, 5)),
                ((ZlibRs, 6), (ZlibRs, 6)),
                ((ZlibRs, 7), (ZlibRs, 7)),
                ((ZlibRs, 9), (ZlibRs, 9)),
                ((ZlibRs, 9), (ZlibRs, 9)),
            ]
        );
    }

    #[test]
    fn the_miniz_writer_writes_what_miniz_oxide_writes_in_one_call() {
        let data = sample();
        for level in 1..=9 {
            let expected = miniz_oxide::deflate::compress_to_vec(&data, level);
            for write in [1, 4096, 65_536, data.len()] {
                let mut writer = MinizWriter::new(Vec::new(), DataFormat::Raw, level);
                for chunk in data.chunks(write) {
                    writer.write_all(chunk).unwrap();
                }
                writer.flush().unwrap();
                assert_eq!(writer.finish().unwrap(), expected, "level {level}, {write}");
            }
        }
    }

    #[test]
    fn a_zlib_stream_has_the_flevel_of_its_level_and_reads_back() {
        let data = sample();
        for level in 1..=9 {
            let way = way(level);
            let stream = match way.backend {
                Backend::MinizOxide => {
                    let mut writer = MinizWriter::new(Vec::new(), DataFormat::Zlib, way.level);
                    writer.write_all(&data).unwrap();
                    writer.finish().unwrap()
                }
                Backend::ZlibRs => {
                    let mut encoder = flate2::write::ZlibEncoder::new(
                        Vec::new(),
                        flate2::Compression::new(u32::from(way.level)),
                    );
                    encoder.write_all(&data).unwrap();
                    encoder.finish().unwrap()
                }
            };
            assert_eq!(stream[1] >> 6, zlib_flevel(level), "level {level}");
            let mut back = Vec::new();
            flate2::read::ZlibDecoder::new(&stream[..])
                .read_to_end(&mut back)
                .unwrap();
            assert!(back == data, "level {level}");
        }
    }
}
