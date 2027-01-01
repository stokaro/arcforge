use arcforge_platform_macos::{Edition, EmbeddedQuickLook, NativeShell, permits_pdf_preview};
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAppearanceNameAqua, NSApplication, NSProgressIndicator, NSView, NSWindow,
    NSWindowDidBecomeKeyNotification,
};
use objc2_foundation::{NSNotificationCenter, NSPoint, NSRect, NSSize, NSString};
use raw_window_handle::{HandleError, HasWindowHandle, WindowHandle};

use super::{Test, pictures};

pub(crate) const TESTS: &[Test] = &[
    (
        "embedded_quick_look_stays_in_its_viewport_and_detaches",
        stays_in_its_viewport_and_detaches,
    ),
    (
        "embedded_quick_look_rejects_encrypted_or_oversized_pdf_documents",
        rejects_encrypted_or_oversized_pdf_documents,
    ),
    (
        "embedded_quick_look_keeps_same_named_preview_controls_with_their_owners",
        keeps_same_named_preview_controls_with_their_owners,
    ),
    (
        "exiting_full_screen_restores_only_the_preview_owner_once",
        full_screen_owner,
    ),
];

struct Owner<'a>(&'a NSWindow);

impl HasWindowHandle for Owner<'_> {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // SAFETY: The caller's retained NSWindow owns this test content view.
        Ok(unsafe { WindowHandle::borrow_raw(pictures::handle(self.0)) })
    }
}

fn full_screen_owner(mtm: MainThreadMarker) {
    // SAFETY: AppKit provides these immutable names on the main thread.
    let (appearance, enter, leave) = unsafe {
        (
            NSAppearanceNameAqua,
            objc2_app_kit::NSWindowWillEnterFullScreenNotification,
            objc2_app_kit::NSWindowDidExitFullScreenNotification,
        )
    };
    let root = pictures::owner(mtm, appearance);
    let preview = pictures::owner(mtm, appearance);
    let other = pictures::owner(mtm, appearance);
    let shell =
        NativeShell::attach_document(&Owner(&root), Edition::default(), false, || {}).unwrap();
    let launch = root.frame();
    shell.preview_window_registration()(Owner(&preview).window_handle().unwrap());
    let center = NSNotificationCenter::defaultCenter();
    let notify = |name, sender: &NSWindow| {
        // SAFETY: The documented sender of both notifications is NSWindow.
        unsafe { center.postNotificationName_object(name, Some(sender)) };
    };
    root.setContentSize(NSSize::new(700.0, 420.0));
    root.center();
    let original = root.frame();
    // macOS moves the inactive owner back to the launch origin before
    // restoring the launch size on the way out of the preview's Space.
    // SAFETY: AppKit provides this immutable name on the main thread.
    let moving = unsafe { objc2_app_kit::NSWindowWillMoveNotification };
    assert_ne!(launch.origin, original.origin);
    notify(enter, &preview);
    root.setFrameOrigin(launch.origin);
    notify(moving, &root);
    root.setFrame_display(launch, false);
    notify(leave, &preview);
    assert_eq!(root.frame(), original);
    // On the hosted Mac the move to launch origin is followed by a
    // resize notification before the owner takes on its launch size.
    // SAFETY: AppKit provides this immutable name on the main thread.
    let resizing = unsafe { objc2_app_kit::NSWindowWillStartLiveResizeNotification };
    notify(enter, &preview);
    root.setFrameOrigin(launch.origin);
    notify(resizing, &root);
    root.setFrame_display(launch, false);
    notify(leave, &preview);
    assert_eq!(root.frame(), original);
    // An actual resize to a different size at that origin must stick.
    notify(enter, &preview);
    root.setFrameOrigin(launch.origin);
    notify(resizing, &root);
    root.setContentSize(NSSize::new(740.0, 460.0));
    let resized = root.frame();
    notify(leave, &preview);
    assert_eq!(root.frame(), resized);
    root.setFrame_display(original, false);
    // A move to a different position still belongs to the user.
    notify(enter, &preview);
    notify(moving, &root);
    root.setFrameOrigin(launch.origin);
    let moved = root.frame();
    notify(leave, &preview);
    assert_eq!(root.frame(), moved);
    root.setFrame_display(original, false);
    notify(enter, &preview);
    root.setContentSize(NSSize::new(960.0, 540.0));
    let changed = root.frame();
    assert_ne!(original, changed);
    notify(leave, &other);
    assert_eq!(root.frame(), changed);
    notify(leave, &preview);
    assert_eq!(root.frame(), original);
    // The animation and the return to the original Space can each
    // set the owner's frame. The first correction doesn't end the latter.
    root.setFrame_display(launch, false);
    shell.preview_window_registration()(Owner(&preview).window_handle().unwrap());
    assert_eq!(root.frame(), original);
    // On the hosted Mac the owner's launch frame can be applied after
    // the preview has already returned to its original Space.
    notify(enter, &preview);
    notify(leave, &preview);
    root.setFrame_display(launch, false);
    shell.preview_window_registration()(Owner(&preview).window_handle().unwrap());
    assert_eq!(root.frame(), original);
    // The same frame chosen by hand must stick, even immediately after exit.
    notify(enter, &preview);
    notify(leave, &preview);
    // SAFETY: AppKit provides this immutable name on the main thread.
    notify(
        unsafe { objc2_app_kit::NSWindowWillStartLiveResizeNotification },
        &root,
    );
    root.setFrame_display(launch, false);
    shell.preview_window_registration()(Owner(&preview).window_handle().unwrap());
    assert_eq!(root.frame(), launch);
    // The preview is still open. The user can now resize the document.
    root.setFrame_display(changed, false);
    notify(leave, &preview);
    assert_eq!(root.frame(), changed);
    // A user resize on a second screen also wins during full screen.
    notify(enter, &preview);
    // SAFETY: AppKit provides this immutable name on the main thread.
    notify(
        unsafe { objc2_app_kit::NSWindowWillStartLiveResizeNotification },
        &root,
    );
    root.setFrame_display(original, false);
    notify(leave, &preview);
    assert_eq!(root.frame(), original);
    root.setFrame_display(changed, false);
    shell.clear_preview_window();
    assert_eq!(root.frame(), changed);
    notify(enter, &preview);
    root.setFrame_display(original, false);
    notify(leave, &preview);
    assert_eq!(root.frame(), original);
    // Space can dismiss the whole viewer without a windowed intermediate
    // state. The rendering host releases its preview before the exit event.
    shell.preview_window_registration()(Owner(&preview).window_handle().unwrap());
    notify(enter, &preview);
    root.setFrame_display(changed, false);
    shell.clear_preview_window();
    assert_eq!(root.frame(), original);
    // Space unbinds the viewer before AppKit restores the launch frame
    // a second time. No preview registration follows that close.
    // On macOS 15 the second resize starts at the launch origin with
    // the restored size, even after the document is key again.
    root.setFrameOrigin(launch.origin);
    notify(resizing, &root);
    root.setFrame_display(launch, false);
    shell.clear_preview_window();
    assert_eq!(root.frame(), original);
    // A real move to that origin is not permission to override a resize.
    shell.preview_window_registration()(Owner(&preview).window_handle().unwrap());
    notify(enter, &preview);
    root.setFrame_display(launch, false);
    shell.clear_preview_window();
    root.setFrameOrigin(launch.origin);
    notify(moving, &root);
    notify(resizing, &root);
    root.setFrame_display(launch, false);
    shell.clear_preview_window();
    assert_eq!(root.frame(), launch);
    root.setFrame_display(original, false);
    // A real drag after the same exit takes precedence, even if it ends
    // exactly at the launch frame.
    shell.preview_window_registration()(Owner(&preview).window_handle().unwrap());
    notify(enter, &preview);
    root.setFrame_display(launch, false);
    shell.clear_preview_window();
    assert_eq!(root.frame(), original);
    notify(resizing, &root);
    root.setFrame_display(launch, false);
    shell.clear_preview_window();
    assert_eq!(root.frame(), launch);
}

fn keeps_same_named_preview_controls_with_their_owners(mtm: MainThreadMarker) {
    // SAFETY: AppKit provides these immutable names on the main thread.
    let appearance = unsafe { NSAppearanceNameAqua };
    let roots = [
        pictures::owner(mtm, appearance),
        pictures::owner(mtm, appearance),
    ];
    let previews = [
        pictures::owner(mtm, appearance),
        pictures::owner(mtm, appearance),
    ];
    let shells = roots.each_ref().map(|root| {
        NativeShell::attach_document(&Owner(root), Edition::default(), false, || {}).unwrap()
    });
    let app = NSApplication::sharedApplication(mtm);
    let center = NSNotificationCenter::defaultCenter();
    let became_key = |window: &NSWindow| {
        // SAFETY: The notification has the documented NSWindow sender.
        unsafe {
            center.postNotificationName_object(NSWindowDidBecomeKeyNotification, Some(window))
        };
        app.mainMenu().unwrap()
    };
    let menus = roots.each_ref().map(|root| became_key(root));
    assert_ne!(&*menus[0] as *const _, &*menus[1] as *const _);
    for (preview, shell) in previews.iter().zip(&shells) {
        preview.setTitle(&NSString::from_str("Report.pdf — Preview"));
        shell.preview_window_registration()(Owner(preview).window_handle().unwrap());
        shell.update_pdf_preview_control(Some(true), false);
    }
    for (preview, menu) in previews.iter().zip(&menus) {
        assert_eq!(preview.titlebarAccessoryViewControllers().count(), 1);
        assert!(std::ptr::eq(&*became_key(preview), &**menu));
    }

    let buttons = previews.each_ref().map(|preview| {
        preview
            .titlebarAccessoryViewControllers()
            .objectAtIndex(0)
            .view()
            .subviews()
            .objectAtIndex(0)
            .downcast::<objc2_app_kit::NSButton>()
            .unwrap()
    });
    shells[0].update_pdf_preview_control(Some(true), true);
    assert_eq!(buttons[0].title().to_string(), "Reload Quick Look");
    assert_eq!(buttons[1].title().to_string(), "Open in Quick Look");
    shells[0].update_pdf_preview_control(Some(false), false);
    assert!(!buttons[0].isEnabled());
    assert_eq!(buttons[0].title().to_string(), "Open in Quick Look");
    shells[0].clear_preview_window();
    shells[0].update_pdf_preview_control(None, false);
    assert_eq!(previews[0].titlebarAccessoryViewControllers().count(), 0);
    assert_eq!(previews[1].titlebarAccessoryViewControllers().count(), 1);
    became_key(&roots[1]);
    assert!(std::ptr::eq(&*became_key(&previews[0]), &*menus[1]));
}

fn rejects_encrypted_or_oversized_pdf_documents(_: MainThreadMarker) {
    let directory = tempfile::tempdir().unwrap();
    let pdf = directory.path().join("Pages.pdf");
    let write = |fixture: &str| {
        let bytes: Vec<u8> = fixture
            .split_ascii_whitespace()
            .map(|pair| u8::from_str_radix(pair, 16).unwrap())
            .collect();
        std::fs::write(&pdf, bytes).unwrap();
    };
    write(include_str!(
        "../../../../tests/fixtures/embedded-preview-page.hex"
    ));
    assert!(permits_pdf_preview(&pdf, 1));
    assert!(!permits_pdf_preview(&pdf, 0));

    // This PDF has an owner password and opens with an empty user password.
    // Testing for an unlocked document alone would admit it.
    write(include_str!(
        "../../../../tests/fixtures/embedded-preview-restricted.hex"
    ));
    assert!(!permits_pdf_preview(&pdf, 1));

    std::fs::write(&pdf, b"%PDF-1.6").unwrap();
    assert!(!permits_pdf_preview(&pdf, 1));
}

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

    let preview = EmbeddedQuickLook::attach(
        handle,
        &image,
        "Sample.png",
        [10.0, 30.0, 160.0, 85.0],
        true,
        std::sync::Arc::new(()),
    )
    .expect("AppKit embeds Quick Look for the supported image");
    let subviews = content.subviews();
    assert_eq!(subviews.count(), initial_count + 1);
    let view = subviews.objectAtIndex(initial_count);
    assert_eq!(
        view.frame(),
        rect(10.0, content.bounds().size.height - 115.0, 160.0, 85.0)
    );

    // Quick Look puts its spinner deeper in the same view.
    assert!(!preview.is_loading());
    let holder = NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, 40.0, 40.0));
    let spinner = NSProgressIndicator::initWithFrame(
        NSProgressIndicator::alloc(mtm),
        rect(4.0, 4.0, 32.0, 32.0),
    );
    holder.addSubview(&spinner);
    view.addSubview(&holder);
    assert!(preview.is_loading());
    spinner.setHidden(true);
    assert!(!preview.is_loading());
    spinner.setHidden(false);

    preview.hide();
    assert!(view.isHidden());
    assert!(preview.is_hidden());
    assert!(
        !preview.is_loading(),
        "a view behind another tab waits for nothing"
    );
    holder.removeFromSuperview();
    assert_eq!(content.subviews().count(), initial_count + 1);

    let larger = [12.0, 46.0, 300.0, 130.0];
    assert!(!preview.place(sibling_handle, larger));
    assert!(!preview.place(handle, [0.0, 0.0, 0.0, 130.0]));
    assert!(preview.place(handle, larger));
    assert!(!view.isHidden());
    assert_eq!(content.subviews().count(), initial_count + 1);
    assert_eq!(
        view.frame(),
        rect(12.0, content.bounds().size.height - 176.0, 300.0, 130.0)
    );

    drop(preview);
    assert_eq!(content.subviews().count(), initial_count);
    // Reload in the same viewport and with the very same local file.
    let reloaded = EmbeddedQuickLook::attach(
        handle,
        &image,
        "Sample.png",
        larger,
        true,
        std::sync::Arc::new(()),
    )
    .expect("the replacement can attach to the same viewport");
    let replacement = content.subviews().objectAtIndex(initial_count);
    assert!(!std::ptr::eq(&*view, &*replacement));
    assert!(view.window().is_none());
    assert!(
        replacement
            .window()
            .is_some_and(|owner| std::ptr::eq(&*owner, &*window))
    );
    drop(reloaded);
    assert_eq!(content.subviews().count(), initial_count);
    assert!(image.is_file(), "the calling session owns the preview file");
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}
