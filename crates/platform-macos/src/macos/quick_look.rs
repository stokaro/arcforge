//! Public QuickLookUI responder, item, data source, and transition delegate.

use std::{
    cell::{Cell, RefCell},
    path::Path,
    ptr,
    sync::Arc,
};

use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, extern_protocol, msg_send};
use objc2_app_kit::{
    NSEvent, NSEventModifierFlags, NSEventType, NSImage, NSPanel, NSResponder, NSView, NSWindow,
    NSWindowDelegate, NSWorkspace,
};
use objc2_foundation::{
    MainThreadMarker, NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize,
    NSString, NSURL,
};
use objc2_uniform_type_identifiers::UTType;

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
        let path = NSString::from_str(path.to_str()?);
        let Some(class) = AnyClass::get(c"QLPreviewPanel") else {
            #[cfg(feature = "native-capture")]
            eprintln!("arcforge quick look: framework class unavailable");
            return None;
        };
        let mtm: MainThreadMarker = window.mtm();
        let item = Item::alloc(mtm).set_ivars(ItemIvars {
            url: NSURL::fileURLWithPath(&path),
            title: NSString::from_str(title),
            _file_lease: lease,
        });
        // SAFETY: Item uses the NSObject initializer, after initializing ivars.
        let item: Retained<Item> = unsafe { msg_send![super(item), init] };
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
