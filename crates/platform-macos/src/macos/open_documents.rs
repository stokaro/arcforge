//! Open-documents Apple events, which Finder, the Dock, `open -a` and
//! `NSWorkspace` (a Quick Look extension's Open button among them) send
//! instead of passing the files on the command line.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use objc2::rc::Retained;
use objc2::{MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::NSApplicationWillFinishLaunchingNotification;
use objc2_foundation::{
    MainThreadMarker, NSAppleEventDescriptor, NSAppleEventManager, NSNotification,
    NSNotificationCenter, NSObject, NSObjectProtocol,
};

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
            let (paths, skipped) = files_of(event);
            if skipped > 0 {
                eprintln!(
                    "arcforge: ignored {skipped} item(s) of an open request that are not files"
                );
            }
            if !paths.is_empty() {
                deliver(OpenRequest { paths });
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

/// The files an open-documents event names, in its order, and the number
/// of its items that are not files.
pub(super) fn files_of(event: &NSAppleEventDescriptor) -> (Vec<PathBuf>, usize) {
    // SAFETY: paramDescriptorForKeyword: takes an AEKeyword (`unsigned
    // int`) and returns nil when the event has no such parameter.
    let direct: Option<Retained<NSAppleEventDescriptor>> =
        unsafe { msg_send![event, paramDescriptorForKeyword: DIRECT_OBJECT] };
    let Some(direct) = direct else {
        return (Vec::new(), 0);
    };
    if descriptor_type(&direct) != LIST {
        return match file_path(&direct) {
            Some(path) => (vec![path], 0),
            None => (Vec::new(), 1),
        };
    }
    let mut paths = Vec::new();
    let mut skipped = 0;
    // Apple event lists count from 1.
    for index in 1..=direct.numberOfItems() {
        match direct
            .descriptorAtIndex(index)
            .and_then(|item| file_path(&item))
        {
            Some(path) => paths.push(path),
            None => skipped += 1,
        }
    }
    (paths, skipped)
}

fn descriptor_type(descriptor: &NSAppleEventDescriptor) -> u32 {
    // SAFETY: descriptorType returns the descriptor's DescType, a
    // four-character code (`unsigned int`).
    unsafe { msg_send![descriptor, descriptorType] }
}

/// `typeFileURL`: a URL the sender spelled itself.
const FILE_URL: u32 = code(b"furl");
/// File references that Foundation resolves: `typeBookmarkData` (what
/// Launch Services sends for `open -a`, Finder and `NSWorkspace`),
/// `typeAlias`, `typeFSRef` and `typeFSS`. Text is left out, although
/// `fileURLValue` would read it as a path.
const FILE_REFERENCES: [u32; 4] = [code(b"bmrk"), code(b"alis"), code(b"fsrf"), code(b"fss ")];

/// The native path of one item.
fn file_path(item: &NSAppleEventDescriptor) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;

    let kind = descriptor_type(item);
    if kind != FILE_URL && !FILE_REFERENCES.contains(&kind) {
        return None;
    }
    let url = item.fileURLValue()?;
    if !url.isFileURL() {
        return None;
    }
    let text = url.absoluteURL()?.absoluteString()?.to_string();
    let path = PathBuf::from(std::ffi::OsString::from_vec(
        crate::file_url::file_url_path(&text)?,
    ));
    if kind == FILE_URL {
        return Some(path);
    }
    // Foundation spells a resolved reference decomposed (NFD), even when the
    // name on disk is precomposed, and has already followed its symbolic
    // links. realpath returns the file system's own spelling, so the path
    // equals the one the Open panel, the Files pane and the command line give
    // for the same file. A file that has gone keeps the resolved spelling,
    // and opening it reports the error.
    Some(std::fs::canonicalize(&path).unwrap_or(path))
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    use objc2::ClassType;
    use objc2::runtime::AnyObject;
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
                vec![
                    path(b"/tmp/arcforge open/with space.zip"),
                    path(b"/tmp/arcforge open/-leading hyphen.zip"),
                    path("/tmp/arcforge open/Zwölf 日本.zip".as_bytes()),
                ],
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
                vec![
                    path(b"/tmp/caf\xc3\xa9.zip"),
                    path(b"/tmp/cafe\xcc\x81.zip"),
                    path(b"/tmp/archive-\xff.zip"),
                ],
                0
            )
        );
    }

    #[test]
    fn a_bookmark_resolves_to_the_name_on_disk() {
        let directory = tempfile::tempdir().expect("temporary directory");
        // std writes the precomposed bytes, which APFS keeps.
        let archive = directory.path().join("Zwölf café.zip");
        std::fs::write(&archive, b"").expect("fixture");
        let on_disk = std::fs::canonicalize(&archive).expect("canonical path");
        let url = NSURL::from_file_path(&on_disk).expect("file URL");
        // SAFETY: bookmarkDataWithOptions:includingResourceValuesForKeys:
        // relativeToURL:error: takes an option mask (`NSUInteger`), two
        // optional objects and an optional error pointer, and returns an
        // NSData or nil. descriptorWithDescriptorType:data: takes a DescType
        // (`unsigned int`) and that NSData.
        let bookmark: Retained<NSAppleEventDescriptor> = unsafe {
            let data: Option<Retained<AnyObject>> = msg_send![
                &url,
                bookmarkDataWithOptions: 0usize,
                includingResourceValuesForKeys: Option::<&AnyObject>::None,
                relativeToURL: Option::<&NSURL>::None,
                error: std::ptr::null_mut::<*mut AnyObject>()
            ];
            let data = data.expect("bookmark data");
            msg_send![
                NSAppleEventDescriptor::class(),
                descriptorWithDescriptorType: code(b"bmrk"),
                data: &*data
            ]
        };
        let (paths, skipped) = files_of(&open_documents_event(Some(&list(&[bookmark]))));
        assert_eq!(skipped, 0);
        // The bytes on disk, not Foundation's decomposed spelling.
        assert_eq!(paths, [on_disk]);
    }

    #[test]
    fn a_single_file_without_a_list_is_one_path() {
        let event = open_documents_event(Some(&file("file:///tmp/one.zip")));
        assert_eq!(files_of(&event), (vec![path(b"/tmp/one.zip")], 0));
    }

    #[test]
    fn items_that_are_not_local_files_are_counted_and_left_out() {
        let event = open_documents_event(Some(&list(&[
            file("https://example.com/a.zip"),
            NSAppleEventDescriptor::descriptorWithString(&NSString::from_str("/tmp/text.zip")),
            file("file:///tmp/kept.zip"),
        ])));
        assert_eq!(files_of(&event), (vec![path(b"/tmp/kept.zip")], 2));
    }

    #[test]
    fn an_event_without_files_names_nothing() {
        assert_eq!(files_of(&open_documents_event(None)), (Vec::new(), 0));
        let empty = open_documents_event(Some(&list(&[])));
        assert_eq!(files_of(&empty), (Vec::new(), 0));
    }
}
