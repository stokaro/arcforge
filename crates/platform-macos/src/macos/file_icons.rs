use objc2::AnyThread;
use objc2::rc::autoreleasepool;
use objc2_app_kit::{
    NSBitmapFormat, NSBitmapImageRep, NSDeviceRGBColorSpace, NSGraphicsContext, NSWorkspace,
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
        let data = bitmap.bitmapData();
        if data.is_null() || bitmap.bytesPerRow() != side * 4 {
            return None;
        }
        // `bitmap` owns these bytes through the draw and subsequent copy. Initialize
        // every byte so transparent pixels and the alpha channel start at zero.
        unsafe { data.write_bytes(0, len) };
        let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&bitmap)?;
        let previous = NSGraphicsContext::currentContext();
        NSGraphicsContext::setCurrentContext(Some(&context));
        image.drawInRect(NSRect::new(
            NSPoint::ZERO,
            NSSize::new(f64::from(pixels), f64::from(pixels)),
        ));
        NSGraphicsContext::setCurrentContext(previous.as_deref());
        // AppKit no longer draws to the buffer. Copy it before releasing the bitmap.
        Some(unsafe { std::slice::from_raw_parts(data, len) }.to_vec())
    })
}

#[cfg(test)]
mod tests {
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
