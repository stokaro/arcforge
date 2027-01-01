//! Previews and small pictures of image files, decoded on the archive worker and never on the UI
//! thread. The decoders are in `uturis-picture`, which ArcForge shares with other programs. This
//! file has ArcForge's limits, its texts, and the choice of the system's decoder.

use std::io::{Cursor, Read, Seek};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use arcforge_core::archive::{ArchiveError, CancellationToken, EntryPreviewRange};
use uturis_base::{Error, LimitKind, Limits, NotShown, Stop};
use uturis_picture::{Format, Picture, PictureFile, Pixels, Request};

const MAX_INPUT_BYTES: usize = super::jobs::EXTENDED_PREVIEW_BYTES as usize;
const MAX_PREVIEW_SIDE: u32 = 2048;
const MIB: u64 = 1024 * 1024;
/// The largest raster decoded whole. A larger JPEG, PNG or TIFF is reduced
/// while it is decoded.
const MAX_DECODED_BYTES: u64 = 96 * MIB;
/// Only the first page or frame is shown, but the decoder follows the list of
/// all of them.
const MAX_FRAMES: u32 = 1_000_000;
/// The most time for one small picture. A file of a few hundred kilobytes can
/// have billions of pixels, and the other pictures wait for it.
const THUMBNAIL_TIME: Duration = Duration::from_secs(5);

/// A decoded image for the preview.
#[derive(Clone, Debug)]
pub(super) struct Decoded {
    pub image: Arc<egui::ColorImage>,
    /// What a person should know about it: a part of the image is missing.
    pub note: Option<String>,
}

/// A known image with invalid contents, or one whose decoder needs too much
/// memory, remains available as raw Hex. The image is made smaller while it is
/// decoded or after that, so that camera images fit the preview without a
/// large texture. None when the bytes are not an image this build decodes.
pub(super) fn decode(
    bytes: &[u8],
    name: Option<&str>,
    native: Option<super::PreviewImageDecoder>,
    cancel: &CancellationToken,
) -> Option<Result<Decoded, String>> {
    let hint = name.and_then(format_of_name);
    let format = Format::detect(bytes, hint)?;
    if cancel.is_cancelled() {
        return None;
    }
    let portable = || {
        let source = Cursor::new(bytes);
        read(source, format, MAX_PREVIEW_SIDE, &limits(format), cancel)
            .map(Decoded::from)
            .map_err(|failure| failure.message(format))
    };
    let mut decoded = None;
    if matches!(format, Format::Jpeg | Format::Png)
        && bytes.len() <= MAX_INPUT_BYTES
        && let Some(decode) = native
    {
        // The system says nothing about damage. If the portable decoder finds
        // nothing missing either, the system still draws the image, because it
        // knows the colors of more profiles.
        if !super::image_damage::seems_whole(format, bytes) {
            let result = portable();
            if cancel.is_cancelled() {
                return None;
            }
            if matches!(&result, Ok(decoded) if decoded.note.is_some()) {
                return Some(result);
            }
            decoded = Some(result);
        }
        let image = decode(bytes, MAX_PREVIEW_SIDE, cancel);
        if cancel.is_cancelled() {
            return None;
        }
        if let Some(image) = image {
            return Some(Ok(Decoded {
                image: Arc::new(image),
                note: None,
            }));
        }
    }
    decoded.or_else(|| format.is_supported().then(portable))
}

/// The image within `side` pixels, or at its own size when it is smaller.
/// None when the bytes are not an image this build decodes, when it takes too
/// long, or when much of it is missing: a small picture has no place to say so.
pub(super) fn thumbnail(
    bytes: &[u8],
    name: &str,
    side: u32,
    cancel: &CancellationToken,
) -> Option<egui::ColorImage> {
    let format = Format::detect(bytes, format_of_name(name))?;
    let stop = Stop::from_flag(cancel.shared_flag()).with_time_limit(THUMBNAIL_TIME);
    small_picture(bytes, format, side, &stop)
}

fn small_picture(bytes: &[u8], format: Format, side: u32, stop: &Stop) -> Option<egui::ColorImage> {
    let mut file = PictureFile::from_bytes(bytes, Some(format), &limits(format), stop).ok()?;
    let request = Request::within(side).with_gaps();
    let picture = file.decode(&request, stop).ok()?;
    let missing = picture.not_shown.iter().map(|it| match *it {
        NotShown::Rows {
            missing, at_least, ..
        } => missing.unwrap_or(at_least),
        _ => 0,
    });
    let missing = missing.max().unwrap_or(0);
    if missing > 0 && missing > file.info(0, stop).ok()?.height / 10 {
        return None;
    }
    Some(color_image(&picture))
}

/// Read the first frame's original dimensions on the worker. The preview
/// raster may have been reduced or rotated by the system decoder.
#[cfg(target_os = "macos")]
pub(super) fn recorded_dimensions(
    bytes: &[u8],
    name: Option<&str>,
    cancel: &CancellationToken,
) -> Option<[u32; 2]> {
    let format = Format::detect(bytes, name.and_then(format_of_name))?;
    let stop = Stop::from_flag(cancel.shared_flag());
    let mut file = PictureFile::from_bytes(bytes, Some(format), &limits(format), &stop).ok()?;
    let info = file.info(0, &stop).ok()?;
    Some([info.width, info.height])
}

/// Whether the name is that of an image this build decodes.
pub(super) fn has_image_name(name: &str) -> bool {
    format_of_name(name).is_some_and(Format::is_supported)
}

fn format_of_name(name: &str) -> Option<Format> {
    Format::from_extension(Path::new(name).extension()?)
}

/// The format of an image that can be decoded from a checked source a part at a time, by the first
/// bytes of the source.
pub(super) fn format_read_in_parts(bytes: &[u8]) -> Option<Format> {
    Format::detect(bytes, None).filter(|format| format.is_read_in_parts())
}

/// Decodes an image of [`format_read_in_parts`]. A typed failure of the source is kept, even if the
/// decoder reports invalid image data.
pub(super) fn decode_range(
    source: &EntryPreviewRange,
    format: Format,
    cancel: &CancellationToken,
) -> Result<Result<Decoded, String>, ArchiveError> {
    let mut limits = limits(format);
    // Only parts of the file are in memory.
    limits.input_bytes = u64::MAX;
    let mut cursor = source.render_reader(cancel);
    let decoded = read(&mut cursor, format, MAX_PREVIEW_SIDE, &limits, cancel);
    cursor.finish()?;
    Ok(decoded
        .map(Decoded::from)
        .map_err(|failure| failure.message(format)))
}

fn limits(format: Format) -> Limits {
    let mut limits = Limits::default();
    limits.input_bytes = MAX_INPUT_BYTES as u64;
    limits.decoder_bytes = MAX_DECODED_BYTES;
    limits.frames = MAX_FRAMES;
    if format != Format::Jpeg {
        // The bytes are the limit, so a gray scan can have more pixels than a
        // color image. A JPEG keeps the limit of 24 megapixels, because its
        // decoder also needs memory for its own work.
        limits.pixels = u64::MAX;
    }
    limits
}

/// Why there is no image, and its size if the file names one.
struct Failure {
    error: Error,
    size: Option<[u32; 2]>,
}

fn read(
    source: impl Read + Seek,
    format: Format,
    side: u32,
    limits: &Limits,
    cancel: &CancellationToken,
) -> Result<Picture, Failure> {
    let stop = Stop::from_flag(cancel.shared_flag());
    let mut file = PictureFile::open(source, Some(format), limits, &stop)
        .map_err(|error| Failure { error, size: None })?;
    // A damaged image shows what is left of it.
    let request = Request::within(side).with_gaps();
    file.decode(&request, &stop).map_err(|error| {
        let info = file.info(0, &stop).ok();
        Failure {
            error,
            size: info.map(|info| [info.width, info.height]),
        }
    })
}

impl Failure {
    fn message(&self, format: Format) -> String {
        const ELSEWHERE: &str = "Open it in your default image app or view the bytes in Hex.";
        let name = name_of(format);
        match (&self.error, self.size) {
            (Error::Stopped | Error::OutOfTime, _) => "Image preview canceled.".into(),
            (
                Error::Limit {
                    kind: LimitKind::InputBytes,
                    ..
                },
                _,
            ) => format!(
                "Image preview exceeds the {} MiB entry limit.",
                MAX_INPUT_BYTES as u64 / MIB
            ),
            (
                Error::Limit {
                    kind: LimitKind::Frames,
                    ..
                },
                _,
            ) => format!("This {name} file has too many pages or frames for the preview. {ELSEWHERE}"),
            // The decoder can only decode it whole.
            (
                Error::Limit {
                    kind: LimitKind::DecoderBytes,
                    needed: Some(needed),
                    ..
                },
                Some([width, height]),
            ) if !format.is_read_in_parts() => format!(
                "This {name} image of {width} × {height} pixels needs {} MiB to decode, more than the preview's limit of {} MiB. {ELSEWHERE}",
                needed.div_ceil(MIB),
                MAX_DECODED_BYTES / MIB
            ),
            (Error::Limit { .. }, _) if format == Format::Jpeg => {
                format!("This JPEG needs more decoder memory than the preview allows. {ELSEWHERE}")
            }
            (Error::Limit { .. }, _) => {
                format!(
                    "This image needs more memory to decode than the preview allows. {ELSEWHERE}"
                )
            }
            (Error::NotSupported { .. }, _) => {
                format!("The preview cannot show this kind of {name} image. {ELSEWHERE}")
            }
            (_, Some([0, _] | [_, 0])) => {
                "The image has no pixels: its width or height is 0.".into()
            }
            (Error::EndMissing, _) => {
                "The file ends too early, and nothing of the image can be shown. Its bytes remain available in Hex.".into()
            }
            _ if format.is_read_in_parts() => format!(
                "{name} data could not be decoded. The original bytes remain available in Hex."
            ),
            _ => "Image data could not be decoded. The verified bytes remain available in Hex."
                .into(),
        }
    }
}

fn name_of(format: Format) -> &'static str {
    match format {
        Format::Bmp => "BMP",
        Format::Dds => "DDS",
        Format::Exr => "EXR",
        Format::Farbfeld => "FF",
        Format::Gif => "GIF",
        Format::Hdr => "HDR",
        Format::Ico => "ICO",
        Format::Jpeg => "JPEG",
        Format::Png => "PNG",
        Format::Pnm => "PNM",
        Format::Qoi => "QOI",
        Format::Tga => "TGA",
        Format::Tiff => "TIFF",
        Format::WebP => "WebP",
        // Nothing asks for the name of a format that is not supported.
        _ => "",
    }
}

impl From<Picture> for Decoded {
    fn from(picture: Picture) -> Self {
        Self {
            image: Arc::new(color_image(&picture)),
            note: super::not_shown::note(&picture.not_shown),
        }
    }
}

pub(super) fn color_image(picture: &Picture) -> egui::ColorImage {
    let size = [picture.width as usize, picture.height as usize];
    match &picture.pixels {
        Pixels::Gray(pixels) => egui::ColorImage::from_gray(size, pixels),
        Pixels::Rgb(pixels) => egui::ColorImage::from_rgb(size, pixels),
        Pixels::Rgba(pixels) => egui::ColorImage::from_rgba_unmultiplied(size, pixels),
    }
}

#[cfg(test)]
mod tests {
    use image::{DynamicImage, ImageEncoder as _, ImageFormat, codecs::png::PngEncoder};

    use super::*;

    fn decode(bytes: &[u8], name: Option<&str>) -> Option<Result<egui::ColorImage, String>> {
        let decoded = super::decode(bytes, name, None, &CancellationToken::new())?;
        Some(decoded.map(|decoded| {
            assert_eq!(decoded.note, None);
            Arc::unwrap_or_clone(decoded.image)
        }))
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

    /// Image I/O draws a cut file and calls it complete, as this decoder does.
    fn silent_system(_: &[u8], _: u32, _: &CancellationToken) -> Option<egui::ColorImage> {
        Some(egui::ColorImage::filled([5, 5], egui::Color32::BLUE))
    }

    #[test]
    fn a_damaged_image_has_a_note_where_the_system_decodes_too() {
        let decode = |bytes: &[u8]| {
            super::decode(bytes, None, Some(silent_system), &CancellationToken::new())
                .expect("recognized")
                .expect("decoded")
        };
        let is_by_system = |decoded: &Decoded| decoded.image.resolution() == [5, 5];
        for format in [ImageFormat::Jpeg, ImageFormat::Png] {
            let good = encoded(640, 480, format);
            let shown = decode(&good);
            assert!(is_by_system(&shown), "{format:?}");
            assert_eq!(shown.note, None, "{format:?}");

            let cut = decode(&good[..good.len() / 2]);
            assert_eq!(cut.image.resolution(), [640, 480], "{format:?}");
            let note = cut.note.expect("a note");
            assert!(note.starts_with("The file ends too early: "), "{note}");

            // Only the mark at the end is missing, and all pixels are there.
            let mark = if format == ImageFormat::Png { 12 } else { 2 };
            let shown = decode(&good[..good.len() - mark]);
            assert!(is_by_system(&shown), "{format:?}");
            assert_eq!(shown.note, None, "{format:?}");
        }

        let mut changed = encoded(640, 480, ImageFormat::Png);
        let place = changed.len() / 2;
        changed[place] ^= 0x10;
        let changed = decode(&changed);
        assert_eq!(changed.image.resolution(), [640, 480]);
        assert!(
            changed
                .note
                .expect("a note")
                .starts_with("The image is damaged: ")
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

    /// Some cameras and programs write a few bytes too many in front of a
    /// marker, and every other program shows these files.
    #[test]
    fn a_jpeg_with_extra_bytes_in_front_of_a_marker_is_shown() {
        let photo = encoded(64, 48, ImageFormat::Jpeg);
        let table = photo
            .windows(2)
            .position(|marker| marker == [0xff, 0xdb])
            .expect("a quantization table");
        for extra in [&[0_u8][..], &[0, 0, 0, 0], &[0xff, 0]] {
            let mut photo = photo.clone();
            photo.splice(table..table, extra.iter().copied());
            let preview = decode(&photo, Some("photo.jpg")).unwrap().unwrap();
            assert_eq!(preview.resolution(), [64, 48], "{extra:?}");
            let small = thumbnail(&photo, "photo.jpg", 48, &CancellationToken::new());
            assert_eq!(small.unwrap().resolution(), [48, 36], "{extra:?}");
        }
    }

    #[test]
    fn a_jpeg_with_a_wrong_byte_near_its_start_is_shown_with_a_note() {
        let good = encoded(64, 48, ImageFormat::Jpeg);
        let pixels = decode(&good, None).unwrap().unwrap();
        // The first segment gets a marker that nobody uses.
        let mut photo = good;
        photo[3] = 0xa0;
        let decoded = super::decode(&photo, None, None, &CancellationToken::new());
        let decoded = decoded.expect("recognized").expect("shown");
        assert_eq!(decoded.image.pixels(), pixels.pixels());
        assert_eq!(
            decoded.note.as_deref(),
            Some("The image is damaged: a part of it can be missing or wrong.")
        );
        let small = thumbnail(&photo, "photo.jpg", 48, &CancellationToken::new());
        assert_eq!(small.unwrap().resolution(), [48, 36]);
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
        // Few pixels, of 8 bytes each, keep the test fast. 220 of 256 steps are
        // 219 of 255.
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
        assert_eq!(preview.resolution(), [158, 2048], "turned as its Exif says");
        let row = &preview.pixels()[1024 * 158..][..158];
        assert_eq!(row[2], egui::Color32::from_rgb(0, 0, 219));
        assert_eq!(row[155], egui::Color32::from_rgb(219, 0, 0));

        let mut tiff = Cursor::new(Vec::new());
        tiff::encoder::TiffEncoder::new(&mut tiff)
            .unwrap()
            .with_compression(tiff::encoder::Compression::Lzw)
            .write_image::<tiff::encoder::colortype::RGBA16>(width, height, &image)
            .unwrap();
        let preview = decode(tiff.get_ref(), Some("scan.tif"))
            .expect("TIFF recognized")
            .expect("reduced TIFF");
        assert_eq!(preview.resolution(), [2048, 158]);
        assert_eq!(preview.pixels()[0], egui::Color32::from_rgb(219, 0, 0));
        let last = preview.pixels().last();
        assert_eq!(last, Some(&egui::Color32::from_rgb(0, 0, 219)));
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
    fn a_cut_image_shows_what_is_left_and_says_how_much_is_missing() {
        let pixels = image::RgbImage::from_fn(64, 64, |x, y| {
            // Noise, so that half of the file is about half of the rows.
            image::Rgb([(x * 37 + y * 101) as u8, (x * y) as u8, (x ^ (y * 7)) as u8])
        });
        let mut png = Cursor::new(Vec::new());
        pixels.write_to(&mut png, ImageFormat::Png).unwrap();
        let png = &png.get_ref()[..png.get_ref().len() / 2];
        let decoded = super::decode(png, None, None, &CancellationToken::new())
            .expect("recognized")
            .expect("shows what is left");
        assert_eq!(decoded.image.resolution(), [64, 64]);
        let [red, green, blue] = pixels.get_pixel(5, 1).0;
        assert_eq!(
            decoded.image.pixels()[64 + 5],
            egui::Color32::from_rgb(red, green, blue)
        );
        let note = decoded.note.expect("a note");
        let rows = note
            .strip_prefix("The file ends too early: ")
            .and_then(|note| note.strip_suffix(" rows are missing."))
            .unwrap_or_else(|| panic!("{note}"));
        assert!((20..=44).contains(&rows.parse().unwrap()), "{note}");
    }

    #[test]
    fn a_small_picture_is_shown_only_if_little_of_it_is_missing() {
        let pixels = image::RgbImage::from_fn(64, 200, |x, y| {
            image::Rgb([(x * 37 + y * 101) as u8, (x * y) as u8, (x ^ (y * 7)) as u8])
        });
        for format in [ImageFormat::Png, ImageFormat::Jpeg] {
            let mut bytes = Cursor::new(Vec::new());
            pixels.write_to(&mut bytes, format).unwrap();
            let bytes = bytes.into_inner();
            let small = |percent: usize| {
                let cut = &bytes[..bytes.len() * percent / 100];
                let decoded = super::decode(cut, None, None, &CancellationToken::new());
                let decoded = decoded.expect("recognized").expect("shows what is left");
                let small = thumbnail(cut, "a", 20, &CancellationToken::new());
                (decoded.note, small.map(|small| small.resolution()))
            };
            assert_eq!(small(100), (None, Some([6, 20])), "{format:?}");
            let (note, few) = small(96);
            assert!(note.is_some(), "{format:?}");
            assert_eq!(few, Some([6, 20]), "{format:?}, {note:?}");
            let (note, many) = small(70);
            assert!(note.is_some(), "{format:?}");
            assert_eq!(many, None, "{format:?}, {note:?}");
        }
    }

    #[test]
    fn a_small_picture_that_takes_too_long_is_left_out() {
        let png = encoded(300, 200, ImageFormat::Png);
        let late = Stop::new().with_time_limit(Duration::ZERO);
        assert!(small_picture(&png, Format::Png, 48, &late).is_none());
        let small = small_picture(&png, Format::Png, 48, &Stop::new());
        assert_eq!(small.unwrap().resolution(), [48, 32]);
    }

    #[test]
    fn the_first_of_very_many_pages_is_shown() {
        const PAGES: usize = 10_001;
        // The same frame many times between the head and the last byte.
        let one = encoded(4, 4, ImageFormat::Gif);
        let colors = 3 << ((one[10] & 7) + 1);
        assert_ne!(one[10] & 0x80, 0, "the head has a table of colors");
        let (head, frame) = one[..one.len() - 1].split_at(13 + colors);
        let gif = [head, &frame.repeat(PAGES), b"\x3b"].concat();

        let mut tiff = Cursor::new(Vec::new());
        let mut encoder = tiff::encoder::TiffEncoder::new(&mut tiff).unwrap();
        for page in 0..PAGES {
            let gray = [if page == 0 { 7 } else { 200 }; 16];
            encoder
                .write_image::<tiff::encoder::colortype::Gray8>(4, 4, &gray)
                .unwrap();
        }

        for (bytes, color) in [
            (gif.as_slice(), egui::Color32::from_rgb(30, 120, 210)),
            (tiff.get_ref(), egui::Color32::from_gray(7)),
        ] {
            let shown = decode(bytes, None).expect("recognized").expect("decoded");
            assert_eq!(shown.pixels(), vec![color; 16]);
        }
    }

    #[test]
    fn an_error_says_what_is_wrong() {
        let message = |error, format| Failure { error, size: None }.message(format);
        let frames = Error::Limit {
            kind: LimitKind::Frames,
            most: MAX_FRAMES.into(),
            needed: None,
        };
        assert_eq!(
            message(frames, Format::Gif),
            "This GIF file has too many pages or frames for the preview. Open it in your default image app or view the bytes in Hex."
        );
        // Only the start of a file is there, without a row of the image.
        for format in [ImageFormat::Png, ImageFormat::Bmp] {
            let bytes = encoded(64, 64, format);
            assert_eq!(
                decode(&bytes[..20], None).expect("recognized").unwrap_err(),
                "The file ends too early, and nothing of the image can be shown. Its bytes remain available in Hex.",
                "{format:?}"
            );
        }
    }

    #[test]
    fn colors_that_nobody_sees_do_not_shine_through_in_a_small_image() {
        // Every second pixel is green and fully transparent.
        let pixels = image::RgbaImage::from_fn(4096, 2, |x, _| {
            image::Rgba(if x % 2 == 0 {
                [200, 0, 0, 255]
            } else {
                [0, 255, 0, 0]
            })
        });
        let mut png = Cursor::new(Vec::new());
        pixels.write_to(&mut png, ImageFormat::Png).unwrap();
        let image = decode(png.get_ref(), None).unwrap().unwrap();
        assert_eq!(image.resolution(), [2048, 1]);
        let half = egui::Color32::from_rgba_unmultiplied(200, 0, 0, 128);
        assert!(
            image.pixels().iter().all(|pixel| *pixel == half),
            "{:?}",
            image.pixels()[0]
        );
    }

    #[test]
    fn a_canceled_preview_and_an_empty_image_say_so() {
        let cancel = CancellationToken::new();
        cancel.cancel();
        let png = encoded(3, 2, ImageFormat::Png);
        assert!(super::decode(&png, None, None, &cancel).is_none());
        assert!(thumbnail(&png, "a.png", 48, &cancel).is_none());
        let limits = limits(Format::Png);
        let Err(failure) = read(Cursor::new(&png), Format::Png, 48, &limits, &cancel) else {
            panic!("decoded after the cancellation");
        };
        let message = failure.message(Format::Png);
        assert_eq!(message, "Image preview canceled.");

        let mut empty = b"farbfeld".to_vec();
        empty.extend([0; 8]);
        assert_eq!(
            decode(&empty, None).expect("recognized").unwrap_err(),
            "The image has no pixels: its width or height is 0."
        );
    }

    /// ArcForge Unpacker has no Zstandard code.
    #[test]
    fn a_tiff_with_zstandard_is_shown_where_the_edition_has_the_decoder() {
        // A frame with one block that is not compressed: 2 × 2 gray pixels.
        let frame = [
            0x28, 0xb5, 0x2f, 0xfd, 0x20, 4, 0x21, 0, 0, 10, 60, 120, 240,
        ];
        let tags: [(u16, u32); 9] = [
            (256, 2),                  // ImageWidth
            (257, 2),                  // ImageLength
            (258, 8),                  // BitsPerSample
            (259, 50_000),             // Compression
            (262, 1),                  // PhotometricInterpretation
            (273, 122),                // StripOffsets
            (277, 1),                  // SamplesPerPixel
            (278, 2),                  // RowsPerStrip
            (279, frame.len() as u32), // StripByteCounts
        ];
        let mut bytes = b"II*\0\x08\0\0\0\x09\0".to_vec();
        for (tag, value) in tags {
            bytes.extend(tag.to_le_bytes());
            bytes.extend([4, 0, 1, 0, 0, 0]);
            bytes.extend(value.to_le_bytes());
        }
        bytes.extend([0; 4]);
        assert_eq!(bytes.len(), 122);
        bytes.extend(frame);

        let decoded = decode(&bytes, None).expect("recognized");
        if cfg!(arcforge_variant = "unpacker-free") {
            assert_eq!(
                decoded.unwrap_err(),
                "The preview cannot show this kind of TIFF image. Open it in your default image app or view the bytes in Hex."
            );
        } else {
            let gray = [10, 60, 120, 240].map(egui::Color32::from_gray);
            assert_eq!(decoded.unwrap().pixels(), gray);
        }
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
