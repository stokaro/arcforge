//! AppKit owns the gesture and calls a writer only when a file promise is
//! fulfilled. This adapter does not read archive data or stage a file.

use std::cell::{Cell, RefCell};
use std::ffi::CStr;
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use block2::{DynBlock, RcBlock};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{AnyThread, DefinedClass, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::{
    NSDragOperation, NSDraggingContext, NSDraggingItem, NSDraggingSession, NSDraggingSource,
    NSEvent, NSEventMask, NSEventType, NSFilePromiseProvider, NSFilePromiseProviderDelegate,
    NSView, NSWindow, NSWorkspace,
};
use objc2_foundation::{
    MainThreadMarker, NSArray, NSDictionary, NSError, NSLocalizedDescriptionKey, NSObject,
    NSObjectProtocol, NSOperationQueue, NSPoint, NSRect, NSSize, NSString, NSURL,
};
use objc2_uniform_type_identifiers::UTType;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

fn trace(message: std::fmt::Arguments<'_>) {
    if cfg!(debug_assertions) && std::env::var_os("ARCFORGE_TRACE_FINDER_DROP").is_some() {
        eprintln!("finder-drop: {message}");
    }
}

pub type PromiseWriter = Arc<dyn Fn(&Path) -> Result<(), String> + Send + Sync>;

pub struct FilePromise {
    pub name: String,
    pub directory: bool,
    pub write: PromiseWriter,
}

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
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSFilePromiseProviderDelegate for Delegate {
        #[unsafe(method_id(filePromiseProvider:fileNameForType:))]
        fn name(&self, _: &NSFilePromiseProvider, _: &NSString) -> Retained<NSString> {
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
            trace(format_args!("writer invoked"));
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
            trace(format_args!("writer completed: {result:?}"));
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

#[derive(Default)]
struct DragState {
    ended: Cell<bool>,
}

define_class!(
    // SAFETY: NSObject has no subclass invariants. AppKit calls this
    // session's source on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = DragState]
    struct DragSource;

    unsafe impl NSObjectProtocol for DragSource {}

    unsafe impl NSDraggingSource for DragSource {
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn operation(&self, _: &NSDraggingSession, context: NSDraggingContext) -> NSDragOperation {
            if context == NSDraggingContext::OutsideApplication {
                NSDragOperation::Copy
            } else {
                NSDragOperation::empty()
            }
        }

        #[unsafe(method(draggingSession:endedAtPoint:operation:))]
        fn ended(&self, _: &NSDraggingSession, _: NSPoint, operation: NSDragOperation) {
            trace(format_args!("session ended: {operation:?}"));
            self.ivars().ended.set(true);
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
                trace(format_args!(
                    "dragged event {:?}, current mouse {:?}, held {}",
                    event.locationInWindow(),
                    NSEvent::mouseLocation(),
                    NSEvent::pressedMouseButtons()
                ));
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
    pub fn start(&mut self, promises: Vec<FilePromise>, wake: impl Fn() + 'static) -> bool {
        let Some(mtm) = MainThreadMarker::new() else {
            return false;
        };
        if promises.is_empty() || !self.has_outside_drag() {
            return false;
        }
        let (Some(view), Some(event)) = (self.view.load(), self.event.borrow_mut().take()) else {
            return false;
        };
        trace(format_args!("starting {} promises", promises.len()));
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
            let delegate = Delegate::alloc().set_ivars(PromiseState {
                item,
                queue: queue.clone(),
            });
            // SAFETY: Initialize NSObject after installing the Rust fields.
            let delegate: Retained<Delegate> = unsafe { msg_send![super(delegate), init] };
            let provider = NSFilePromiseProvider::initWithFileType_delegate(
                NSFilePromiseProvider::alloc(),
                &content_type.identifier(),
                ProtocolObject::from_ref(&*delegate),
            );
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
        let source = DragSource::alloc(mtm).set_ivars(DragState::default());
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
