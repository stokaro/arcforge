//! The quit Apple event, which the Dock's Quit, logging out, restarting and
//! other applications (`NSRunningApplication.terminate`, AppleScript) send.
//!
//! AppKit's own handler calls `terminate:`, and winit's application delegate
//! does not answer `applicationShouldTerminate:`, so the process ended at
//! once: without the question about unsaved changes, and without removing
//! its session's temporary folders, which the next start then offered to
//! delete as if ArcForge had crashed. While the shell is attached, the
//! event closes the window as Quit in the menu does, with the same
//! questions; without it, the event terminates as before.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use objc2::rc::Retained;
use objc2::{MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::NSApplication;
use objc2_foundation::{
    MainThreadMarker, NSAppleEventDescriptor, NSAppleEventManager, NSObject, NSObjectProtocol,
};

use super::open_documents::CORE_EVENT_CLASS;

/// `kAEQuitApplication`.
const QUIT_APPLICATION: u32 = u32::from_be_bytes(*b"quit");

/// `kAEQuitReason`, which the system gives with the event.
const QUIT_REASON: u32 = u32::from_be_bytes(*b"why?");
/// The user logs out, restarts or shuts down: `kAEReallyLogOut`,
/// `kAERestart` and `kAEShutDown`, and the ones with their own question.
const SESSION_ENDINGS: [u32; 6] = [
    u32::from_be_bytes(*b"rlgo"),
    u32::from_be_bytes(*b"logo"),
    u32::from_be_bytes(*b"rest"),
    u32::from_be_bytes(*b"rrst"),
    u32::from_be_bytes(*b"shut"),
    u32::from_be_bytes(*b"rsdn"),
];

type Quit = Box<dyn Fn() -> bool>;

thread_local! {
    /// Live windows that can handle an application quit request, newest first.
    static QUIT: RefCell<BTreeMap<u64, Quit>> = const { RefCell::new(BTreeMap::new()) };
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
    /// The last quit event came from the end of the session.
    static SESSION_ENDS: Cell<bool> = const { Cell::new(false) };
    /// The latest route; an older shell's drop leaves a newer one in place.
    static LATEST: Cell<u64> = const { Cell::new(0) };
}

fn ends_the_session(event: &NSAppleEventDescriptor) -> bool {
    // SAFETY: The method takes a four-character code (`unsigned int`) and
    // returns an autoreleased descriptor or nil.
    let reason: Option<Retained<NSAppleEventDescriptor>> =
        unsafe { msg_send![event, attributeDescriptorForKeyword: QUIT_REASON] };
    reason.is_some_and(|reason| {
        // SAFETY: Both take nothing and return a four-character code, zero
        // for a descriptor of another type.
        let codes: [u32; 2] = unsafe {
            [
                msg_send![&*reason, enumCodeValue],
                msg_send![&*reason, typeCodeValue],
            ]
        };
        codes.iter().any(|code| SESSION_ENDINGS.contains(code))
    })
}

/// Whether ArcForge quits because the session ends.
pub(crate) fn session_ends() -> bool {
    SESSION_ENDS.get()
}

/// The user kept ArcForge open, which ends the logging out too.
pub(crate) fn session_goes_on() {
    SESSION_ENDS.set(false);
}

/// One call of [`route`], for [`unroute`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Route(u64);

define_class!(
    // SAFETY: NSObject has no subclass invariants and this class has no
    // ivars or Drop. AppKit dispatches Apple events on the main thread,
    // which MainThreadOnly records.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[name = "ArcForgeQuitTarget"]
    struct QuitTarget;

    // SAFETY: NSObjectProtocol imposes no additional safety requirements.
    unsafe impl NSObjectProtocol for QuitTarget {}

    impl QuitTarget {
        // SAFETY: NSAppleEventManager calls an event handler's selector with
        // the event and its reply descriptor.
        #[unsafe(method(handleQuit:withReplyEvent:))]
        fn quit(&self, event: &NSAppleEventDescriptor, _reply: &NSAppleEventDescriptor) {
            SESSION_ENDS.set(ends_the_session(event));
            // The handler may enqueue into the shell; it does not reenter
            // this slot.
            let taken = QUIT.with(|quit| quit.borrow().values().rev().any(|quit| quit()));
            if !taken {
                NSApplication::sharedApplication(self.mtm()).terminate(None);
            }
        }
    }
);

/// Give quit events to `quit` until [`unroute`]. The handler replaces
/// AppKit's, which it installs while the application finishes launching,
/// before any window exists; the shell attaches later.
pub(super) fn route(mtm: MainThreadMarker, quit: impl Fn() -> bool + 'static) -> Route {
    let route = Route(LATEST.get() + 1);
    LATEST.set(route.0);
    QUIT.with(|slot| slot.borrow_mut().insert(route.0, Box::new(quit)));
    if INSTALLED.replace(true) {
        return route;
    }
    let allocated = QuitTarget::alloc(mtm).set_ivars(());
    // SAFETY: NSObject's designated initializer, after the (empty) Rust
    // ivars were set.
    let target: Retained<QuitTarget> = unsafe { msg_send![super(allocated), init] };
    let manager = NSAppleEventManager::sharedAppleEventManager();
    // SAFETY: The selector is the target's handler, which takes the two
    // descriptors the manager passes. The event class and ID are
    // four-character codes (`unsigned int`). The manager does not retain
    // the handler, so the target is leaked below for the rest of the
    // process.
    unsafe {
        let _: () = msg_send![
            &manager,
            setEventHandler: &*target,
            andSelector: sel!(handleQuit:withReplyEvent:),
            forEventClass: CORE_EVENT_CLASS,
            andEventID: QUIT_APPLICATION
        ];
    }
    std::mem::forget(target);
    route
}

/// Drop this window's route. Other windows can still handle Quit.
pub(super) fn unroute(route: Route) {
    QUIT.with(|slot| slot.borrow_mut().remove(&route.0));
}
