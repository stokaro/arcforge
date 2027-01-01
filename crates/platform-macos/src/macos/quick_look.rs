//! Public QuickLookUI responder, item, data source, and transition delegate.

use std::{
    cell::{Cell, RefCell},
    path::Path,
    ptr::{self, NonNull},
    sync::Arc,
};

use block2::RcBlock;
use objc2::rc::{Allocated, Retained, Weak};
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, extern_protocol, msg_send};
use objc2_app_kit::{
    NSEvent, NSEventMask, NSEventModifierFlags, NSEventType, NSImage, NSPanel, NSProgressIndicator,
    NSResponder, NSView, NSWindow, NSWindowDelegate, NSWindowStyleMask, NSWorkspace,
};
use objc2_core_foundation::{CFString, CFURL, CFURLPathStyle};
use objc2_core_graphics::CGPDFDocument;
use objc2_foundation::{
    MainThreadMarker, NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize,
    NSString, NSURL,
};
use objc2_uniform_type_identifiers::UTType;
use raw_window_handle::{RawWindowHandle, WindowHandle};

mod watch;
pub use watch::{LoadStep, LoadWatch};

#[link(name = "Quartz", kind = "framework")]
unsafe extern "C" {}

// Public QuickLookUI protocols from the macOS SDK. These narrow bindings
// keep all framework types inside the platform adapter.
extern_protocol!(
    #[allow(
        clippy::missing_safety_doc,
        reason = "objc2's protocol macro obscures the documented safety contract"
    )]
    /// # Safety
    /// Implement the required QuickLookUI item URL selector on the main thread.
    unsafe trait QLPreviewItem: NSObjectProtocol + MainThreadOnly {
        #[unsafe(method(previewItemURL))]
        #[unsafe(method_family = none)]
        fn url(&self) -> Retained<NSURL>;

        #[optional]
        #[unsafe(method(previewItemTitle))]
        #[unsafe(method_family = none)]
        fn title(&self) -> Retained<NSString>;
    }
);

extern_protocol!(
    #[allow(
        clippy::missing_safety_doc,
        reason = "objc2's protocol macro obscures the documented safety contract"
    )]
    /// # Safety
    /// Supply the item count and the corresponding retained preview items to Quick Look.
    unsafe trait QLPreviewPanelDataSource: NSObjectProtocol + MainThreadOnly {
        #[unsafe(method(numberOfPreviewItemsInPreviewPanel:))]
        #[unsafe(method_family = none)]
        fn count(&self, panel: &NSPanel) -> isize;

        #[unsafe(method(previewPanel:previewItemAtIndex:))]
        #[unsafe(method_family = none)]
        fn item(&self, panel: &NSPanel, index: isize) -> Option<Retained<Item>>;
    }
);

extern_protocol!(
    #[allow(
        clippy::missing_safety_doc,
        reason = "objc2's protocol macro obscures the documented safety contract"
    )]
    /// # Safety
    /// Implement the SDK callback signatures for an AppKit Quick Look panel.
    unsafe trait QLPreviewPanelDelegate: NSWindowDelegate {
        #[optional]
        #[unsafe(method(previewPanel:sourceFrameOnScreenForPreviewItem:))]
        #[unsafe(method_family = none)]
        fn source_frame(&self, panel: &NSPanel, item: &AnyObject) -> NSRect;

        #[optional]
        #[unsafe(method(previewPanel:transitionImageForPreviewItem:contentRect:))]
        #[unsafe(method_family = none)]
        unsafe fn transition_image(
            &self,
            panel: &NSPanel,
            item: &AnyObject,
            content_rect: *mut NSRect,
        ) -> Option<Retained<NSImage>>;

        #[optional]
        #[unsafe(method(previewPanel:handleEvent:))]
        #[unsafe(method_family = none)]
        fn handle_event(&self, panel: &NSPanel, event: &NSEvent) -> bool;
    }
);

struct ItemIvars {
    url: Retained<NSURL>,
    title: Retained<NSString>,
    // Quick Look can retain the item beyond the workspace's panel state.
    _file_lease: Arc<dyn Send + Sync>,
}

define_class!(
    // SAFETY: NSObject has no subclass invariants. Quick Look calls these
    // accessors on the main thread while it is showing the item.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[name = "ArcForgeQuickLookItem"]
    #[ivars = ItemIvars]
    struct Item;

    unsafe impl NSObjectProtocol for Item {}

    unsafe impl QLPreviewItem for Item {
        #[unsafe(method_id(previewItemURL))]
        fn url(&self) -> Retained<NSURL> {
            self.ivars().url.clone()
        }

        #[unsafe(method_id(previewItemTitle))]
        fn title(&self) -> Retained<NSString> {
            self.ivars().title.clone()
        }
    }
);

fn preview_item(
    path: &Path,
    title: &str,
    lease: Arc<dyn Send + Sync>,
    mtm: MainThreadMarker,
) -> Option<Retained<Item>> {
    let path = NSString::from_str(path.to_str()?);
    let item = Item::alloc(mtm).set_ivars(ItemIvars {
        url: NSURL::fileURLWithPath(&path),
        title: NSString::from_str(title),
        _file_lease: lease,
    });
    // SAFETY: Item uses the NSObject initializer after initializing its ivars.
    Some(unsafe { msg_send![super(item), init] })
}

/// Inspect a verified private PDF on its preparation worker. A document can
/// be encrypted even when Core Graphics opened it without asking for a password.
pub fn permits_pdf_preview(path: &Path, max_pages: usize) -> bool {
    let Some(path) = path.to_str() else {
        return false;
    };
    let path = CFString::from_str(path);
    let Some(url) = CFURL::with_file_system_path(
        None,
        Some(&path),
        CFURLPathStyle::CFURLPOSIXPathStyle,
        false,
    ) else {
        return false;
    };
    let Some(pdf) = CGPDFDocument::with_url(Some(&url)) else {
        return false;
    };
    !CGPDFDocument::is_encrypted(Some(&pdf))
        && (1..=max_pages).contains(&CGPDFDocument::number_of_pages(Some(&pdf)))
}

/// The Quick Look surface inside a borrowed AppKit viewport. Its caller owns
/// the local file until this surface is dropped.
pub struct EmbeddedQuickLook {
    view: Retained<NSView>,
    _item: Retained<Item>,
    key_monitor: Option<Retained<AnyObject>>,
}

impl EmbeddedQuickLook {
    pub fn attach(
        handle: WindowHandle<'_>,
        path: &Path,
        title: &str,
        bounds: [f64; 4],
        browse_images: bool,
        lease: Arc<dyn Send + Sync>,
    ) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let parent = content_view(&handle)?;
        // A detached viewport cannot host a preview. The owner can retry
        // once AppKit has installed its content view in the window.
        let _owner = parent.window()?;
        let rect = content_rect(parent, bounds)?;
        let class = AnyClass::get(c"QLPreviewView")?;
        let item = preview_item(path, title, lease, mtm)?;
        // SAFETY: QLPreviewView subclasses NSView, and the SDK declares
        // `initWithFrame:style:` with an NSRect and NSUInteger. Zero is
        // QLPreviewViewStyleNormal. The item implements QLPreviewItem.
        let view: Retained<NSView> = unsafe {
            let allocated: Allocated<NSView> = msg_send![class, alloc];
            let view: Option<Retained<NSView>> =
                msg_send![allocated, initWithFrame: rect, style: 0usize];
            let view = view?;
            let _: () = msg_send![&*view, setShouldCloseWithWindow: false];
            // Assigning the item starts loading. Attach the replacement to
            // its window first, including on an explicit PDF reload.
            parent.addSubview(&view);
            let _: () = msg_send![&*view, setPreviewItem: &*item];
            view
        };
        if std::env::var_os("ARCFORGE_TRACE_PREVIEW_FRAMES").is_some() {
            eprintln!("ArcForge embedded Quick Look attached");
        }
        let key_monitor = monitor_preview_keys(&view, browse_images);
        Some(Self {
            view,
            _item: item,
            key_monitor,
        })
    }

    /// Reveal the native view in the content rectangle from the latest UI pass.
    pub fn place(&self, handle: WindowHandle<'_>, bounds: [f64; 4]) -> bool {
        let Some(parent) = content_view(&handle) else {
            return false;
        };
        // SAFETY: This surface retains the child on the main thread while
        // AppKit returns its current superview.
        let Some(superview) = (unsafe { self.view.superview() }) else {
            return false;
        };
        if !ptr::eq(parent, &*superview) {
            return false;
        }
        let Some(rect) = content_rect(parent, bounds) else {
            return false;
        };
        if self.view.frame() != rect {
            self.view.setFrame(rect);
        }
        if self.view.isHidden() {
            self.view.setHidden(false);
        }
        true
    }

    /// Whether the visible view shows its spinner in place of the document.
    /// The service draws the document in a view of its own, so an indicator
    /// among the children always belongs to loading.
    pub fn is_loading(&self) -> bool {
        shows_progress(&self.view)
    }

    pub fn is_hidden(&self) -> bool {
        self.view.isHidden()
    }

    /// Hide the rendered preview without restarting Quick Look on the next tab switch.
    pub fn hide(&self) {
        if !self.view.isHidden() {
            self.return_focus();
            self.view.setHidden(true);
        }
    }

    fn return_focus(&self) {
        if let Some(window) = self.view.window()
            && preview_has_focus(&window, &self.view)
            // SAFETY: The child and window are retained on the main thread.
            && let Some(parent) = unsafe { self.view.superview() }
        {
            window.makeFirstResponder(Some(&parent));
        }
    }
}

impl Drop for EmbeddedQuickLook {
    fn drop(&mut self) {
        if let Some(monitor) = self.key_monitor.take() {
            // SAFETY: We own the token returned by the AppKit monitor registration.
            unsafe { NSEvent::removeMonitor(&monitor) };
        }
        self.return_focus();
        // SAFETY: This is the public, one-shot QLPreviewView teardown. The
        // owner still holds the item and its file throughout this call.
        let _: () = unsafe { msg_send![&*self.view, close] };
        self.view.removeFromSuperview();
        if std::env::var_os("ARCFORGE_TRACE_PREVIEW_FRAMES").is_some() {
            eprintln!("ArcForge embedded Quick Look detached");
        }
    }
}

fn shows_progress(view: &NSView) -> bool {
    !view.isHidden()
        && (view.downcast_ref::<NSProgressIndicator>().is_some()
            || view.subviews().iter().any(|child| shows_progress(&child)))
}

pub(super) fn content_view<'window>(handle: &'window WindowHandle<'_>) -> Option<&'window NSView> {
    MainThreadMarker::new()?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return None;
    };
    // SAFETY: The raw AppKit handle borrows its NSView for this callback.
    Some(unsafe { handle.ns_view.cast::<NSView>().as_ref() })
}

fn content_rect(parent: &NSView, [x, y, width, height]: [f64; 4]) -> Option<NSRect> {
    if ![x, y, width, height].iter().all(|value| value.is_finite()) || width <= 0.0 || height <= 0.0
    {
        return None;
    }
    let bounds = parent.bounds();
    let top = if parent.isFlipped() {
        y
    } else {
        bounds.size.height - y - height
    };
    Some(NSRect::new(
        NSPoint::new(bounds.origin.x + x, bounds.origin.y + top),
        NSSize::new(width, height),
    ))
}

fn preview_has_focus(window: &NSWindow, preview: &NSView) -> bool {
    window
        .firstResponder()
        .and_then(|responder| responder.downcast::<NSView>().ok())
        .is_some_and(|view| view.isDescendantOf(preview))
}

pub(super) fn embedded_preview_has_focus(window: &NSWindow) -> bool {
    let Some(class) = AnyClass::get(c"QLPreviewView") else {
        return false;
    };
    let mut focus = window
        .firstResponder()
        .and_then(|responder| responder.downcast::<NSView>().ok());
    while let Some(view) = focus {
        if view.isKindOfClass(class) && !view.isHidden() {
            return true;
        }
        // SAFETY: AppKit retains the view hierarchy on the main thread.
        focus = unsafe { view.superview() };
    }
    false
}

fn monitor_preview_keys(view: &NSView, browse_images: bool) -> Option<Retained<AnyObject>> {
    const SPACE: u16 = 49;
    const ESCAPE: u16 = 53;
    const LEFT: u16 = 123;
    const RIGHT: u16 = 124;
    let preview = Weak::new(view);
    let handler = RcBlock::new(move |event: NonNull<NSEvent>| {
        // SAFETY: AppKit gives the monitor a live event on the main thread.
        let key = unsafe { event.as_ref() };
        let Some(view) = preview.load() else {
            return event.as_ptr();
        };
        let Some(window) = view.window() else {
            return event.as_ptr();
        };
        let modifiers = NSEventModifierFlags::Shift
            | NSEventModifierFlags::Control
            | NSEventModifierFlags::Option
            | NSEventModifierFlags::Command;
        let code = key.keyCode();
        let image_arrow = browse_images && matches!(code, LEFT | RIGHT);
        if view.isHidden()
            || (!matches!(code, SPACE | ESCAPE) && !image_arrow)
            || key.modifierFlags().intersects(modifiers)
            || !key
                .window(view.mtm())
                .is_some_and(|owner| ptr::eq(&*owner, &*window))
            || !preview_has_focus(&window, &view)
        {
            return event.as_ptr();
        }
        if image_arrow {
            // The archive shell owns image navigation even while Quick Look has focus.
            // SAFETY: The child and window are retained on the main thread.
            let Some(parent) = (unsafe { view.superview() }) else {
                return event.as_ptr();
            };
            if key.r#type() == NSEventType::KeyDown {
                parent.keyDown(key);
            } else {
                parent.keyUp(key);
            }
        } else if key.r#type() != NSEventType::KeyDown {
            return event.as_ptr();
        } else if code == ESCAPE && window.styleMask().contains(NSWindowStyleMask::FullScreen) {
            if !key.isARepeat() {
                window.toggleFullScreen(None);
            }
        } else if code != SPACE || !key.isARepeat() {
            window.performClose(None);
        }
        ptr::null_mut()
    });
    // SAFETY: The handler returns the input event or null and is unregistered
    // before the retained preview is destroyed.
    unsafe {
        NSEvent::addLocalMonitorForEventsMatchingMask_handler(
            NSEventMask::KeyDown | NSEventMask::KeyUp,
            &handler,
        )
    }
}

struct Preview {
    item: Retained<Item>,
    icon: Option<Retained<NSImage>>,
}

struct ResponderIvars {
    preview: RefCell<Option<Preview>>,
    anchor: Cell<Option<[f64; 4]>>,
    render_view: Weak<NSView>,
    wake: Box<dyn Fn()>,
}

define_class!(
    // SAFETY: NSResponder is subclassable. All callbacks match the public
    // Quick Look UI headers and run on the AppKit thread.
    #[unsafe(super = NSResponder)]
    #[thread_kind = MainThreadOnly]
    #[name = "ArcForgeQuickLookResponder"]
    #[ivars = ResponderIvars]
    struct Responder;

    unsafe impl NSObjectProtocol for Responder {}

    impl Responder {
        #[unsafe(method(acceptsPreviewPanelControl:))]
        fn accepts(&self, _panel: &NSPanel) -> bool {
            let ready = self.ivars().preview.borrow().is_some();
            #[cfg(feature = "native-capture")]
            eprintln!("arcforge quick look: asked to control panel (ready={ready})");
            ready
        }

        #[unsafe(method(beginPreviewPanelControl:))]
        fn begin(&self, panel: &NSPanel) {
            #[cfg(feature = "native-capture")]
            eprintln!("arcforge quick look: took panel control");
            // SAFETY: In this callback this responder owns the panel. Quick
            // Look's weak slots are valid for as long as it remains attached.
            unsafe {
                let _: () = msg_send![panel, setDataSource: self];
                let _: () = msg_send![panel, setDelegate: self];
            }
        }

        #[unsafe(method(endPreviewPanelControl:))]
        fn end(&self, panel: &NSPanel) {
            // SAFETY: Quick Look is relinquishing control. Detach both slots
            // before the responder or its item can be released.
            unsafe {
                let _: () = msg_send![panel, setDataSource: None::<&AnyObject>];
                let _: () = msg_send![panel, setDelegate: None::<&AnyObject>];
            }
            (self.ivars().wake)();
        }

    }

    unsafe impl QLPreviewPanelDataSource for Responder {
        #[unsafe(method(numberOfPreviewItemsInPreviewPanel:))]
        fn count(&self, _panel: &NSPanel) -> isize {
            isize::from(self.ivars().preview.borrow().is_some())
        }

        #[unsafe(method_id(previewPanel:previewItemAtIndex:))]
        fn item(&self, _panel: &NSPanel, index: isize) -> Option<Retained<Item>> {
            (index == 0)
                .then(|| self.ivars().preview.borrow().as_ref().map(|preview| preview.item.clone()))
                .flatten()
        }

    }

    unsafe impl QLPreviewPanelDelegate for Responder {
        #[unsafe(method(previewPanel:sourceFrameOnScreenForPreviewItem:))]
        fn source_frame(&self, _panel: &NSPanel, item: &AnyObject) -> NSRect {
            if super::reduce_motion() || !self.matches(item) {
                return NSRect::ZERO;
            }
            let Some(view) = self.ivars().render_view.load() else {
                return NSRect::ZERO;
            };
            let Some(window) = view.window() else {
                return NSRect::ZERO;
            };
            let Some([left, top, width, height]) = self.ivars().anchor.get() else {
                return NSRect::ZERO;
            };
            let bounds = view.bounds();
            let y = if view.isFlipped() {
                bounds.origin.y + top
            } else {
                bounds.origin.y + bounds.size.height - top - height
            };
            let rect = NSRect::new(
                NSPoint::new(bounds.origin.x + left, y),
                NSSize::new(width, height),
            );
            let frame = window.convertRectToScreen(view.convertRect_toView(rect, None));
            #[cfg(feature = "native-capture")]
            eprintln!("arcforge quick look: source frame {} {} {} {}",
                frame.origin.x, frame.origin.y, frame.size.width, frame.size.height);
            frame
        }

        #[unsafe(method_id(previewPanel:transitionImageForPreviewItem:contentRect:))]
        unsafe fn transition_image(
            &self,
            _panel: &NSPanel,
            item: &AnyObject,
            content_rect: *mut NSRect,
        ) -> Option<Retained<NSImage>> {
            let animated = !super::reduce_motion()
                && self.ivars().anchor.get().is_some()
                && self.matches(item);
            let image = animated.then(|| self.ivars().preview.borrow().as_ref()?.icon.clone()).flatten();
            if let Some(image) = &image && !content_rect.is_null() {
                // SAFETY: Quick Look supplies a writable NSRect out parameter
                // for the duration of this delegate callback.
                unsafe { content_rect.write(NSRect::new(NSPoint::ZERO, image.size())) };
            }
            #[cfg(feature = "native-capture")]
            if image.is_some() {
                eprintln!("arcforge quick look: transition image");
            }
            image
        }

        #[unsafe(method(previewPanel:handleEvent:))]
        fn handle_event(&self, panel: &NSPanel, event: &NSEvent) -> bool {
            const SPACE: u16 = 49;
            const ESCAPE: u16 = 53;
            let dismiss = event.r#type() == NSEventType::KeyDown
                && !event.isARepeat()
                && !event.modifierFlags().intersects(
                    NSEventModifierFlags::Shift | NSEventModifierFlags::Option
                        | NSEventModifierFlags::Control | NSEventModifierFlags::Command,
                )
                && matches!(event.keyCode(), SPACE | ESCAPE);
            if dismiss {
                panel.orderOut(None);
                (self.ivars().wake)();
            }
            dismiss
        }

    }

    unsafe impl NSWindowDelegate for Responder {
        #[allow(non_snake_case)]
        #[unsafe(method(windowDidResignKey:))]
        fn windowDidResignKey(&self, _note: &NSNotification) {
            (self.ivars().wake)();
        }

        #[allow(non_snake_case)]
        #[unsafe(method(windowWillClose:))]
        fn windowWillClose(&self, _note: &NSNotification) {
            (self.ivars().wake)();
        }
    }
);

impl Responder {
    fn matches(&self, item: &AnyObject) -> bool {
        let expected = self
            .ivars()
            .preview
            .borrow()
            .as_ref()
            .map(|preview| preview.item.ivars().url.clone());
        // SAFETY: Quick Look passes an object conforming to QLPreviewItem.
        let actual: Option<Retained<NSURL>> = unsafe { msg_send![item, previewItemURL] };
        expected.is_some() && expected == actual
    }
}

/// A temporary link in the archive window's active responder chain.
pub(super) struct QuickLook {
    responder: Retained<Responder>,
    predecessor: Retained<NSResponder>,
    previous: Option<Retained<NSResponder>>,
    panel: Retained<NSPanel>,
}

pub(super) struct ItemFile<'a> {
    pub(super) path: &'a Path,
    pub(super) title: &'a str,
    pub(super) lease: Arc<dyn Send + Sync>,
}

impl QuickLook {
    pub(super) fn open(
        window: &NSWindow,
        render_view: &NSView,
        file: ItemFile<'_>,
        anchor: Option<[f64; 4]>,
        wake: impl Fn() + 'static,
    ) -> Option<Self> {
        let ItemFile { path, title, lease } = file;
        let Some(class) = AnyClass::get(c"QLPreviewPanel") else {
            #[cfg(feature = "native-capture")]
            eprintln!("arcforge quick look: framework class unavailable");
            return None;
        };
        let mtm: MainThreadMarker = window.mtm();
        let item = preview_item(path, title, lease, mtm)?;
        let icon = Path::new(title)
            .extension()
            .and_then(|extension| extension.to_str())
            .and_then(|extension| UTType::typeWithFilenameExtension(&NSString::from_str(extension)))
            .map(|kind| NSWorkspace::sharedWorkspace().iconForContentType(&kind));
        let responder = Responder::alloc(mtm).set_ivars(ResponderIvars {
            preview: RefCell::new(Some(Preview { item, icon })),
            anchor: Cell::new(anchor),
            render_view: Weak::new(render_view),
            wake: Box::new(wake),
        });
        let predecessor = window.firstResponder().unwrap_or_else(|| {
            let view: &NSResponder = render_view;
            view.retain()
        });
        // SAFETY: The NSResponder initializer and Quick Look UI selectors
        // match the SDK. QuickLook retains both adjacent responders and
        // restores their link before releasing the temporary responder.
        let quick_look = unsafe {
            let responder: Retained<Responder> = msg_send![super(responder), init];
            let panel: Option<Retained<NSPanel>> = msg_send![class, sharedPreviewPanel];
            let panel = panel?;
            let previous = predecessor.nextResponder();
            responder.setNextResponder(previous.as_deref());
            predecessor.setNextResponder(Some(&responder));
            Self {
                responder,
                predecessor,
                previous,
                panel,
            }
        };

        // SAFETY: The responder chain has just changed, which is the
        // documented circumstance for updating the singleton's controller.
        // On some systems Quick Look claims its controller while ordering
        // the panel in. Let AppKit complete that step before checking it.
        unsafe {
            let _: () = msg_send![&*quick_look.panel, updateController];
        }
        quick_look.panel.makeKeyAndOrderFront(None);
        if !quick_look.controls_panel() {
            #[cfg(feature = "native-capture")]
            eprintln!("arcforge quick look: responder not selected after ordering panel");
            quick_look.panel.orderOut(None);
            return None;
        }
        let visible = quick_look.panel.isVisible();
        #[cfg(feature = "native-capture")]
        if visible {
            eprintln!(
                "arcforge quick look: system panel {}",
                quick_look.panel.windowNumber()
            );
        }
        visible.then_some(quick_look)
    }

    pub(super) fn set_anchor(&self, anchor: Option<[f64; 4]>) {
        self.responder.ivars().anchor.set(anchor);
    }

    pub(super) fn visible(&self) -> bool {
        self.panel.isVisible() && self.controls_panel()
    }

    pub(super) fn focus(&self) {
        if self.controls_panel() {
            self.panel.makeKeyAndOrderFront(None);
        }
    }

    fn controls_panel(&self) -> bool {
        // SAFETY: currentController is the public, non-owning identity getter.
        let controller: *const AnyObject = unsafe { msg_send![&*self.panel, currentController] };
        let responder: &AnyObject = &self.responder;
        ptr::eq(controller, responder)
    }
}

impl Drop for QuickLook {
    fn drop(&mut self) {
        if self.controls_panel() && self.panel.isVisible() {
            self.panel.orderOut(None);
        }
        // SAFETY: Both adjacent responders are retained through restoration.
        // Leave any replacement that AppKit installed in the meantime alone.
        unsafe {
            let responder: &NSResponder = &self.responder;
            if self
                .predecessor
                .nextResponder()
                .as_deref()
                .is_some_and(|next| ptr::eq(next, responder))
            {
                self.predecessor.setNextResponder(self.previous.as_deref());
            }
            self.responder.ivars().preview.borrow_mut().take();
            let _: () = msg_send![&*self.panel, updateController];
        }
    }
}

pub(super) fn key_panel() -> Option<Retained<NSPanel>> {
    let class = AnyClass::get(c"QLPreviewPanel")?;
    // SAFETY: These public accessors never create a panel unless one already
    // exists. All menu callbacks run on the main thread.
    unsafe {
        let exists: bool = msg_send![class, sharedPreviewPanelExists];
        if !exists {
            return None;
        }
        let panel: Option<Retained<NSPanel>> = msg_send![class, sharedPreviewPanel];
        panel.filter(|panel| panel.isKeyWindow())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn quick_look_panel_and_protocols_are_loaded_by_the_linked_framework() {
        use objc2::runtime::{AnyClass, AnyProtocol};
        assert!(AnyClass::get(c"QLPreviewPanel").is_some());
        assert!(AnyProtocol::get(c"QLPreviewItem").is_some());
        assert!(AnyProtocol::get(c"QLPreviewPanelDataSource").is_some());
        assert!(AnyProtocol::get(c"QLPreviewPanelDelegate").is_some());
    }
}
