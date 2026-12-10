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
  grants. It never writes, extracts or launches archive content. "Open in
  ArcForge" hands the original file URL to the app through `NSWorkspace`.
- **Windows:** the handler runs in Explorer's preview host process
  (`prevhost.exe`), out of process and at low integrity. ArcForge does not
  set `DisableLowILProcessIsolation`. The handler reads only the lent
  stream, and writes only its bounded private copy below
  `LocalAppData\Low`.

FFI stays in one private module per adapter crate, as in the existing
platform crates: `unsafe_code` is denied crate-wide and allowed only there,
with each call documented. The core gains no AppKit or COM dependency.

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
  `ArcForge.app/Contents/PlugIns/` and has no installer step of its own in
  any edition. macOS registers it when the user first opens the app
  (copying the app is not enough), drops it when the app is replaced and
  registers the new copy when that copy is opened, and removes it when the
  app is moved to the Trash. The user turns it on or off in System
  Settings → General → Login Items & Extensions → Extensions (By Category
  on macOS 26) → Quick Look ⓘ, as for other apps' Quick Look extensions.
  The switch and `pluginkit -e use|ignore` set the same election, which
  macOS keeps by bundle identifier through upgrade, uninstall and
  reinstall. When several apps preview ZIP, the system chooses one and
  keeps its choice until something changes it; neither the order of
  installation nor a switch that is on decides it reliably, while
  switching the other app's extension off does. `pluginkit -m -A -D -v -p
  com.apple.quicklook.preview` reports the candidates and their elections.
  Declaring a content type is not proof that the system chose ArcForge,
  and ArcForge never changes another app's election.

  #98 (2026-12-10) adds no installer action, no election control and no
  registration command to ArcForge. The system route above is the only
  one, in every edition: the App Store edition cannot run install
  scripts, and a control that switched other apps' extensions off would
  override the user's choice. The
  [lifecycle contract](../release.md#quick-look-extension-lifecycle)
  lists what each edition must show and which editions are verified.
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

The macOS lifecycle (#98) is recorded in the release contract. The
Windows installer's registration and removal follow #59; signing and
notarization are #61, the App Store edition #635.

## Not decided here

- Payload previews of a selected member inside the preview.
- A Spotlight importer that indexes member names, which BetterZip offers
  as a separate extension (#104).
- File Provider and Shell namespace navigation (see decision 1, #644).
- A Share extension that creates an archive from shared files (#645).
