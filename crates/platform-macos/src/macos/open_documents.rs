//! Open-documents Apple events, which Finder, the Dock, `open -a` and
//! `NSWorkspace` (a Quick Look extension's Open button among them) send
//! instead of passing the files on the command line.

use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};

use objc2::rc::Retained;
use objc2::{ClassType, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationDidUnhideNotification,
    NSApplicationWillFinishLaunchingNotification, NSPasteboard, NSPasteboardTypeFileURL,
};
use objc2_foundation::{
    MainThreadMarker, NSAppleEventDescriptor, NSAppleEventManager, NSBundle, NSData,
    NSNotification, NSNotificationCenter, NSObject, NSObjectProtocol, NSString, NSURL,
    NSURLBookmarkResolutionOptions,
};

use crate::{ListenError, OpenIntent, OpenRequest};

/// A four-character code (`AEEventClass`, `AEEventID`, `AEKeyword`,
/// `DescType`), as the C headers spell it.
const fn code(name: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*name)
}

/// `kCoreEventClass`.
pub(super) const CORE_EVENT_CLASS: u32 = code(b"aevt");
/// `kAEOpenDocuments`.
pub(super) const OPEN_DOCUMENTS: u32 = code(b"odoc");
/// `keyDirectObject`: the event's list of files.
pub(super) const DIRECT_OBJECT: u32 = code(b"----");
/// `typeAEList`.
const LIST: u32 = code(b"list");

type Wake = Arc<dyn Fn() + Send + Sync>;

/// Requests wait here between the Apple event and the next frame.
struct Inbox {
    requests: Vec<OpenRequest>,
    wake: Option<Wake>,
}

static INBOX: Mutex<Inbox> = Mutex::new(Inbox {
    requests: Vec::new(),
    wake: None,
});

static LISTENING: AtomicBool = AtomicBool::new(false);

/// The resolver thread's queue. Every event goes through it, so requests
/// arrive in the order of their events.
static RESOLVER: Mutex<Option<Sender<Pending>>> = Mutex::new(None);

/// One item of an event, as the main thread reads it without touching the
/// file system.
#[derive(Debug, Eq, PartialEq)]
enum Item {
    /// A file URL's path, as the sender spelled it.
    Path(PathBuf),
    /// Finder can put a file ID URL on the Services pasteboard.
    FileReferenceUrl(String),
    /// A bookmark, alias, FSRef or FSSpec record (its type and data), for
    /// the resolver thread.
    Reference { kind: u32, data: Vec<u8> },
    /// A file URL that names no local file.
    Unresolved,
}

/// The files of one event, on their way to the resolver thread.
#[derive(Debug, Default, Eq, PartialEq)]
struct Pending {
    items: Vec<Item>,
    intent: OpenIntent,
    /// ArcForge was active when the event arrived.
    activated: bool,
}

fn inbox() -> std::sync::MutexGuard<'static, Inbox> {
    // Nothing panics while the lock is held; a poisoned queue is still whole.
    INBOX.lock().unwrap_or_else(PoisonError::into_inner)
}

define_class!(
    // SAFETY: NSObject has no subclass invariants and this class has no
    // ivars or Drop. AppKit posts the launch notification and dispatches
    // Apple events on the main thread, which MainThreadOnly records.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[name = "ArcForgeOpenDocumentsTarget"]
    struct OpenDocumentsTarget;

    // SAFETY: NSObjectProtocol imposes no additional safety requirements.
    unsafe impl NSObjectProtocol for OpenDocumentsTarget {}

    impl OpenDocumentsTarget {
        // SAFETY: NSNotificationCenter sends the notification as the only
        // argument of an observer's selector.
        #[unsafe(method(applicationWillFinishLaunching:))]
        fn will_finish_launching(&self, _notification: &NSNotification) {
            self.install_handler();
            self.install_services_provider();
        }

        // SAFETY: NSNotificationCenter passes the matching notification.
        #[unsafe(method(applicationDidUnhide:))]
        fn did_unhide(&self, _notification: &NSNotification) {
            let wake = inbox().wake.clone();
            if let Some(wake) = wake {
                wake();
            }
        }

        // SAFETY: NSAppleEventManager calls an event handler's selector with
        // the event and its reply descriptor.
        #[unsafe(method(handleOpenDocuments:withReplyEvent:))]
        fn open_documents(&self, event: &NSAppleEventDescriptor, _reply: &NSAppleEventDescriptor) {
            let (mut pending, not_files) = read_event(event);
            // Launch Services activates the application before it sends
            // the event, unless the sender opens in the background (`open
            // -g`, NSWorkspace with `activates` off). The event itself does
            // not say so in a documented way.
            pending.activated = NSApplication::sharedApplication(self.mtm()).isActive();
            // Counts only, never names: the log shows how far a request
            // got (received, resolved, then served or waiting).
            eprintln!(
                "arcforge: open request received: {} file(s), {not_files} other item(s) left out, {}",
                pending.items.len(),
                if pending.activated {
                    "while active"
                } else {
                    "in the background"
                }
            );
            if pending.items.is_empty() {
                return;
            }
            let _ = enqueue(pending);
        }

        // SAFETY: AppKit calls the selector declared in NSServices on the
        // main thread with its pasteboard, user data and optional error slot.
        #[unsafe(method(archiveFileService:userData:error:))]
        fn archive_file_service(
            &self,
            pasteboard: &NSPasteboard,
            user_data: Option<&NSString>,
            error: Option<&mut *mut NSString>,
        ) {
            let result = service_request(pasteboard, user_data).and_then(|pending| {
                enqueue(pending).then_some(()).ok_or("ArcForge could not receive the selected files.")
            });
            match result {
                Ok(()) => {
                    // This is an explicit Finder command that can open a review
                    // or chooser. Ordinary background opens never use this path.
                    let app = NSApplication::sharedApplication(self.mtm());
                    if app.isHidden() {
                        app.unhide(None);
                    }
                    #[allow(deprecated, reason = "activate() needs macOS 14")]
                    app.activateIgnoringOtherApps(true);
                }
                Err(message) => {
                    if let Some(error) = error {
                        *error = Retained::autorelease_ptr(NSString::from_str(message));
                    }
                }
            }
        }
    }
);

impl OpenDocumentsTarget {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let allocated = Self::alloc(mtm).set_ivars(());
        // SAFETY: NSObject's designated initializer, after the (empty) Rust
        // ivars were set.
        unsafe { msg_send![super(allocated), init] }
    }

    fn install_services_provider(&self) {
        if NSBundle::mainBundle()
            .objectForInfoDictionaryKey(&NSString::from_str("NSServices"))
            .is_some()
        {
            // SAFETY: The bundled NSServices entries name this target's
            // archiveFileService:userData:error: selector. The listener
            // retains the target for the process lifetime.
            unsafe {
                NSApplication::sharedApplication(self.mtm())
                    .setServicesProvider(Some(self.as_ref()))
            };
        }
    }

    /// Replace AppKit's handler for open-documents events with this target.
    fn install_handler(&self) {
        let manager = NSAppleEventManager::sharedAppleEventManager();
        // SAFETY: The selector is this class's handler, which takes the two
        // descriptors the manager passes. The event class and ID are
        // four-character codes (`unsigned int`). The manager does not retain
        // the handler; `listen` never releases this target.
        unsafe {
            let _: () = msg_send![
                &manager,
                setEventHandler: self,
                andSelector: sel!(handleOpenDocuments:withReplyEvent:),
                forEventClass: CORE_EVENT_CLASS,
                andEventID: OPEN_DOCUMENTS
            ];
        }
    }
}

/// Receive open-documents events for the rest of the process.
///
/// AppKit installs its own handler for the event while the application
/// finishes launching. It then posts `NSApplicationWillFinishLaunching`
/// and only afterwards dispatches the event that launched the application
/// (`application:openURLs:` arrives before `applicationDidFinishLaunching:`).
/// Replacing the handler at that notification is late enough to win over
/// AppKit's and early enough for a cold launch. winit keeps its application
/// delegate: this adds an observer and an event handler, nothing more.
pub(crate) fn listen() -> Result<(), ListenError> {
    let mtm = MainThreadMarker::new().ok_or(ListenError::NotMainThread)?;
    if LISTENING.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    let (sender, receiver) = channel();
    if std::thread::Builder::new()
        .name("arcforge-open-documents".into())
        .spawn(move || resolve_requests(receiver))
        .is_err()
    {
        LISTENING.store(false, Ordering::SeqCst);
        return Err(ListenError::NoResolver);
    }
    *RESOLVER.lock().unwrap_or_else(PoisonError::into_inner) = Some(sender);
    let target = OpenDocumentsTarget::new(mtm);
    // SAFETY: The selector is the target's notification method with the
    // documented argument. The notification name is AppKit's constant. The
    // center does not retain observers; the target is leaked below.
    unsafe {
        NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
            &target,
            sel!(applicationWillFinishLaunching:),
            Some(NSApplicationWillFinishLaunchingNotification),
            None,
        );
        NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
            &target,
            sel!(applicationDidUnhide:),
            Some(NSApplicationDidUnhideNotification),
            None,
        );
    }
    // An application that has already finished launching posts no further
    // launch notification; it receives later events through this handler.
    target.install_handler();
    if NSApplication::sharedApplication(mtm).isRunning() {
        target.install_services_provider();
    }
    // The observer and the event handler hold the target unretained for the
    // rest of the process.
    std::mem::forget(target);
    Ok(())
}

fn deliver(request: OpenRequest) {
    let wake = {
        let mut inbox = inbox();
        inbox.requests.push(request);
        inbox.wake.clone()
    };
    // Without a lock held: the waker may enter the event loop's proxy.
    if let Some(wake) = wake {
        wake();
    }
}

pub(crate) fn set_waker(wake: Wake) {
    let pending = {
        let mut inbox = inbox();
        inbox.wake = Some(wake.clone());
        !inbox.requests.is_empty()
    };
    if pending {
        wake();
    }
}

pub(crate) fn application_is_hidden() -> bool {
    MainThreadMarker::new().is_some_and(|mtm| NSApplication::sharedApplication(mtm).isHidden())
}

pub(crate) fn take() -> Vec<OpenRequest> {
    std::mem::take(&mut inbox().requests)
}

/// The items of an open-documents event, in its order, and the number of
/// its items that are not files at all. This reads the event only: a file
/// reference is resolved on the resolver thread, since resolving it reads
/// the file system and may wait for a slow volume.
fn read_event(event: &NSAppleEventDescriptor) -> (Pending, usize) {
    // SAFETY: paramDescriptorForKeyword: takes an AEKeyword (`unsigned
    // int`) and returns nil when the event has no such parameter.
    let direct: Option<Retained<NSAppleEventDescriptor>> =
        unsafe { msg_send![event, paramDescriptorForKeyword: DIRECT_OBJECT] };
    let Some(direct) = direct else {
        return (Pending::default(), 0);
    };
    let descriptors = if descriptor_type(&direct) == LIST {
        // Apple event lists count from 1.
        (1..=direct.numberOfItems())
            .map(|index| direct.descriptorAtIndex(index))
            .collect()
    } else {
        vec![Some(direct)]
    };
    let mut pending = Pending::default();
    let mut not_files = 0;
    for descriptor in descriptors {
        match descriptor.as_deref().and_then(read_item) {
            Some(item) => pending.items.push(item),
            None => not_files += 1,
        }
    }
    (pending, not_files)
}

fn descriptor_type(descriptor: &NSAppleEventDescriptor) -> u32 {
    // SAFETY: descriptorType returns the descriptor's DescType, a
    // four-character code (`unsigned int`).
    unsafe { msg_send![descriptor, descriptorType] }
}

/// `typeFileURL`: a URL the sender spelled itself.
const FILE_URL: u32 = code(b"furl");
/// `typeBookmarkData`: what Launch Services sends for `open -a`, Finder and
/// `NSWorkspace`.
const BOOKMARK: u32 = code(b"bmrk");
/// Older file references: `typeAlias`, `typeFSRef` and `typeFSS`. Text is
/// left out, although `fileURLValue` would read it as a path.
const OLDER_REFERENCES: [u32; 3] = [code(b"alis"), code(b"fsrf"), code(b"fss ")];

/// One item, or `None` for an item that is not a file.
fn read_item(item: &NSAppleEventDescriptor) -> Option<Item> {
    let kind = descriptor_type(item);
    if kind == FILE_URL {
        // The URL is the descriptor's data; reading it touches no file.
        return Some(
            item.fileURLValue()
                .and_then(|url| url_path(&url))
                .map_or(Item::Unresolved, Item::Path),
        );
    }
    (kind == BOOKMARK || OLDER_REFERENCES.contains(&kind)).then(|| Item::Reference {
        kind,
        data: item.data().to_vec(),
    })
}

/// The path of a local file URL, from its percent escapes: Foundation's
/// file system representation decomposes precomposed names and fails for
/// bytes that are not UTF-8.
fn url_path(url: &NSURL) -> Option<PathBuf> {
    if !url.isFileURL() {
        return None;
    }
    let text = url.absoluteURL()?.absoluteString()?.to_string();
    path_from_file_url(&text)
}

fn path_from_file_url(text: &str) -> Option<PathBuf> {
    Some(PathBuf::from(std::ffi::OsString::from_vec(
        crate::file_url::file_url_path(text)?,
    )))
}

fn enqueue(pending: Pending) -> bool {
    RESOLVER
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .is_some_and(|resolver| resolver.send(pending).is_ok())
}

fn service_request(
    pasteboard: &NSPasteboard,
    user_data: Option<&NSString>,
) -> Result<Pending, &'static str> {
    let intent = match user_data.map(ToString::to_string).as_deref() {
        Some("compress") => OpenIntent::Compress,
        Some("extract") => OpenIntent::Extract,
        Some("test") => OpenIntent::Test,
        _ => return Err("ArcForge did not recognize the Finder action."),
    };
    let no_files = "Select files or folders in Finder first.";
    let selection = pasteboard.pasteboardItems().ok_or(no_files)?;
    let count = selection.count();
    if count == 0 {
        return Err(no_files);
    }
    if intent != OpenIntent::Compress && count != 1 {
        return Err("Select one archive for this Finder action.");
    }

    // Match the request budget on the other desktop launch paths. Bound
    // both the number of items copied and the bytes retained by the queue.
    let mut budget = 8 * 1024 * 1024usize;
    let too_large = "This Finder selection is too large for ArcForge.";
    budget = budget.checked_sub(count).ok_or(too_large)?;
    // SAFETY: AppKit exports the file URL pasteboard type for the process lifetime.
    let file_url_type = unsafe { NSPasteboardTypeFileURL };
    let mut items = Vec::new();
    for item in selection.iter() {
        let local_file = "Every selected item must be a local file or folder.";
        let text = item.stringForType(file_url_type).ok_or(local_file)?;
        if text.length() > budget {
            return Err(too_large);
        }
        let text = text.to_string();
        budget = budget.checked_sub(text.len()).ok_or(too_large)?;
        let path = path_from_file_url(&text).ok_or(local_file)?;
        // Resolving a Finder file ID can touch the file system, so keep its URL
        // intact until the resolver runs. Ordinary URLs keep the sender's bytes.
        let item = if path
            .as_os_str()
            .as_encoded_bytes()
            .starts_with(b"/.file/id=")
        {
            Item::FileReferenceUrl(text)
        } else {
            Item::Path(path)
        };
        items.push(item);
    }
    Ok(Pending {
        items,
        activated: true,
        intent,
    })
}

fn resolve_requests(requests: Receiver<Pending>) {
    for pending in requests {
        let request = objc2::rc::autoreleasepool(|_| resolve(pending));
        eprintln!(
            "arcforge: open request resolved: {} file(s) found, {} not found",
            request.paths.len(),
            request.unresolved
        );
        // A request of files that are all missing still reaches the window,
        // which says so.
        deliver(request);
    }
}

/// Resolve an event's file references, on the resolver thread.
fn resolve(pending: Pending) -> OpenRequest {
    let activated = pending.activated;
    let mut paths = Vec::new();
    let mut unresolved = 0;
    for item in pending.items {
        let path = match item {
            Item::Path(path) => Some(path),
            Item::FileReferenceUrl(text) => NSURL::URLWithString(&NSString::from_str(&text))
                .filter(|url| url.isFileReferenceURL())
                .and_then(|url| url.filePathURL())
                .and_then(|url| canonical_file_url_path(&url)),
            Item::Reference { kind, data } => resolve_reference(kind, &data),
            Item::Unresolved => None,
        };
        match path {
            Some(path) => paths.push(path),
            None => unresolved += 1,
        }
    }
    OpenRequest {
        paths,
        unresolved,
        activated,
        intent: pending.intent,
    }
}

/// The path of a file reference, or `None` for a file that cannot be found,
/// such as one deleted since or on a volume that is not mounted.
fn resolve_reference(kind: u32, data: &[u8]) -> Option<PathBuf> {
    let url = if kind == BOOKMARK {
        // Without UI and without mounting: a request names files on the
        // volumes the sender sees, and the resolver must not wait for a
        // server or ask anything.
        let options = NSURLBookmarkResolutionOptions::WithoutUI
            | NSURLBookmarkResolutionOptions::WithoutMounting;
        super::bookmark::resolve(data, options).ok()?.0
    } else {
        let data = NSData::with_bytes(data);
        // Records older than bookmarks: Foundation's coercion resolves them.
        // SAFETY: descriptorWithDescriptorType:data: takes a DescType
        // (`unsigned int`) and an NSData, and returns nil for data it cannot
        // hold.
        let descriptor: Option<Retained<NSAppleEventDescriptor>> = unsafe {
            msg_send![
                NSAppleEventDescriptor::class(),
                descriptorWithDescriptorType: kind,
                data: &*data
            ]
        };
        descriptor?.fileURLValue()?
    };
    canonical_file_url_path(&url)
}

fn canonical_file_url_path(url: &NSURL) -> Option<PathBuf> {
    let path = url_path(url)?;
    // Foundation spells a resolved reference decomposed (NFD), even when the
    // name on disk is precomposed, and spells /tmp as /private/tmp, having
    // followed its symbolic links. realpath returns the file system's own
    // spelling of the resolved file, which is how the Open panel and the
    // Files pane name it.
    Some(std::fs::canonicalize(&path).unwrap_or(path))
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    use objc2_foundation::{NSString, NSURL};

    use super::*;

    fn open_documents_event(
        direct: Option<&NSAppleEventDescriptor>,
    ) -> Retained<NSAppleEventDescriptor> {
        // SAFETY: The documented constructor with an AEEventClass and
        // AEEventID (`unsigned int`), no target, kAutoGenerateReturnID
        // (`short`) and kAnyTransactionID (`int`).
        let event: Retained<NSAppleEventDescriptor> = unsafe {
            msg_send![
                NSAppleEventDescriptor::class(),
                appleEventWithEventClass: CORE_EVENT_CLASS,
                eventID: OPEN_DOCUMENTS,
                targetDescriptor: Option::<&NSAppleEventDescriptor>::None,
                returnID: -1i16,
                transactionID: 0i32
            ]
        };
        if let Some(direct) = direct {
            // SAFETY: setParamDescriptor:forKeyword: takes a descriptor and
            // an AEKeyword (`unsigned int`).
            let _: () =
                unsafe { msg_send![&event, setParamDescriptor: direct, forKeyword: DIRECT_OBJECT] };
        }
        event
    }

    fn file(url_text: &str) -> Retained<NSAppleEventDescriptor> {
        let url = NSURL::URLWithString(&NSString::from_str(url_text)).expect("valid URL");
        NSAppleEventDescriptor::descriptorWithFileURL(&url)
    }

    fn list(items: &[Retained<NSAppleEventDescriptor>]) -> Retained<NSAppleEventDescriptor> {
        let list = NSAppleEventDescriptor::listDescriptor();
        for item in items {
            // Index 0 appends.
            list.insertDescriptor_atIndex(item, 0);
        }
        list
    }

    fn path(bytes: &[u8]) -> PathBuf {
        PathBuf::from(OsStr::from_bytes(bytes))
    }

    /// What the handler and then the resolver thread make of an event: the
    /// request, and the number of items that are not files.
    fn files_of(event: &NSAppleEventDescriptor) -> (OpenRequest, usize) {
        let (pending, not_files) = read_event(event);
        (resolve(pending), not_files)
    }

    fn request(paths: Vec<PathBuf>, unresolved: usize) -> OpenRequest {
        OpenRequest {
            paths,
            unresolved,
            activated: false,
            intent: OpenIntent::OpenArchives,
        }
    }

    fn pasteboard(urls: &[&str]) -> Retained<NSPasteboard> {
        use objc2::runtime::ProtocolObject;
        use objc2_app_kit::{NSPasteboardItem, NSPasteboardWriting};
        use objc2_foundation::NSArray;

        let board = NSPasteboard::pasteboardWithUniqueName();
        let items: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> = urls
            .iter()
            .map(|url| {
                let item = NSPasteboardItem::new();
                // SAFETY: AppKit exports the constant for the process lifetime.
                let file_url_type = unsafe { NSPasteboardTypeFileURL };
                assert!(item.setString_forType(&NSString::from_str(url), file_url_type));
                ProtocolObject::from_retained(item)
            })
            .collect();
        assert!(board.writeObjects(&NSArray::from_retained_slice(&items)));
        board
    }

    #[test]
    fn finder_services_keep_ordered_native_paths_and_reject_partial_selections() {
        let files = pasteboard(&[
            "file:///tmp/-a%20b",
            "file:///tmp/%e6%97%a5",
            "file:///tmp/%ff",
        ]);
        let compress = NSString::from_str("compress");
        let extract = NSString::from_str("extract");
        let test = NSString::from_str("test");
        assert_eq!(
            resolve(service_request(&files, Some(&compress)).unwrap()),
            OpenRequest {
                paths: vec![
                    path(b"/tmp/-a b"),
                    path("/tmp/日".as_bytes()),
                    path(b"/tmp/\xff")
                ],
                unresolved: 0,
                activated: true,
                intent: OpenIntent::Compress,
            }
        );
        assert!(service_request(&files, Some(&extract)).is_err());

        let mixed = pasteboard(&["file:///tmp/a", "file://elsewhere/tmp/b"]);
        assert!(service_request(&mixed, Some(&compress)).is_err());
        let single = pasteboard(&["file:///tmp/one.zip"]);
        assert_eq!(
            service_request(&single, Some(&extract)).unwrap().intent,
            OpenIntent::Extract
        );
        assert_eq!(
            service_request(&single, Some(&test)).unwrap().intent,
            OpenIntent::Test
        );
    }

    #[test]
    fn finder_services_resolve_file_references_after_receiving_the_selection() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let archive = directory.path().join("-café 日本.zip");
        std::fs::write(&archive, b"").expect("fixture");
        let reference = NSURL::from_file_path(&archive)
            .expect("file URL")
            .fileReferenceURL()
            .expect("file reference URL");
        let text = reference
            .absoluteString()
            .expect("absolute URL")
            .to_string();
        let board = pasteboard(&[&text]);
        let test = NSString::from_str("test");
        let pending = service_request(&board, Some(&test)).expect("accept reference");

        let renamed = archive.with_file_name("-renamed café 日本.zip");
        std::fs::rename(archive, &renamed).expect("rename before resolving");
        assert_eq!(
            resolve(pending),
            OpenRequest {
                paths: vec![std::fs::canonicalize(&renamed).expect("canonical path")],
                unresolved: 0,
                activated: true,
                intent: OpenIntent::Test,
            }
        );
        let pending = service_request(&board, Some(&test)).expect("accept reference");
        std::fs::remove_file(renamed).expect("remove before resolving");
        assert_eq!(
            resolve(pending),
            OpenRequest {
                paths: Vec::new(),
                unresolved: 1,
                activated: true,
                intent: OpenIntent::Test,
            }
        );
    }

    /// A bookmark item, as Launch Services sends for Finder and `open -a`.
    fn bookmark(file: &std::path::Path) -> Retained<NSAppleEventDescriptor> {
        let url = NSURL::from_file_path(file).expect("file URL");
        let data = url
            .bookmarkDataWithOptions_includingResourceValuesForKeys_relativeToURL_error(
                objc2_foundation::NSURLBookmarkCreationOptions::empty(),
                None,
                None,
            )
            .expect("bookmark data");
        // SAFETY: descriptorWithDescriptorType:data: takes a DescType
        // (`unsigned int`) and an NSData.
        let descriptor: Option<Retained<NSAppleEventDescriptor>> = unsafe {
            msg_send![
                NSAppleEventDescriptor::class(),
                descriptorWithDescriptorType: BOOKMARK,
                data: &*data
            ]
        };
        descriptor.expect("bookmark descriptor")
    }

    #[test]
    fn an_open_documents_list_becomes_native_paths_in_its_order() {
        let event = open_documents_event(Some(&list(&[
            file("file:///tmp/arcforge%20open/with%20space.zip"),
            file("file:///tmp/arcforge%20open/-leading%20hyphen.zip"),
            file("file:///tmp/arcforge%20open/Zw%C3%B6lf%20%E6%97%A5%E6%9C%AC.zip"),
        ])));
        assert_eq!(
            files_of(&event),
            (
                request(
                    vec![
                        path(b"/tmp/arcforge open/with space.zip"),
                        path(b"/tmp/arcforge open/-leading hyphen.zip"),
                        path("/tmp/arcforge open/Zwölf 日本.zip".as_bytes()),
                    ],
                    0
                ),
                0
            )
        );
    }

    #[test]
    fn names_keep_their_normalization_and_bytes_that_are_not_utf8() {
        let event = open_documents_event(Some(&list(&[
            file("file:///tmp/caf%C3%A9.zip"),
            file("file:///tmp/cafe%CC%81.zip"),
            file("file:///tmp/archive-%FF.zip"),
        ])));
        assert_eq!(
            files_of(&event),
            (
                request(
                    vec![
                        path(b"/tmp/caf\xc3\xa9.zip"),
                        path(b"/tmp/cafe\xcc\x81.zip"),
                        path(b"/tmp/archive-\xff.zip"),
                    ],
                    0
                ),
                0
            )
        );
    }

    #[test]
    fn a_bookmark_is_resolved_off_the_main_thread_to_the_name_on_disk() {
        let directory = tempfile::tempdir().expect("temporary directory");
        // std writes the precomposed bytes, which APFS keeps.
        let archive = directory.path().join("Zwölf café.zip");
        std::fs::write(&archive, b"").expect("fixture");
        let on_disk = std::fs::canonicalize(&archive).expect("canonical path");
        let event = open_documents_event(Some(&list(&[bookmark(&on_disk)])));

        // The main thread copies the bookmark and reads no file.
        let (pending, not_files) = read_event(&event);
        assert_eq!(not_files, 0);
        assert!(matches!(
            pending.items.as_slice(),
            [Item::Reference { kind: BOOKMARK, .. }]
        ));
        // The bytes on disk, not Foundation's decomposed spelling.
        assert_eq!(resolve(pending), request(vec![on_disk], 0));
    }

    #[test]
    fn a_bookmark_to_a_file_that_has_gone_is_counted_as_not_found() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let kept = std::fs::canonicalize(directory.path())
            .expect("canonical directory")
            .join("kept.zip");
        let gone = kept.with_file_name("gone.zip");
        std::fs::write(&kept, b"").expect("fixture");
        std::fs::write(&gone, b"").expect("fixture");
        let event = open_documents_event(Some(&list(&[bookmark(&gone), bookmark(&kept)])));
        std::fs::remove_file(&gone).expect("remove the file");

        assert_eq!(files_of(&event), (request(vec![kept], 1), 0));
    }

    #[test]
    fn a_single_file_without_a_list_is_one_path() {
        let event = open_documents_event(Some(&file("file:///tmp/one.zip")));
        assert_eq!(
            files_of(&event),
            (request(vec![path(b"/tmp/one.zip")], 0), 0)
        );
    }

    #[test]
    fn remote_urls_are_not_found_and_items_that_are_not_files_are_left_out() {
        let event = open_documents_event(Some(&list(&[
            file("https://example.com/a.zip"),
            NSAppleEventDescriptor::descriptorWithString(&NSString::from_str("/tmp/text.zip")),
            file("file:///tmp/kept.zip"),
        ])));
        assert_eq!(
            files_of(&event),
            (request(vec![path(b"/tmp/kept.zip")], 1), 1)
        );
    }

    #[test]
    fn an_event_without_files_names_nothing() {
        assert_eq!(
            files_of(&open_documents_event(None)),
            (request(vec![], 0), 0)
        );
        let empty = open_documents_event(Some(&list(&[])));
        assert_eq!(files_of(&empty), (request(vec![], 0), 0));
    }
}
