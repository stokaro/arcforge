# macOS presentation boundary

This crate installs a real AppKit `NSToolbar`, `NSSearchToolbarItem`, and application
`NSMenu` on the existing eframe window. AppKit draws and positions the real window
controls, native toolbar materials, grouped controls, search field, menus and
overflow. The outline, Favorites and inspector start at the toolbar's lower edge.
Pane animations stay inside the content area. This is a
native shell adapter, not a claim that the remaining egui table and inspector are
native AppKit controls or that the design review is complete.

The safe public interface passes owned `Command` values and a `State` snapshot,
and the files the system asks ArcForge to open as `OpenRequest`s of native paths.
The crate does not import egui, the archive provider or the worker controller.
Unsupported archive operations remain disabled. Normal Open is File → Open and
Command+O; the toolbar follows the supplied BetterZip 6 order beginning with
Extract. No BetterZip or Apple image assets are bundled: symbol images are requested
from the installed operating system at runtime.

## Audited unsafe scope

All unsafe code of this crate is confined to the private `macos` module. The rest
of the crate denies unsafe code. `src/keychain.rs` and `src/memory.rs` are not part
of this crate: they are compiled into `arcforge-platform-fs`, as its private macOS
keychain and memory modules, and their audit is in that crate's README. The module supplies objc2 callback and target-action declarations
and copies the AppKit file-type bitmap into an owned Rust buffer.

- File-type icons use `NSWorkspace` with a uniform type derived from a suffix or
  `public.folder`. The worker renders each icon in a bounded AppKit-owned RGBA
  bitmap, restores its thread's previous graphics context, then copies the bytes
  while the native bitmap is retained. The renderer receives only owned bytes.
  [NSWorkspace icon lookup](https://developer.apple.com/documentation/appkit/nsworkspace/icon(for:))

- The custom class subclasses `NSObject`, has no custom `Drop`, and is
  `MainThreadOnly`. Its toolbar delegate methods have the exact signatures in
  pinned objc2-app-kit 0.3.2. It implements no window or application delegate, so
  winit retains ownership of its event loop, window lifecycle and content view.
- Open-documents Apple events (`OpenRequests`) use a second `NSObject` subclass
  with no ivars and no custom `Drop`, `MainThreadOnly`. `listen` sets it as
  `NSAppleEventManager`'s handler for `kCoreEventClass`/`kAEOpenDocuments`
  with `setEventHandler:andSelector:forEventClass:andEventID:` at once, and
  again from `NSApplicationWillFinishLaunchingNotification`, for which it
  registers the same object: AppKit installs its own handler while it
  finishes launching, before that notification, and dispatches the launch
  event afterwards. The immediate call covers an application that has already
  finished launching. Neither the center nor the manager retains the target,
  so it is leaked for the life of the process. It is no application delegate:
  winit's delegate keeps reopen, activation and termination. The keyword
  methods (`paramDescriptorForKeyword:`, `descriptorType`,
  `descriptorWithDescriptorType:data:`) and the handler registration are
  called through `msg_send!` with four-character codes as `unsigned int`,
  because the typed objc2 bindings need the unlocked `objc2-core-services`
  crate. `URLByResolvingBookmarkData:` goes through `msg_send!` too: its
  `BOOL *` argument is spelled `*` on x86_64, where objc2-foundation's
  `*mut Bool` fails objc2's debug check of the message, so the resolver
  passes a null pointer typed for each architecture's spelling.
- The handler reads the event on the main thread without touching the file
  system: the path of a file URL item, and a copy of the data of a bookmark,
  alias, FSRef or FSSpec item; other items are logged and left out. A thread
  of its own, `arcforge-open-documents`, takes the events in order. It
  resolves a bookmark with `URLByResolvingBookmarkData:` without UI and
  without mounting a volume, rebuilds an older record as a descriptor and
  reads its `fileURLValue`, and passes the resolved path through `realpath`
  for the name on disk. That file system access is bounded by the volume it
  touches: a slow or unresponsive network volume holds the requests behind it
  on that thread, never the main thread. A path is decoded from the URL's
  percent escapes, since Foundation's file system representation decomposes
  precomposed names and fails for bytes that are not UTF-8. Requests go to a
  mutex queue; the waker runs on the resolver thread after the lock is
  released. [Apple event handlers in Cocoa](https://developer.apple.com/documentation/foundation/nsappleeventmanager/seteventhandler(_:andselector:foreventclass:andeventid:))
- The same object handles `kInternetEventClass`/`kAEGetURL` for the Quick
  Look extension's Open in ArcForge request
  (`com.stokaro.arcforge://quick-look-open/<token>`, see the
  [extension's README](../quicklook-macos/README.md#open-in-arcforge)). On
  the main thread it reads only the URL's token and the event's
  `keySenderAuditTokenAttr` through `attributeDescriptorForKeyword:`. The
  resolver thread checks the sender in the private `request_sender` module
  before it touches the request file. That module declares the Security
  framework's `SecCodeCopySelf`, `SecCodeCopyGuestWithAttributes`,
  `SecCodeCheckValidity`, `SecCodeCopyStaticCode`, `SecCodeCopyPath`,
  `SecCodeCopySigningInformation`, `SecStaticCodeCreateWithPath` and
  `SecRequirementCreateWithString` with their C signatures, and the
  `kSecGuestAttributeAudit` and `kSecCodeInfo*` keys as `NSString`, CF types
  being toll-free bridged. Every object a Copy or Create function returns is
  owned: CF dictionaries and URLs are taken with `Retained::from_raw`, code
  and requirement objects are released once by a drop guard. An audit token
  must be exactly the 32 bytes of `audit_token_t`; the kernel resolves it to
  the one process instance it names, so a reused pid does not pass. A
  refused request reaches no window; one log line gives the count and the
  reason for each refusal, never a URL or a path. The request is read
  under the account's home folder from `getpwuid_r`, declared from libc
  with the 64-bit C layout of `struct passwd` and called with a growing
  buffer that outlives every string it returns. `quick_look_handoff` walks
  from there with rustix's `openat` and `O_NOFOLLOW`, opens the request
  with `O_NONBLOCK`, requires a regular file with one name through
  `fstat`, and deletes it with `unlinkat` in the same folder.
- Each `msg_send!` invokes `NSObject.init` on an allocated custom class only
  after Rust ivars have been initialized. No raw window pointer is dereferenced.
  Window discovery compares the borrowed raw NSView address with content views
  obtained through safe AppKit calls, then retains the exact matching NSWindow.
- Target-action setters connect only retained instances of that custom class to
  methods with the documented sender type, or documented AppKit responder-chain
  actions. The toolbar callback safely downcasts its object sender because a
  native overflow representation may supply a menu item. Explicit overflow menu
  representations retain the same command tags. Menu and toolbar tags are checked
  before they become Rust commands.
  Delegates and action targets are weak in AppKit. `NativeShell` retains the target
  until its toolbar is detached and its menus are restored. Rust queue borrows are
  released before invoking the repaint callback or reentering AppKit.
- Standard Edit actions first use AppKit's responder chain, preserving native
  search-field and sheet editing. Only an unhandled action enters the Rust queue
  for egui's clipboard/selection commands.
- An expiring Save confirmation uses a main-run-loop timer with one retained
  target. The target checks the specific retained sheet against the document
  window's sheets before calling `endSheet:returnCode:` with Cancel. The
  completion handler invalidates the timer even if the user answers first.
  [AppKit sheet dismissal](https://developer.apple.com/documentation/appkit/nswindow/endsheet(_:returncode:))
- A review sheet whose first button is Cancel gives that button Return as its
  key equivalent, so it is the default button (#434). Because a button has one
  key equivalent, a local key-down monitor answers Escape and Command-period
  in that sheet: the handler holds the sheet and button weakly, acts only on
  events whose window is that sheet, sends `performClick:` with a nil sender
  to the enabled button, and returns null for the consumed event or the live
  event otherwise. The sheet's completion handler removes the monitor once.
  [Local event monitors](https://developer.apple.com/documentation/appkit/nsevent/addlocalmonitorforevents(matching:handler:))
- Document alerts (`show_alert`) are an `NSAlert` of ArcForge, never a
  CoreFoundation user notification, which would belong to the system and
  outlive the process. With the window that holds the parent view, the
  alert is a sheet that shares the review sheet's completion handler,
  #434 key monitor and close-request timer. Without one, it is modal to
  the application: a one-shot main-run-loop timer in the default mode,
  with one retained target that holds the alert and the answer, calls
  `runModal` after the current event has been handled, so winit's event
  handler is never entered again from inside it. A second timer in
  `NSModalPanelRunLoopMode` polls the close request and calls `abortModal`
  only while the alert's own window is the application's modal window.
  When `runModal` returns, that timer is invalidated and the key monitor
  removed before the answer is delivered. The unsafe calls are the timer
  creation and scheduling, the appearance-name constants for an alert
  without a window, and the monitor removal.
  [abortModal](https://developer.apple.com/documentation/appkit/nsapplication/abortmodal())
  The action that deletes data, such as Discard, Delete, Revert or Replace
  File, gets `hasDestructiveAction` (macOS 11 and later, checked with
  `respondsToSelector:`), which AppKit draws in red, as its own alerts draw
  Delete (#503). Don't Save in the document close alert stays as AppKit's
  close alert draws it; Return keeps choosing Cancel wherever the choice
  loses data.
  [hasDestructiveAction](https://developer.apple.com/documentation/appkit/nsbutton/hasdestructiveaction)
  `NSAlert` has no Details control, so an alert with technical text, such
  as the reason a file did not open or the `--open-as` ID of an archive
  inside a file, gets an accessory view of AppKit controls (#504): a
  disclosure triangle and a Details title, closed at first, that open a
  bordered, selectable `NSTextView` in the small system font. The text
  grows from three to ten lines and then scrolls. Opening or closing it
  calls `layout` on the alert, which resizes the sheet. The view's target
  lives as long as the sheet's completion handler or the modal alert's
  timer target, since buttons do not retain their targets.
- Capture-only Escape builds one key-down event for the verified attached
  alert sheet's window number and passes it to `NSApplication`'s
  `sendEvent:`, the path a real key press takes; it posts nothing to the
  window server or other applications.
- The archive password sheet (#49) is an `NSAlert` on the document window with
  one `NSSecureTextField`, or two when a new password is typed twice, in a
  280 pt accessory view. The only unsafe calls are the accessibility label
  setter, the unretained key-view loop between the two fields (both retained by
  the accessory view and the completion block) and the close-request timer
  shared with the Save confirmation. The completion handler reads each field
  once, after the sheet has ended, into an owned `String`, aborts any edit and
  empties the field before the alert is released. Cancel and a close request
  answer `Cancel`, and the typed text is never logged; `PasswordReply`'s
  `Debug` output redacts it. The caller moves the text into a zeroized buffer.
  [NSSecureTextField](https://developer.apple.com/documentation/appkit/nssecuretextfield)
- New Archive's save sheet (#502) is an `NSSavePanel` with an accessory view
  holding a Format label and an `NSPopUpButton` of the archive types. Its
  target is an `NSObject` subclass with no custom `Drop`, which holds the panel
  weakly and the suffixes as owned strings; when the selection changes it
  replaces the suffix in the name field. The only unsafe calls are the
  target's `init` and the pop-up's `setTarget:` and `setAction:`; a control
  does not retain its target, so the sheet's completion handler holds it until
  the panel ends. `allowedContentTypes` is not set, because compound suffixes
  such as `.tar.gz` have no system type and AppKit would append a second one.
- Capture-only sheet cancellation checks that the attached window is an
  `NSSavePanel` or `NSOpenPanel`, that its sheet parent is this exact retained
  NSWindow, and that the requested window number still matches. It sends the
  documented `cancel:` action to that panel only. It never searches for or
  cancels unrelated dialogs.
- Capture-only Undo/Redo selects the retained, installed native Edit-menu item
  through `performActionForItemAtIndex:`. The native target-action and editor
  responder chain retain ownership; the helper verifies the expected workspace
  command was actually queued before the document-state checks. It refuses an
  attached sheet, a replaced menu or an unavailable action and records diagnostic
  state. This is native-menu coverage, not macOS keyboard delivery, and posts no
  input outside the application.

The adapter does no archive processing and no filesystem I/O apart from
resolving the files an open-documents event names and reading a Quick Look
request, on a thread of its own,
replaces no native content view, and creates no background AppKit windows or views. Open With
(#163) asks Launch Services for the applications of a type on a worker
thread: `UTType` from the name's extension, then `NSWorkspace`'s
`URLsForApplicationsToOpenContentType:` and
`URLForApplicationToOpenContentType:` (macOS 12 and later), and
`NSFileManager`'s display name, inside an autorelease pool. objc2 marks
these classes usable from any thread. Opening uses `open -a`. `NativeShell` is neither
`Send` nor `Sync`. It must live for the desktop window's lifetime and be dropped on
the main thread. The modern shell is installed only on macOS 11 and later; the
portable frontend remains available if attachment is unavailable.

## Evidence and validation

Implementation uses the already pinned objc2 0.6.5 and AppKit/Foundation 0.3.2 API
definitions. Primary API references:

- [NSToolbar](https://developer.apple.com/documentation/appkit/nstoolbar)
- [Unified toolbar style](https://developer.apple.com/documentation/appkit/nswindow/toolbarstyle-swift.enum/unified)
- [NSSearchToolbarItem](https://developer.apple.com/documentation/appkit/nssearchtoolbaritem)
- [NSToolbarDelegate](https://developer.apple.com/documentation/appkit/nstoolbardelegate)
- [objc2 class declaration safety](https://docs.rs/objc2/0.6.5/objc2/macro.define_class.html#safety)

The supplied BetterZip captures remain external reference evidence; see
`docs/reference/betterzip-6.md`. macOS compilation and actual native window/menu/
Open-sheet captures are required to validate this boundary. A Linux test run or a
renderer-only image does not establish native chrome correctness.
