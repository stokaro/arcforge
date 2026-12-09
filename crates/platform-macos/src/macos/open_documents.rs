//! Open-documents Apple events, which Finder, the Dock, `open -a` and
//! `NSWorkspace` send instead of passing the files on the command line, and
//! the URL event of the Quick Look extension's Open in ArcForge button.

use std::ffi::{c_char, c_int};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};

use objc2::rc::Retained;
use objc2::{ClassType, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSApplication, NSApplicationWillFinishLaunchingNotification};
use objc2_foundation::{
    MainThreadMarker, NSAppleEventDescriptor, NSAppleEventManager, NSData, NSError, NSNotification,
    NSNotificationCenter, NSObject, NSObjectProtocol, NSURL, NSURLBookmarkResolutionOptions,
};

use crate::quick_look_handoff::{self, Token};
use crate::{ListenError, OpenRequest};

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
/// `kInternetEventClass` and `kAEGetURL`: a URL of a scheme the application
/// registers, which Launch Services sends to open it.
const INTERNET_EVENT_CLASS: u32 = code(b"GURL");
const GET_URL: u32 = code(b"GURL");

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
    /// A bookmark, alias, FSRef or FSSpec record (its type and data), for
    /// the resolver thread.
    Reference { kind: u32, data: Vec<u8> },
    /// A file URL that names no local file.
    Unresolved,
    /// The Quick Look extension's request, which names its file in a
    /// request file, and the audit token of the event's sender. The resolver
    /// thread checks the sender, then reads the request.
    QuickLook { token: Token, sender: Vec<u8> },
}

/// The files of one event, on their way to the resolver thread.
#[derive(Debug, Default, Eq, PartialEq)]
struct Pending {
    items: Vec<Item>,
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
            send(pending);
        }

        // SAFETY: NSAppleEventManager calls an event handler's selector with
        // the event and its reply descriptor.
        #[unsafe(method(handleGetURL:withReplyEvent:))]
        fn get_url(&self, event: &NSAppleEventDescriptor, _reply: &NSAppleEventDescriptor) {
            // A web page or another application can open ArcForge's URLs
            // too. Only a request ArcForge's own extension sent and wrote
            // opens a file; anything else is refused without a word to the
            // user, and the log counts it with the reason.
            let Some(token) = read_url_event(event) else {
                log_refused(&["not a Quick Look request".to_owned()]);
                return;
            };
            send(Pending {
                items: vec![Item::QuickLook {
                    token,
                    sender: sender_audit_token(event),
                }],
                activated: NSApplication::sharedApplication(self.mtm()).isActive(),
            });
        }
    }
);

/// Queue an event's files for the resolver thread.
fn send(pending: Pending) {
    if pending.items.is_empty() {
        return;
    }
    let resolver = RESOLVER.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(resolver) = resolver.as_ref() {
        // The thread runs for the life of the process.
        let _ = resolver.send(pending);
    }
}

impl OpenDocumentsTarget {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let allocated = Self::alloc(mtm).set_ivars(());
        // SAFETY: NSObject's designated initializer, after the (empty) Rust
        // ivars were set.
        unsafe { msg_send![super(allocated), init] }
    }

    /// Replace AppKit's handlers for open-documents and URL events with
    /// this target.
    fn install_handler(&self) {
        let manager = NSAppleEventManager::sharedAppleEventManager();
        // SAFETY: The selectors are this class's handlers, which take the
        // two descriptors the manager passes. The event classes and IDs are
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
            let _: () = msg_send![
                &manager,
                setEventHandler: self,
                andSelector: sel!(handleGetURL:withReplyEvent:),
                forEventClass: INTERNET_EVENT_CLASS,
                andEventID: GET_URL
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
    }
    // An application that has already finished launching posts no further
    // launch notification; it receives later events through this handler.
    target.install_handler();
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

/// `keySenderAuditTokenAttr`: the sender's `audit_token_t`, which the
/// system fills in. When Launch Services relays an open, it is the token of
/// the process that asked for it.
const SENDER_AUDIT_TOKEN: u32 = code(b"tokn");

/// The bytes of an event's sender audit token, or none.
fn sender_audit_token(event: &NSAppleEventDescriptor) -> Vec<u8> {
    // SAFETY: attributeDescriptorForKeyword: takes an AEKeyword (`unsigned
    // int`) and returns nil when the event has no such attribute.
    let token: Option<Retained<NSAppleEventDescriptor>> =
        unsafe { msg_send![event, attributeDescriptorForKeyword: SENDER_AUDIT_TOKEN] };
    token.map(|token| token.data().to_vec()).unwrap_or_default()
}

/// The token of a URL event's Quick Look request, or `None` for any other
/// URL.
fn read_url_event(event: &NSAppleEventDescriptor) -> Option<Token> {
    // SAFETY: As in `read_event`.
    let direct: Option<Retained<NSAppleEventDescriptor>> =
        unsafe { msg_send![event, paramDescriptorForKeyword: DIRECT_OBJECT] };
    quick_look_handoff::request_token(&direct?.stringValue()?.to_string())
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
    use std::os::unix::ffi::OsStringExt;

    if !url.isFileURL() {
        return None;
    }
    let text = url.absoluteURL()?.absoluteString()?.to_string();
    Some(PathBuf::from(std::ffi::OsString::from_vec(
        crate::file_url::file_url_path(&text)?,
    )))
}

/// The one log line of the refused URLs of an event: their count and the
/// reason for each, never a URL or a path.
fn log_refused(reasons: &[String]) {
    eprintln!(
        "arcforge: open request refused: {} URL(s): {}",
        reasons.len(),
        reasons.join("; ")
    );
}

/// `struct passwd` of `<pwd.h>` on macOS, 64-bit: `uid_t` and `gid_t` are
/// 32-bit, `time_t` is 64-bit.
#[repr(C)]
struct Passwd {
    name: *mut c_char,
    password: *mut c_char,
    uid: u32,
    gid: u32,
    change: i64,
    class: *mut c_char,
    gecos: *mut c_char,
    dir: *mut c_char,
    shell: *mut c_char,
    expire: i64,
}

unsafe extern "C" {
    /// libSystem's getpwuid_r(3).
    fn getpwuid_r(
        uid: u32,
        entry: *mut Passwd,
        buffer: *mut c_char,
        size: usize,
        result: *mut *mut Passwd,
    ) -> c_int;
}

/// The account's home folder from the user database. `$HOME` is not used:
/// the environment can point it anywhere, and with it the container a
/// request is read from.
fn account_home() -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;

    let uid = rustix::process::getuid().as_raw();
    let mut buffer: Vec<c_char> = vec![0; 4096];
    loop {
        let mut entry = std::mem::MaybeUninit::<Passwd>::uninit();
        let mut result: *mut Passwd = std::ptr::null_mut();
        // SAFETY: `entry` is writable storage for one `struct passwd` with
        // the C layout above, the buffer is valid for writes of its length,
        // and `result` is a valid out slot. On success the function sets
        // `result` to `entry`, whose strings point into the buffer.
        let status = unsafe {
            getpwuid_r(
                uid,
                entry.as_mut_ptr(),
                buffer.as_mut_ptr(),
                buffer.len(),
                &mut result,
            )
        };
        if Some(status) == rustix::io::Errno::RANGE.raw_os_error().into() && buffer.len() < 1 << 20
        {
            buffer.resize(buffer.len() * 2, 0);
            continue;
        }
        if status != 0 || result != entry.as_mut_ptr() {
            return None;
        }
        // SAFETY: The call returned 0 and set `result` to `entry`, so it
        // filled every field of `entry`.
        let entry = unsafe { entry.assume_init() };
        if entry.dir.is_null() {
            return None;
        }
        // SAFETY: A non-null `dir` is a NUL-terminated string in `buffer`,
        // which is still alive and not written again before this read.
        let bytes = unsafe { std::ffi::CStr::from_ptr(entry.dir) }.to_bytes();
        let home = PathBuf::from(std::ffi::OsStr::from_bytes(bytes));
        return home.is_absolute().then_some(home);
    }
}

fn resolve_requests(requests: Receiver<Pending>) {
    for pending in requests {
        let home = account_home();
        let (request, refused) = objc2::rc::autoreleasepool(|_| resolve(pending, home.as_deref()));
        if !refused.is_empty() {
            log_refused(&refused);
            if request.paths.is_empty() && request.unresolved == 0 {
                // Only refused requests: nothing reaches the window.
                continue;
            }
        }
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

/// Resolve an event's file references, on the resolver thread, with the
/// reason each Quick Look request was refused for. `home` is the account's
/// home folder.
fn resolve(pending: Pending, home: Option<&Path>) -> (OpenRequest, Vec<String>) {
    let activated = pending.activated;
    let mut paths = Vec::new();
    let mut unresolved = 0;
    let mut refused = Vec::new();
    for item in pending.items {
        match item {
            Item::Path(path) => paths.push(path),
            Item::Reference { kind, data } => match resolve_reference(kind, &data) {
                Some(path) => paths.push(path),
                None => unresolved += 1,
            },
            Item::Unresolved => unresolved += 1,
            Item::QuickLook { token, sender } => match quick_look_request(&token, &sender, home) {
                Ok(path) => paths.push(path),
                Err(reason) => refused.push(reason),
            },
        }
    }
    (
        OpenRequest {
            paths,
            unresolved,
            activated,
        },
        refused,
    )
}

/// The file of a Quick Look request, or the reason it was refused; see
/// `quick_look_handoff`. The sender is checked first, so a request from
/// anyone else leaves the extension's request file alone.
fn quick_look_request(
    token: &Token,
    sender: &[u8],
    home: Option<&Path>,
) -> Result<PathBuf, String> {
    let Some(home) = home.filter(|home| home.is_absolute()) else {
        return Err("no home folder for the account".to_owned());
    };
    if !super::request_sender::is_own_extension(sender) {
        return Err("not sent by this ArcForge's Quick Look extension".to_owned());
    }
    let path = quick_look_handoff::take_request(home, token, std::time::SystemTime::now())
        .map_err(|refusal| refusal.to_string())?;
    Ok(std::fs::canonicalize(&path).unwrap_or(path))
}

/// The `BOOL *` argument of `+[NSURL URLByResolvingBookmarkData:options:
/// relativeToURL:bookmarkDataIsStale:error:]`, typed so that objc2 encodes
/// it as the runtime spells it in the method's signature. BOOL is `signed
/// char` on x86_64, and the runtime spells this argument `*`, the code of a
/// C string, which objc2 gives a pointer to `i8` and not the `^c` of
/// objc2-foundation's `*mut Bool`: the generated binding fails objc2's
/// check of every message send in a debug build there. BOOL is `bool` on
/// arm64, where `*mut Bool` is the runtime's `^B`. Either way the argument
/// is a null pointer of the same size, so only the check sees a difference.
#[cfg(target_arch = "x86_64")]
type StaleFlag = *mut i8;
#[cfg(not(target_arch = "x86_64"))]
type StaleFlag = *mut objc2::runtime::Bool;

/// The path of a file reference, or `None` for a file that cannot be found,
/// such as one deleted since or on a volume that is not mounted.
fn resolve_reference(kind: u32, data: &[u8]) -> Option<PathBuf> {
    let data = NSData::with_bytes(data);
    let url = if kind == BOOKMARK {
        // Without UI and without mounting: a request names files on the
        // volumes the sender sees, and the resolver must not wait for a
        // server or ask anything.
        let stale: StaleFlag = std::ptr::null_mut();
        // SAFETY: The arguments have the types of the method's signature:
        // an NSData, NSURLBookmarkResolutionOptions (NSUInteger), a nil
        // NSURL, a `BOOL *` that may be null (see `StaleFlag` for its
        // spelling), and the `NSError **` that `error: _` supplies. The
        // method returns a retained NSURL, or nil with the error set.
        let resolved: Result<Retained<NSURL>, Retained<NSError>> = unsafe {
            msg_send![
                NSURL::class(),
                URLByResolvingBookmarkData: &*data,
                options: NSURLBookmarkResolutionOptions::WithoutUI
                    | NSURLBookmarkResolutionOptions::WithoutMounting,
                relativeToURL: None::<&NSURL>,
                bookmarkDataIsStale: stale,
                error: _
            ]
        };
        resolved.ok()?
    } else {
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
    let path = url_path(&url)?;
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
        let (request, refused) = resolve(pending, Some(Path::new("/nonexistent")));
        assert!(refused.is_empty());
        (request, not_files)
    }

    fn request(paths: Vec<PathBuf>, unresolved: usize) -> OpenRequest {
        OpenRequest {
            paths,
            unresolved,
            activated: false,
        }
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
        assert_eq!(
            resolve(pending, Some(Path::new("/nonexistent"))),
            (request(vec![on_disk], 0), Vec::new())
        );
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

    fn url_event(url: &str) -> Retained<NSAppleEventDescriptor> {
        // SAFETY: As in `open_documents_event`, for kInternetEventClass and
        // kAEGetURL.
        let event: Retained<NSAppleEventDescriptor> = unsafe {
            msg_send![
                NSAppleEventDescriptor::class(),
                appleEventWithEventClass: INTERNET_EVENT_CLASS,
                eventID: GET_URL,
                targetDescriptor: Option::<&NSAppleEventDescriptor>::None,
                returnID: -1i16,
                transactionID: 0i32
            ]
        };
        let direct = NSAppleEventDescriptor::descriptorWithString(&NSString::from_str(url));
        // SAFETY: As in `open_documents_event`.
        let _: () =
            unsafe { msg_send![&event, setParamDescriptor: &*direct, forKeyword: DIRECT_OBJECT] };
        event
    }

    const TOKEN: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn a_url_event_names_a_request_token_or_nothing() {
        let request = url_event(&format!("com.stokaro.arcforge://quick-look-open/{TOKEN}"));
        assert_eq!(
            read_url_event(&request),
            quick_look_handoff::request_token(&format!(
                "com.stokaro.arcforge://quick-look-open/{TOKEN}"
            ))
        );
        assert!(read_url_event(&request).is_some());
        for other in [
            "com.stokaro.arcforge://open?path=/etc/hosts",
            "file:///tmp/a.zip",
            "https://example.com/",
        ] {
            assert_eq!(read_url_event(&url_event(other)), None, "{other}");
        }
        // An event this test built has no sender.
        assert!(sender_audit_token(&request).is_empty());
    }

    #[test]
    fn a_request_from_another_sender_opens_nothing_and_keeps_the_request() {
        let home = tempfile::tempdir().expect("temporary home");
        let token = quick_look_handoff::request_token(&format!(
            "com.stokaro.arcforge://quick-look-open/{TOKEN}"
        ))
        .expect("token");
        let file = quick_look_handoff::request_file(home.path(), &token);
        std::fs::create_dir_all(file.parent().expect("requests folder")).expect("folder");
        std::fs::write(&file, b"/tmp/a.zip").expect("request");
        for sender in [Vec::new(), vec![0; 32]] {
            let pending = Pending {
                items: vec![Item::QuickLook {
                    token: token.clone(),
                    sender,
                }],
                activated: true,
            };
            let (request, refused) = resolve(pending, Some(home.path()));
            assert_eq!(
                refused,
                ["not sent by this ArcForge's Quick Look extension"]
            );
            assert!(request.paths.is_empty());
            assert_eq!(request.unresolved, 0, "a refusal is not a missing file");
            assert!(file.exists(), "the sender is checked before the request");
        }
        let pending = Pending {
            items: vec![Item::QuickLook {
                token: token.clone(),
                sender: vec![0; 32],
            }],
            activated: true,
        };
        let (_, refused) = resolve(pending, None);
        assert_eq!(refused, ["no home folder for the account"]);
        assert!(file.exists());
    }

    #[test]
    fn the_home_folder_comes_from_the_user_database() {
        // The C layout of `struct passwd` on 64-bit macOS.
        assert_eq!(std::mem::size_of::<Passwd>(), 72);
        assert_eq!(std::mem::offset_of!(Passwd, dir), 48);
        let home = account_home().expect("the account has a home folder");
        assert!(home.is_absolute(), "{}", home.display());
        assert!(home.is_dir(), "{}", home.display());
    }
}
