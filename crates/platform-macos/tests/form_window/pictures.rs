//! Pictures of the windows, drawn by AppKit into bitmaps of this process.

use std::path::Path;

use arcforge_form::Form;
use arcforge_platform_macos::FormWindow;
use objc2::rc::Retained;
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly, class};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceName, NSAppearanceNameAqua,
    NSAppearanceNameDarkAqua, NSBackingStoreType, NSBitmapImageFileType, NSBitmapImageRep,
    NSDeviceRGBColorSpace, NSTableRowView, NSView, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{
    NSDate, NSDictionary, NSObjectProtocol, NSPoint, NSRect, NSRunLoop, NSSize,
};
use raw_window_handle::{AppKitWindowHandle, RawWindowHandle};

use super::{drive, forms};

pub(crate) fn write(mtm: MainThreadMarker, directory: &Path) {
    std::fs::create_dir_all(directory).expect("the picture directory");
    // SAFETY: AppKit exports both names on every supported macOS.
    let looks = unsafe {
        [
            ("light", NSAppearanceNameAqua),
            ("dark", NSAppearanceNameDarkAqua),
        ]
    };
    for (look, name) in looks {
        let save = |form: Form, scene: &str, prepare: &dyn Fn(&FormWindow)| {
            let owner = owner(mtm, name);
            let window =
                FormWindow::prepare(Some(handle(&owner)), "", form, |_| {}).expect("a form window");
            prepare(&window);
            let png = draw(&window);
            std::fs::write(directory.join(format!("{scene}-{look}.png")), png).expect("a picture");
        };
        save(forms::settings(), "settings", &|_| {});
        save(forms::settings(), "search", &|window| {
            let field = drive::find(&drive::window(window).contentView().unwrap(), "search");
            drive::search(&field.unwrap().downcast().unwrap(), "files");
        });
        let mut formats = forms::settings();
        formats.page = 2;
        save(formats, "formats", &|_| {});
        let mut sorted = forms::sortable();
        let table = forms::table(&mut sorted, forms::FORMATS);
        table.order = Some(arcforge_form::Order {
            column: 1,
            descending: true,
        });
        table.search.as_mut().expect("its search field").text = "ar".into();
        save(sorted, "formats-sorted", &|_| {});
        let mut extracting = forms::settings();
        extracting.page = 1;
        save(extracting, "extracting", &|_| {});
        let mut activity = forms::activity(40);
        let table = forms::table(&mut activity, forms::ACTIVITY);
        table.selected = Some(1);
        table.rows[1].detail = REPORT.into();
        table.buttons[0].enabled = true;
        save(activity, "activity", &|_| {});
        save(forms::activity(0), "activity-empty", &|_| {});
        save(forms::chooser(), "chooser", &|_| {});
        save(forms::rules(), "rules", &|_| {});
        for page in 0..forms::assistant().pages.len() {
            let mut steps = forms::assistant();
            steps.page = page;
            save(steps, &format!("assistant-{page}"), &|_| {});
        }
    }
}

const REPORT: &str = "Test of Photos from the summer 2.zip\n\n3 of 120 files are damaged:\n  IMG_0012.HEIC: the checksum does not match\n  IMG_0044.HEIC: the data ends too early\n  IMG_0071.HEIC: the checksum does not match\n\n117 files are intact.";

pub(crate) fn owner(mtm: MainThreadMarker, appearance: &NSAppearanceName) -> Retained<NSWindow> {
    // SAFETY: NSWindow's designated initializer. The window is retained
    // here and never closed.
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(800.0, 600.0)),
            NSWindowStyleMask::Titled,
            NSBackingStoreType::Buffered,
            true,
        )
    };
    // SAFETY: The owner is released by this program alone.
    unsafe { window.setReleasedWhenClosed(false) };
    window.setAppearance(NSAppearance::appearanceNamed(appearance).as_deref());
    window
}

pub(crate) fn handle(window: &NSWindow) -> RawWindowHandle {
    let view = window.contentView().expect("a content view");
    RawWindowHandle::AppKit(AppKitWindowHandle::new(
        std::ptr::NonNull::from(&*view).cast(),
    ))
}

/// The whole window with its title bar, at two pixels to a point.
fn draw(window: &FormWindow) -> Vec<u8> {
    let window = drive::window(window);
    let content = window.contentView().expect("a content view");
    // SAFETY: The window retains its frame view for as long as it lives.
    let frame = unsafe { content.superview() }.expect("a frame view");
    for _ in 0..3 {
        window.layoutIfNeeded();
        NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.05));
    }
    hide_selection(&frame);
    let size = frame.bounds().size;
    // SAFETY: Null planes let AppKit allocate the bitmap that the other
    // numbers describe.
    let bitmap = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            (size.width * 2.0) as isize,
            (size.height * 2.0) as isize,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            0,
            0,
        )
    }
    .expect("a bitmap");
    bitmap.setSize(size);
    frame.cacheDisplayInRect_toBitmapImageRep(frame.bounds(), &bitmap);
    // SAFETY: The empty dictionary has no values of a wrong type.
    unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }
    .expect("PNG data")
    .to_vec()
}

/// A source list marks its selected row with a visual effect view. Without
/// the window server that view has nothing to blend with and draws solid
/// black, so the pictures leave it out.
fn hide_selection(root: &NSView) {
    for view in root.subviews() {
        if view.downcast_ref::<NSTableRowView>().is_some() {
            for mark in view.subviews() {
                if mark.isKindOfClass(class!(NSVisualEffectView)) {
                    mark.setHidden(true);
                }
            }
        } else {
            hide_selection(&view);
        }
    }
}
