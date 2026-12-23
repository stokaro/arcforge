//! Small image previews decoded on the archive worker, never on the UI thread.

use std::io::{BufReader, Cursor, Read, Seek};

use arcforge_core::archive::{ArchiveError, CancellationToken, EntryPreviewRange};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};

#[path = "preview_image_jpeg.rs"]
mod jpeg;
#[path = "preview_image_reduce.rs"]
mod reduce;

const MAX_INPUT_BYTES: usize = super::jobs::EXTENDED_PREVIEW_BYTES as usize;
const MAX_PREVIEW_SIDE: u32 = 2048;
/// The largest raster decoded whole. A larger JPEG, PNG or TIFF is reduced
/// while it is decoded.
const MAX_DECODED_BYTES: u64 = 96 * 1024 * 1024;

/// A known image with invalid contents, or one whose decoder needs too much
/// memory, remains available as raw Hex. Choose how to decode by the output
/// size, then keep a bounded thumbnail so that camera images fit the preview
/// without a large texture.
pub(super) fn decode(
    bytes: &[u8],
    name: Option<&str>,
    native: Option<super::PreviewImageDecoder>,
    cancel: &CancellationToken,
) -> Option<Result<egui::ColorImage, String>> {
    let format = image::guess_format(bytes).ok().or_else(|| {
        // TGA has no reliable leading signature. Only use its filename hint.
        let format = ImageFormat::from_path(name?).ok()?;
        (format == ImageFormat::Tga).then_some(format)
    })?;
    if cancel.is_cancelled() {
        return None;
    }
    if matches!(format, ImageFormat::Jpeg | ImageFormat::Png)
        && bytes.len() <= MAX_INPUT_BYTES
        && let Some(decode) = native
    {
        let image = decode(bytes, MAX_PREVIEW_SIDE, cancel);
        if cancel.is_cancelled() {
            return None;
        }
        if let Some(image) = image {
            return Some(Ok(image));
        }
    }
    supports_format(format).then(|| decode_image(bytes, format, cancel).map(color_image))
}

/// Raster decoders that can read a checked source a part at a time.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum RangedRaster {
    Jpeg,
    Png,
    Tiff,
}

impl RangedRaster {
    pub fn from_prefix(bytes: &[u8]) -> Option<Self> {
        match image::guess_format(bytes).ok() {
            Some(ImageFormat::Jpeg) => Some(Self::Jpeg),
            Some(ImageFormat::Png) => Some(Self::Png),
            Some(ImageFormat::Tiff) => Some(Self::Tiff),
            _ if bytes.starts_with(b"II+\0") || bytes.starts_with(b"MM\0+") => Some(Self::Tiff),
            _ => None,
        }
    }

    /// Keep a typed source failure even if the decoder reports invalid image data.
    pub fn decode(
        self,
        source: &EntryPreviewRange,
        cancel: &CancellationToken,
    ) -> Result<Result<egui::ColorImage, String>, ArchiveError> {
        let mut cursor = source.render_reader(cancel);
        let decoded = self.decode_reader(&mut cursor, cancel);
        cursor.finish()?;
        Ok(decoded)
    }

    fn decode_reader(
        self,
        source: impl Read + Seek,
        cancel: &CancellationToken,
    ) -> Result<egui::ColorImage, String> {
        let reader = BufReader::with_capacity(128 * 1024, source);
        match self {
            Self::Jpeg => jpeg::decode_buffered(reader, cancel),
            Self::Png => reduce::png(reader, MAX_PREVIEW_SIDE as u16, cancel),
            Self::Tiff => reduce::tiff(reader, MAX_PREVIEW_SIDE as u16, cancel),
        }
        .map(color_image)
    }
}

fn supports_format(format: ImageFormat) -> bool {
    // image 0.25.10 reports DDS as disabled in this query even when its
    // dds feature compiles the DXT decoder used by ImageReader.
    format == ImageFormat::Dds || format.reading_enabled()
}

/// Whether the name is that of an image this build decodes.
pub(super) fn has_image_name(name: &str) -> bool {
    ImageFormat::from_path(name).is_ok_and(supports_format)
}

/// The image within `side` pixels, or at its own size when it is smaller.
/// None when the bytes are not an image this build decodes.
pub(super) fn thumbnail(
    bytes: &[u8],
    name: &str,
    side: u32,
    cancel: &CancellationToken,
) -> Option<egui::ColorImage> {
    let format = image::guess_format(bytes)
        .ok()
        .or_else(|| {
            ImageFormat::from_path(name)
                .ok()
                .filter(|format| *format == ImageFormat::Tga)
        })
        .filter(|format| supports_format(*format))?;
    let mut decoded = decode_image(bytes, format, cancel).ok()?;
    if decoded.width().max(decoded.height()) > side {
        decoded = decoded.thumbnail(side, side);
    }
    Some(color_image(decoded))
}

fn decode_image(
    bytes: &[u8],
    format: ImageFormat,
    cancel: &CancellationToken,
) -> Result<DynamicImage, String> {
    if bytes.len() > MAX_INPUT_BYTES {
        return Err("Image preview exceeds the 64 MiB entry limit.".into());
    }
    if format == ImageFormat::Jpeg
        && let Some(result) = jpeg::decode_large(bytes, cancel)
    {
        return result;
    }
    if format == ImageFormat::Tiff {
        reduce::check_tiff(bytes)?;
    }
    let mut limits = Limits::default();
    limits.max_alloc = Some(128 * 1024 * 1024);
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(image_error)?;
    let (width, height) = decoder.dimensions();
    if width == 0 || height == 0 {
        return Err("The image has no pixels: its width or height is 0.".into());
    }
    let needed = decoder.total_bytes();
    if needed > MAX_DECODED_BYTES {
        drop(decoder);
        return match format {
            ImageFormat::Png => reduce::png(Cursor::new(bytes), MAX_PREVIEW_SIDE as u16, cancel),
            ImageFormat::Tiff => reduce::tiff(Cursor::new(bytes), MAX_PREVIEW_SIDE as u16, cancel),
            _ => Err(too_large(format, [width, height], needed)),
        };
    }
    let orientation = decoder.orientation().map_err(image_error)?;
    let mut decoded = DynamicImage::from_decoder(decoder).map_err(image_error)?;
    decoded.apply_orientation(orientation);
    Ok(decoded)
}

fn color_image(mut decoded: DynamicImage) -> egui::ColorImage {
    if decoded.width().max(decoded.height()) > MAX_PREVIEW_SIDE {
        decoded = decoded.thumbnail(MAX_PREVIEW_SIDE, MAX_PREVIEW_SIDE);
    }
    let rgba = decoded.into_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw())
}

/// The image's decoder can only decode it whole.
fn too_large(format: ImageFormat, [width, height]: [u32; 2], needed: u64) -> String {
    const MIB: u64 = 1024 * 1024;
    let name = match format {
        ImageFormat::WebP => "WebP".to_owned(),
        _ => format.extensions_str()[0].to_uppercase(),
    };
    format!(
        "This {name} image of {width} × {height} pixels needs {} MiB to decode, more than the preview's limit of {} MiB. Open it in your default image app or view the bytes in Hex.",
        needed.div_ceil(MIB),
        MAX_DECODED_BYTES / MIB
    )
}

fn image_error(error: image::ImageError) -> String {
    match error {
        image::ImageError::Limits(_) => {
            "This image needs more memory to decode than the preview allows. Open it in your default image app or view the bytes in Hex.".into()
        }
        _ => "Image data could not be decoded. The verified bytes remain available in Hex.".into(),
    }
}

#[cfg(test)]
#[path = "preview_image_research.rs"]
mod research;

#[cfg(test)]
mod tests {
    use image::{ImageEncoder as _, codecs::png::PngEncoder};

    use super::*;

    fn decode(bytes: &[u8], name: Option<&str>) -> Option<Result<egui::ColorImage, String>> {
        super::decode(bytes, name, None, &CancellationToken::new())
    }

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
    fn dxt1_dds_uses_the_built_in_preview_and_thumbnail_decoder() {
        // A 4 × 4 red swatch encoded as DXT1 without mipmaps by ImageMagick.
        let dds = [
            0x44, 0x44, 0x53, 0x20, 0x7c, 0x00, 0x00, 0x00, 0x07, 0x10, 0x08, 0x00, 0x04, 0x00,
            0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x49, 0x4d, 0x41, 0x47, 0x45, 0x4d, 0x41, 0x47, 0x49, 0x43,
            0x4b, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00,
            0x44, 0x58, 0x54, 0x31, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0xf8, 0x00, 0xf8, 0x00, 0x00, 0x00, 0x00,
        ];
        let pixels = vec![egui::Color32::RED; 16];
        let image = decode(&dds, Some("Swatch.dds"))
            .expect("DDS recognized by the preview")
            .expect("DXT1 decoded");
        assert_eq!(image.resolution(), [4, 4]);
        assert_eq!(image.pixels(), pixels);
        assert!(has_image_name("Swatch.dds"));
        let small = thumbnail(&dds, "Swatch.dds", 2, &CancellationToken::new())
            .expect("DDS thumbnail decoded");
        assert_eq!(small.resolution(), [2, 2]);
        assert_eq!(small.pixels(), vec![egui::Color32::RED; 4]);
    }

    #[test]
    fn canceling_the_platform_decode_skips_the_portable_fallback() {
        let png = encoded(3, 2, ImageFormat::Png);
        let cancel = CancellationToken::new();
        let image = super::decode(
            &png,
            None,
            Some(|_, _, cancel| {
                cancel.cancel();
                None
            }),
            &cancel,
        );
        assert!(cancel.is_cancelled());
        assert!(
            image.is_none(),
            "the canceled preview started another decode"
        );
    }

    #[test]
    fn decodes_png_pixels_and_jpeg_dimensions() {
        let png = decode(&encoded(3, 2, ImageFormat::Png), None)
            .expect("PNG recognized")
            .expect("PNG decoded");
        assert_eq!(png.resolution(), [3, 2]);
        assert_eq!(png.pixels(), vec![egui::Color32::from_rgb(30, 120, 210); 6]);
        let jpeg = decode(&encoded(3, 2, ImageFormat::Jpeg), None)
            .expect("JPEG recognized")
            .expect("JPEG decoded");
        assert_eq!(jpeg.resolution(), [3, 2]);
    }

    #[test]
    fn previews_a_full_size_jpeg_as_a_bounded_thumbnail() {
        let photo = encoded(4032, 3024, ImageFormat::Jpeg);
        let preview = decode(&photo, Some("photo.jpg")).unwrap().unwrap();
        assert_eq!(preview.resolution(), [2048, 1536]);
    }

    #[test]
    fn previews_a_small_jpeg_with_a_large_raster() {
        let photo = encoded(8000, 6000, ImageFormat::Jpeg);
        assert!(photo.len() < 4 * 1024 * 1024);

        let preview = decode(&photo, Some("large.jpg"))
            .expect("JPEG recognized")
            .expect("bounded thumbnail from a 48-megapixel JPEG");
        assert_eq!(preview.resolution(), [2048, 1536]);
    }

    #[test]
    fn previews_a_wide_jpeg_with_its_exif_orientation() {
        let photo = image::RgbImage::from_fn(20_000, 400, |_, y| {
            if y < 200 {
                image::Rgb([220, 30, 30])
            } else {
                image::Rgb([30, 30, 220])
            }
        });
        let mut encoded = Cursor::new(Vec::new());
        DynamicImage::ImageRgb8(photo)
            .write_to(&mut encoded, ImageFormat::Jpeg)
            .expect("encode panoramic JPEG");
        let mut encoded = encoded.into_inner();
        let exif = b"Exif\0\0II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
        let length = u16::try_from(exif.len() + 2).unwrap().to_be_bytes();
        let (high, low) = (length[0], length[1]);
        encoded.splice(
            2..2,
            [0xff, 0xe1, high, low]
                .into_iter()
                .chain(exif.iter().copied()),
        );

        let preview = decode(&encoded, Some("panorama.jpg"))
            .expect("JPEG recognized")
            .expect("reduced JPEG with EXIF orientation");
        let [width, height] = preview.resolution();
        assert_eq!(height, 2048);
        assert!(width.abs_diff(41) <= 1);
        let row = &preview.pixels()[(height / 2) * width..][..width];
        assert!(row[2].b() > 200 && row[2].r() < 60);
        assert!(row[width - 3].r() > 200 && row[width - 3].b() < 60);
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
            assert_eq!(preview.resolution(), [3, 2], "{format:?}");
        }
    }

    #[test]
    fn previews_png_and_tiff_images_too_large_to_decode_whole() {
        // Few pixels, of 8 bytes each, keep the test fast.
        let [width, height] = [13_000, 1_000];
        assert!(u64::from(width * height) * 8 > MAX_DECODED_BYTES);
        let [red, blue] = [[220 << 8, 0, 0, u16::MAX], [0, 0, 220 << 8, u16::MAX]];
        let image: image::ImageBuffer<image::Rgba<u16>, _> =
            image::ImageBuffer::from_fn(width, height, |_, y| {
                image::Rgba(if y < height / 2 { red } else { blue })
            });

        let mut png = Vec::new();
        let mut encoder = PngEncoder::new(&mut png);
        // Orientation 6: a camera held upright.
        let exif = b"II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
        encoder.set_exif_metadata(exif.to_vec()).unwrap();
        image.write_with_encoder(encoder).expect("encode PNG");
        let preview = decode(&png, Some("panorama.png"))
            .expect("PNG recognized")
            .expect("reduced PNG");
        assert_eq!(preview.resolution(), [157, 2048], "turned as its Exif says");
        let row = &preview.pixels()[1024 * 157..][..157];
        assert_eq!(row[2], egui::Color32::from_rgb(0, 0, 220));
        assert_eq!(row[154], egui::Color32::from_rgb(220, 0, 0));

        let mut tiff = Cursor::new(Vec::new());
        tiff::encoder::TiffEncoder::new(&mut tiff)
            .unwrap()
            .with_compression(tiff::encoder::Compression::Lzw)
            .write_image::<tiff::encoder::colortype::RGBA16>(width, height, &image)
            .unwrap();
        let preview = decode(tiff.get_ref(), Some("scan.tif"))
            .expect("TIFF recognized")
            .expect("reduced TIFF");
        assert_eq!(preview.resolution(), [2048, 157]);
        assert_eq!(preview.pixels()[0], egui::Color32::from_rgb(220, 0, 0));
        let last = preview.pixels().last();
        assert_eq!(last, Some(&egui::Color32::from_rgb(0, 0, 220)));
    }

    #[test]
    fn a_format_without_a_reduced_decoder_names_its_size_and_the_limit() {
        // A farbfeld header: 8 bytes a pixel.
        let mut bytes = b"farbfeld".to_vec();
        bytes.extend([0, 0, 0x20, 0, 0, 0, 0x10, 0]);
        bytes.extend([0; 64]);
        assert_eq!(
            decode(&bytes, Some("large.ff"))
                .expect("recognized")
                .unwrap_err(),
            "This FF image of 8192 × 4096 pixels needs 256 MiB to decode, more than the preview's limit of 96 MiB. Open it in your default image app or view the bytes in Hex."
        );
    }

    #[test]
    fn a_narrow_image_of_any_length_has_a_preview() {
        let wide = decode(&encoded(20_000, 1, ImageFormat::Png), None)
            .expect("PNG recognized")
            .expect("decoded");
        assert_eq!(wide.resolution(), [2048, 1]);
    }

    #[test]
    fn refuses_input_above_the_entry_limit() {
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
