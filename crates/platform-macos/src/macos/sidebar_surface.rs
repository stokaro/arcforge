use objc2::rc::Retained;
use objc2::{MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationDidBecomeActiveNotification,
    NSApplicationDidResignActiveNotification, NSAutoresizingMaskOptions, NSColor,
    NSCompositingOperation, NSRectFillUsingOperation, NSView, NSWindowDidBecomeMainNotification,
    NSWindowDidResignMainNotification,
};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSRect};

define_class!(
    // SAFETY: The view only paints an AppKit color into its own bounds and
    // observes the activation of its owning app and window on the main thread.
    #[unsafe(super = NSView)]
    #[thread_kind = MainThreadOnly]
    struct SidebarSurface;

    impl SidebarSurface {
        #[unsafe(method(drawRect:))]
        fn draw(&self, _dirty: NSRect) {
            // Resolve the color in AppKit's drawing appearance. Resolving it
            // at initialization can retain a light tint when Dark Mode starts.
            const ACTIVE_WINDOW_BACKGROUND_SHARE: f64 = 0.65;
            NSColor::windowBackgroundColor()
                .colorWithAlphaComponent(ACTIVE_WINDOW_BACKGROUND_SHARE)
                .setFill();
            NSRectFillUsingOperation(self.bounds(), NSCompositingOperation::SourceOver);
        }

        #[unsafe(method(viewDidChangeEffectiveAppearance))]
        fn appearance_changed(&self) {
            // SAFETY: Forward the AppKit lifecycle callback to NSView.
            let _: () = unsafe { msg_send![super(self), viewDidChangeEffectiveAppearance] };
            self.setNeedsDisplay(true);
        }

        #[unsafe(method(viewDidMoveToWindow))]
        fn moved(&self) {
            // SAFETY: Forward the lifecycle callback and replace the old
            // subscriptions. AppKit sends these notifications on the main
            // thread. updateActivity: accepts the single notification object.
            unsafe {
                let _: () = msg_send![super(self), viewDidMoveToWindow];
                let center = NSNotificationCenter::defaultCenter();
                center.removeObserver(self);
                if let Some(window) = self.window() {
                    let app = NSApplication::sharedApplication(self.mtm());
                    let update = sel!(updateActivity:);
                    for name in [NSApplicationDidBecomeActiveNotification, NSApplicationDidResignActiveNotification] {
                        center.addObserver_selector_name_object(self, update, Some(name), Some(&app));
                    }
                    for name in [NSWindowDidBecomeMainNotification, NSWindowDidResignMainNotification] {
                        center.addObserver_selector_name_object(self, update, Some(name), Some(&window));
                    }
                }
            }
            self.sync_activity();
        }

        #[unsafe(method(updateActivity:))]
        fn activity_changed(&self, _notification: &NSNotification) {
            self.sync_activity();
        }
    }
);

impl SidebarSurface {
    fn sync_activity(&self) {
        let app = NSApplication::sharedApplication(self.mtm());
        let active = app.isActive() && self.window().is_some_and(|window| window.isMainWindow());
        self.setHidden(!active);
    }
}

/// Temper the native backdrop in the active pane while preserving its desktop
/// tint. When the application is inactive, AppKit draws its own quieter material.
pub(super) fn add_to(effect: &NSView) {
    // SAFETY: Initialize the NSView subclass using the designated initializer.
    let allocated = SidebarSurface::alloc(effect.mtm()).set_ivars(());
    let surface: Retained<SidebarSurface> =
        unsafe { msg_send![super(allocated), initWithFrame: effect.bounds()] };
    surface.setClipsToBounds(true);
    surface.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    effect.addSubview(&surface);
}
