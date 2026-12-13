//! AppKit owns the gesture and calls a writer only when a file promise is
//! fulfilled. An app or the Dock that takes file URLs instead reads a
//! promised URL, and the opener writes its copy only then. This adapter
//! does not read archive data or stage a file itself.

use std::cell::{Cell, RefCell};
use std::ffi::CStr;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use block2::{DynBlock, RcBlock};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{
    AnyThread, ClassType, DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel,
};
use objc2_app_kit::{
    NSDragOperation, NSDraggingContext, NSDraggingItem, NSDraggingSession, NSDraggingSource,
    NSEvent, NSEventMask, NSEventType, NSFilePromiseProvider, NSFilePromiseProviderDelegate,
    NSPasteboard, NSPasteboardType, NSPasteboardTypeFileURL, NSPasteboardWriting,
    NSPasteboardWritingOptions, NSView, NSWindow, NSWorkspace,
};
use objc2_foundation::{
    MainThreadMarker, NSArray, NSDictionary, NSError, NSLocalizedDescriptionKey, NSObject,
    NSObjectProtocol, NSOperationQueue, NSPoint, NSRect, NSSize, NSString, NSURL,
};
use objc2_uniform_type_identifiers::UTType;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

pub type PromiseWriter = Arc<dyn Fn(&Path) -> Result<(), String> + Send + Sync>;
/// Write the copy an app reads by its file URL and give its path. AppKit
/// may ask more than once; the opener gives the same path each time.
pub type FileOpener = Arc<dyn Fn() -> Result<PathBuf, String> + Send + Sync>;
/// Told when a receiver asks for the promised file's name, which it does
/// only to take the promise.
pub type PromiseClaim = Arc<dyn Fn() + Send + Sync>;

pub struct FilePromise {
    pub name: String,
    pub directory: bool,
    pub write: PromiseWriter,
    pub open: FileOpener,
    pub claimed: PromiseClaim,
}

fn file_url_type() -> &'static NSPasteboardType {
    // SAFETY: AppKit exports this constant string for the process lifetime.
    unsafe { NSPasteboardTypeFileURL }
}

struct ProviderState {
    open: FileOpener,
    directory: bool,
}

define_class!(
    // SAFETY: NSFilePromiseProvider documents subclassing to add pasteboard
    // types. The opener is Send + Sync and immutable after construction.
    #[unsafe(super(NSFilePromiseProvider, NSObject))]
    #[thread_kind = AnyThread]
    #[ivars = ProviderState]
    #[name = "ArcForgeOutboundFilePromiseProvider"]
    struct PromiseProvider;

    unsafe impl NSObjectProtocol for PromiseProvider {}

    unsafe impl NSPasteboardWriting for PromiseProvider {
        #[unsafe(method_id(writableTypesForPasteboard:))]
        fn writable_types(&self, pasteboard: &NSPasteboard) -> Retained<NSArray<NSPasteboardType>> {
            // SAFETY: NSFilePromiseProvider implements this required method
            // of NSPasteboardWriting with this signature.
            let promised: Retained<NSArray<NSPasteboardType>> =
                unsafe { msg_send![super(self), writableTypesForPasteboard: pasteboard] };
            let mut types = promised.to_vec();
            types.push(file_url_type().retain());
            NSArray::from_retained_slice(&types)
        }

        #[unsafe(method(writingOptionsForType:pasteboard:))]
        fn writing_options(
            &self,
            kind: &NSPasteboardType,
            pasteboard: &NSPasteboard,
        ) -> NSPasteboardWritingOptions {
            if kind.isEqualToString(file_url_type()) {
                // Written only when a receiver reads it.
                NSPasteboardWritingOptions::Promised
            } else if NSFilePromiseProvider::class()
                .instance_method(sel!(writingOptionsForType:pasteboard:))
                .is_some()
            {
                // SAFETY: The superclass implements this optional method, as
                // checked above, with this signature.
                unsafe {
                    msg_send![super(self), writingOptionsForType: kind, pasteboard: pasteboard]
                }
            } else {
                NSPasteboardWritingOptions::empty()
            }
        }

        #[unsafe(method_id(pasteboardPropertyListForType:))]
        fn property_list(&self, kind: &NSPasteboardType) -> Option<Retained<AnyObject>> {
            if !kind.isEqualToString(file_url_type()) {
                // SAFETY: NSFilePromiseProvider implements this required
                // method of NSPasteboardWriting with this signature.
                return unsafe { msg_send![super(self), pasteboardPropertyListForType: kind] };
            }
            // The receiver waits for the URL, so the copy is written now.
            self.file_url()
        }
    }
);

struct PromiseState {
    item: FilePromise,
    queue: Retained<NSOperationQueue>,
}

define_class!(
    // SAFETY: NSObject has no subclass invariants. The writer is Send + Sync
    // and both its name and operation queue are immutable after construction.
    #[unsafe(super(NSObject))]
    #[thread_kind = AnyThread]
    #[ivars = PromiseState]
    #[name = "ArcForgeOutboundFilePromiseDelegate"]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSFilePromiseProviderDelegate for Delegate {
        #[unsafe(method_id(filePromiseProvider:fileNameForType:))]
        fn name(&self, _: &NSFilePromiseProvider, _: &NSString) -> Retained<NSString> {
            // Asked before the drag ends, unlike the write on the queue.
            (self.ivars().item.claimed)();
            NSString::from_str(&self.ivars().item.name)
        }

        #[unsafe(method_id(operationQueueForFilePromiseProvider:))]
        fn queue(&self, _: &NSFilePromiseProvider) -> Retained<NSOperationQueue> {
            self.ivars().queue.clone()
        }

        #[unsafe(method(filePromiseProvider:writePromiseToURL:completionHandler:))]
        fn write(
            &self,
            _: &NSFilePromiseProvider,
            url: &NSURL,
            done: &DynBlock<dyn Fn(*mut NSError)>,
        ) {
            let result = if url.isFileURL() {
                // SAFETY: Foundation supplies the live URL's NUL-terminated
                // native spelling throughout this callback.
                let bytes =
                    unsafe { CStr::from_ptr(url.fileSystemRepresentation().as_ptr()) }.to_bytes();
                let path = Path::new(std::ffi::OsStr::from_bytes(bytes));
                (self.ivars().item.write)(path)
            } else {
                Err("The drop destination did not provide a file URL.".into())
            };

            let error = result.err().map(|message| {
                let description = NSString::from_str(&message);
                // SAFETY: The NSError user-info dictionary contains the
                // documented localized description string.
                unsafe {
                    let value: &AnyObject = description.as_ref();
                    let info = NSDictionary::from_slices(&[NSLocalizedDescriptionKey], &[value]);
                    NSError::errorWithDomain_code_userInfo(
                        &NSString::from_str("com.stokaro.arcforge.file-drop"),
                        1,
                        Some(&info),
                    )
                }
            });
            done.call((error.as_ref().map_or(std::ptr::null_mut(), |error| {
                Retained::as_ptr(error).cast_mut()
            }),));
        }
    }
);

impl PromiseProvider {
    fn file_url(&self) -> Option<Retained<AnyObject>> {
        let path = (self.ivars().open)().ok()?;
        let url = NSURL::fileURLWithPath_isDirectory(
            &NSString::from_str(path.to_str()?),
            self.ivars().directory,
        );
        url.pasteboardPropertyListForType(file_url_type())
    }
}

type Ended = Box<dyn FnOnce(bool)>;

#[derive(Default)]
struct DragState {
    ended: Cell<bool>,
    /// Told whether the receiver took the drop.
    done: RefCell<Option<Ended>>,
}

define_class!(
    // SAFETY: NSObject has no subclass invariants. AppKit calls this
    // session's source on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = DragState]
    #[name = "ArcForgeOutboundDragSource"]
    struct DragSource;

    unsafe impl NSObjectProtocol for DragSource {}

    unsafe impl NSDraggingSource for DragSource {
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn operation(&self, _: &NSDraggingSession, context: NSDraggingContext) -> NSDragOperation {
            if context == NSDraggingContext::OutsideApplication {
                // Finder copies. The Dock and apps that open a dropped file
                // ask for the generic operation, which has no copy badge.
                NSDragOperation::Copy | NSDragOperation::Generic
            } else {
                NSDragOperation::empty()
            }
        }

        #[unsafe(method(draggingSession:endedAtPoint:operation:))]
        fn ended(&self, _: &NSDraggingSession, _: NSPoint, operation: NSDragOperation) {
            self.ivars().ended.set(true);
            if let Some(done) = self.ivars().done.take() {
                done(!operation.is_empty());
            }
        }
    }
);

pub struct ArchiveDrag {
    view: Weak<NSView>,
    window: Weak<NSWindow>,
    event: Rc<RefCell<Option<Retained<NSEvent>>>>,
    monitor: Retained<AnyObject>,
    source: Option<Retained<DragSource>>,
}

impl ArchiveDrag {
    /// Record the real AppKit event even when the renderer has reported that
    /// the mouse left its client area. All captured events still reach AppKit.
    pub fn attach<W: HasWindowHandle + ?Sized>(
        window: &W,
        wake: impl Fn() + 'static,
    ) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let handle = window.window_handle().ok()?;
        let RawWindowHandle::AppKit(raw) = handle.as_raw() else {
            return None;
        };
        // SAFETY: raw-window-handle lends the live AppKit view on the main thread.
        let view = unsafe { raw.ns_view.cast::<NSView>().as_ref() };
        let window = Weak::new(&*view.window()?);
        let owner = window.clone();
        let event = Rc::new(RefCell::new(None));
        let current = event.clone();
        let handler = RcBlock::new(move |incoming: std::ptr::NonNull<NSEvent>| {
            // SAFETY: AppKit hands the monitor its live event on the main thread.
            let event = unsafe { incoming.as_ref() };
            if matches!(
                event.r#type(),
                NSEventType::LeftMouseDown | NSEventType::LeftMouseUp
            ) {
                current.borrow_mut().take();
            } else if owner
                .load()
                .zip(event.window(mtm))
                .is_some_and(|(owner, window)| owner == window)
            {
                current.replace(Some(event.retain()));
                wake();
            }
            incoming.as_ptr()
        });
        // SAFETY: The callback returns the same valid event. Drop unregisters it.
        let monitor = unsafe {
            NSEvent::addLocalMonitorForEventsMatchingMask_handler(
                NSEventMask::LeftMouseDown
                    | NSEventMask::LeftMouseDragged
                    | NSEventMask::LeftMouseUp,
                &handler,
            )
        }?;
        Some(Self {
            view: Weak::new(view),
            window,
            event,
            monitor,
            source: None,
        })
    }

    pub fn has_outside_drag(&self) -> bool {
        if self
            .source
            .as_ref()
            .is_some_and(|source| !source.ivars().ended.get())
            || NSEvent::pressedMouseButtons() & 1 == 0
        {
            return false;
        }
        let event = self.event.borrow();
        self.window
            .load()
            .zip(event.as_ref())
            .is_some_and(|(window, _)| {
                let point = NSEvent::mouseLocation();
                let frame = window.frame();
                point.x < frame.origin.x
                    || point.x >= frame.origin.x + frame.size.width
                    || point.y < frame.origin.y
                    || point.y >= frame.origin.y + frame.size.height
            })
    }

    /// Hand off a still-held drag from the workspace to the platform.
    /// `ended` learns whether the receiver took the drop, once AppKit ends
    /// a drag that started.
    pub fn start(
        &mut self,
        promises: Vec<FilePromise>,
        wake: impl Fn() + 'static,
        ended: impl FnOnce(bool) + 'static,
    ) -> bool {
        let Some(mtm) = MainThreadMarker::new() else {
            return false;
        };
        if promises.is_empty() || !self.has_outside_drag() {
            return false;
        }
        let (Some(view), Some(event)) = (self.view.load(), self.event.borrow_mut().take()) else {
            return false;
        };

        let queue = NSOperationQueue::new();
        queue.setMaxConcurrentOperationCount(1);
        let mouse = NSEvent::mouseLocation();
        let Some(window) = self.window.load() else {
            return false;
        };
        let point = view.convertPoint_fromView(window.convertPointFromScreen(mouse), None);
        let mut items = Vec::with_capacity(promises.len());
        for (index, item) in promises.into_iter().enumerate() {
            let identifier = if item.directory {
                "public.folder"
            } else {
                "public.data"
            };
            let Some(fallback) = UTType::typeWithIdentifier(&NSString::from_str(identifier)) else {
                return false;
            };
            let content_type = (!item.directory)
                .then(|| Path::new(&item.name).extension()?.to_str())
                .flatten()
                .and_then(|extension| {
                    UTType::typeWithFilenameExtension(&NSString::from_str(extension))
                })
                .filter(|kind| !kind.isDynamic() && kind.conformsToType(&fallback))
                .unwrap_or(fallback);
            let icon = NSWorkspace::sharedWorkspace().iconForContentType(&content_type);
            let opener = ProviderState {
                open: item.open.clone(),
                directory: item.directory,
            };
            let delegate = Delegate::alloc().set_ivars(PromiseState {
                item,
                queue: queue.clone(),
            });
            // SAFETY: Initialize NSObject after installing the Rust fields.
            let delegate: Retained<Delegate> = unsafe { msg_send![super(delegate), init] };
            let delegate_object: &ProtocolObject<dyn NSFilePromiseProviderDelegate> =
                ProtocolObject::from_ref(&*delegate);
            let provider = PromiseProvider::alloc().set_ivars(opener);
            // SAFETY: Run the superclass's designated initializer after
            // installing the Rust fields; the delegate outlives the call.
            let provider: Retained<PromiseProvider> = unsafe {
                msg_send![
                    super(provider),
                    initWithFileType: &*content_type.identifier(),
                    delegate: delegate_object
                ]
            };
            // SAFETY: userInfo retains our own delegate until AppKit disposes
            // this provider. The delegate has no owning reference back.
            unsafe { provider.setUserInfo(Some(delegate.as_ref())) };
            let drag = NSDraggingItem::initWithPasteboardWriter(
                NSDraggingItem::alloc(),
                ProtocolObject::from_ref(&*provider),
            );
            let offset = index.min(4) as f64 * 4.0;
            // SAFETY: The drag image is a live NSImage valid as frame contents.
            unsafe {
                drag.setDraggingFrame_contents(
                    NSRect::new(
                        NSPoint::new(point.x - 16.0 + offset, point.y - 16.0 - offset),
                        NSSize::new(32.0, 32.0),
                    ),
                    Some(icon.as_ref()),
                );
            }
            items.push(drag);
        }
        let source = DragSource::alloc(mtm).set_ivars(DragState {
            ended: Cell::new(false),
            done: RefCell::new(Some(Box::new(ended))),
        });
        // SAFETY: Initialize NSObject after installing the Rust fields.
        let source: Retained<DragSource> = unsafe { msg_send![super(source), init] };
        let session = view.beginDraggingSessionWithItems_event_source(
            &NSArray::from_retained_slice(&items),
            &event,
            ProtocolObject::from_ref(&*source),
        );
        session.setAnimatesToStartingPositionsOnCancelOrFail(true);
        self.source = Some(source);
        wake();
        true
    }
}

impl Drop for ArchiveDrag {
    fn drop(&mut self) {
        // SAFETY: this is the live token obtained at attach, on the main thread.
        unsafe { NSEvent::removeMonitor(&self.monitor) };
    }
}
