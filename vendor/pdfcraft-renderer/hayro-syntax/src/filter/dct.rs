use crate::object::Dict;
use crate::object::dict::keys::COLOR_TRANSFORM;
use crate::object::stream::{FilterResult, ImageColorSpace, ImageData, ImageDecodeParams};
use alloc::borrow::Cow;
use alloc::vec::Vec;
use core::num::NonZeroU32;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::colorspace::ColorSpace::CMYK;
use zune_jpeg::zune_core::options::DecoderOptions;
use zune_jpeg::{JpegDecoder, JpegScale};

const MAX_SOURCE_JPEG_BYTES: usize = 16 << 20;
const MAX_REDUCED_PIXELS: usize = 4 << 20;

pub(crate) fn decode(
    data: &[u8],
    params: &Dict<'_>,
    image_params: &ImageDecodeParams,
) -> Option<FilterResult<'static>> {
    if image_params.width > u16::MAX as u32 || image_params.height > u16::MAX as u32 {
        return None;
    }
    let large = u64::from(image_params.width) * u64::from(image_params.height) > 1 << 24;
    if large
        && (!super::reduced_jpeg_size_ok(image_params.width, image_params.height)
            || image_params.target_dimension.is_none()
            || image_params.is_indexed
            || data.len() > MAX_SOURCE_JPEG_BYTES)
    {
        return None;
    }

    // Some PDFs have weird JPEGs where the JPEG metadata is completely wrong
    // (for example indicating that one of the dimensions is u16::MAX), but the
    // metadata in the PDF image dictionary is correct. Therefore, we first
    // validate the JPEG metadata and patch the data if any of the dimensions
    // are too large (if they are too small, they will just be padded later on).
    let data = maybe_patch_jpeg_dimensions(data, image_params)?;

    let options = DecoderOptions::default()
        .set_max_width(u16::MAX as usize)
        .set_max_height(u16::MAX as usize);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(&*data), options);
    decoder.decode_headers().ok()?;

    let color_transform = params.get::<u8>(COLOR_TRANSFORM);
    let input_color_space = decoder.input_colorspace().unwrap();

    let mut out_colorspace = if let Some(num_components) = image_params.num_components
        && !matches!(num_components, 1 | 3 | 4)
    {
        ColorSpace::MultiBand(NonZeroU32::new(num_components as u32)?)
    } else {
        match input_color_space {
            ColorSpace::YCbCr => {
                if color_transform.is_none_or(|c| c == 1) {
                    ColorSpace::RGB
                } else {
                    ColorSpace::YCbCr
                }
            }
            ColorSpace::RGB | ColorSpace::RGBA => ColorSpace::RGB,
            ColorSpace::Luma | ColorSpace::LumaA => ColorSpace::Luma,
            // TODO: Find test case with color transform on cmyk
            CMYK => CMYK,
            ColorSpace::YCCK => ColorSpace::YCCK,
            _ => ColorSpace::RGB,
        }
    };

    // In case image had APP14 marker, we might have to override the colorspace.
    if input_color_space == CMYK && decoder.info().unwrap().components == 3 {
        out_colorspace = ColorSpace::RGB;
    }

    decoder.set_options(decoder.options().jpeg_set_out_colorspace(out_colorspace));
    let (mut decoded, width, height) = if large {
        if !matches!(
            out_colorspace,
            ColorSpace::Luma | ColorSpace::RGB | ColorSpace::YCbCr
        ) {
            return None;
        }
        let target = image_params.target_dimension?;
        decode_reduced(
            &data,
            &mut decoder,
            (image_params.width, image_params.height),
            target,
        )?
    } else {
        let decoded = decoder.decode().ok()?;
        let (width, height) = decoder.dimensions()?;
        (decoded, width as u32, height as u32)
    };

    if out_colorspace == ColorSpace::YCCK {
        // See <https://github.com/mozilla/pdf.js/blob/69595a29192b7704733404a42a2ebb537601117b/src/core/jpg.js#L1331>
        for c in decoded.chunks_mut(4) {
            let y = c[0] as f32;
            let cb = c[1] as f32;
            let cr = c[2] as f32;
            c[0] = (434.456 - y - 1.402 * cr) as u8;
            c[1] = (119.541 - y + 0.344 * cb + 0.714 * cr) as u8;
            c[2] = (481.816 - y - 1.772 * cb) as u8;
        }
    }

    let image_data = ImageData {
        alpha: None,
        color_space: match out_colorspace {
            ColorSpace::RGB | ColorSpace::YCbCr => Some(ImageColorSpace::Rgb),
            ColorSpace::Luma => Some(ImageColorSpace::Gray),
            ColorSpace::YCCK | CMYK => Some(ImageColorSpace::Cmyk),
            ColorSpace::MultiBand(_) => None,
            _ => None,
        },
        bits_per_component: 8,
        width,
        height,
    };

    Some(FilterResult {
        data: Cow::Owned(decoded),
        image_data: Some(image_data),
    })
}

/// A sequential scan with all components in its first SOS decodes a row of
/// MCUs at a time. Progressive and multi-scan JPEGs can require full-size
/// coefficient planes even with a reduced output, so they keep the old cap.
fn decode_reduced(
    data: &[u8],
    decoder: &mut JpegDecoder<ZCursor<&[u8]>>,
    source: (u32, u32),
    target: (u32, u32),
) -> Option<(Vec<u8>, u32, u32)> {
    let info = decoder.info()?;
    if !info.sof.is_sequential_dct()
        || !matches!(info.components, 1 | 3)
        || (u32::from(info.width), u32::from(info.height)) != source
    {
        return None;
    }
    let scan_end = usize::try_from(decoder.inner_reader().position().ok()?).ok()?;
    let scan_length = 6 + 2 * info.components;
    let scan_start = scan_end.checked_sub(usize::from(scan_length) + 2)?;
    if !data
        .get(scan_start..scan_end)?
        .starts_with(&[0xff, 0xda, 0, scan_length, info.components])
    {
        return None;
    }

    let mut plan = None;
    for scale in [JpegScale::Eighth, JpegScale::Quarter, JpegScale::Half] {
        let (width, height) = decoder.scaled_dimensions(scale)?;
        if width.checked_mul(height)? > MAX_REDUCED_PIXELS {
            break;
        }
        plan = Some((scale, width as u32, height as u32));
        if width as u32 >= target.0 && height as u32 >= target.1 {
            break;
        }
    }
    let (scale, width, height) = plan?;
    let packed = decoder.scaled_output_buffer_size(scale)?;
    if packed > MAX_REDUCED_PIXELS * 3 {
        return None;
    }
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(packed).ok()?;
    pixels.resize(packed, 0);
    decoder.decode_scaled_into(scale, &mut pixels).ok()?;
    Some((pixels, width, height))
}

fn maybe_patch_jpeg_dimensions<'a>(
    data: &'a [u8],
    image_params: &ImageDecodeParams,
) -> Option<Cow<'a, [u8]>> {
    let sof_offset = find_sof_marker(data)?;

    let height_offset = sof_offset.checked_add(5)?;
    let width_offset = sof_offset.checked_add(7)?;

    let jpeg_height = u16::from_be_bytes([
        *data.get(height_offset)?,
        *data.get(height_offset.checked_add(1)?)?,
    ]);
    let jpeg_width = u16::from_be_bytes([
        *data.get(width_offset)?,
        *data.get(width_offset.checked_add(1)?)?,
    ]);

    let jpeg_area = (jpeg_width as usize).checked_mul(jpeg_height as usize)?;
    let image_area = (image_params.width as usize).checked_mul(image_params.height as usize)?;
    let need_patch = jpeg_area > image_area;

    if !need_patch {
        return Some(Cow::Borrowed(data));
    }

    let target_w = (image_params.width as u16).to_be_bytes();
    let target_h = (image_params.height as u16).to_be_bytes();

    let mut patched = data.to_vec();
    patched[height_offset..height_offset.checked_add(2)?].copy_from_slice(&target_h);
    patched[width_offset..width_offset.checked_add(2)?].copy_from_slice(&target_w);

    Some(Cow::Owned(patched))
}

fn find_sof_marker(data: &[u8]) -> Option<usize> {
    let mut i = 0_usize;

    while i.checked_add(1).is_some_and(|next| next < data.len()) {
        if data[i] != 0xFF {
            i += 1;
            continue;
        }

        let marker = data[i + 1];

        // Note: Not sure if 100% correct/robust, is AI-generated.
        match marker {
            // All SOF markers carry dimensions: SOF0–SOF15, excluding
            // 0xC4 (DHT), 0xC8 (JPG), 0xCC (DAC) which are not frame markers.
            0xC0..=0xCF if marker != 0xC4 && marker != 0xC8 && marker != 0xCC => {
                return Some(i);
            }
            // Skip padding bytes (0xFF followed by 0xFF).
            0xFF => {
                i += 1;

                continue;
            }
            // SOI (0xD8), EOI (0xD9), TEM (0x01) and stuffed byte (0x00)
            // are standalone markers with no payload.
            0xD8 | 0xD9 | 0x01 | 0x00 => {
                i += 2;

                continue;
            }
            // All other markers have a 2-byte length field — skip over them.
            _ => {
                let len_start = i.checked_add(2)?;
                let len_end = i.checked_add(3)?;
                let seg_len =
                    u16::from_be_bytes([*data.get(len_start)?, *data.get(len_end)?]) as usize;

                i = i.checked_add(2)?.checked_add(seg_len)?;
            }
        }
    }

    None
}
