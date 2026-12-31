# macOS presentation boundary

License: [PolyForm Strict 1.0.0](LICENSE), unlike the rest of ArcForge
([licensing](../../docs/decisions/licensing.md)).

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

## Command-line tool

Only a direct-download app bundle exposes the two CLI menu items.
`macos/cli_tool.rs` presents AppKit alerts, dispatches inspection and
changes to a worker and sends the owned result back through the main
`NSOperationQueue`. The main thread alone presents the next alert.
`macos/cli_tool/link.rs` passes the bundled path and expected link identity
as arguments to the fixed program in `link.sh`. For the system folder
`authorize.applescript` quotes the arguments separately and uses the
standard macOS authorization prompt. No archive path or archive data is
part of this operation. See the [link contract](../../docs/decisions/macos-dmg.md#the-command-line-tool).

## Audited unsafe scope

All unsafe code of this crate is confined to the private `macos` module. The rest
of the crate denies unsafe code. The module supplies objc2 callback and
target-action declarations and copies the AppKit file-type bitmap into an owned
Rust buffer. The macOS calls of the core and the command-line program are in
[`arcforge-platform-fs`](../platform-fs/README.md).

- File-type icons use `NSWorkspace` with a uniform type derived from a suffix or
  `public.folder`. The worker renders each icon in a bounded AppKit-owned RGBA
  bitmap, restores its thread's previous graphics context, then copies the bytes
  while the native bitmap is retained. The renderer receives only owned bytes.
  The path bar uses the same worker result. AppKit gets a separate 16-point
  image with a 32 × 32 bitmap after the adapter checks the slice length,
  row stride and destination pointer. No file path leaves the archive.
  [NSWorkspace icon lookup](https://developer.apple.com/documentation/appkit/nsworkspace/icon(for:))
- Image I/O decodes checked JPEG and PNG payloads on the preview worker. The
  adapter validates the detected type, image status and pixel dimensions before
  requesting an orientation-corrected thumbnail. An owned `CFData` stays live
  through thumbnail creation. The bounded bitmap context borrows an initialized
  Rust buffer, draws in sRGB and is released before returning premultiplied RGBA.
  The adapter checks for cancellation between native operations, and the worker
  checks again before trying the portable decoder.

- Detached system previews use the public QuickLookUI `QLPreviewView` as a child
  of the AppKit view borrowed from eframe. The adapter owns the child and its
  preview item on the main thread. The desktop workspace keeps the local file
  alive through `close` and detachment. Its AppKit event monitor holds a weak
  reference to the child and is unregistered during teardown. The PDF preparation
  worker inspects a private file with Core Graphics before creating a preview
  item. It requires an unencrypted document with a nonzero page count within
  ArcForge's current preview limit.
  The system service can lose the request to open the file. `EmbeddedQuickLook`
  tells whether the view shows a progress indicator, and `LoadWatch` decides
  when to replace it. The desktop entry point waits 300 ms between two views of
  the same file. [What was measured](../../docs/verification/macos-workspace.md#a-quick-look-view-that-never-loads)
  [QuickLookUI preview view](https://developer.apple.com/documentation/quicklookui/qlpreviewview) ·
  [Core Graphics PDF document](https://developer.apple.com/documentation/coregraphics/cgpdfdocument)

- The Share action takes one retained, immutable `NSURL` from the worker.
  The worker requires a [file reference URL](https://developer.apple.com/documentation/foundation/nsurl/filereferenceurl%28%29)
  and returns its resolved file to the caller for verification. The
  reference stays in memory. The main thread passes only that URL, which
  implements `NSPasteboardWriting`, to `NSSharingServicePicker`. The
  window retains the picker and leaves service selection to the user.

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
  crate. `URLByResolvingBookmarkData:` (`src/macos/bookmark.rs`) goes through
  `msg_send!` too: its `BOOL *` argument is spelled `*` on x86_64, where
  objc2-foundation's `*mut Bool` fails objc2's debug check of the message, so
  the pointer is typed for each architecture's spelling.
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
- Help prepares a plain string on an owned pasteboard item on the main thread.
  The imported `NSPasteboardTypeString` constant lives for the process. The
  item stays retained through the write. Only a successful write can replace
  the selection label with a temporary copy confirmation.
- The Spotlight installer reads a bounded, local property list through Foundation.
  Its file URL is retained for the synchronous dictionary read. The keys are
  strings and the values stay untyped until checked. Both the top-level bundle
  identifier and executable must match before a copy can be replaced or removed.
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
- The access panel of the sandboxed editions (#634) is an `NSOpenPanel` sheet
  with a message and its own button title. `AccessDelegate`, an `NSObject`
  subclass with no custom `Drop` and `MainThreadOnly`, implements
  `panel:shouldEnableURL:` and `panel:validateURL:error:` with the protocol's
  signatures: only the file or folder that was asked for, or a folder around it,
  is accepted, and any other choice gets an autoreleased `NSError` with the text
  to show. The panel holds its delegate weakly, so the sheet's completion
  handler keeps it until the panel ends. Choosing the item in the panel is what
  gives the process access; nothing is started or stopped for that.
  [NSOpenSavePanelDelegate](https://developer.apple.com/documentation/appkit/nsopensavepaneldelegate)
- Security-scoped bookmarks (#634) are made with
  `bookmarkDataWithOptions:…` and `NSURLBookmarkCreationWithSecurityScope`, and
  resolved without interface and without mounting a volume. A resolved URL whose
  `startAccessingSecurityScopedResource` returned true has one owner,
  `ScopedAccess`, which calls `stopAccessingSecurityScopedResource` once when it
  is dropped. `NSURL` is thread-safe, and these calls run on worker threads.
  macOS makes such bookmarks only for signed code.
  [startAccessingSecurityScopedResource](https://developer.apple.com/documentation/foundation/nsurl/startaccessingsecurityscopedresource())
- The save sheet of Convert Archive (#502) is an `NSSavePanel` with an accessory view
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
- `FormWindow` (`src/macos/form.rs`) shows an `arcforge_form::Form` in an
  `NSWindow` of its own: ArcForge Settings, Activity, Select by Filter and New
  Archive. New Archive is a sheet on an archive window that is on screen, and
  stands alone otherwise. Its password is in two `NSSecureTextField`s, or in
  `NSTextField`s while it is shown. The host reports it only when both are the
  same, in a type that is wiped, and empties the fields when the window closes.
  `FormHost`, an `NSObject` subclass, is the window's, toolbar's, fields' and
  tables' delegate, the tables' data source and every control's target. AppKit
  holds all of these weakly, and `FormWindow` retains the host, which retains
  the window (`releasedWhenClosed` is off). `FormPanel`, `AreaView` and
  `FormTable` subclass `NSWindow`, `NSView` and `NSTableView`. They are
  `MainThreadOnly`, have no custom `Drop`, hold the host through a weak
  reference, and override only `performKeyEquivalent:`, `cancelOperation:`,
  `layout`, `setFrameSize:`, `isFlipped` and `keyDown:` with AppKit's
  signatures. Each action is installed only on controls of the class its method
  names; the two with an `NSControl` sender downcast it. The host reports an
  event only after it has released its `RefCell` borrows, and keeps itself and
  replaced views alive with an autorelease, because the answer may update the
  window or drop its handle. An edit found during an update goes out from
  `performSelector:withObject:afterDelay:` with a nil object, for which the run
  loop retains the host. A field whose text counts while it is typed reports it
  from `controlTextDidChange:`. While `hasMarkedText` says that an input method
  has unfinished text in it, new views for the same page wait, because AppKit
  would end that text. The raw handle names the content view, which the window
  retains, or the host when a form of another kind replaced it.
  `tests/form_window.rs` drives these windows without showing them, and with
  `ARCFORGE_FORM_PICTURES=<directory>` it writes pictures that AppKit draws into
  bitmaps of the test process.

The adapter does no archive processing and no filesystem I/O apart from
resolving the files an open-documents event names, on a thread of its own,
replaces no native content view of the document window, and creates no AppKit
windows or views in the background. Open With (#163) asks Launch Services for
the applications of a type on a worker thread: `UTType` from the name's extension, then `NSWorkspace`'s
`URLsForApplicationsToOpenContentType:` and
`URLForApplicationToOpenContentType:` (macOS 12 and later), and
`NSFileManager`'s display name, inside an autorelease pool. objc2 marks
these classes usable from any thread. Opening uses `open -a`.

Notifications after an archive operation (#64) use `UNUserNotificationCenter`.
`currentNotificationCenter` raises an exception in a process without a bundle, so
the crate asks for an application bundle and its identifier first. The calls come
from the thread of the actions and wait, with a limit, for completion handlers that
send owned values through a channel; a late answer finds the receiver gone. The
handlers read `NSError` and `UNNotificationSettings` only during their call. The
permission is asked for before the first notification, never at launch. The delegate,
an `NSObject` subclass without ivars, lets a notification show while ArcForge is in
front. The center holds it weakly, so it is leaked once for the life of the process.

`NativeShell` is neither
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
