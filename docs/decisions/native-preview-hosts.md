# Decision: native preview hosts

Status: accepted, 2026-12-08. Issue: #94, for the Quick Look extension (#96)
and the Explorer preview handler (#97) of epic #13. Contracts:
[shared preview model](../native-preview-model.md),
[sources, detection and nesting](../architecture.md#sources-detection-and-nesting).

## Decision

1. **A preview shows an archive's hierarchy inside the host's preview
   surface. It is not a folder the host can navigate.** Quick Look shows
   the outline in its panel; Explorer shows it in the preview pane. Opening
   an archive as a folder in Finder's or Explorer's own navigation is a
   different extension point: a File Provider extension on macOS, a Shell
   namespace extension on Windows. Each has its own lifecycle, interfaces
   and risks, and neither is delivered by this epic. #644 researches
   them.
2. **Each host's own source type is read through the shared
   [`ReadSource`](../../crates/core/src/archive/source.rs) contract of #53.**
   There is no second source abstraction. Quick Look hands an extension a
   file URL, which is a path. Explorer hands a preview handler an
   `IStream`, which becomes a [`HostStream`](../../crates/core/src/archive/source/host_stream.rs):
   bytes the host *lends* for one request.
3. **A lent stream is read in place where the provider can, and otherwise
   through a bounded private copy.** The ZIP provider reads lent bytes in
   place, the way it already reads the files of a split ZIP. A format whose
   provider reads only files (7z, RAR, TAR and compressed streams) gets a
   private copy of at most `PreviewLimits::lent_copy_bytes`, 256 MiB by
   default, made under a budget of its own and removed when the request's
   load returns (see Budgets). A larger stream is refused at that limit
   before anything is copied; a limit of 0 refuses those formats as
   unsupported. A path is never copied.
4. **Every request has a generation and a cancellation token**
   ([`PreviewRequests`](../../crates/core/src/archive/preview_host.rs)).
   Starting a new request, closing the preview or dropping the surface
   cancels the current one, and its late result is dropped.
5. **No extra worker process.** The hosts already run the preview in an
   isolated process (see Isolation), and the preview reads metadata only,
   under short budgets.

## Sources per adapter

| | Path (CLI, desktop, Quick Look) | Lent stream (Explorer) |
| --- | --- | --- |
| Owner | The caller names a file; Quick Look's sandbox grants read access to the previewed file | The host owns the `IStream`; the request holds one reference and releases it when its load returns |
| Seekable | Yes, a regular file. A FIFO or device is refused without waiting on it | Required: the length comes from `IStream::Stat` and reads seek. A stream that cannot report its length is refused before any read |
| Length | The opened file's | `STATSTG.cbSize` when the request starts |
| Stable-source evidence | File identity (`same_file::Handle`), length, modification and change time, checked by `HostFile` | The host's length and `STATSTG.mtime` ([`HostStamp`](../../crates/core/src/archive/source/host_stream.rs)), compared before each operation and after the open. A stream that ends before its length is reported as changed |
| Reopen | Payload operations reopen the path and check identity and stamp | None: a lent stream has no path, and its snapshot's `path()` is empty. The snapshot offers listing and Info only, checks the host's stamp, and cannot be revalidated |
| Identity shown | The file's path | The host's name for the stream (`STATSTG.pwcsName`), for display only and never opened, nor its folder listed (`SourceLayer::Host`) |
| Formats | Every format the core lists by path; a host declares only the types whose listing it verified | ZIP and ZIP64 in place; every other format the core lists by path, through the bounded copy |

When the host reports no modification time (`STATSTG.mtime` zero), only a
change of length is seen; a rewrite of the same length during the request is
then not detected, and the request's short life is the remaining bound. A
host that lends a borrowed file handle instead of a stream would be read the
same way, as a `HostReader`; neither adapter receives one.

The CLI and the desktop keep the path route unchanged.

## Budgets

A preview is background work the user is not waiting on, so it uses the
short [`ArchiveLimits::default`](../../crates/core/src/archive/mod.rs)
budget, not the unlimited one of an open the user started:

- 100,000 entries;
- 32 MiB of central directory;
- 32 MiB of retained metadata;
- 256 MiB read in total;
- 15 seconds.

The model adds its own bounds ([`PreviewModelLimits`](../native-preview-model.md#bounded-work-and-partial-states)):
100,000 records, 110,000 nodes, depth 128, 64 MiB of text, and 5 seconds.
These apply equally to the path and the lent stream. Offsets are checked
`u64` arithmetic in both routes.

A preview has no temporary disk in its open's budget, so a path preview
never copies: the parts of a byte-split archive (`.zip.001`) are not joined,
and the files of a split ZIP are read where they are, as in any open. The
private copy of a lent stream has a budget of its own: at most
`lent_copy_bytes` read and written, and the time the request has left. It is
written in the process's private session folder and removed with the
snapshot before `load_preview` returns. The preview host on Windows cannot
write to the user's temporary folder at low integrity, so the handler starts
its session below `LocalAppData\Low` (`temporary::use_process_root`) and
clears sessions a crashed preview host left there
(`Session::clear_abandoned_work`).

A lent stream is asked for at most 64 KiB per call, and the budget's
deadline and cancellation are checked between calls. Each call crosses into
the host's process, so the Explorer handler reads a 64 KiB block for a
smaller read and serves the reads inside it from memory: listing a
50,000-entry ZIP in place took 150,116 calls without it and 199 with it. One host call cannot
be interrupted: a stream that blocks inside `IStream::Read` holds the worker
thread that made the call until it returns. It never holds the host's UI
thread. Teardown cancels the token and does not wait for the worker.

## Requests and threads

`PreviewRequests::begin` advances the generation and cancels the previous
token. `close` cancels the current request on unload, and dropping the
surface does the same. `load_preview` runs on a worker thread: it opens the
source, builds the model, and drops the snapshot and the source before it
returns, so a lent stream's reference is released when its request ends.
The adapter delivers the outcome to its UI thread and applies it only if
`PreviewTicket::accept` still finds the generation current at that moment.

- **Quick Look:** the view controller starts a request in
  `preparePreviewOfFileAtURL:completionHandler:`. The load runs on a
  background thread and the outline is filled on the main thread. The
  controller cancels its request when it is deallocated.
- **Explorer:** `IInitializeWithStream::Initialize` only keeps the stream.
  `DoPreview` creates the child window, then reads on a worker thread
  through an agile reference to the stream, so the host's STA thread does
  not decode. `Unload` cancels the request, destroys the child window and
  releases the stream.

## Isolation

- **macOS:** the extension runs in its own process under App Sandbox. It
  has no network entitlement and no file access beyond the file Quick Look
  grants. It never writes, extracts or launches archive content. Open in
  ArcForge hands the file's path to the app in a URL; the direct edition's
  extension has one temporary exception, Launch Services opens, for that
  button; see [Open in ArcForge](#open-in-arcforge).
- **Windows:** the handler runs in Explorer's preview host process
  (`prevhost.exe`), out of process and at low integrity. ArcForge does not
  set `DisableLowILProcessIsolation`. The handler reads only the lent
  stream, and writes only its bounded private copy below
  `LocalAppData\Low`.

FFI stays in one private module per adapter crate, as in the existing
platform crates: `unsafe_code` is denied crate-wide and allowed only there,
with each call documented. The core gains no AppKit or COM dependency.

## Open in ArcForge

Status: accepted by the owner, 2026-12-09, for the direct (Developer ID)
edition. Issue: #96.

**Diagnosis.** A Quick Look extension's sandbox denies the `lsopen`
operation. Every `NSWorkspace` open from the extension failed with
`NSCocoaErrorDomain` 256 over `NSOSStatusErrorDomain` -54, and the kernel
logged `Sandbox: arcforge-quicklook deny(1) lsopen`. The extension
context's `openURL:` returns NO at once. Probes on GitHub-hosted macOS 15
runners, Apple silicon and Intel, with the exception below in place showed
the rest: Launch Services opens a document from a sandboxed caller only
with an application that claims its type, so opening the archive with
ArcForge, by URL or by an open-documents event, failed with -10820
(`kLSAppDoesNotClaimTypeErr`) and CoreServicesUIAgent showed "The
application ArcForge cannot open the specified document or URL". ArcForge
declared no document types at the time; since #58 it declares its types at
rank Alternate, and the direct open has not been tried again. Opening a
URL of a scheme ArcForge registers worked, cold and warm.

**Decision.** The direct edition's extension carries exactly one temporary
exception:

```xml
<key>com.apple.security.temporary-exception.sbpl</key>
<string>(allow lsopen)</string>
```

The button opens `com.stokaro.arcforge://quick-look-open?path=<path>`,
with the file's absolute path percent-encoded byte by byte, with the
ArcForge.app around the extension, so that no other copy or application
receives it. It turns off Launch Services' own alerts, so a failure shows
only under the outline. ArcForge accepts the URL only when the event's
sender audit token names a process of its own extension: valid code with
the extension's identifier, ArcForge's Team ID under Developer ID, at
`Contents/PlugIns/ArcForgeQuickLook.appex` of the running app, with the
code directory hash of the extension there. Only then does it parse the
URL, strictly: the exact scheme, host and one parameter, nothing but
unreserved characters and percent escapes, an absolute path of at most
1023 bytes without NUL. It opens that path as an open-documents event
would. Anything else is refused without a message, and the log records
the reason. The sender check is the protection: ArcForge reads nothing
from the extension's container. An earlier version wrote the path to a
one-time request file there. Since macOS 14, App Data protection can ask
the user before one app reads another app's container unless both have
the same Team ID, and ad hoc builds have none. The file was a second gate,
since forging a request also needed write access to the extension's
container, but the sender check alone is enough: macOS writes the sender's
audit token into the event, and ArcForge accepts only its own extension's
code, signature and team. So the file was removed.
The [extension's README](../../crates/quicklook-macos/README.md#open-in-arcforge)
has the details. `cargo xtask package` and `verify-package` require this
exception and fail on any other temporary exception, so a broader one
cannot ship by accident.

**Risk.** The exception lets the extension, a process that parses
untrusted archives, ask Launch Services to open any URL or file it can
name, with the application Launch Services picks. It grants no file access:
files still open in the receiving application under its own rights, and
the extension still reads only the file Quick Look grants. A compromised
extension could launch applications, open web pages or start another app's
URL handlers, which an ordinary sandboxed app may do anyway. A
compromised extension could make ArcForge open any archive the user can
read, read-only, in a window, as File > Open does; it gains no access to
the content. Other processes cannot use the URL, since ArcForge checks the
sender's code before it reads the URL. The sandbox profile language
(`sbpl`) is undocumented, so a macOS update could change what the rule
means. CI clicks the button on every run on macOS 15, in the Apple
silicon leg and in the x86_64 leg under Rosetta 2. On main it also clicks
it on macOS 26 with the Apple silicon package, in the Quick Look macOS 26
ARM64 job. That job waits for the slowest native leg and adds about eight
minutes, so pull requests skip it.

**Precedent.** Apparency's Quick Look extension carries the same
`com.apple.security.temporary-exception.sbpl` entitlement with
`(allow lsopen)` for its "Open With Apparency" button, which also opens a
custom URL, and ships outside the App Store with Developer ID. Notarization
checks the signature, the hardened runtime and malware, not sandbox
exceptions. A Developer ID run of ArcForge's own release has not been
notarized with the exception yet.

**App Store rule.** The Mac App Store edition (#571) has neither the
exception nor the button. App Review asks for a justification of every
temporary exception, and `sbpl` is not a documented entitlement, so the
store edition does not depend on it being accepted. Until the
packager builds that edition, [release](../release.md#quick-look-extension)
and the [App Store setup](../mac-app-store-setup.md) record the rule; the
edition's packaging must sign the extension without the exception and hide
the button, and its verification must fail on any temporary exception.

## Why no extra worker process

An extra process would add IPC, packaging and its own signing to protect
against a risk the hosts already contain: both run the extension
out of process, sandboxed or at low integrity, and both kill a hung
preview. The preview parses metadata only, under the budgets above, and
decodes no payloads. Revisit this if a later slice decodes payloads of
formats with large native decoders inside the preview.

## Minimum systems

- **macOS:** the view-based Quick Look preview extension
  (`QLPreviewingController`) exists since macOS 10.15. The extension
  declares the app's minimum, macOS 11, which #58 publishes and enforces
  as the deployment target of every executable
  ([decision](macos-dmg.md#minimum-macos)). Tested systems are recorded
  by #96.
- **Windows:** preview handlers exist since Windows Vista. ArcForge targets
  Windows 10 and 11, x64 and ARM64, with a native DLL for each
  architecture. #97 tested Windows Server 2025 x64 and Windows 11 ARM64;
  consumer Windows 11 x64 and Windows 10 are not tested yet.

## Activation and removal

- **macOS:** the extension ships inside the app at
  `ArcForge.app/Contents/PlugIns/`. LaunchServices registers it with the
  app. The user turns it on or off in System Settings, under Login Items &
  Extensions on macOS 15 and later, as for other apps' Quick Look
  extensions. When several apps preview ZIP, the system chooses one;
  `pluginkit -m -p com.apple.quicklook.preview` reports the candidates and
  which one is enabled. Declaring a content type is not proof that the
  system chose ArcForge.
- **Windows:** the handler is registered per user, in the native
  architecture's registry view:
  - its CLSID under `HKCU\Software\Classes\CLSID`, run by the preview host's
    `AppID`;
  - its entry under `PreviewHandlers`;
  - the preview-handler `shellex` key under `SystemFileAssociations` for
    every extension of a format the build lists as readable
    (`arcforge-cli formats`), except one whose key already names another
    handler.

  This changes neither an extension's ProgID nor the default app that opens
  it. Removal walks the user's `SystemFileAssociations` and deletes only
  keys that still name ArcForge's CLSID, so it also removes extensions an
  earlier build listed. A handler under the extension's ProgID or the
  extension key itself comes first in Explorer's lookup and wins over this
  one. The [handler's README](../../crates/preview-windows/README.md)
  records the keys and their checks.

  Checked in File Explorer on Windows Server 2025 x64 (build 26100) and
  Windows 11 ARM64 (build 26200) on GitHub-hosted runners: on both,
  `.zip` has the ProgID `CompressedFolder` and `.7z`, `.rar`, `.tar` and
  `.gz` have `ArchiveFolder`, neither carries a preview handler, and the
  per-user `SystemFileAssociations` key is the one Explorer honors.
  `prevhost.exe` ran at low integrity in the native architecture and
  loaded the DLL from the registered path. The
  [native evidence](../../screenshots/native-archive-preview/windows/README.md)
  records the registry before and after, and that removal left no key.

Production packaging, signing and upgrade are #98 and the release work
(#58, #59, #61). They are not part of this decision.

## Not decided here

- Payload previews of a selected member inside the preview.
- A Spotlight importer that indexes member names, which BetterZip offers
  as a separate extension (#104).
- File Provider and Shell namespace navigation (see decision 1, #644).
- A Share extension that creates an archive from shared files (#645).
