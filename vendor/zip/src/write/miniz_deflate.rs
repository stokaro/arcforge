//! ArcForge: Deflate entries written by miniz_oxide called directly.
//!
//! flate2 builds one backend for the whole program. ArcForge builds it on
//! zlib-rs, which writes larger or slower output than miniz_oxide at the low
//! levels, so it asks for miniz_oxide there with [`miniz_oxide_level`]. The
//! compressor is set up as flate2's miniz_oxide backend sets one up, so an
//! entry has the bytes flate2 wrote with that backend.

use std::io::{self, Write};

use miniz_oxide::DataFormat;
use miniz_oxide::deflate::core::{CompressorOxide, TDEFLFlush, TDEFLStatus, compress_to_output};

/// The `compression_level` of a Deflated entry that miniz_oxide writes at
/// `level` 1 to 9: the level, negated.
pub const fn miniz_oxide_level(level: u8) -> i64 {
    -(level as i64)
}

/// A raw Deflate stream written by miniz_oxide. Its bytes do not depend on
/// how the input arrives in writes.
pub(crate) struct MinizDeflateEncoder<W: Write> {
    compressor: Box<CompressorOxide>,
    inner: W,
    output: Vec<u8>,
}

impl<W: Write> MinizDeflateEncoder<W> {
    pub(crate) fn new(inner: W, level: u8) -> Self {
        let mut compressor = Box::<CompressorOxide>::default();
        compressor.set_format_and_level(DataFormat::Raw, level);
        Self {
            compressor,
            inner,
            output: Vec::new(),
        }
    }

    pub(crate) fn get_ref(&self) -> &W {
        &self.inner
    }

    pub(crate) fn get_mut(&mut self) -> &mut W {
        &mut self.inner
    }

    /// Ends the stream and returns the writer.
    pub(crate) fn finish(mut self) -> io::Result<W> {
        self.compress(&[], TDEFLFlush::Finish)?;
        Ok(self.inner)
    }

    fn compress(&mut self, input: &[u8], flush: TDEFLFlush) -> io::Result<()> {
        let output = &mut self.output;
        let (status, consumed) = compress_to_output(&mut self.compressor, input, flush, |bytes| {
            output.extend_from_slice(bytes);
            true
        });
        match status {
            TDEFLStatus::Okay | TDEFLStatus::Done if consumed == input.len() => {
                self.inner.write_all(&self.output)?;
                self.output.clear();
                Ok(())
            }
            _ => Err(io::Error::other("miniz_oxide could not compress the data")),
        }
    }
}

impl<W: Write> Write for MinizDeflateEncoder<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.compress(bytes, TDEFLFlush::None)?;
        Ok(bytes.len())
    }

    /// Flushes the writer. Data the compressor holds stays there: a sync
    /// flush would change the output.
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}
