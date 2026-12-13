use std::io::{self, BufRead, BufReader, Cursor, Read, Seek, SeekFrom};
use std::mem::size_of;

use arcforge_core::archive::CancellationToken;
use image::{DynamicImage, GrayAlphaImage, GrayImage, RgbImage, RgbaImage, metadata::Orientation};
use zune_jpeg::zune_core::{
    bytestream::ZByteReaderTrait, colorspace::ColorSpace, options::DecoderOptions,
};
use zune_jpeg::{JpegDecoder, JpegScale, errors::DecodeErrors};

use super::MAX_PREVIEW_SIDE;

/// A JPEG up to this size is decoded whole.
const MAX_SOURCE_SIDE: u32 = 16_384;
const MAX_SOURCE_PIXELS: u64 = 24 * 1024 * 1024;

// Working memory for the decoder's sample planes, scan coefficients (when
// needed), and packed RGB output. Entry bytes and the final texture have
// their own limits.
const MAX_JPEG_WORK_BYTES: u64 = 192 * 1024 * 1024;
const JPEG_WORK_OVERHEAD: u64 = 8 * 1024 * 1024;
const MCU_ALIGNMENT: u64 = 32;
const MEMORY_LIMIT: &str = "This JPEG needs more decoder memory than the preview allows. Open it in your default image app or view the bytes in Hex.";
const UNSUPPORTED_ENCODING: &str = "This JPEG encoding does not support a reduced preview. Open it in your default image app or view the bytes in Hex.";
const INVALID_JPEG: &str =
    "JPEG data could not be decoded. The original bytes remain available in Hex.";
const SCALES: [JpegScale; 7] = [
    JpegScale::Eighth,
    JpegScale::Quarter,
    JpegScale::ThreeEighths,
    JpegScale::Half,
    JpegScale::FiveEighths,
    JpegScale::ThreeQuarters,
    JpegScale::SevenEighths,
];

pub(super) fn decode_large(
    bytes: &[u8],
    cancel: &CancellationToken,
) -> Option<Result<DynamicImage, String>> {
    let dimensions = jpeg_dimensions(&mut Cursor::new(bytes), cancel);
    if cancel.is_cancelled() {
        return Some(Err("Image preview canceled.".into()));
    }
    let (width, height) = dimensions?;
    if width.max(height) <= MAX_SOURCE_SIDE
        && u64::from(width) * u64::from(height) <= MAX_SOURCE_PIXELS
    {
        return None;
    }
    Some(decode_from_reader(Cursor::new(bytes), cancel))
}

pub(super) fn decode_buffered(
    reader: BufReader<impl Read + Seek>,
    cancel: &CancellationToken,
) -> Result<DynamicImage, String> {
    decode_from_reader(JpegReader(reader), cancel)
}

// The decoder backs up four bytes when an entropy read encounters 0xff.
// A plain BufReader seek discards its buffer even for this short rewind.
struct JpegReader<R>(BufReader<R>);

impl<R: Read> Read for JpegReader<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.read(buffer)
    }
}

impl<R: Read> BufRead for JpegReader<R> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        self.0.fill_buf()
    }

    fn consume(&mut self, amount: usize) {
        self.0.consume(amount);
    }
}

impl<R: Read + Seek> Seek for JpegReader<R> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        if let SeekFrom::Current(delta) = position {
            self.0.seek_relative(delta)?;
            self.0.stream_position()
        } else {
            self.0.seek(position)
        }
    }

    fn seek_relative(&mut self, offset: i64) -> io::Result<()> {
        self.0.seek_relative(offset)
    }

    fn stream_position(&mut self) -> io::Result<u64> {
        self.0.stream_position()
    }
}

fn decode_from_reader(
    mut reader: impl BufRead + Seek,
    cancel: &CancellationToken,
) -> Result<DynamicImage, String> {
    let metadata = metadata_budget(&mut reader, cancel)?;
    reader.rewind().map_err(|_| INVALID_JPEG)?;
    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::RGB)
        .set_max_width(usize::from(u16::MAX))
        .set_max_height(usize::from(u16::MAX))
        .set_strict_mode(true);
    let mut decoder = JpegDecoder::new_with_options(reader, options);
    let decode_cancel = cancel.clone();
    decoder.set_cancel(move || decode_cancel.is_cancelled());
    decoder.decode_headers().map_err(decode_error)?;
    check_cancel(cancel)?;
    let info = decoder
        .info()
        .ok_or("Missing dimensions in the JPEG header.")?;
    decode_bounded(decoder, info, metadata).map_err(str::to_owned)
}

fn decode_bounded(
    mut decoder: JpegDecoder<impl ZByteReaderTrait>,
    info: zune_jpeg::ImageInfo,
    metadata: MetadataBudget,
) -> Result<DynamicImage, &'static str> {
    if info.sof.is_lossless() || info.width == 0 || info.height == 0 {
        return Err(UNSUPPORTED_ENCODING);
    }
    let coefficient_bytes = coefficient_budget(&mut decoder, &info, &metadata)
        .ok_or("Could not determine the JPEG's decoder memory requirements.")?;
    let output_color = match decoder.input_colorspace() {
        Some(color @ (ColorSpace::Luma | ColorSpace::LumaA | ColorSpace::RGBA)) => color,
        _ => ColorSpace::RGB,
    };
    decoder.set_options(decoder.options().jpeg_set_out_colorspace(output_color));
    let components = u64::from(info.components);
    // Component rows, upsampling buffers, and padded color conversion rows.
    let row_scratch = (u64::from(info.width) + MCU_ALIGNMENT) * (components + 1) * 96;
    let fixed_bytes = metadata.bytes + coefficient_bytes + row_scratch + JPEG_WORK_OVERHEAD;
    let [full_width, full_height] = [usize::from(info.width), usize::from(info.height)];
    drop(info);

    let fits = |width: usize, height: usize, packed: usize| {
        // At most one sample per component and pixel, plus padding for a
        // partial MCU at each edge.
        let samples = (width as u64 + MCU_ALIGNMENT)
            * (height as u64 + MCU_ALIGNMENT)
            * components
            * size_of::<i16>() as u64;
        fixed_bytes + packed as u64 + samples <= MAX_JPEG_WORK_BYTES
    };
    let full = decoder.output_buffer_size().filter(|&packed| {
        full_width.max(full_height) <= MAX_PREVIEW_SIDE as usize
            && fits(full_width, full_height, packed)
    });
    let (scale, width, height, packed) = if let Some(packed) = full {
        (None, full_width, full_height, packed)
    } else {
        let mut plan = None;
        for scale in SCALES {
            let (width, height) = decoder
                .scaled_dimensions(scale)
                .ok_or("Invalid JPEG dimensions for a reduced preview.")?;
            let packed = decoder
                .scaled_output_buffer_size(scale)
                .ok_or("Invalid JPEG output size for a reduced preview.")?;
            if !fits(width, height, packed) {
                break;
            }
            plan = Some((Some(scale), width, height, packed));
            if width.max(height) >= MAX_PREVIEW_SIDE as usize {
                break;
            }
        }
        plan.ok_or(MEMORY_LIMIT)?
    };
    let mut output = Vec::new();
    output
        .try_reserve_exact(packed)
        .map_err(|_| "Could not allocate the JPEG preview.")?;
    output.resize(packed, 0);
    match scale {
        Some(scale) => decoder.decode_scaled_into(scale, &mut output),
        None => decoder.decode_into(&mut output),
    }
    .map_err(decode_error)?;
    let orientation = decoder
        .exif()
        .and_then(|exif| Orientation::from_exif_chunk(exif));
    drop(decoder);
    let (width, height) = (width as u32, height as u32);
    let mut image = match output_color {
        ColorSpace::Luma => {
            GrayImage::from_raw(width, height, output).map(DynamicImage::ImageLuma8)
        }
        ColorSpace::LumaA => {
            GrayAlphaImage::from_raw(width, height, output).map(DynamicImage::ImageLumaA8)
        }
        ColorSpace::RGBA => {
            RgbaImage::from_raw(width, height, output).map(DynamicImage::ImageRgba8)
        }
        _ => RgbImage::from_raw(width, height, output).map(DynamicImage::ImageRgb8),
    }
    .ok_or("The JPEG decoder returned an invalid preview size.")?;
    if let Some(orientation) = orientation {
        image.apply_orientation(orientation);
    }
    Ok(image)
}

fn coefficient_budget(
    decoder: &mut JpegDecoder<impl ZByteReaderTrait>,
    info: &zune_jpeg::ImageInfo,
    metadata: &MetadataBudget,
) -> Option<u64> {
    // When the first sequential scan contains every component, Zune
    // decodes an MCU row at a time without retaining frame coefficients.
    if info.sof.is_sequential_dct() && metadata.initial_scan == Some(info.components) {
        return Some(0);
    }
    let bytes_per_coefficient = if info.sof.is_progressive() {
        size_of::<i16>()
    } else {
        size_of::<i32>()
    } as u64;
    let planes = decoder.raw_output().layout()?;
    Some(
        planes
            .get(..usize::from(info.components))?
            .iter()
            .map(|plane| {
                (plane.stride as u64 + MCU_ALIGNMENT)
                    * (plane.allocated_height as u64 + MCU_ALIGNMENT)
                    * bytes_per_coefficient
            })
            .sum(),
    )
}

fn decode_error(error: DecodeErrors) -> &'static str {
    match error {
        DecodeErrors::Cancelled => "Image preview canceled.",
        DecodeErrors::Unsupported(_) => UNSUPPORTED_ENCODING,
        _ => INVALID_JPEG,
    }
}

/// Read only far enough to rule out the existing full-resolution path.
fn jpeg_dimensions(
    reader: &mut (impl BufRead + Seek),
    cancel: &CancellationToken,
) -> Option<(u32, u32)> {
    read_start(reader).ok()?;
    loop {
        let (marker, length) = next_segment(reader, false, cancel).ok()?;
        if is_frame_marker(marker) {
            if length < 5 {
                return None;
            }
            let [_, h1, h2, w1, w2] = read_exact(reader).ok()?;
            return Some((
                u32::from(u16::from_be_bytes([w1, w2])),
                u32::from(u16::from_be_bytes([h1, h2])),
            ));
        }
        if matches!(marker, 0xd9 | 0xda) {
            return None;
        }
        reader.seek_relative(i64::from(length)).ok()?;
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct MetadataBudget {
    bytes: u64,
    initial_scan: Option<u8>,
}

/// Account for retained APP copies, extended XMP assembly and metadata
/// cloned with ImageInfo. Check between segments and during entropy scans.
/// The decoder still independently validates and interprets the image.
fn metadata_budget(
    reader: &mut (impl BufRead + Seek),
    cancel: &CancellationToken,
) -> Result<MetadataBudget, &'static str> {
    check_cancel(cancel)?;
    read_start(reader)?;
    let mut budget = MetadataBudget::default();
    let mut saw_scan = false;
    let mut in_scan = false;
    loop {
        let (marker, mut length) = next_segment(reader, in_scan, cancel)?;
        match marker {
            0x00 | 0xd0..=0xd7 if in_scan => {}
            0xd9 if saw_scan => return Ok(budget),
            0xda => {
                if !saw_scan && length != 0 {
                    let [components] = read_exact(reader)?;
                    length -= 1;
                    if length == 3 + 2 * u16::from(components) {
                        budget.initial_scan = Some(components);
                    }
                }
                saw_scan = true;
                in_scan = true;
            }
            0xe0..=0xef => {
                in_scan = false;
                budget.bytes += 3 * u64::from(length) + 256;
                if budget.bytes + JPEG_WORK_OVERHEAD > MAX_JPEG_WORK_BYTES {
                    return Err(MEMORY_LIMIT);
                }
            }
            // DHT, DAC, DQT, DRI and COM may sit between scans as well.
            0xc4 | 0xcc | 0xdb | 0xdd | 0xfe => in_scan = false,
            code if is_frame_marker(code) && !saw_scan => {}
            _ => return Err(INVALID_JPEG),
        }
        reader
            .seek_relative(i64::from(length))
            .map_err(|_| INVALID_JPEG)?;
    }
}

fn is_frame_marker(marker: u8) -> bool {
    matches!(marker, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf)
}

fn check_cancel(cancel: &CancellationToken) -> Result<(), &'static str> {
    if cancel.is_cancelled() {
        return Err("Image preview canceled.");
    }
    Ok(())
}

fn read_exact<const SIZE: usize>(reader: &mut impl BufRead) -> Result<[u8; SIZE], &'static str> {
    let mut bytes = [0; SIZE];
    reader.read_exact(&mut bytes).map_err(|_| INVALID_JPEG)?;
    Ok(bytes)
}

fn read_start(reader: &mut impl BufRead) -> Result<(), &'static str> {
    if read_exact(reader)? != [0xff, 0xd8] {
        return Err(INVALID_JPEG);
    }
    Ok(())
}

fn next_matching_byte(
    reader: &mut impl BufRead,
    matches: impl Fn(u8) -> bool,
    cancel: &CancellationToken,
) -> Result<u8, &'static str> {
    const CHUNK_BYTES: usize = 64 * 1024;
    loop {
        check_cancel(cancel)?;
        let bytes = reader.fill_buf().map_err(|_| INVALID_JPEG)?;
        let length = bytes.len().min(CHUNK_BYTES);
        if length == 0 {
            return Err(INVALID_JPEG);
        }
        if let Some(index) = bytes[..length].iter().copied().position(&matches) {
            let byte = bytes[index];
            reader.consume(index + 1);
            return Ok(byte);
        }
        reader.consume(length);
    }
}

fn next_segment(
    reader: &mut impl BufRead,
    in_scan: bool,
    cancel: &CancellationToken,
) -> Result<(u8, u16), &'static str> {
    check_cancel(cancel)?;
    if in_scan {
        next_matching_byte(reader, |byte| byte == 0xff, cancel)?;
    } else if read_exact(reader)? != [0xff] {
        return Err(INVALID_JPEG);
    }
    let marker = next_matching_byte(reader, |byte| byte != 0xff, cancel)?;
    // Byte stuffing, TEM, restart markers, SOI and EOI carry no payload.
    let length = if matches!(marker, 0x00 | 0x01 | 0xd0..=0xd9) {
        0
    } else {
        u16::from_be_bytes(read_exact(reader)?)
            .checked_sub(2)
            .ok_or(INVALID_JPEG)?
    };
    Ok((marker, length))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jpeg_decode_keeps_buffered_entropy_across_short_rewinds() {
        struct Counted<'a> {
            bytes: usize,
            reader: Cursor<&'a [u8]>,
        }

        impl Read for Counted<'_> {
            fn read(&mut self, output: &mut [u8]) -> std::io::Result<usize> {
                let count = self.reader.read(output)?;
                self.bytes += count;
                Ok(count)
            }
        }

        impl Seek for Counted<'_> {
            fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
                self.reader.seek(to)
            }
        }

        let mut random = 1_u32;
        let raster = image::RgbImage::from_fn(768, 384, |_, _| {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let [_, red, green, blue] = random.to_be_bytes();
            image::Rgb([red, green, blue])
        });
        let mut bytes = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut bytes)
            .encode_image(&raster)
            .unwrap();
        assert!(bytes.windows(2).any(|pair| pair == [0xff, 0x00]));
        let mut source = Counted {
            reader: Cursor::new(bytes.as_slice()),
            bytes: 0,
        };
        let reader = BufReader::with_capacity(128 * 1024, &mut source);
        let decoded = decode_buffered(reader, &CancellationToken::new()).unwrap();
        assert_eq!((decoded.width(), decoded.height()), raster.dimensions());
        // Allow the metadata scan, decoding pass and boundary refills.
        assert!(
            source.bytes <= 3 * bytes.len(),
            "{} bytes read for a {}-byte JPEG",
            source.bytes,
            bytes.len(),
        );
    }

    #[test]
    fn budgets_app_segments_across_scans_without_counting_stuffed_bytes() {
        let bytes = [
            0xff, 0xd8, // SOI
            0xff, 0xe1, 0, 3, 0, // One APP byte
            0xff, 0xda, 0, 2, // Scan header
            0xff, 0x00, 0xe1, 0xff, 0xd0, // Stuffed data and restart
            0xff, 0xe2, 0, 4, 0, 0, // Two APP bytes after a scan
            0xff, 0xd9, // EOI
        ];
        let cancel = CancellationToken::new();
        assert_eq!(
            metadata_budget(&mut Cursor::new(bytes), &cancel),
            Ok(MetadataBudget {
                bytes: 2 * 256 + 3 * 3,
                initial_scan: None
            })
        );
        assert_eq!(
            metadata_budget(&mut Cursor::new(&bytes[..bytes.len() - 3]), &cancel),
            Err(INVALID_JPEG)
        );
        let out_of_scan = [0xff, 0xd8, 0xff, 0xd0, 0xff, 0xda, 0, 2, 0xff, 0xd9];
        assert_eq!(
            metadata_budget(&mut Cursor::new(out_of_scan), &cancel),
            Err(INVALID_JPEG)
        );
        cancel.cancel();
        assert_eq!(
            metadata_budget(&mut Cursor::new(bytes), &cancel),
            Err("Image preview canceled.")
        );
    }
}
