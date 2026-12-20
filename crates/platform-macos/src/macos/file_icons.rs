use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use block2::RcBlock;
use objc2::AnyThread;
use objc2::msg_send;
use objc2::rc::{Allocated, Retained, autoreleasepool};
use objc2::runtime::{AnyClass, AnyObject};
use objc2_app_kit::{
    NSBitmapFormat, NSBitmapImageRep, NSColorSpace, NSDeviceRGBColorSpace, NSGraphicsContext,
    NSImage, NSWorkspace,
};
use objc2_foundation::{NSError, NSPoint, NSRect, NSSize, NSString, NSURL};
use objc2_uniform_type_identifiers::UTType;

const DATA_TYPE: &str = "public.data";
const FOLDER_TYPE: &str = "public.folder";

#[link(name = "QuickLookThumbnailing", kind = "framework")]
unsafe extern "C" {}

/// The system icon for a virtual entry’s type. No file is opened.
pub fn file_type_icon(extension: Option<&str>, pixels: u16) -> Option<Vec<u8>> {
    if !(8..=512).contains(&pixels) {
        return None;
    }
    autoreleasepool(|_| {
        let content_type = match extension {
            Some(extension) => UTType::typeWithFilenameExtension(&NSString::from_str(extension))
                .filter(|content_type| !content_type.isDynamic())
                .or_else(|| UTType::typeWithIdentifier(&NSString::from_str(DATA_TYPE)))?,
            None => UTType::typeWithIdentifier(&NSString::from_str(FOLDER_TYPE))?,
        };
        let image = NSWorkspace::sharedWorkspace().iconForContentType(&content_type);
        render_icon(&image, pixels)
    })
}

/// The system's icon for a real item, including folder and per-item artwork.
/// NSWorkspace documents this lookup as safe on the icon worker thread.
pub fn file_path_icon(path: &Path, pixels: u16) -> Option<Vec<u8>> {
    if !(8..=64).contains(&pixels) || !path.is_absolute() {
        return None;
    }
    let path = path.to_str()?;
    autoreleasepool(|_| {
        let image = NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(path));
        render_icon(&image, pixels)
    })
}

pub fn generic_file_icon(pixels: u16) -> Option<Vec<u8>> {
    if !(8..=512).contains(&pixels) {
        return None;
    }
    autoreleasepool(|_| {
        let content_type = UTType::typeWithIdentifier(&NSString::from_str(DATA_TYPE))?;
        let image = NSWorkspace::sharedWorkspace().iconForContentType(&content_type);
        render_icon(&image, pixels)
    })
}

/// Ask Quick Look for the system icon of a folder with a child folder. Only a
/// synthetic directory is used: archive filenames and data never leave the app.
pub fn folder_with_subfolders_icon(pixels: u16) -> Option<Vec<u8>> {
    if !(8..=64).contains(&pixels) || !objc2::available!(macos = 26.0) {
        return None;
    }
    static NEXT_FIXTURE: AtomicU64 = AtomicU64::new(0);
    let parent = std::env::temp_dir();
    let fixture = (0..8).find_map(|_| {
        let sequence = NEXT_FIXTURE.fetch_add(1, Ordering::Relaxed);
        let path = parent.join(format!("ArcForge-Icon-{}-{sequence}", std::process::id()));
        fs::create_dir(&path).ok().map(|()| FolderIconFixture(path))
    })?;
    fs::create_dir(fixture.0.join("Folder")).ok()?;
    autoreleasepool(|_| folder_thumbnail(fixture, pixels))
}

struct FolderIconFixture(PathBuf);

impl Drop for FolderIconFixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir(self.0.join("Folder"));
        let _ = fs::remove_dir(&self.0);
    }
}

fn folder_thumbnail(fixture: FolderIconFixture, pixels: u16) -> Option<Vec<u8>> {
    let url = NSURL::fileURLWithPath_isDirectory(&NSString::from_str(fixture.0.to_str()?), true);
    let generator = AnyClass::get(c"QLThumbnailGenerator")?;
    let request = AnyClass::get(c"QLThumbnailGenerationRequest")?;
    let (send, receive) = mpsc::sync_channel(1);
    let completion = RcBlock::new(
        move |representation: *mut AnyObject, _error: *mut NSError| {
            // The asynchronous request can outlive cancellation on the worker.
            let _fixture = &fixture;
            let icon = if representation.is_null() {
                None
            } else {
                // Quick Look keeps the representation alive during its callback.
                let image: Retained<NSImage> = unsafe { msg_send![representation, NSImage] };
                render_icon(&image, pixels)
            };
            let _ = send.try_send(icon);
        },
    );
    let points = f64::from(pixels) / 2.0;
    // These are the public QuickLookThumbnailing selectors and argument types.
    // 1 is QLThumbnailGenerationRequestRepresentationTypeIcon.
    unsafe {
        let generator: Retained<AnyObject> = msg_send![generator, sharedGenerator];
        let request: Allocated<AnyObject> = msg_send![request, alloc];
        let request: Retained<AnyObject> = msg_send![
            request, initWithFileAtURL: &*url,
            size: NSSize::new(points, points), scale: 2.0_f64, representationTypes: 1_usize
        ];
        let _: () = msg_send![&*generator, generateBestRepresentationForRequest: &*request, completionHandler: &*completion];
        // The resolver already runs on the icon worker. Bound the wait and
        // cancel the request on timeout. Its callback owns the test folder.
        match receive.recv_timeout(Duration::from_secs(2)) {
            Ok(icon) => icon,
            Err(_) => {
                let _: () = msg_send![&*generator, cancelRequest: &*request];
                None
            }
        }
    }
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

fn rgba_bitmap(pixels: u16) -> Option<Retained<NSBitmapImageRep>> {
    let side = pixels as isize;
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
    if bitmap.bytesPerRow() != side * 4 {
        return None;
    }
    Some(bitmap)
}

const PATH_PIXELS: u16 = 32;

/// A fixed 16 pt square with a 2× representation keeps the text aligned
/// even for portrait or landscape artwork.
pub(super) fn path_image(rgba: &[u8]) -> Option<Retained<NSImage>> {
    if rgba.len() != usize::from(PATH_PIXELS).pow(2) * 4 {
        return None;
    }
    let bitmap = rgba_bitmap(PATH_PIXELS)?;
    let data = std::ptr::NonNull::new(bitmap.bitmapData())?;
    // SAFETY: The fresh, non-planar bitmap owns exactly 32 rows of
    // 32 RGBA pixels. Its storage is distinct from the worker's slice.
    unsafe {
        data.as_ptr()
            .copy_from_nonoverlapping(rgba.as_ptr(), rgba.len())
    };
    let size = NSSize::new(16., 16.);
    bitmap.setSize(size);
    let image = NSImage::initWithSize(NSImage::alloc(), size);
    image.addRepresentation(&bitmap);
    Some(image)
}

pub(super) fn path_placeholder(symbol: &NSImage) -> Option<Retained<NSImage>> {
    // NSPathControl stretches a symbol to the bar height when given the
    // symbol directly. Use the same square as the eventual file icon.
    let image = path_image(&render_icon(symbol, PATH_PIXELS)?)?;
    image.setTemplate(true);
    Some(image)
}

fn render_icon(image: &NSImage, pixels: u16) -> Option<Vec<u8>> {
    let bitmap = rgba_bitmap(pixels)?;
    let len = usize::from(pixels) * usize::from(pixels) * 4;
    let data = std::ptr::NonNull::new(bitmap.bitmapData())?.as_ptr();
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
    fn path_artwork_needs_a_full_retina_square() {
        assert!(super::path_image(&[]).is_none());
        assert!(super::path_image(&[0; 32 * 32 * 4 - 1]).is_none());
        let image = super::path_image(&[255; 32 * 32 * 4]).unwrap();
        assert_eq!(image.size(), super::NSSize::new(16., 16.));
        assert!(!image.isTemplate());
    }

    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    use objc2::rc::autoreleasepool;
    use objc2_app_kit::{NSImage, NSWorkspace, NSWorkspaceIconCreationOptions};
    use objc2_foundation::NSString;

    #[test]
    fn quick_look_renders_a_system_icon_for_a_folder_with_a_child() {
        if !objc2::available!(macos = 26.0) {
            return;
        }
        let icon = super::folder_with_subfolders_icon(32).expect("Quick Look folder icon");
        assert_eq!(icon.len(), 32 * 32 * 4);
        assert!(icon.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0));
        assert_ne!(Some(icon), super::file_type_icon(None, 32));
    }

    #[test]
    fn disk_icon_preserves_a_folders_custom_finder_icon() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let folder =
            std::env::temp_dir().join(format!("arcforge-icon-{}-{nonce}", std::process::id()));
        fs::create_dir(&folder).expect("create isolated icon fixture");
        // On a busy CI runner NSWorkspace sometimes declines to set the icon
        // once and sets it on the next try; the test is about reading it.
        let applied = (0..3).any(|attempt| {
            if attempt > 0 {
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
            autoreleasepool(|_| {
                // Use an AppKit image with visibly different artwork from a folder.
                let image = NSImage::imageNamed(&NSString::from_str("NSComputer"));
                image.is_some_and(|image| {
                    NSWorkspace::sharedWorkspace().setIcon_forFile_options(
                        Some(&image),
                        &NSString::from_str(folder.to_str().unwrap()),
                        NSWorkspaceIconCreationOptions::empty(),
                    )
                })
            })
        });
        let disk = super::file_path_icon(&folder, 32);
        fs::remove_dir_all(&folder).expect("remove isolated icon fixture");
        assert!(applied, "install the fixture's custom Finder icon");
        let disk = disk.expect("AppKit returns the custom folder icon");
        assert!(disk.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0));
        assert_ne!(Some(disk), super::file_type_icon(None, 32));
    }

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
        for pixels in [16, 32, 128] {
            let size = usize::from(pixels);
            for kind in [None, Some("txt"), Some("png")] {
                let rgba = super::file_type_icon(kind, pixels).expect("system file-type image");
                assert_eq!(rgba.len(), size * size * 4);
                assert!(rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0));
            }
        }
        assert_eq!(
            super::file_type_icon(Some("arcforge-unknown-type-test"), 16),
            super::generic_file_icon(16)
        );
        assert_eq!(super::generic_file_icon(128).unwrap().len(), 128 * 128 * 4);
        assert_eq!(super::generic_file_icon(512).unwrap().len(), 512 * 512 * 4);
        assert!(super::file_type_icon(None, 513).is_none());
    }
}
