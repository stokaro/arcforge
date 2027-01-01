//! The AppKit window of a [`Form`]: ArcForge Settings, Activity and New
//! Archive.
//!
//! [`FormHost`] is the delegate, data source and action target of every view
//! in the window. It keeps the last form only to know what the user sees;
//! the workspace answers each event with a new one. `page.rs` builds and
//! lays out the rows of a page, `table.rs` the tables. See ../../README.md.

use std::path::PathBuf;
use std::ptr::NonNull;

use arcforge_form::{Form, FormEvent};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSControl, NSDragOperation, NSDraggingInfo, NSEvent,
    NSEventModifierFlags, NSEventType, NSModalResponseCancel, NSPasteboardTypeFileURL, NSTableView,
    NSTextView, NSView, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{MainThreadMarker, NSIndexSet, NSPoint, NSRect, NSSize, NSString, NSURL};
use raw_window_handle::{
    AppKitWindowHandle, HandleError, HasWindowHandle, RawWindowHandle, WindowHandle,
};

mod blocks;
mod host;
mod page;
mod parts;
mod password;
mod root;
mod table;

use host::FormHost;

/// The tag of the list of pages. Every other control has its row's key,
/// which is never negative.
const PAGES_TAG: isize = -1;

/// A modeless AppKit window that shows a [`Form`] with native controls.
///
/// It belongs to the main thread. The window is released with this handle,
/// and dropping the handle closes it. `notify` runs on the main thread,
/// never inside a call of this type and never while the window holds a
/// borrow of its state, so it may call [`FormWindow::update`], or drop the
/// handle.
///
/// The handle is a [`HasWindowHandle`]: [`show_alert`](super::show_alert)
/// and [`review_inputs`](super::review_inputs) attach a sheet to this
/// window when they get its raw handle.
pub struct FormWindow {
    host: Retained<FormHost>,
}

impl FormWindow {
    /// Show a window for `form`. It follows the appearance of the window
    /// that holds the `owner` view. `identifier` names the window for
    /// accessibility and for its saved frame.
    ///
    /// With `attached` it is a sheet on that window, which waits until the
    /// form is done. Without a window on screen it stands alone.
    pub fn open(
        owner: Option<RawWindowHandle>,
        identifier: &str,
        form: Form,
        attached: bool,
        notify: impl Fn(FormEvent) + 'static,
    ) -> Result<Self, String> {
        let window = Self::build(owner, identifier, form, attached, Box::new(notify))?;
        window.activate();
        Ok(window)
    }

    /// [`FormWindow::open`] without showing the window, for tests.
    #[doc(hidden)]
    pub fn prepare(
        owner: Option<RawWindowHandle>,
        identifier: &str,
        form: Form,
        notify: impl Fn(FormEvent) + 'static,
    ) -> Result<Self, String> {
        Self::build(owner, identifier, form, false, Box::new(notify))
    }

    fn build(
        owner: Option<RawWindowHandle>,
        identifier: &str,
        form: Form,
        attached: bool,
        notify: Box<dyn Fn(FormEvent)>,
    ) -> Result<Self, String> {
        let mtm = MainThreadMarker::new().ok_or("a form window requires the main thread")?;
        let owner = owner.and_then(|owner| super::alert::owning_window(mtm, owner));
        // A window in the Dock shows no sheet.
        let parent = owner
            .clone()
            .filter(|owner| attached && owner.isVisible() && !owner.isMiniaturized());
        let host = FormHost::new(mtm, identifier, form, parent, notify);
        host.build_window(owner.as_deref(), identifier);
        Ok(Self { host })
    }

    /// Show `form` in place of the one on screen.
    pub fn update(&self, form: Form) {
        self.host.update(form);
    }

    /// Bring the window to the front, opening it again if it was closed.
    pub fn activate(&self) {
        self.host.ivars().open.set(true);
        match &self.host.ivars().parent {
            Some(parent) if self.window().sheetParent().is_none() => {
                parent.beginSheet_completionHandler(self.window(), None);
            }
            _ => self.window().makeKeyAndOrderFront(None),
        }
    }

    pub fn is_visible(&self) -> bool {
        self.window().isVisible()
    }

    /// Close the window, and the sheet on it. [`FormEvent::Closed`] is only
    /// for a user who closes it. A text edit that had not ended is reported
    /// after this call.
    pub fn close(&self) {
        if self.host.ivars().open.replace(false) {
            self.host.keep_edits();
        }
        end_sheet(self.window());
        self.host.clear_password();
        self.host.leave_parent();
        self.window().close();
    }

    /// The window, for a sheet of the shell.
    pub(crate) fn window(&self) -> &NSWindow {
        self.host.window()
    }
}

impl Drop for FormWindow {
    fn drop(&mut self) {
        self.close();
    }
}

impl FormWindow {
    /// Show the last lines of the text below a list, for a capture of them.
    #[cfg(feature = "native-capture")]
    pub fn show_detail_end(&self) {
        for pane in self.host.shown().iter().flat_map(|shown| shown.panes()) {
            pane.show_detail_end();
        }
    }

    /// The number of the window in the window server, for a capture of it.
    pub fn window_number(&self) -> Option<u32> {
        u32::try_from(self.window().windowNumber())
            .ok()
            .filter(|number| *number != 0)
    }
}

impl HasWindowHandle for FormWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let view = self
            .window()
            .contentView()
            .ok_or(HandleError::Unavailable)?;
        let handle = AppKitWindowHandle::new(NonNull::from(&*view).cast());
        // SAFETY: The handle names the window's content view. The window
        // retains it, and `retired` keeps a replaced one, for the life of
        // `self`, which the returned handle borrows.
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::AppKit(handle)) })
    }
}

/// Dismiss the sheet on `window`, as its Cancel button does.
fn end_sheet(window: &NSWindow) -> bool {
    let sheet = window.attachedSheet();
    if let Some(sheet) = &sheet {
        window.endSheet_returnCode(sheet, NSModalResponseCancel);
    }
    sheet.is_some()
}

#[cfg(feature = "native-capture")]
pub(super) fn is_form(window: &NSWindow) -> bool {
    window.downcast_ref::<FormPanel>().is_some()
}

/// The form window that has the keyboard, itself or through its sheet.
pub(super) fn key_panel(mtm: MainThreadMarker) -> Option<Retained<FormPanel>> {
    let key = NSApplication::sharedApplication(mtm).keyWindow()?;
    // A form can be a sheet itself.
    let key = match key.downcast::<FormPanel>() {
        Ok(panel) => return Some(panel),
        Err(key) => key,
    };
    key.sheetParent()
        .unwrap_or(key)
        .downcast::<FormPanel>()
        .ok()
}

/// Whether a form window is on screen, so that File > Close applies to it.
pub(super) fn any_visible(mtm: MainThreadMarker) -> bool {
    NSApplication::sharedApplication(mtm)
        .windows()
        .iter()
        .any(|window| window.isVisible() && window.downcast_ref::<FormPanel>().is_some())
}

define_class!(
    // SAFETY: NSWindow allows subclasses. This one is initialized with the
    // designated initializer, has no custom Drop, and adds key handling only.
    #[unsafe(super = NSWindow)]
    #[thread_kind = MainThreadOnly]
    #[ivars = Weak<FormHost>]
    pub(super) struct FormPanel;

    impl FormPanel {
        // SAFETY: The signature matches NSWindow's method. Command-F and
        // Command-W come here before the menu bar, where they belong to
        // the archive.
        #[unsafe(method(performKeyEquivalent:))]
        fn key_equivalent(&self, event: &NSEvent) -> bool {
            // SAFETY: NSWindow implements the overridden method.
            let taken: bool = unsafe { msg_send![super(self), performKeyEquivalent: event] };
            taken || self.window_key(event)
        }

        // SAFETY: The signature matches NSWindow's method, which still
        // handles every event.
        #[unsafe(method(sendEvent:))]
        fn send_event(&self, event: &NSEvent) {
            if matches!(event.r#type(), NSEventType::KeyDown | NSEventType::LeftMouseDown)
                && let Some(host) = self.ivars().load()
            {
                host.user_acted();
            }
            // SAFETY: NSWindow implements the overridden method.
            unsafe { msg_send![super(self), sendEvent: event] }
        }

        // SAFETY: The signature matches NSDraggingDestination, which a window
        // implements for the views in it that take no files.
        #[unsafe(method(draggingEntered:))]
        fn dragging_entered(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            let takes = self.ivars().load().is_some_and(|host| host.takes_files());
            if takes && !dropped_files(info).is_empty() {
                NSDragOperation::Copy
            } else {
                NSDragOperation::None
            }
        }

        // SAFETY: As above.
        #[unsafe(method(performDragOperation:))]
        fn perform_drag(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            let files = dropped_files(info);
            let host = self.ivars().load().filter(|host| host.takes_files());
            match host {
                Some(host) if !files.is_empty() => {
                    host.files_dropped(files);
                    true
                }
                _ => false,
            }
        }

        // SAFETY: AppKit sends Escape and Command-period up the responder
        // chain as this action with an optional sender.
        #[unsafe(method(cancelOperation:))]
        fn cancel(&self, _sender: Option<&AnyObject>) {
            self.cancel_operation();
        }
    }
);

impl FormPanel {
    fn new(
        mtm: MainThreadMarker,
        host: Weak<FormHost>,
        style: NSWindowStyleMask,
    ) -> Retained<Self> {
        let allocated = Self::alloc(mtm).set_ivars(host);
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(720.0, 500.0));
        // SAFETY: This is NSWindow's designated initializer with its
        // documented argument types.
        unsafe {
            msg_send![
                super(allocated),
                initWithContentRect: frame,
                styleMask: style,
                backing: NSBackingStoreType::Buffered,
                defer: false,
            ]
        }
    }

    /// Command-F, Command-W and Command-period.
    fn window_key(&self, event: &NSEvent) -> bool {
        if self.attachedSheet().is_some() {
            return false;
        }
        match command_letter(event).as_deref() {
            Some("\r") => self.ivars().load().is_some_and(|host| host.finish()),
            Some("f") => self.find(),
            Some("w") => {
                self.leave();
                true
            }
            // A text takes this key itself, as it does Escape.
            Some(".") if !self.edits_text() => {
                self.cancel_operation();
                true
            }
            _ => false,
        }
    }

    fn edits_text(&self) -> bool {
        self.firstResponder()
            .is_some_and(|responder| responder.downcast_ref::<NSTextView>().is_some())
    }

    /// Escape, when the view with the keyboard has no use for it.
    fn cancel_operation(&self) {
        if let Some(host) = self.ivars().load() {
            host.cancel();
        }
    }

    /// File > Close, while this window or its sheet has the keyboard.
    pub(super) fn close_from_menu(&self) {
        if !end_sheet(self) {
            self.leave();
        }
    }

    /// Close the window as the user does. A sheet has no close button.
    fn leave(&self) {
        match self.ivars().load() {
            Some(host) => host.dismiss_step(),
            None => self.performClose(None),
        }
    }

    /// Put the keyboard in the search field, if the window has one.
    pub(super) fn find(&self) -> bool {
        self.ivars()
            .load()
            .and_then(|host| host.root()?.search.clone())
            .is_some_and(|field| self.makeFirstResponder(Some(&field)))
    }
}

/// The letter pressed with Command alone. With Command down, AppKit gives
/// the Latin letter of the key on a Cyrillic or Greek layout too.
fn command_letter(event: &NSEvent) -> Option<String> {
    let held = event.modifierFlags()
        & (NSEventModifierFlags::Shift
            | NSEventModifierFlags::Control
            | NSEventModifierFlags::Option
            | NSEventModifierFlags::Command);
    if held != NSEventModifierFlags::Command {
        return None;
    }
    Some(event.characters()?.to_string().to_lowercase())
}

/// The files that are dragged over a window, by their paths. Finder names
/// some by an ID, which the system turns into the path.
fn dropped_files(info: &ProtocolObject<dyn NSDraggingInfo>) -> Vec<PathBuf> {
    // SAFETY: AppKit exports this constant.
    let kind = unsafe { NSPasteboardTypeFileURL };
    let items = info.draggingPasteboard().pasteboardItems();
    items
        .iter()
        .flat_map(|items| items.iter())
        .filter_map(|item| {
            let url = NSURL::URLWithString(&*item.stringForType(kind)?)?;
            url.filePathURL()?.to_file_path()
        })
        .collect()
}

fn text(value: &str) -> Retained<NSString> {
    NSString::from_str(value)
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}

fn view(view: &NSView) -> Retained<NSView> {
    view.retain()
}

/// The tag of the controls of the row with `key`.
fn tag_of(key: u16) -> isize {
    key as isize
}

/// The key of the row that `control` belongs to.
fn row_key(control: &NSControl) -> Option<u16> {
    u16::try_from(control.tag()).ok()
}

/// Select `row` alone, or nothing.
fn select_row(table: &NSTableView, row: Option<usize>) {
    match row {
        Some(row) => {
            table.selectRowIndexes_byExtendingSelection(&NSIndexSet::indexSetWithIndex(row), false)
        }
        // SAFETY: nil is a valid sender.
        None => unsafe { table.deselectAll(None) },
    }
}
