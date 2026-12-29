//! Audited AppKit boundary of the Share extension. See ../README.md.
//!
//! The Share menu starts the extension and creates its principal class,
//! [`ShareController`], with the shared items in its extension context. The
//! controller reads the file URL of each item, hands the files to ArcForge's
//! New Archive service and ends the request. It draws nothing of its own:
//! the review and the progress are ArcForge's.

use std::ffi::{CString, c_char, c_int};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use block2::RcBlock;
use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyObject, Bool, ProtocolObject};
use objc2::{ClassType, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::{
    NSApplicationActivationOptions, NSPasteboard, NSPasteboardWriting, NSPerformService,
    NSResponder, NSRunningApplication, NSView, NSViewController, NSWorkspace,
    NSWorkspaceOpenConfiguration,
};
use objc2_foundation::{
    NSArray, NSBundle, NSCoder, NSData, NSDate, NSDictionary, NSError, NSExtensionContext,
    NSExtensionItem, NSItemProvider, NSLocalizedDescriptionKey, NSObject, NSPoint, NSRect,
    NSRunLoop, NSSecureCoding, NSSize, NSString, NSURL,
};

#[link(name = "Foundation", kind = "framework")]
unsafe extern "C" {
    /// The app extension entry point. It connects to the host and runs the
    /// main run loop; Xcode makes it the entry symbol of extension targets.
    fn NSExtensionMain(argc: c_int, argv: *mut *mut c_char) -> c_int;
}

unsafe extern "C" {
    /// libSystem's syslog(3), as in the Quick Look extension: the unified
    /// log keeps its text readable.
    fn syslog(priority: c_int, format: *const c_char, ...);
}

const LOG_USER_NOTICE: c_int = (1 << 3) | 5;
const FILE_URL: &str = "public.file-url";
const ERROR_DOMAIN: &str = "com.stokaro.arcforge.share";
/// How long the extension waits for ArcForge to start.
const LAUNCH_WAIT: Duration = Duration::from_secs(15);

/// Record a step in the unified log, where `log show --predicate 'process
/// == "arcforge-share"'` finds it. Steps carry counts, never names or paths.
fn log(message: &str) {
    let Ok(text) = CString::new(format!("ArcForge Share: {message}")) else {
        return;
    };
    // SAFETY: The format has exactly one %s conversion, matched by one
    // NUL-terminated string that outlives the call.
    unsafe { syslog(LOG_USER_NOTICE, c"%s".as_ptr(), text.as_ptr()) };
}

pub fn run() -> ! {
    // The host looks the principal class up by name; classes defined in
    // Rust are registered on first use.
    let _ = ShareController::class();
    let arguments: Vec<CString> = std::env::args_os()
        .map(|argument| CString::new(argument.as_bytes()).unwrap_or_default())
        .collect();
    let mut argv: Vec<*mut c_char> = arguments
        .iter()
        .map(|argument| argument.as_ptr().cast_mut())
        .chain(std::iter::once(ptr::null_mut()))
        .collect();
    let argc = c_int::try_from(arguments.len()).unwrap_or(0);
    // SAFETY: argv is a null-terminated array of `argc` NUL-terminated
    // strings, alive for the whole call because NSExtensionMain only
    // returns when the process ends.
    let status = unsafe { NSExtensionMain(argc, argv.as_mut_ptr()) };
    std::process::exit(status)
}

define_class!(
    // SAFETY: NSViewController's subclass contract: both designated
    // initializers are forwarded, and the view is built in loadView.
    #[unsafe(super(NSViewController, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ArcForgeShareViewController"]
    struct ShareController;

    impl ShareController {
        #[unsafe(method_id(initWithNibName:bundle:))]
        fn init_with_nib(
            this: Allocated<Self>,
            nib: Option<&NSString>,
            bundle: Option<&NSBundle>,
        ) -> Option<Retained<Self>> {
            let this = this.set_ivars(());
            // SAFETY: The designated initializer of the superclass, with
            // the arguments the host passed.
            unsafe { msg_send![super(this), initWithNibName: nib, bundle: bundle] }
        }

        #[unsafe(method_id(initWithCoder:))]
        fn init_with_coder(this: Allocated<Self>, coder: &NSCoder) -> Option<Retained<Self>> {
            let this = this.set_ivars(());
            // SAFETY: The other designated initializer of the superclass.
            unsafe { msg_send![super(this), initWithCoder: coder] }
        }

        /// An empty view, for the moment before the request ends. There is
        /// no nib to load.
        #[unsafe(method(loadView))]
        fn load_view(&self) {
            let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1.0, 1.0));
            let view = NSView::initWithFrame(NSView::alloc(self.mtm()), frame);
            self.setView(&view);
            self.receive();
        }
    }
);

impl ShareController {
    /// Read the file URL of every shared item, off the main thread as the
    /// item providers answer, then pass the files on.
    fn receive(&self) {
        let Some(context) = self.extensionContext() else {
            log("no extension context");
            return;
        };
        let providers: Vec<Retained<NSItemProvider>> = context
            .inputItems()
            .iter()
            .filter_map(|item| item.downcast::<NSExtensionItem>().ok())
            .filter_map(|item| item.attachments())
            .flat_map(|attachments| attachments.to_vec())
            .collect();
        log(&format!("{} items shared", providers.len()));
        let file_url = NSString::from_str(FILE_URL);
        let providers: Vec<_> = providers
            .into_iter()
            .filter(|provider| provider.hasItemConformingToTypeIdentifier(&file_url))
            .collect();
        let gathering = Arc::new(Gathering {
            shared: Mutex::new(vec![None; providers.len()]),
            waiting: Mutex::new(providers.len()),
            context: Mutex::new(Some(MainThreadBound::new(context.clone(), self.mtm()))),
        });
        if providers.is_empty() {
            gathering.finish();
            return;
        }
        for (index, provider) in providers.iter().enumerate() {
            let gathering = Arc::clone(&gathering);
            let handler = RcBlock::new(
                move |item: *mut ProtocolObject<dyn NSSecureCoding>, _error: *mut NSError| {
                    // SAFETY: The provider passes an object or null that
                    // lives for the call; retaining it keeps it after.
                    let item = unsafe { Retained::retain(item.cast::<AnyObject>()) };
                    gathering.received(index, item.and_then(|item| file_path(&item)));
                },
            );
            // SAFETY: The handler block matches NSItemProviderCompletionHandler;
            // the provider copies it and calls it once.
            unsafe {
                provider.loadItemForTypeIdentifier_options_completionHandler(
                    &file_url,
                    None,
                    RcBlock::as_ptr(&handler),
                );
            }
        }
    }
}

/// The paths as they arrive, and the request to end once all have.
struct Gathering {
    shared: Mutex<Vec<Option<PathBuf>>>,
    waiting: Mutex<usize>,
    context: Mutex<Option<MainThreadBound<Retained<NSExtensionContext>>>>,
}

impl Gathering {
    fn received(&self, index: usize, path: Option<PathBuf>) {
        if let Ok(mut shared) = self.shared.lock()
            && let Some(slot) = shared.get_mut(index)
        {
            *slot = path;
        }
        let last = self.waiting.lock().is_ok_and(|mut waiting| {
            *waiting = waiting.saturating_sub(1);
            *waiting == 0
        });
        if last {
            self.finish();
        }
    }

    /// Hand the files to ArcForge on the main thread and end the request.
    fn finish(&self) {
        let shared = self
            .shared
            .lock()
            .map(|mut shared| std::mem::take(&mut *shared))
            .unwrap_or_default();
        let Some(context) = self
            .context
            .lock()
            .ok()
            .and_then(|mut context| context.take())
        else {
            return;
        };
        DispatchQueue::main().exec_async(move || {
            let Some(mtm) = MainThreadMarker::new() else {
                return;
            };
            let context = context.into_inner(mtm);
            match crate::shared_paths(shared) {
                Ok(paths) => {
                    log(&format!("passing {} files to ArcForge", paths.len()));
                    if pass_on(&paths, mtm) {
                        finish_share(&context);
                    } else {
                        log("the service refused the files");
                        cancel(
                            &context,
                            "ArcForge didn’t open. Open ArcForge once, then share the files again.",
                        );
                    }
                }
                Err(refused) => {
                    log(&format!("refused: {refused:?}"));
                    cancel(&context, &refused.message());
                }
            }
        });
    }
}

/// The local path of a shared file URL, which a provider gives as an
/// `NSURL` or as the URL's data.
fn file_path(item: &AnyObject) -> Option<PathBuf> {
    let url = if let Some(url) = item.downcast_ref::<NSURL>() {
        url.retain()
    } else {
        let data = item.downcast_ref::<NSData>()?;
        NSURL::URLWithDataRepresentation_relativeToURL(data, None)
    };
    if !url.isFileURL() {
        return None;
    }
    Some(PathBuf::from(url.path()?.to_string()))
}

/// Call ArcForge's New Archive service with the files, after starting
/// ArcForge if it is not running. AppKit can accept the request before
/// ArcForge reads the pasteboard.
fn pass_on(paths: &[PathBuf], mtm: MainThreadMarker) -> bool {
    start_arcforge(mtm);
    let pasteboard = NSPasteboard::pasteboardWithUniqueName();
    pasteboard.clearContents();
    let urls: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> = paths
        .iter()
        .map(|path| {
            let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
            ProtocolObject::from_retained(url)
        })
        .collect();
    let written = pasteboard.writeObjects(&NSArray::from_retained_slice(&urls));
    let performed =
        written && NSPerformService(&NSString::from_str(crate::SERVICE), Some(&pasteboard));
    log(if performed {
        "AppKit accepted the service request"
    } else {
        "the service did not run"
    });
    // Both a launching app (macOS 26.6) and an already running app (27.3)
    // can read after NSPerformService returns. Leave accepted URL-only
    // pasteboards to the pasteboard server. Release a failed handoff here.
    if !performed {
        // SAFETY: `-[NSPasteboard releaseGlobally]` takes no arguments and
        // returns nothing.
        let () = unsafe { msg_send![&*pasteboard, releaseGlobally] };
    }
    performed
}

fn sole_arcforge() -> Option<Retained<NSRunningApplication>> {
    let identifier = NSString::from_str(crate::APPLICATION_ID);
    let running = NSRunningApplication::runningApplicationsWithBundleIdentifier(&identifier);
    running.firstObject().filter(|_| running.count() == 1)
}

/// Finder can take focus back while the Share picker closes. Request
/// activation after the handoff completes, targeting only the process
/// that was running at delivery. Never open a copy or resend the files.
fn finish_share(context: &NSExtensionContext) {
    let recipient = sole_arcforge();
    let completion = RcBlock::new(move |expired: Bool| {
        if expired.as_bool() {
            return;
        }
        if let Some(app) = &recipient
            && sole_arcforge().as_ref() == Some(app)
        {
            log(
                if app.activateWithOptions(NSApplicationActivationOptions::empty()) {
                    "requested activation after completing the share"
                } else {
                    "activation was declined"
                },
            );
        }
    });
    // SAFETY: End the request once, with no items. The block owns only
    // the retained, thread-safe NSRunningApplication and ignores expiry.
    unsafe { context.completeRequestReturningItems_completionHandler(None, Some(&completion)) };
}

/// Start ArcForge, the app around the extension, if no ArcForge runs, and
/// wait until it has finished launching. A service call that has to start
/// ArcForge itself starts it, but the files do not arrive (macOS 26.6), so
/// the extension starts it first. An ArcForge that is still launching, just
/// opened by the user, is waited for in the same way. It runs on the main
/// thread, whose run loop it turns while it waits.
fn start_arcforge(_main_thread: MainThreadMarker) {
    let identifier = NSString::from_str(crate::APPLICATION_ID);
    let running = || NSRunningApplication::runningApplicationsWithBundleIdentifier(&identifier);
    if running().iter().any(|app| app.isFinishedLaunching()) {
        return;
    }
    let failed = Arc::new(AtomicBool::new(false));
    if running().count() == 0 {
        // ArcForge.app/Contents/PlugIns/ArcForgeShare.appex
        let app = NSBundle::mainBundle()
            .bundleURL()
            .URLByDeletingLastPathComponent()
            .and_then(|plugins| plugins.URLByDeletingLastPathComponent())
            .and_then(|contents| contents.URLByDeletingLastPathComponent());
        let Some(app) = app else {
            log("ArcForge's bundle not found");
            return;
        };
        log("starting ArcForge");
        // In the background: an active ArcForge would take the focus from
        // the app that shows the Share menu, which then ends the extension
        // before it calls the service. New Archive brings ArcForge forward
        // itself.
        let configuration = NSWorkspaceOpenConfiguration::configuration();
        configuration.setActivates(false);
        let failure = Arc::clone(&failed);
        let handler = RcBlock::new(
            move |_app: *mut NSRunningApplication, error: *mut NSError| {
                if !error.is_null() {
                    failure.store(true, Ordering::Release);
                }
            },
        );
        NSWorkspace::sharedWorkspace().openApplicationAtURL_configuration_completionHandler(
            &app,
            &configuration,
            Some(&handler),
        );
    } else {
        log("waiting for ArcForge to finish launching");
    }
    let deadline = Instant::now() + LAUNCH_WAIT;
    while Instant::now() < deadline {
        // Let the main run loop deliver the launch while waiting.
        NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.1));
        if failed.load(Ordering::Acquire) {
            log("ArcForge did not start");
            return;
        }
        if running().iter().any(|app| app.isFinishedLaunching()) {
            return;
        }
    }
    log("ArcForge did not finish launching in time");
}

fn cancel(context: &NSExtensionContext, message: &str) {
    let message = NSString::from_str(message);
    // SAFETY: Foundation exports the key for the process lifetime.
    let key = unsafe { NSLocalizedDescriptionKey };
    let info = NSDictionary::<NSString, AnyObject>::from_slices(&[key], &[&*message]);
    // SAFETY: A valid domain, code and user info dictionary.
    let error = unsafe {
        NSError::errorWithDomain_code_userInfo(&NSString::from_str(ERROR_DOMAIN), 1, Some(&info))
    };
    context.cancelRequestWithError(&error);
}
