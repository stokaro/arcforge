//! AppKit owns the gesture and calls a writer only when a file promise is
//! fulfilled. An app or the Dock that takes file URLs instead reads the
//! URL of a second dragging item, and the opener writes its copy only then.
//! AppKit gives no public way to add a lazily written type to a file
//! promise provider: it never asks the provider for one, so that item is a
//! pasteboard item with a data provider. This adapter does not read
//! archive data or stage a file itself.
//!
//! The Dock takes both items of a drop on an app's icon: it reads the file
//! URL and asks for the promise in the user's temporary folder, then opens
//! both files in the app. A promise into that folder is refused, so the app
//! opens only the copy it read, and a drop that ends with the generic
//! operation, as the Dock's does, is not one where Finder took the promise.

use std::cell::{Cell, RefCell};
use std::ffi::CStr;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use block2::{DynBlock, RcBlock};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{AnyThread, DefinedClass, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::{
    NSDragOperation, NSDraggingContext, NSDraggingItem, NSDraggingSession, NSDraggingSource,
    NSEvent, NSEventMask, NSEventType, NSFilePromiseProvider, NSFilePromiseProviderDelegate,
    NSPasteboard, NSPasteboardItem, NSPasteboardItemDataProvider, NSPasteboardType,
    NSPasteboardTypeFileURL, NSPasteboardWritingOptions, NSView, NSWindow, NSWorkspace,
};
use objc2_foundation::{
    MainThreadMarker, NSArray, NSCocoaErrorDomain, NSDictionary, NSError, NSFileManager,
    NSLocalizedDescriptionKey, NSObject, NSObjectProtocol, NSOperationQueue, NSPoint, NSRect,
    NSSize, NSString, NSURL,
};
use objc2_uniform_type_identifiers::UTType;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// Write the supplied path. The second argument says the destination
/// assigned a different filename than the source offered.
pub type PromiseWriter = Arc<dyn Fn(&Path, bool) -> Result<PromiseDelivery, String> + Send + Sync>;

pub enum PromiseDelivery {
    Written,
    Cancelled,
}
/// Write the copy an app reads by its file URL and give its path. AppKit
/// may ask more than once; the opener gives the same path each time.
pub type FileOpener = Arc<dyn Fn() -> Result<PathBuf, String> + Send + Sync>;
/// Told, as the drag ends, that a receiver asked for the promised file's
/// name, which it does only to take the promise. The Dock asks as well but
/// gets the file URL, so a drop that ends with its generic operation is not
/// told.
pub type PromiseClaim = Arc<dyn Fn() + Send + Sync>;

pub struct FilePromise {
    pub name: String,
    pub directory: bool,
    pub write: PromiseWriter,
    /// `None` offers apps and the Dock nothing: only Finder takes the item.
    pub open: Option<FileOpener>,
    pub immediate: Option<PathBuf>,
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
    // SAFETY: NSObject has no subclass invariants. The opener is Send +
    // Sync and immutable after construction.
    #[unsafe(super(NSObject))]
    #[thread_kind = AnyThread]
    #[ivars = ProviderState]
    #[name = "ArcForgeOutboundFileURLProvider"]
    struct UrlProvider;

    unsafe impl NSObjectProtocol for UrlProvider {}

    unsafe impl NSPasteboardItemDataProvider for UrlProvider {
        #[unsafe(method(pasteboard:item:provideDataForType:))]
        fn provide(
            &self,
            _: Option<&NSPasteboard>,
            item: &NSPasteboardItem,
            kind: &NSPasteboardType,
        ) {
            if !kind.isEqualToString(file_url_type()) {
                return;
            }
            // The receiver waits for the URL, so the copy is written now.
            // A failed write leaves the type empty, and the receiver
            // finds no file.
            let Some(url) = self.file_url() else {
                return;
            };
            item.setString_forType(&url, kind);
        }
    }
);

impl UrlProvider {
    fn file_url(&self) -> Option<Retained<NSString>> {
        let path = (self.ivars().open)().ok()?;
        NSURL::fileURLWithPath_isDirectory(
            &NSString::from_str(path.to_str()?),
            self.ivars().directory,
        )
        .absoluteString()
    }
}

// The single item keeps the provider's promise types first. AppKit gets
// a URL string at pasteboard write time, never a request to create a copy.
define_class!(
    // SAFETY: The provider is initialized with its usual type and delegate.
    // The extra immutable URL is detached from the archive and the UI.
    #[unsafe(super(NSFilePromiseProvider))]
    #[thread_kind = AnyThread]
    #[ivars = Retained<NSString>]
    #[name = "ArcForgeReadyPromise"]
    struct ReadyPromise;

    impl ReadyPromise {
        #[unsafe(method_id(writableTypesForPasteboard:))]
        fn types(&self, board: &NSPasteboard) -> Retained<NSArray<NSPasteboardType>> {
            // SAFETY: Exact NSPasteboardWriting superclass method signature.
            let types: Retained<NSArray<NSPasteboardType>> = unsafe { msg_send![super(self), writableTypesForPasteboard: board] };
            types.arrayByAddingObject(file_url_type())
        }

        #[unsafe(method(writingOptionsForType:pasteboard:))]
        fn options(&self, kind: &NSPasteboardType, board: &NSPasteboard) -> NSPasteboardWritingOptions {
            if kind.isEqualToString(file_url_type()) {
                return NSPasteboardWritingOptions::empty();
            }
            // SAFETY: Preserve AppKit's own options for all other types.
            unsafe { msg_send![super(self), writingOptionsForType: kind, pasteboard: board] }
        }

        #[unsafe(method_id(pasteboardPropertyListForType:))]
        fn property(&self, kind: &NSPasteboardType) -> Option<Retained<AnyObject>> {
            if kind.isEqualToString(file_url_type()) {
                eprintln!("TRIAL writing immediate public.file-url");
                Some(Retained::into_super(Retained::into_super(self.ivars().clone())))
            } else {
                // SAFETY: Exact NSPasteboardWriting superclass method signature.
                unsafe { msg_send![super(self), pasteboardPropertyListForType: kind] }
            }
        }
    }
);

struct PromiseState {
    item: FilePromise,
    queue: Retained<NSOperationQueue>,
    /// A receiver asked for the file's name.
    asked: Arc<AtomicBool>,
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
            // Finder asks before the drag ends, unlike the write on the
            // queue; the drag's end decides whether this was Finder.
            self.ivars().asked.store(true, Ordering::Release);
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
                eprintln!(
                    "TRIAL promise requested in temp={}",
                    in_temporary_folder(path)
                );
                if in_temporary_folder(path) {
                    // The Dock: its app opens the copy it read by URL, or,
                    // for a drag that offers apps nothing, no file at all.
                    let refused = cancelled_promise_error();
                    done.call((Retained::as_ptr(&refused).cast_mut(),));
                    return;
                }
                let requested = NSString::from_str(&self.ivars().item.name)
                    .precomposedStringWithCanonicalMapping();
                let renamed = url.lastPathComponent().is_some_and(|assigned| {
                    !assigned
                        .precomposedStringWithCanonicalMapping()
                        .isEqualToString(&requested)
                });
                (self.ivars().item.write)(path, renamed)
            } else {
                Err("The drop destination did not provide a file URL.".into())
            };

            let error = match result {
                Ok(PromiseDelivery::Written) => None,
                Ok(PromiseDelivery::Cancelled) => Some(cancelled_promise_error()),
                Err(message) => {
                    let description = NSString::from_str(&message);
                    // SAFETY: The NSError user-info dictionary contains the
                    // documented localized description string.
                    Some(unsafe {
                        let value: &AnyObject = description.as_ref();
                        let info =
                            NSDictionary::from_slices(&[NSLocalizedDescriptionKey], &[value]);
                        NSError::errorWithDomain_code_userInfo(
                            &NSString::from_str("com.stokaro.arcforge.file-drop"),
                            1,
                            Some(&info),
                        )
                    })
                }
            };
            done.call((error.as_ref().map_or(std::ptr::null_mut(), |error| {
                Retained::as_ptr(error).cast_mut()
            }),));
        }
    }
);

type Ended = Box<dyn FnOnce(bool)>;

/// Foundation's NSUserCancelledError, whose feature this crate does not
/// enable.
const USER_CANCELLED: isize = 3072;

fn cancelled_promise_error() -> Retained<NSError> {
    // SAFETY: Foundation exports the domain for the process lifetime, and
    // the error uses no user info. Finder dismisses a canceled promise.
    unsafe { NSError::errorWithDomain_code_userInfo(NSCocoaErrorDomain, USER_CANCELLED, None) }
}

/// Whether a promise destination is directly in a user's temporary folder,
/// where the Dock asks for promised files. The Dock names its own folder,
/// which is not a sandboxed ArcForge's, so any folder of that form counts.
fn in_temporary_folder(path: &Path) -> bool {
    let Some(parent) = path.parent() else {
        return false;
    };
    let parent = parent
        .canonicalize()
        .unwrap_or_else(|_| parent.to_path_buf());
    user_temporary_folder(&parent)
        || temporary_folder().is_some_and(|folder| directly_in(path, &folder))
}

/// Whether `folder` has the form of the temporary folder macOS gives each
/// user: /private/var/folders/<bucket>/<user>/T.
fn user_temporary_folder(folder: &Path) -> bool {
    use std::path::Component::{Normal, RootDir};
    let parts = folder.components().collect::<Vec<_>>();
    let parts = match parts.as_slice() {
        [RootDir, Normal(private), rest @ ..] if *private == "private" => rest,
        [RootDir, rest @ ..] => rest,
        _ => return false,
    };
    matches!(parts, [Normal(var), Normal(folders), Normal(_), Normal(_), Normal(t)]
        if *var == "var" && *folders == "folders" && *t == "T")
}

/// ArcForge's own temporary folder, which outside the sandbox is the one
/// the Dock uses.
fn temporary_folder() -> Option<PathBuf> {
    let url = NSFileManager::defaultManager().temporaryDirectory();
    // SAFETY: Foundation supplies the live URL's NUL-terminated native
    // spelling while `url` is alive.
    let bytes = unsafe { CStr::from_ptr(url.fileSystemRepresentation().as_ptr()) }.to_bytes();
    Some(PathBuf::from(std::ffi::OsStr::from_bytes(bytes))).filter(|path| path.is_absolute())
}

/// Whether `path` names an item directly inside `folder`, with links in
/// either resolved: the Dock names /var for /private/var.
fn directly_in(path: &Path, folder: &Path) -> bool {
    let parent = path.parent().and_then(|parent| parent.canonicalize().ok());
    parent.is_some() && parent == folder.canonicalize().ok()
}

/// Whether a drop that ended with `operation` let Finder take the promises
/// whose names were asked. The Dock opens files with the generic operation
/// and gets the copies it read by URL.
fn finder_took_promises(operation: NSDragOperation) -> bool {
    !operation.is_empty() && operation != NSDragOperation::Generic
}

/// Tell the claim of each promise whose name was asked, when Finder took
/// them.
fn claim_taken_promises(operation: NSDragOperation, claims: &[(Arc<AtomicBool>, PromiseClaim)]) {
    if finder_took_promises(operation) {
        for (asked, claimed) in claims {
            if asked.load(Ordering::Acquire) {
                claimed();
            }
        }
    }
}

#[derive(Default)]
struct DragState {
    ended: Cell<bool>,
    /// Told whether the receiver took the drop.
    done: RefCell<Option<Ended>>,
    /// Each promise's asked flag and claim.
    claims: Vec<(Arc<AtomicBool>, PromiseClaim)>,
    /// The file URL items' data providers, kept for the whole session:
    /// a pasteboard item does not document that it keeps its provider.
    #[expect(dead_code, reason = "held only to keep the providers alive")]
    providers: Vec<Retained<UrlProvider>>,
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
            eprintln!("TRIAL operation={:?}", operation);
            self.ivars().ended.set(true);
            claim_taken_promises(operation, &self.ivars().claims);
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
        let total = promises.len();
        let ready = promises.iter().filter(|item| item.immediate.is_some()).count();
        let mut items = Vec::with_capacity(promises.len() * 2);
        let mut providers = Vec::with_capacity(promises.len());
        let mut claims = Vec::with_capacity(promises.len());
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
            let url_provider = item.open.clone().map(|open| {
                let provider = UrlProvider::alloc().set_ivars(ProviderState {
                    open,
                    directory: item.directory,
                });
                // SAFETY: Initialize NSObject after installing the Rust fields.
                let provider: Retained<UrlProvider> = unsafe { msg_send![super(provider), init] };
                provider
            });
            let asked = Arc::new(AtomicBool::new(false));
            claims.push((asked.clone(), item.claimed.clone()));
            let delegate = Delegate::alloc().set_ivars(PromiseState {
                item,
                queue: queue.clone(),
                asked,
            });
            // SAFETY: Initialize NSObject after installing the Rust fields.
            let delegate: Retained<Delegate> = unsafe { msg_send![super(delegate), init] };
            let delegate_object: &ProtocolObject<dyn NSFilePromiseProviderDelegate> =
                ProtocolObject::from_ref(&*delegate);
            let provider = if let Some(path) = delegate.ivars().item.immediate.as_ref() {
                let Some(url) = path.to_str().and_then(|path| {
                    NSURL::fileURLWithPath_isDirectory(&NSString::from_str(path), false)
                        .absoluteString()
                }) else {
                    return false;
                };
                let promise = ReadyPromise::alloc().set_ivars(url);
                // SAFETY: Invoke the required designated initializer with the same delegate.
                let initialized: Retained<ReadyPromise> = unsafe {
                    msg_send![super(promise), initWithFileType: &*content_type.identifier(), delegate: delegate_object]
                };
                Retained::into_super(initialized)
            } else {
                NSFilePromiseProvider::initWithFileType_delegate(
                    NSFilePromiseProvider::alloc(),
                    &content_type.identifier(),
                    delegate_object,
                )
            };
            // SAFETY: userInfo retains our own delegate until AppKit disposes
            // this provider. The delegate has no owning reference back.
            unsafe { provider.setUserInfo(Some(delegate.as_ref())) };
            let drag = NSDraggingItem::initWithPasteboardWriter(
                NSDraggingItem::alloc(),
                ProtocolObject::from_ref(&*provider),
            );
            let offset = index.min(4) as f64 * 4.0;
            let frame = NSRect::new(
                NSPoint::new(point.x - 16.0 + offset, point.y - 16.0 - offset),
                NSSize::new(32.0, 32.0),
            );
            // SAFETY: The drag image is a live NSImage valid as frame contents.
            unsafe { drag.setDraggingFrame_contents(frame, Some(icon.as_ref())) };
            items.push(drag);
            if let Some(url_provider) = url_provider {
                // Its own item, so an app that reads file URLs finds one; it
                // has no image of its own, and Finder takes the promise.
                let url_item = NSPasteboardItem::new();
                if !url_item.setDataProvider_forTypes(
                    ProtocolObject::from_ref(&*url_provider),
                    &NSArray::from_slice(&[file_url_type()]),
                ) {
                    return false;
                }
                let url_drag = NSDraggingItem::initWithPasteboardWriter(
                    NSDraggingItem::alloc(),
                    ProtocolObject::from_ref(&*url_item),
                );
                // SAFETY: An empty frame contents is valid.
                unsafe { url_drag.setDraggingFrame_contents(frame, None) };
                items.push(url_drag);
                providers.push(url_provider);
            }
        }
        let source = DragSource::alloc(mtm).set_ivars(DragState {
            ended: Cell::new(false),
            done: RefCell::new(Some(Box::new(ended))),
            claims,
            providers,
        });
        // SAFETY: Initialize NSObject after installing the Rust fields.
        let source: Retained<DragSource> = unsafe { msg_send![super(source), init] };
        eprintln!("PROBE promised={total} ready={ready} dragging={}", items.len());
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_file_directly_in_the_folder_is_in_it() {
        let folder = tempfile::tempdir().unwrap();
        let nested = folder.path().join("nested");
        std::fs::create_dir(&nested).unwrap();
        assert!(directly_in(&folder.path().join("Notes.txt"), folder.path()));
        assert!(!directly_in(&nested.join("Notes.txt"), folder.path()));
        assert!(!directly_in(&folder.path().join("Notes.txt"), &nested));
    }

    #[test]
    fn a_folder_named_through_a_link_is_the_same_folder() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("folder");
        std::fs::create_dir(&folder).unwrap();
        let link = root.path().join("link");
        std::os::unix::fs::symlink(&folder, &link).unwrap();
        assert!(directly_in(&link.join("Notes.txt"), &folder));
        assert!(directly_in(&folder.join("Notes.txt"), &link));
    }

    #[test]
    fn a_file_in_a_users_temporary_folder_is_refused_and_one_below_it_is_not() {
        // The Dock names /var, which links to /private/var.
        for folder in [
            "/private/var/folders/h1/3fttc54x7z3g2knkcdc1ckch0000gn/T",
            "/var/folders/jn/h2s6tv791h76hrvb66f711gm0000gn/T",
        ] {
            assert!(user_temporary_folder(Path::new(folder)), "{folder}");
        }
        for folder in [
            "/private/var/folders/h1/3fttc54x7z3g2knkcdc1ckch0000gn/T/TemporaryItems",
            "/private/var/folders/h1/3fttc54x7z3g2knkcdc1ckch0000gn/C",
            "/private/var/folders/h1/T",
            "/Users/someone/Library/Containers/app/Data/tmp",
            "/Users/someone/Desktop",
        ] {
            assert!(!user_temporary_folder(Path::new(folder)), "{folder}");
        }
        let own = temporary_folder().unwrap();
        assert!(own.is_absolute() && own.is_dir(), "{own:?}");
        assert!(in_temporary_folder(&own.join("Notes.txt")));
        assert!(!in_temporary_folder(&own.join("Folder").join("Notes.txt")));
    }

    #[test]
    fn only_finders_drop_claims_the_promises_whose_names_were_asked() {
        let told = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let claim = |asked: bool| {
            let told = told.clone();
            let claimed: PromiseClaim = Arc::new(move || {
                told.fetch_add(1, Ordering::SeqCst);
            });
            (Arc::new(AtomicBool::new(asked)), claimed)
        };
        let claims = [claim(true), claim(false), claim(true)];
        for (operation, expected) in [
            (NSDragOperation::empty(), 0),
            (NSDragOperation::Generic, 0),
            (NSDragOperation::Copy, 2),
        ] {
            told.store(0, Ordering::SeqCst);
            claim_taken_promises(operation, &claims);
            assert_eq!(told.load(Ordering::SeqCst), expected, "{operation:?}");
        }
    }
}
