//! Client-area frames of the real preview controller, for evidence where no
//! screen can be captured. AppKit draws the controller's own views into a
//! bitmap; there is no window chrome and no Quick Look host. Only
//! `examples/render_scenes.rs` calls this; the extension never does.

use std::cell::Cell;
use std::path::Path;
use std::ptr;
use std::rc::Rc;
use std::time::{Duration, Instant};

use arcforge_core::archive::PreviewState;
use objc2::rc::Retained;
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, msg_send};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
    NSApplication, NSApplicationActivationPolicy, NSAutoresizingMaskOptions, NSBackingStoreType,
    NSBitmapImageFileType, NSBitmapImageRep, NSBox, NSBoxType, NSColor, NSControlStateValueOff,
    NSControlStateValueOn, NSDeviceRGBColorSpace, NSEvent, NSEventModifierFlags, NSEventType,
    NSResponder, NSTitlePosition, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{
    NSBundle, NSDate, NSDefaultRunLoopMode, NSDictionary, NSIndexSet, NSPoint, NSRect, NSRunLoop,
    NSSize, NSString, NSURL,
};

use super::{PreviewController, Views, node_index};
use crate::columns::{Column, Settings};

/// One frame: an archive, a size in points, and what a person would do
/// before looking.
pub struct RenderScene<'a> {
    pub archive: &'a Path,
    pub output: &'a Path,
    pub size: (f64, f64),
    pub scale: f64,
    pub dark: bool,
    pub settings: Settings,
    /// Folder labels to expand, outermost first.
    pub expand: &'a [&'a str],
    /// A folder to expand with everything below it, as Option-click does.
    pub expand_recursively: Option<&'a str>,
    /// Click Show Hidden Items after expanding.
    pub toggle_hidden: bool,
    /// Exercise the same outline through a column change and a hidden-item reload.
    pub check_configuration: bool,
    pub select: Option<&'a str>,
    /// Drag the divider at Date Modified's right edge by this many points,
    /// to the right when positive, through the header's own tracking.
    pub drag_date_divider: Option<f64>,
}

/// What the frame shows, as text.
pub struct RenderReport {
    pub state: String,
    pub summary: String,
    pub message: String,
    pub rows: usize,
    /// The rendered size in points and in pixels.
    pub points: (f64, f64),
    pub pixels: (usize, usize),
}

pub fn render_scene(scene: &RenderScene) -> Result<RenderReport, String> {
    let mtm = MainThreadMarker::new().ok_or("scenes render on the main thread")?;
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Prohibited);

    // SAFETY: The designated initializer, called as Quick Look calls it.
    let controller: Option<Retained<PreviewController>> = unsafe {
        msg_send![
            PreviewController::alloc(mtm),
            initWithNibName: None::<&NSString>,
            bundle: None::<&NSBundle>
        ]
    };
    let controller = controller.ok_or("the controller did not initialize")?;
    controller
        .ivars()
        .show_hidden
        .set(scene.settings.show_hidden);
    *controller.ivars().settings.borrow_mut() = scene.settings.clone();

    let (width, height) = scene.size;
    let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height));
    // SAFETY: A borderless, buffered window that is never ordered on screen.
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            frame,
            NSWindowStyleMask::Borderless,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    // SAFETY: The window is owned by this Retained, not released by close.
    unsafe { window.setReleasedWhenClosed(false) };
    // SAFETY: Reading AppKit's appearance name constants.
    let name = unsafe {
        if scene.dark {
            NSAppearanceNameDarkAqua
        } else {
            NSAppearanceNameAqua
        }
    };
    window.setAppearance(NSAppearance::appearanceNamed(name).as_deref());
    // The Quick Look panel draws the background behind the view; a filled
    // box stands in for it.
    let background = NSBox::new(mtm);
    background.setBoxType(NSBoxType::Custom);
    background.setTitlePosition(NSTitlePosition::NoTitle);
    background.setBorderWidth(0.0);
    background.setFillColor(&NSColor::windowBackgroundColor());
    background.setContentViewMargins(NSSize::new(0.0, 0.0));
    let root = controller.view();
    root.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    controller.setPreferredContentSize(frame.size);
    background.setContentView(Some(&root));
    window.setContentView(Some(&background));
    let fit = || {
        window.setContentSize(frame.size);
        background.setFrame(frame);
        root.setFrame(frame);
    };
    fit();

    let url = NSURL::from_file_path(scene.archive).ok_or("the archive path is not a file URL")?;
    let failure = Rc::new(Cell::new(None));
    let reported_failure = Rc::clone(&failure);
    let completion = block2::RcBlock::new(move |error: *mut objc2_foundation::NSError| {
        // SAFETY: The preparation callback supplies null or a live NSError.
        reported_failure.set(unsafe { error.as_ref() }.map(|error| error.code()));
    });
    controller.prepare(&url, &completion);
    let deadline = Instant::now() + Duration::from_secs(120);
    while controller.ivars().model.borrow().state == PreviewState::Loading {
        if let Some(code) = failure.get() {
            return Err(format!(
                "Quick Look declined the capture request with Cocoa error {code}"
            ));
        }
        if Instant::now() > deadline {
            return Err("the archive did not load within 120 seconds".into());
        }
        run_loop(0.05);
    }

    let views = controller
        .ivars()
        .views
        .get()
        .ok_or("the view was not built")?;
    for label in scene.expand {
        let item = views.outline.itemAtRow(row(&controller, views, label)?);
        // SAFETY: The item is one of this outline's own items.
        unsafe { views.outline.expandItem(item.as_deref()) };
    }
    if let Some(label) = scene.expand_recursively {
        let item = views.outline.itemAtRow(row(&controller, views, label)?);
        // SAFETY: As above.
        unsafe {
            views
                .outline
                .expandItem_expandChildren(item.as_deref(), true)
        };
    }
    let toggle_hidden = || {
        let on = views.hidden.state() != NSControlStateValueOn;
        views.hidden.setState(if on {
            NSControlStateValueOn
        } else {
            NSControlStateValueOff
        });
        // SAFETY: The checkbox's own action, with the checkbox as sender.
        let _: () = unsafe { msg_send![&*controller, toggleHiddenItems: &*views.hidden] };
    };
    if scene.check_configuration {
        verify_configuration(&controller, views, toggle_hidden)?;
    } else if scene.toggle_hidden {
        toggle_hidden();
    }
    if let Some(distance) = scene.drag_date_divider {
        window.layoutIfNeeded();
        drag_divider(&app, &window, views, Column::Modified, distance)?;
    }
    if let Some(label) = scene.select {
        let row = row(&controller, views, label)?;
        let rows = NSIndexSet::indexSetWithIndex(row as usize);
        views
            .outline
            .selectRowIndexes_byExtendingSelection(&rows, false);
        views.outline.scrollRowToVisible(row);
        window.makeFirstResponder(Some(&views.outline));
    }

    // An expanded folder's rows fade in; draw them after the animation.
    let settled = Instant::now() + Duration::from_millis(600);
    while Instant::now() < settled {
        run_loop(0.05);
    }
    fit();
    background.layoutSubtreeIfNeeded();
    let bounds = background.bounds();
    let pixels = (
        (bounds.size.width * scene.scale).round() as usize,
        (bounds.size.height * scene.scale).round() as usize,
    );
    // SAFETY: Null planes ask AppKit to allocate the pixel buffer.
    let bitmap = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            ptr::null_mut(),
            pixels.0 as isize,
            pixels.1 as isize,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            0,
            0,
        )
    }
    .ok_or("AppKit did not allocate the bitmap")?;
    bitmap.setSize(bounds.size);
    background.cacheDisplayInRect_toBitmapImageRep(bounds, &bitmap);
    // SAFETY: An empty property dictionary of the declared key type.
    let png = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }
    .ok_or("AppKit did not encode the PNG")?;
    std::fs::write(scene.output, png.to_vec())
        .map_err(|error| format!("{}: {error}", scene.output.display()))?;

    let model = controller.ivars().model.borrow().clone();
    let message = if views.message.isHidden() {
        String::new()
    } else {
        format!(
            "{} {}",
            views.title.stringValue(),
            views.detail.stringValue()
        )
        .trim()
        .to_owned()
    };
    let report = RenderReport {
        state: format!("{:?}", model.state),
        summary: views.summary.stringValue().to_string(),
        message,
        rows: views.outline.numberOfRows().max(0) as usize,
        points: (bounds.size.width, bounds.size.height),
        pixels,
    };
    window.close();
    Ok(report)
}

// Trip Photos has two children with the same label. Keep the second
// one's actual model index through both kinds of presentation changes.
fn verify_configuration(
    controller: &PreviewController,
    views: &Views,
    toggle_hidden: impl Fn(),
) -> Result<(), String> {
    let outline = &views.outline;
    let second = row(controller, views, "readme.txt")? + 1;
    let index = node_index(outline.itemAtRow(second).as_deref())
        .ok_or("Missing the second readme after recursive expansion")?;
    if controller.ivars().model.borrow().nodes[index].label != "readme.txt" {
        return Err("Expected the two nested readmes together".into());
    }
    outline.selectRowIndexes_byExtendingSelection(
        &NSIndexSet::indexSetWithIndex(second as usize),
        false,
    );
    let check = |hidden_shown: bool, packed_shown: bool| -> Result<(), String> {
        if outline.numberOfRows() != if hidden_shown { 9 } else { 7 }
            || controller.selected_nodes(views) != [index]
            || views.summary.stringValue().to_string().contains("4 hidden") == hidden_shown
            || row(controller, views, ".private").is_ok() != hidden_shown
        {
            return Err("Quick Look lost its expansion, hidden count or selection".into());
        }
        for (column, field) in &views.columns {
            let shown =
                Column::DEFAULT.contains(column) || (*column == Column::Packed && packed_shown);
            if field.isHidden() == shown {
                return Err(format!("Wrong visibility for {}", column.title()));
            }
        }
        Ok(())
    };
    check(false, false)?;
    let mut found = false;
    for item in views.header_menu.itemArray() {
        if item.title().to_string() == Column::Name.title() {
            return Err("The header must not offer to hide Name".into());
        }
        if item.title().to_string() == Column::Packed.title() {
            if found
                || item.state() != NSControlStateValueOff
                || !controller.apply_column_choice(&item)
                || item.state() != NSControlStateValueOn
            {
                return Err("The Packed Size menu item did not turn on exactly once".into());
            }
            found = true;
        }
    }
    if !found {
        return Err("Packed Size is missing from the header".into());
    }
    check(false, true)?;
    for shown in [true, false, true] {
        toggle_hidden();
        check(shown, true)?;
    }
    Ok(())
}

fn row(controller: &PreviewController, views: &Views, label: &str) -> Result<isize, String> {
    let model = controller.ivars().model.borrow().clone();
    (0..views.outline.numberOfRows())
        .find(|row| {
            node_index(views.outline.itemAtRow(*row).as_deref())
                .is_some_and(|index| model.nodes[index].label == label)
        })
        .ok_or_else(|| format!("no visible row is labeled {label}"))
}

/// Runs the main run loop once, for at most `seconds`.
/// Drag the divider at the right edge of `column`'s header by `distance`
/// points, as a person does: the header view tracks the mouse events from
/// the queue until the button goes up. Setting a width directly would skip
/// what AppKit does during a drag, which gives the difference to the last
/// column.
fn drag_divider(
    app: &NSApplication,
    window: &NSWindow,
    views: &Views,
    column: Column,
    distance: f64,
) -> Result<(), String> {
    let header = views
        .outline
        .headerView()
        .ok_or("the outline has no header")?;
    let index = views
        .outline
        .columnWithIdentifier(&NSString::from_str(column.key()));
    if index < 0 {
        return Err(format!("{} is not shown", column.title()));
    }
    let rect = header.headerRectOfColumn(index);
    let start = header.convertPoint_toView(
        NSPoint::new(
            rect.origin.x + rect.size.width - 1.0,
            rect.origin.y + rect.size.height / 2.0,
        ),
        None,
    );
    let event = |kind: NSEventType, x: f64| {
        let pressure = if kind == NSEventType::LeftMouseUp {
            0.0
        } else {
            1.0
        };
        NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            kind,
            NSPoint::new(x, start.y),
            NSEventModifierFlags(0),
            0.0,
            window.windowNumber(),
            None,
            0,
            1,
            pressure,
        )
        .ok_or("AppKit did not create a mouse event")
    };
    const STEPS: u32 = 12;
    for step in 1..=STEPS {
        let x = start.x + distance * f64::from(step) / f64::from(STEPS);
        let dragged: Retained<NSEvent> = event(NSEventType::LeftMouseDragged, x)?;
        app.postEvent_atStart(&dragged, false);
    }
    let up: Retained<NSEvent> = event(NSEventType::LeftMouseUp, start.x + distance)?;
    app.postEvent_atStart(&up, false);
    let down: Retained<NSEvent> = event(NSEventType::LeftMouseDown, start.x)?;
    let header: &NSResponder = &header;
    header.mouseDown(&down);
    Ok(())
}

fn run_loop(seconds: f64) {
    // SAFETY: Reading the Foundation run loop mode constant.
    let mode = unsafe { NSDefaultRunLoopMode };
    NSRunLoop::currentRunLoop()
        .runMode_beforeDate(mode, &NSDate::dateWithTimeIntervalSinceNow(seconds));
}
