use std::mem::size_of;

use arcforge_core::archive::CancellationToken;
use image::{DynamicImage, GrayAlphaImage, GrayImage, RgbImage, RgbaImage, metadata::Orientation};
use zune_jpeg::zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};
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
    "JPEG data could not be decoded. The verified bytes remain available in Hex.";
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
    let dimensions = jpeg_dimensions(bytes, cancel);
    if cancel.is_cancelled() {
        return Some(Err("Image preview canceled.".into()));
    }
    let (width, height) = dimensions?;
    if width.max(height) <= MAX_SOURCE_SIDE
        && u64::from(width) * u64::from(height) <= MAX_SOURCE_PIXELS
    {
        return None;
    }
    let metadata_bytes = match metadata_budget(bytes, cancel) {
        Ok(bytes) => bytes,
        Err(error) => return Some(Err(error.into())),
    };
    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::RGB)
        .set_max_width(usize::from(u16::MAX))
        .set_max_height(usize::from(u16::MAX))
        .set_strict_mode(true);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    let decode_cancel = cancel.clone();
    decoder.set_cancel(move || decode_cancel.is_cancelled());
    Some(
        decoder
            .decode_headers()
            .map_err(decode_error)
            .and_then(|()| {
                if cancel.is_cancelled() {
                    return Err("Image preview canceled.");
                }
                let info = decoder
                    .info()
                    .ok_or("Missing dimensions in the JPEG header.")?;
                decode_reduced(bytes, decoder, info, metadata_bytes)
            })
            .map_err(str::to_owned),
    )
}

fn decode_reduced(
    bytes: &[u8],
    mut decoder: JpegDecoder<ZCursor<&[u8]>>,
    info: zune_jpeg::ImageInfo,
    metadata_bytes: u64,
) -> Result<DynamicImage, &'static str> {
    if info.sof.is_lossless() || info.width == 0 || info.height == 0 {
        return Err(UNSUPPORTED_ENCODING);
    }
    let coefficient_bytes = coefficient_budget(bytes, &mut decoder, &info)
        .ok_or("Could not determine the JPEG's decoder memory requirements.")?;
    let output_color = match decoder.input_colorspace() {
        Some(color @ (ColorSpace::Luma | ColorSpace::LumaA | ColorSpace::RGBA)) => color,
        _ => ColorSpace::RGB,
    };
    decoder.set_options(decoder.options().jpeg_set_out_colorspace(output_color));
    let components = u64::from(info.components);
    // Component rows, upsampling buffers, and padded color conversion rows.
    let row_scratch = (u64::from(info.width) + MCU_ALIGNMENT) * (components + 1) * 96;
    let fixed_bytes = metadata_bytes + coefficient_bytes + row_scratch + JPEG_WORK_OVERHEAD;
    drop(info);
    let mut plan = None;
    for scale in SCALES {
        let (width, height) = decoder
            .scaled_dimensions(scale)
            .ok_or("Invalid JPEG dimensions for a reduced preview.")?;
        let packed = decoder
            .scaled_output_buffer_size(scale)
            .ok_or("Invalid JPEG output size for a reduced preview.")?;
        // At most one scaled output sample per component and pixel, plus
        // padding for a partial MCU at each edge.
        let samples = (width as u64 + MCU_ALIGNMENT)
            * (height as u64 + MCU_ALIGNMENT)
            * components
            * size_of::<i16>() as u64;
        if fixed_bytes + packed as u64 + samples > MAX_JPEG_WORK_BYTES {
            break;
        }
        plan = Some((scale, width, height, packed));
        if width.max(height) >= MAX_PREVIEW_SIDE as usize {
            break;
        }
    }
    let (scale, width, height, packed) = plan.ok_or(MEMORY_LIMIT)?;
    let mut output = Vec::new();
    output
        .try_reserve_exact(packed)
        .map_err(|_| "Could not allocate the reduced JPEG preview.")?;
    output.resize(packed, 0);
    decoder
        .decode_scaled_into(scale, &mut output)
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
    bytes: &[u8],
    decoder: &mut JpegDecoder<ZCursor<&[u8]>>,
    info: &zune_jpeg::ImageInfo,
) -> Option<u64> {
    // Headers end just after the first SOS segment. If that scan contains all
    // components in a sequential image, Zune decodes an MCU row at a time
    // without retaining the frame's DCT coefficients.
    let scan_end = usize::try_from(decoder.inner_reader().position().ok()?).ok()?;
    if info.sof.is_sequential_dct() && complete_initial_scan(bytes, scan_end, info.components) {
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

fn complete_initial_scan(bytes: &[u8], end: usize, components: u8) -> bool {
    let length = 6 + 2 * u16::from(components);
    let Some(start) = end.checked_sub(usize::from(length) + 2) else {
        return false;
    };
    let [high, low] = length.to_be_bytes();
    bytes
        .get(start..end)
        .is_some_and(|segment| segment.starts_with(&[0xff, 0xda, high, low, components]))
}

fn decode_error(error: DecodeErrors) -> &'static str {
    match error {
        DecodeErrors::Cancelled => "Image preview canceled.",
        DecodeErrors::Unsupported(_) => UNSUPPORTED_ENCODING,
        _ => INVALID_JPEG,
    }
}

/// Read only far enough to rule out the existing full-resolution path.
fn jpeg_dimensions(bytes: &[u8], cancel: &CancellationToken) -> Option<(u32, u32)> {
    let mut remaining = bytes.strip_prefix(&[0xff, 0xd8])?;
    while let Ok((marker, data, rest)) = next_segment(remaining, cancel) {
        if is_frame_marker(marker) {
            let &[_, h1, h2, w1, w2, ..] = data else {
                return None;
            };
            return Some((
                u32::from(u16::from_be_bytes([w1, w2])),
                u32::from(u16::from_be_bytes([h1, h2])),
            ));
        }
        remaining = rest;
    }
    None
}

/// Account for retained APP copies, extended XMP assembly and metadata
/// cloned with ImageInfo. Check between segments and during entropy scans.
/// The decoder still independently validates and interprets the image.
fn metadata_budget(bytes: &[u8], cancel: &CancellationToken) -> Result<u64, &'static str> {
    let mut remaining = bytes.strip_prefix(&[0xff, 0xd8]).ok_or(INVALID_JPEG)?;
    let mut budget = 0;
    let mut saw_scan = false;
    let mut in_scan = false;
    while !remaining.is_empty() {
        if cancel.is_cancelled() {
            return Err("Image preview canceled.");
        }
        let marker_start = if in_scan {
            first_byte_matching(remaining, |byte| byte == 0xff, cancel)?.ok_or(INVALID_JPEG)?
        } else {
            0
        };
        let (marker, data, rest) = next_segment(&remaining[marker_start..], cancel)?;
        match marker {
            0x00 | 0xd0..=0xd7 if in_scan => {}
            0xd9 if saw_scan => return Ok(budget),
            0xda => {
                saw_scan = true;
                in_scan = true;
            }
            0xe0..=0xef => {
                in_scan = false;
                budget += 3 * data.len() as u64 + 256;
                if budget + JPEG_WORK_OVERHEAD > MAX_JPEG_WORK_BYTES {
                    return Err(MEMORY_LIMIT);
                }
            }
            // DHT, DAC, DQT, DRI and COM may sit between scans as well.
            0xc4 | 0xcc | 0xdb | 0xdd | 0xfe => in_scan = false,
            code if is_frame_marker(code) && !saw_scan => {}
            _ => return Err(INVALID_JPEG),
        }
        remaining = rest;
    }
    Err(INVALID_JPEG)
}

fn is_frame_marker(marker: u8) -> bool {
    matches!(marker, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf)
}

fn first_byte_matching(
    bytes: &[u8],
    matches: impl Fn(u8) -> bool,
    cancel: &CancellationToken,
) -> Result<Option<usize>, &'static str> {
    const CHUNK_BYTES: usize = 64 * 1024;
    for (index, chunk) in bytes.chunks(CHUNK_BYTES).enumerate() {
        if cancel.is_cancelled() {
            return Err("Image preview canceled.");
        }
        if let Some(position) = chunk.iter().copied().position(&matches) {
            return Ok(Some(index * CHUNK_BYTES + position));
        }
    }
    Ok(None)
}

fn next_segment<'a>(
    bytes: &'a [u8],
    cancel: &CancellationToken,
) -> Result<(u8, &'a [u8], &'a [u8]), &'static str> {
    let rest = bytes.strip_prefix(&[0xff]).ok_or(INVALID_JPEG)?;
    let marker_start =
        first_byte_matching(rest, |byte| byte != 0xff, cancel)?.ok_or(INVALID_JPEG)?;
    let (&marker, bytes) = rest[marker_start..].split_first().ok_or(INVALID_JPEG)?;
    // Byte stuffing, TEM, restart markers, SOI and EOI carry no payload.
    if matches!(marker, 0x00 | 0x01 | 0xd0..=0xd9) {
        return Ok((marker, &[], bytes));
    }
    let &[high, low, ..] = bytes else {
        return Err(INVALID_JPEG);
    };
    let length = usize::from(u16::from_be_bytes([high, low]));
    Ok((
        marker,
        bytes.get(2..length).ok_or(INVALID_JPEG)?,
        bytes.get(length..).ok_or(INVALID_JPEG)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(metadata_budget(&bytes, &cancel), Ok(2 * 256 + 3 * 3));
        assert_eq!(
            metadata_budget(&bytes[..bytes.len() - 3], &cancel),
            Err(INVALID_JPEG)
        );
        let out_of_scan = [0xff, 0xd8, 0xff, 0xd0, 0xff, 0xda, 0, 2, 0xff, 0xd9];
        assert_eq!(metadata_budget(&out_of_scan, &cancel), Err(INVALID_JPEG));
        cancel.cancel();
        assert_eq!(
            metadata_budget(&bytes, &cancel),
            Err("Image preview canceled.")
        );
    }
}
