//! Synchronous Image I/O for the archive worker. It accepts a byte slice and
//! returns only owned, size-checked pixels.

use objc2_core_foundation::{
    CFArray, CFBoolean, CFData, CFDictionary, CFNumber, CFRetained, CFString, CFType, CGRect,
    CGSize,
};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo,
    CGImageByteOrderInfo, kCGColorSpaceSRGB,
};
use objc2_image_io::{
    CGImageSource, CGImageSourceStatus, kCGImagePropertyPixelHeight, kCGImagePropertyPixelWidth,
    kCGImageSourceCreateThumbnailFromImageAlways, kCGImageSourceCreateThumbnailWithTransform,
    kCGImageSourceShouldCache, kCGImageSourceThumbnailMaxPixelSize,
};

// Bound the compressed copy made for CFData. Larger entries still use the
// portable renderer and its separate allocation limits.
const MAX_SOURCE_BYTES: usize = 16 * 1024 * 1024;
// A wide-color source can take eight bytes per pixel. Limit the source before
// calling a decoder that may allocate its full raster internally.
const MAX_SOURCE_PIXELS: usize = 12 * 1024 * 1024;
const MAX_THUMBNAIL_SIDE: u32 = 2048;

/// Decode a single JPEG or PNG into premultiplied RGBA in sRGB. Call on the
/// preview worker with the payload it has already read and checked. `None`
/// leaves decoding to the portable renderer.
pub fn decode_preview_thumbnail(
    bytes: &[u8],
    max_side: u32,
    cancelled: impl Fn() -> bool,
) -> Option<([usize; 2], Vec<u8>)> {
    if bytes.len() > MAX_SOURCE_BYTES
        || !(1..=MAX_THUMBNAIL_SIDE).contains(&max_side)
        || cancelled()
    {
        return None;
    }
    let type_name = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "public.png"
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        "public.jpeg"
    } else {
        return None;
    };
    let expected_type = CFString::from_str(type_name);
    // SAFETY: Image I/O returns a CFArray of CFString type identifiers.
    let available = unsafe {
        CFRetained::cast_unchecked::<CFArray<CFString>>(CGImageSource::type_identifiers())
    };
    if !available.iter().any(|kind| *kind == *expected_type) {
        return None;
    }

    let data = CFData::from_bytes(bytes);
    // SAFETY: These are public Image I/O keys. The options dictionary sets
    // ShouldCache to a CFBoolean, and the CFData owns the input buffer.
    let source = unsafe {
        let options =
            CFDictionary::from_slices(&[kCGImageSourceShouldCache], &[CFBoolean::new(false)]);
        let source = CGImageSource::with_data(&data, Some(options.as_opaque()))?;
        if source.r#type()? != expected_type
            || source.count() != 1
            || source.status_at_index(0) != CGImageSourceStatus::StatusComplete
        {
            return None;
        }
        source
    };
    // SAFETY: Index 0 is present. Image I/O returns a CFString-keyed dictionary
    // of Core Foundation objects. Check each pixel dimension's type on access.
    let properties = unsafe {
        CFRetained::cast_unchecked::<CFDictionary<CFString, CFType>>(
            source.properties_at_index(0, None)?,
        )
    };
    let dimension = |key| {
        let number = properties.get(key)?.downcast::<CFNumber>().ok()?;
        usize::try_from(number.as_i64()?).ok()
    };
    // SAFETY: The keys are immutable framework-owned CFStrings.
    let (width, height) = unsafe {
        (
            dimension(kCGImagePropertyPixelWidth)?,
            dimension(kCGImagePropertyPixelHeight)?,
        )
    };
    if !(1..=MAX_SOURCE_PIXELS).contains(&width.checked_mul(height)?) || cancelled() {
        return None;
    }
    let side = CFNumber::new_i64(i64::from(max_side));
    let enabled = CFBoolean::new(true);
    // SAFETY: Index 0 is complete. These options have the types specified
    // by Image I/O. Prefer pixels derived from the image to its embedded thumbnail.
    let image = unsafe {
        let options = CFDictionary::<CFString, CFType>::from_slices(
            &[
                kCGImageSourceThumbnailMaxPixelSize,
                kCGImageSourceCreateThumbnailFromImageAlways,
                kCGImageSourceCreateThumbnailWithTransform,
            ],
            &[&*side, enabled, enabled],
        );
        source.thumbnail_at_index(0, Some(options.as_opaque()))?
    };
    if cancelled() {
        return None;
    }
    rgba(&image, max_side as usize).filter(|_| !cancelled())
}

fn rgba(image: &CGImage, max_side: usize) -> Option<([usize; 2], Vec<u8>)> {
    let width = CGImage::width(Some(image));
    let height = CGImage::height(Some(image));
    if width == 0 || height == 0 || width.max(height) > max_side {
        return None;
    }
    let stride = width.checked_mul(4)?;
    let mut pixels = vec![0; stride.checked_mul(height)?];
    // SAFETY: The color-space name is an immutable framework-owned string.
    let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))?;
    let format = CGImageByteOrderInfo::Order32Big.0 | CGImageAlphaInfo::PremultipliedLast.0;
    // SAFETY: The Vec is initialized, spans the bitmap dimensions and stride,
    // and is not accessed again until the context borrowing it has been dropped.
    let context = unsafe {
        CGBitmapContextCreate(
            pixels.as_mut_ptr().cast(),
            width,
            height,
            8,
            stride,
            Some(&space),
            format,
        )?
    };
    CGContext::draw_image(
        Some(&context),
        CGRect::new(Default::default(), CGSize::new(width as f64, height as f64)),
        Some(image),
    );
    drop(context);
    Some(([width, height], pixels))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Two rows in sRGB with opaque, translucent and transparent pixels.
    const PNG: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x02, 0x08, 0x06, 0x00, 0x00, 0x00, 0x72,
        0xb6, 0x0d, 0x24, 0x00, 0x00, 0x00, 0x01, 0x73, 0x52, 0x47, 0x42, 0x00, 0xae, 0xce, 0x1c,
        0xe9, 0x00, 0x00, 0x00, 0x15, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0,
        0xf0, 0x1f, 0x08, 0x1b, 0x18, 0x80, 0x34, 0x08, 0x30, 0x00, 0x00, 0x43, 0xd3, 0x08, 0x79,
        0xc9, 0x15, 0x1c, 0x0f, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60,
        0x82,
    ];

    #[test]
    fn image_io_keeps_the_rows_and_premultiplied_alpha() {
        let (size, rgba) = decode_preview_thumbnail(PNG, 16, || false).expect("Image I/O PNG");
        assert_eq!(size, [2, 2]);
        assert_eq!(
            rgba,
            [255, 0, 0, 255, 0, 128, 0, 128, 0, 0, 255, 255, 0, 0, 0, 0]
        );
    }

    #[test]
    fn image_io_rotates_and_reduces_the_first_jpeg_image() {
        // 32×16 synthetic red and blue stripes, EXIF orientation 6.
        let hex: String = include_str!("../../../../tests/fixtures/imageio-exif-orientation.hex")
            .split_whitespace()
            .collect();
        let jpeg: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
            .collect();
        let (size, pixels) = decode_preview_thumbnail(&jpeg, 64, || false).expect("oriented JPEG");
        assert_eq!(size, [16, 32]);
        let row = &pixels[16 * 16 * 4..17 * 16 * 4];
        assert!(row[2 * 4 + 2] > 170, "blue stripe faces left");
        assert!(row[14 * 4] > 170, "red stripe faces right");
        let (size, _) = decode_preview_thumbnail(&jpeg, 8, || false).expect("reduced JPEG");
        assert_eq!(size, [4, 8]);
    }

    #[test]
    fn unsupported_truncated_or_canceled_input_leaves_the_native_path() {
        assert!(decode_preview_thumbnail(PNG, 256, || true).is_none());
        assert!(decode_preview_thumbnail(b"%PDF-1.6", 256, || false).is_none());
        assert!(decode_preview_thumbnail(&PNG[..24], 256, || false).is_none());
    }
}
