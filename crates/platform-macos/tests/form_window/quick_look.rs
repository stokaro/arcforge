use arcforge_platform_macos::EmbeddedQuickLook;
use objc2::MainThreadMarker;
use objc2_app_kit::NSAppearanceNameAqua;
use objc2_foundation::{NSPoint, NSRect, NSSize};
use raw_window_handle::WindowHandle;

use super::{Test, pictures};

pub(crate) const TESTS: &[Test] = &[(
    "embedded_quick_look_stays_in_its_viewport_and_detaches",
    stays_in_its_viewport_and_detaches,
)];

fn stays_in_its_viewport_and_detaches(mtm: MainThreadMarker) {
    // SAFETY: AppKit provides this immutable appearance name.
    let appearance = unsafe { NSAppearanceNameAqua };
    let window = pictures::owner(mtm, appearance);
    let sibling = pictures::owner(mtm, appearance);
    let content = window.contentView().unwrap();
    // SAFETY: Both owners and their unchanged content views live through the test.
    let handle = unsafe { WindowHandle::borrow_raw(pictures::handle(&window)) };
    let sibling_handle = unsafe { WindowHandle::borrow_raw(pictures::handle(&sibling)) };
    let directory = tempfile::tempdir().unwrap();
    let image = directory.path().join("Preview.png");
    std::fs::write(
        &image,
        include_bytes!("../../../../vendor/eframe/data/icon.png"),
    )
    .unwrap();
    let initial_count = content.subviews().count();

    let preview =
        EmbeddedQuickLook::attach(handle, &image, "Sample.png", [10.0, 30.0, 160.0, 85.0])
            .expect("AppKit embeds Quick Look for the supported image");
    let subviews = content.subviews();
    assert_eq!(subviews.count(), initial_count + 1);
    let view = subviews.objectAtIndex(initial_count);
    assert_eq!(
        view.frame(),
        rect(10.0, content.bounds().size.height - 115.0, 160.0, 85.0)
    );

    let larger = [12.0, 46.0, 300.0, 130.0];
    assert!(!preview.place(sibling_handle, larger));
    assert!(!preview.place(handle, [0.0, 0.0, 0.0, 130.0]));
    assert!(preview.place(handle, larger));
    assert_eq!(
        view.frame(),
        rect(12.0, content.bounds().size.height - 176.0, 300.0, 130.0)
    );

    drop(preview);
    assert_eq!(content.subviews().count(), initial_count);
    assert!(image.is_file(), "the calling session owns the preview file");
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}
