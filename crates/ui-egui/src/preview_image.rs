//! Small image previews decoded on the archive worker, never on the UI thread.

use std::io::Cursor;

use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};

const MAX_INPUT_BYTES: usize = super::jobs::EXTENDED_PREVIEW_BYTES as usize;
const MAX_PREVIEW_SIDE: u32 = 2048;
const MAX_SOURCE_SIDE: u32 = 16_384;
const MAX_SOURCE_PIXELS: u64 = 24 * 1024 * 1024;
const MAX_DECODED_BYTES: u64 = 96 * 1024 * 1024;

/// A known image with invalid or oversized contents remains available as raw
/// Hex. Inspect dimensions and output size before decoding, then keep a bounded
/// thumbnail so ordinary camera images fit the preview without a large texture.
pub(super) fn decode(bytes: &[u8], name: Option<&str>) -> Option<Result<egui::ColorImage, String>> {
    let format = image::guess_format(bytes).ok().or_else(|| {
        // TGA has no reliable leading signature. Only use its filename hint.
        let format = ImageFormat::from_path(name?).ok()?;
        (format == ImageFormat::Tga).then_some(format)
    })?;
    format
        .reading_enabled()
        .then(|| decode_image(bytes, format))
}

fn decode_image(bytes: &[u8], format: ImageFormat) -> Result<egui::ColorImage, String> {
    if bytes.len() > MAX_INPUT_BYTES {
        return Err("Image preview exceeds the 64 MiB entry limit.".into());
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SOURCE_SIDE);
    limits.max_image_height = Some(MAX_SOURCE_SIDE);
    limits.max_alloc = Some(128 * 1024 * 1024);
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(image_error)?;
    let (width, height) = decoder.dimensions();
    if width == 0
        || height == 0
        || width > MAX_SOURCE_SIDE
        || height > MAX_SOURCE_SIDE
        || u64::from(width) * u64::from(height) > MAX_SOURCE_PIXELS
        || decoder.total_bytes() > MAX_DECODED_BYTES
    {
        return Err("Image exceeds the preview source dimensions or decoder memory budget.".into());
    }
    let orientation = decoder.orientation().map_err(image_error)?;
    let mut decoded = DynamicImage::from_decoder(decoder).map_err(image_error)?;
    decoded.apply_orientation(orientation);
    if decoded.width().max(decoded.height()) > MAX_PREVIEW_SIDE {
        decoded = decoded.thumbnail(MAX_PREVIEW_SIDE, MAX_PREVIEW_SIDE);
    }
    let rgba = decoded.into_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        size,
        rgba.as_raw(),
    ))
}

fn image_error(error: image::ImageError) -> String {
    match error {
        image::ImageError::Limits(_) => {
            "Image exceeds the preview dimensions or decoder memory budget.".into()
        }
        _ => "Image data could not be decoded. The verified bytes remain available in Hex.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encoded(width: u32, height: u32, format: ImageFormat) -> Vec<u8> {
        let image = image::RgbImage::from_pixel(width, height, image::Rgb([30, 120, 210]));
        let mut output = Cursor::new(Vec::new());
        let image = DynamicImage::ImageRgb8(image);
        let image = if format == ImageFormat::Ico {
            DynamicImage::ImageRgba8(image.into_rgba8())
        } else {
            image
        };
        image
            .write_to(&mut output, format)
            .expect("encode original test pixels");
        output.into_inner()
    }

    #[test]
    fn decodes_png_pixels_and_jpeg_dimensions() {
        let png = decode(&encoded(3, 2, ImageFormat::Png), None)
            .expect("PNG recognized")
            .expect("PNG decoded");
        assert_eq!(png.size, [3, 2]);
        assert_eq!(png.pixels, vec![egui::Color32::from_rgb(30, 120, 210); 6]);
        let jpeg = decode(&encoded(3, 2, ImageFormat::Jpeg), None)
            .expect("JPEG recognized")
            .expect("JPEG decoded");
        assert_eq!(jpeg.size, [3, 2]);
    }

    #[test]
    fn previews_a_full_size_jpeg_as_a_bounded_thumbnail() {
        let photo = encoded(4032, 3024, ImageFormat::Jpeg);
        let preview = decode(&photo, Some("photo.jpg")).unwrap().unwrap();
        assert_eq!(preview.size, [2048, 1536]);
    }

    #[test]
    fn decodes_additional_raster_formats() {
        for format in [
            ImageFormat::Bmp,
            ImageFormat::Gif,
            ImageFormat::Ico,
            ImageFormat::Tga,
            ImageFormat::Tiff,
            ImageFormat::WebP,
        ] {
            let name = format!("sample.{}", format.extensions_str()[0]);
            let preview = decode(&encoded(3, 2, format), Some(&name))
                .expect("format recognized")
                .unwrap_or_else(|error| panic!("{format:?}: {error}"));
            assert_eq!(preview.size, [3, 2], "{format:?}");
        }
    }

    #[test]
    fn refuses_oversized_dimensions_and_input_without_decoding_pixels() {
        let wide = encoded(MAX_SOURCE_SIDE + 1, 1, ImageFormat::Png);
        assert!(wide.len() < MAX_INPUT_BYTES);
        assert!(decode(&wide, None).expect("PNG recognized").is_err());
        let mut excess = encoded(1, 1, ImageFormat::Png);
        excess.resize(MAX_INPUT_BYTES + 1, 0);
        assert!(decode(&excess, None).expect("PNG recognized").is_err());
    }

    #[test]
    fn distinguishes_invalid_image_data_from_non_image_content() {
        assert!(decode(b"ordinary text\n", None).is_none());
        assert!(
            decode(b"\x89PNG\r\n\x1a\ninvalid", None)
                .expect("PNG signature")
                .is_err()
        );
    }
}
