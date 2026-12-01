use objc2::AnyThread;
use objc2::rc::autoreleasepool;
use objc2_app_kit::{
    NSBitmapFormat, NSBitmapImageRep, NSColorSpace, NSDeviceRGBColorSpace, NSGraphicsContext,
    NSImage, NSWorkspace,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use objc2_uniform_type_identifiers::UTType;

/// Finder's icon for a uniform type, rendered into owned premultiplied RGBA.
/// `None` requests the generic folder. No file or UI window is involved.
pub fn file_type_icon(extension: Option<&str>, pixels: u16) -> Option<Vec<u8>> {
    if !(8..=64).contains(&pixels) {
        return None;
    }
    autoreleasepool(|_| {
        let content_type = match extension {
            Some(extension) => UTType::typeWithFilenameExtension(&NSString::from_str(extension))?,
            None => UTType::typeWithIdentifier(&NSString::from_str("public.folder"))?,
        };
        if content_type.isDynamic() {
            return None;
        }
        let image = NSWorkspace::sharedWorkspace().iconForContentType(&content_type);
        render_icon(&image, pixels)
    })
}

/// System disclosure symbols as tintable premultiplied white masks.
pub fn disclosure_icons(pixels: u16) -> Option<[Vec<u8>; 2]> {
    if !(8..=64).contains(&pixels) {
        return None;
    }
    autoreleasepool(|_| {
        let mask = |name| {
            let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
                &NSString::from_str(name),
                None,
            )?;
            let mut bitmap = render_icon(&image, pixels)?;
            for [r, g, b, alpha] in bitmap.as_chunks_mut::<4>().0 {
                (*r, *g, *b) = (*alpha, *alpha, *alpha);
            }
            Some(bitmap)
        };
        Some([mask("chevron.forward")?, mask("chevron.down")?])
    })
}

fn render_icon(image: &NSImage, pixels: u16) -> Option<Vec<u8>> {
    let side = pixels as isize;
    let len = usize::from(pixels) * usize::from(pixels) * 4;
    // A null planes pointer asks AppKit to allocate a packed, owned bitmap.
    // The size and stride are bounded, and the zero flags select alpha-last.
    let bitmap = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bitmapFormat_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(), std::ptr::null_mut(), side, side, 8, 4, true, false,
            NSDeviceRGBColorSpace, NSBitmapFormat::empty(), side * 4, 32,
        )
    }?;
    // Draw into the same color space as the renderer's textures.
    let bitmap = bitmap.bitmapImageRepByRetaggingWithColorSpace(&NSColorSpace::sRGBColorSpace())?;
    let data = bitmap.bitmapData();
    if data.is_null() || bitmap.bytesPerRow() != side * 4 {
        return None;
    }
    // The bitmap owns these bytes through the draw and subsequent copy.
    unsafe { data.write_bytes(0, len) };
    let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&bitmap)?;
    let previous = NSGraphicsContext::currentContext();
    NSGraphicsContext::setCurrentContext(Some(&context));
    let size = image.size();
    let side = f64::from(pixels);
    let scale = side / size.width.max(size.height);
    let (width, height) = (size.width * scale, size.height * scale);
    image.drawInRect(NSRect::new(
        NSPoint::new((side - width) / 2.0, (side - height) / 2.0),
        NSSize::new(width, height),
    ));
    NSGraphicsContext::setCurrentContext(previous.as_deref());
    // AppKit no longer draws to the buffer. Copy it before releasing the bitmap.
    Some(unsafe { std::slice::from_raw_parts(data, len) }.to_vec())
}

#[cfg(test)]
mod tests {
    #[test]
    fn disclosure_uses_distinct_system_glyph_masks() {
        let [closed, open] = super::disclosure_icons(32).expect("AppKit disclosure symbols");
        assert_ne!(closed, open);
        for mask in [closed, open] {
            assert_eq!(mask.len(), 32 * 32 * 4);
            let pixels = mask.as_chunks::<4>().0;
            assert!(pixels.iter().any(|pixel| pixel[3] > 0));
            assert!(
                pixels
                    .iter()
                    .all(|[r, g, b, alpha]| r == alpha && g == alpha && b == alpha)
            );
        }
    }

    #[test]
    fn appkit_draws_file_types_and_folders_at_the_requested_scale() {
        for pixels in [16, 32] {
            let size = usize::from(pixels);
            for kind in [None, Some("txt"), Some("png")] {
                let rgba = super::file_type_icon(kind, pixels).expect("system file-type image");
                assert_eq!(rgba.len(), size * size * 4);
                assert!(rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0));
            }
        }
        assert!(super::file_type_icon(Some("arcforge-unknown-type-test"), 16).is_none());
        assert!(super::file_type_icon(None, 65).is_none());
    }
}
