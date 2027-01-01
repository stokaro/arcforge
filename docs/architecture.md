# Architecture

## Current scope

The Rust workspace provides ZIP/ZIP64 metadata, bounded Stored/Deflate previews, and extraction into a new or an existing folder through shared core operations, a desktop browser, and a standalone CLI. Filename interpretation retains original bytes and supports explicit fallback/recovery choices. The desktop runs archive I/O and prepared views on bounded background workers. See [current ZIP contracts](zip-browser.md). Archive creation, transactional editing, additional providers, and the complete reference UI remain implementation work in [issue #1](https://github.com/stokaro/arcforge/issues/1).

## Workspace

| Location | Package | Responsibility |
| --- | --- | --- |
| `crates/core` | `arcforge-core` | UI-independent models, operation/capability registry, and shared command behavior |
| `crates/ui-egui` | `arcforge-ui-egui` | Rust desktop presentation and interaction over the shared core |
| `crates/form` | `arcforge-form` | The model of a window of settings: pages, rows, controls, events and search, without a toolkit; no dependencies |
| `crates/platform-macos` | `arcforge-platform-macos` | macOS AppKit toolbar, menus and typed native command/state boundary |
| `crates/platform-windows` | `arcforge-platform-windows` | Windows task dialog for document alerts, Win32 context menus and their appearance, behind typed request/answer boundaries |
| `crates/preview-windows` | `arcforge-preview-windows` | `arcforge_preview.dll`, the File Explorer preview pane handler: a COM server that reads a lent `IStream` through `load_preview` and shows the archive's hierarchy in native Win32 controls |
| `crates/platform-fs` | `arcforge-platform-fs` | The system calls the core and the command-line program need, without a window: filesystem operations on an already-open handle, the Windows console, the credential store and the free memory |
| `crates/quantum` | `arcforge-quantum` | The decoder of Quantum folders in Microsoft cabinets, written for ArcForge from public descriptions of the format; no dependencies |
| `crates/asar` | `arcforge-asar` | A [library of its own](development.md#a-crate-with-its-own-version) that reads, changes and writes ASAR archives and knows nothing of ArcForge. The provider in the core adds what is ArcForge's: capabilities, files beside the archive, staging, review, publication and messages |
| `crates/save-name` | `arcforge-save-name` | The one rule by which every platform's save panel, and ArcForge's check of its answer, gives a new file the chosen type's suffix; no dependencies |
| `crates/sfx-windows` | `arcforge-sfx` | The console program at the start of a self-extracting 7z archive for Windows (#120): it finds the archive after its own image, checks every name, and extracts files and folders into a new folder. The core uses its PE and payload checks to put an archive where it looks; it depends only on sevenz-rust2's decoders and crc32fast |
| `crates/platform-linux` | `arcforge-platform-linux` | The Linux desktop's light or dark preference from the XDG Settings portal over D-Bus, and the window identifier another process uses to attach a dialog to the ArcForge window, without unsafe code |
| `crates/alert-gtk` | `arcforge-alert-gtk` | Linux-only helper executable that shows a document alert as a libadwaita message dialog, transient for the window it is given |
| `apps/arcforge` | `arcforge` | Desktop executable and platform entry point |
| `apps/arcforge-cli` | `afc` | Headless command-line interface over the same core |
| `crates/sdk` | `arcforge-sdk` | The [library](library.md) other Rust programs use: a small, documented facade over the core's operations, with jobs, limits and one error type; no UI or platform type |
| `crates/ffi` | `arcforge-ffi` | `libarcforge`, the C library over the facade, with its header written by cbindgen |
| `xtask` | `xtask` | Checks, builds, tests, and portable development packaging |

```mermaid
flowchart TD
    G["Desktop executable"] --> U["Rust UI"]
    G --> N["AppKit shell on macOS"]
    U --> C["Shared core and commands"]
    L["Standalone CLI"] --> C
    F["C library"] --> S["Rust library facade"]
    S --> C
    X["xtask boundary checks"] -.-> C
```

The core must not depend on `egui`, `eframe`, windowing, or native dialog libraries. The CLI depends on shared core behavior without importing the UI. The two library crates are headless like the CLI: the facade sits above the core, the C library above the facade, and neither may reach a UI crate. The facade is the stable surface for other programs, so the core's own API can keep changing with the app. The desktop executable connects platform startup to the UI. `cargo xtask check` enforces the configured workspace boundaries alongside the other development checks.

### Native presentation boundary

On macOS, the desktop entry point attaches an actual `NSToolbar` and `NSMenu` to its own `NSWindow`. AppKit owns window controls, toolbar layout/materials, menu interaction, search and overflow; egui renders the document contents below it. The adapter has no core or egui dependency. The executable maps its typed commands to the same UI command dispatcher used by portable controls, and mirrors availability, selection, navigation and search state back to AppKit. Unsupported operations remain disabled. The portable toolbar remains available on Windows/Linux and as an explicit attach-failure fallback; a fallback cannot pass macOS native-shell capture acceptance.

The macOS presentation module uses typed `objc2` bindings and main-thread-only retained objects. Its [safety contract](../crates/platform-macos/README.md) covers target/action ABI, weak native delegate ownership, teardown and owned-window identification. Windows presentation keeps its Win32 calls in its private module and records their [audit](../crates/platform-windows/README.md). The Explorer preview handler does the same in its own crate and records its [lifecycle, registration and unsafe scope](../crates/preview-windows/README.md). The separate headless filesystem crate compiles the private filesystem modules under the respective platform directories. Its [safety contract](../crates/platform-fs/README.md) covers borrowed handles, the Win32 rename buffer and the Darwin ACL lifetime. The C library's exported functions read the caller's pointers, so they are unsafe code too, in the one private module its [safety contract](../crates/ffi/README.md) describes. The archive core, the Rust facade, the CLI and the renderer retain the unsafe-code prohibition.

macOS passes the files a user opens from Finder (Open, Open With), drops on the Dock icon or names to `open -a`, and those an app hands over through `NSWorkspace`, such as the Quick Look extension's Open button, as an open-documents Apple event, never in `argv`. winit owns the application delegate and does not forward the event, so `arcforge-platform-macos` replaces AppKit's handler for it through `NSAppleEventManager` at `NSApplicationWillFinishLaunching`, which the desktop arranges before `eframe::run_native`: AppKit has installed its own handler by then, and dispatches the event that launched the application only afterwards, before `applicationDidFinishLaunching:` and the first frame. The handler only reads the event on the main thread. A thread of its own resolves the files, which reads the file system and can wait for a slow volume, queues them as an `OpenRequest` of native paths with the number of files it could not find, and wakes the event loop; the desktop hands the newest request to the workspace. Launch Services activates ArcForge before it sends the event unless the sender opens in the background, so the desktop sends no focus request of its own; it only brings a minimized window out of the Dock, and only when ArcForge was active as the event arrived. Paths come from the file URL's percent escapes, not Foundation's file system representation, which decomposes precomposed names and refuses bytes that are not UTF-8. Launch Services sends bookmarks, resolved without UI and without mounting a volume, whose resolved path Foundation also spells decomposed, so a resolved reference is passed through `realpath` for the name on disk. AppKit does not turn command-line paths into this event (checked on macOS 27.2), so a startup path and an event never name the same launch twice. The workspace treats a request as a file chosen in the Open panel; see [opening files from the system](zip-browser.md#opening-files-from-the-system) for the policy. Each request leaves count-only lines on standard error, never file names: received (on the main thread), resolved (on the resolver thread), and served or waiting for the current task (in the window), so a log shows where a request stopped. Windows and Linux pass the startup path on the command line; forwarding a second launch to the running window there belongs to [#50](https://github.com/stokaro/arcforge/issues/50) and [#56](https://github.com/stokaro/arcforge/issues/56).

The direct-download and Mac App Store bundles also register Finder Services with AppKit; Unpacker does not. A service request carries ordered local file URLs and a typed Compress, Extract, or Test intent. The AppKit callback validates the whole selection before placing it on the existing open-request queue. The resolver converts Finder file ID URLs to paths off the main thread. If any selected reference cannot be found, the document router leaves the whole action unstarted. It activates the app for the explicit command. The document router handles ownership and the ordinary creation, extraction, and integrity operations. Finder’s regular Open With and background open requests use the Apple event handler.

Document alerts go through `NativeAlert`, a toolkit-free description of the question, the consequence and the buttons, and a presenter the desktop installs. On macOS the presenter shows an `NSAlert` through `arcforge-platform-macos`: a sheet on the archive window, or an alert modal to ArcForge's `NSApplication` when there is no window. On Windows the presenter shows the task dialog through `arcforge-platform-windows`. On Linux the presenter supplies an X11 window ID or a Wayland `xdg-foreign` handle to a separate helper process. The portable helper, `arcforge-alert-gtk`, shows an owned libadwaita dialog. Plasma can use the [optional Qt companion](../crates/platform-linux/README.md#plasma-document-alerts) to preserve the same defaults and report actions in the desktop style. If it is unavailable, KDialog handles the prompts it can express exactly. The GTK and Zenity routes remain available according to the alert's requirements. Each answer arrives through a future that the UI polls, so the event loop keeps running: the Windows and Linux dialogs run on a worker, and the AppKit alert answers on the main thread when it ends. A dialog that cannot be shown is logged and reported as unavailable, which keeps the document.

On every OS an alert belongs to ArcForge's window or process: attached to the window, modal to ArcForge, or shown by a helper process ArcForge starts for the window. It never belongs to a system notification service. Without a parent window, rfd's macOS backend shows a CoreFoundation user notification, an alert that belongs to the system and stays on screen after ArcForge exits. ArcForge therefore never shows an rfd message dialog without a window on macOS: with no presenter installed, such an alert is reported as unavailable. rfd remains in use for the open and save panels, which are ArcForge's own `NSOpenPanel` and `NSSavePanel`, attached to the window.

Extraction options open in a document-modal AppKit sheet on macOS and an owned
Win32 dialog on Windows. The workspace supplies the current scope, destination,
policy choices, and validation
state. The desktop returns typed actions to the shared extraction workflow.
Each form has a serial so a response from an earlier destination cannot change
the current draft. The desktop dismisses the options before it presents the
folder picker, password prompt, or extraction confirmation for that window.
On Windows, the dialog thread reports edits to the workspace. Its default action
waits for validation of the latest edit. The Linux workspace draws the form.
When a destination conflict needs a choice, the macOS window presents a second
AppKit sheet with a native table. The user selects a row and chooses its action
from the native popup. The table reads a shared immutable preview on demand.
Only the current review can apply choices or resume extraction. Back releases
the held worker and returns to the destination options.

Settings that persist between launches live in `arcforge_core::settings`: a versioned, bounded JSON object in the user configuration folder. Saving reads the current file, changes its keys and replaces the file in one rename, so keys and schema versions from a newer version and changes from another window are kept; a file that cannot be read is never overwritten. The desktop saves on a thread of its own, collapsing quick changes into the newest. The settings include appearance, hidden files and custom places in Favorites, pane visibility and preferred widths, and the list view. Windows and Linux also save the window size, toolbar visibility, and toolbar layout. Toolbar visibility is saved independently of individual button settings. macOS keeps the window frame and toolbar configuration with AppKit's autosave in the user defaults. Native Favorite paths use a platform-tagged, reversible representation separate from their display labels; a settings file copied to another OS ignores only the foreign paths. **Reset Settings** asks in the platform alert and removes only keys this version owns. `ARCFORGE_PORTABLE_HOME` selects an explicit absolute portable settings directory; an invalid relative value disables persistence instead of falling back to the user profile. egui applies a chosen appearance to the window through winit (`NSWindow.appearance` on macOS, the dark title bar on Windows). The desktop entry point adds what winit leaves out: the Linux portal's color scheme as egui's system theme, and the Win32 menu appearance.

On macOS, **Reset Settings** waits for the settings worker to replace the
file before applying defaults to the window. Cancel is the default. A change
of edition during confirmation requires a fresh decision. An unchanged
second window cannot restore old divider widths when it closes. Other
windows see the committed preview preference unless a user has made a
later choice. A failed reset keeps the current layout and preferences.
The [preset records](presets.md#passwords) and their Keychain references
survive a reset. Saved filters understood by this version, preset defaults,
Drop Bar choices and program approvals are cleared where the edition
supports them.

An unreadable settings file at startup puts Mac preferences and activity
in session storage until the next launch, even if another process repairs
the file. The General page can reveal it in Finder. A newer schema still
supplies supported choices for this session. Neither case permits a reset
or a new Keychain password that would require writing a preset reference.

Normal Open and extraction-parent selection use `rfd` native asynchronous panels parented to the real application window. The UI starts and polls the future on its main thread; it retains native `PathBuf` values independently of display text. Native path labels use the UI's `native_path` formatter: Windows separators remain single, controls and invalid native units remain escaped, and labels are never reopened. Extraction result displays keep the chosen native destination, and saved completions carry the published native path even if preparing its view fails. One pending picker prevents duplicate panels. A document generation guards each result, so cancellation or a stale completion cannot replace a newer document. An extraction parent choice is followed by a compact scope/new-folder review; final placement still uses the core's exclusive new-directory contract. A deliberate advanced Open-by-path action remains secondary.

Filesystem Favorites use a separate worker for actual platform Desktop, Documents and Downloads locations, falling back to an existing Home directory when none are available. At start Files selects Downloads, or else the first place, and lists it, except on macOS when the place is privacy-protected (Desktop, Documents, Downloads, iCloud Drive and other File Provider storage, volumes under `/Volumes`): reading one makes macOS ask the user for access, so Files lists it only once the user opens it (#671). Users add a real folder through the platform folder panel, then remove, rename its display label or reorder it in the sidebar. Temporary and recovery locations are excluded. Discovery, availability checks and directory reads happen off the UI thread and cannot cancel an archive job. Scans inspect immediate children only, limited to 512 entries, 1 MiB of retained metadata and 500 ms checked between filesystem calls. OS-blocked calls are not preemptible. The cache holds at most 32 directories with 16 pending requests; per-path generations reject superseded results. A one-second, nonrecursive metadata observer covers custom roots and expanded folders. A change discards the exact cached generation and queues a fresh bounded scan; missing, removable and inaccessible roots keep their native path with an explicit status. Display labels are separate from native paths. A ZIP badge reports a complete immediate scan of regular `.zip` candidates, not recursive totals or proven-valid archives; partial/error listings have no complete-count badge and say that more items are not shown. Entries the platform's file manager hides are left out, as Finder, Explorer and GNOME Files do: a leading dot and the `UF_HIDDEN` flag on macOS, a leading dot, a trailing `~` and the folder's `.hidden` list on Linux, and the Hidden attribute on Windows. View > Show Hidden Files (Shift-Command-Period on macOS, Ctrl+H on Linux, Explorer's "Hidden Items" wording on Windows) lists them and is saved in `settings.json`; switching it scans the cached folders again, so a hidden entry counts toward the 512-entry limit only while it is shown. Windows files that are both Hidden and System stay out of view, as Explorer keeps protected system files under a separate option. There is no recursive filesystem index.

On Windows, Copy, Cut and Paste wait for a busy clipboard on the UI thread. This is a deliberate exception to the rule that blocking work stays off that thread ([#709](https://github.com/stokaro/arcforge/issues/709)). Only one process at a time can have the Windows clipboard open, and Microsoft Defender, the clipboard history and remote desktop open it after every copy: 10 to 34 ms each time on the GitHub-hosted runners. The window layer gives up after about 25 ms and drops the operation without a message. `crates/ui-egui/src/system_clipboard.rs` replaces it there and tries again every 5 ms. All copies and pastes of one egui pass share a limit of 500 ms; after that the status line says what did nothing and why, and a held shortcut key cannot add up waits within a pass. A worker thread does not remove the wait. Its paste would arrive behind the characters typed after it, or in another field or archive, unless the window held all input until then, and the user would see the same pause. macOS and Linux have no such lock and keep the window layer.

On macOS, Help copies plain text through AppKit. Diagnostics report the live
edition and renderer, scale, menu mode, provider and format information and
selected nonidentifying settings. Desktop Setup reports which integrations
ship with the bundle. Neither operation copies the document selection or its
path. Only a successful pasteboard write reports success. The result appears
for six seconds beside the native path or in the status bar when space is
limited. A new status supersedes it and the selection remains intact.

## Shared operations

Native preview adapters can consume the UI-independent, bounded
[archive hierarchy model](native-preview-model.md). It preserves original record
identities, inferred directories, hidden-item summaries and explicit partial
states while keeping metadata availability separate from provider-approved
payload reads. It performs no payload I/O or filesystem mutation; native host
extensions remain separate work.

Settings, Activity, Find a Command and Select by Filter are forms:
`arcforge-form` describes a window as pages of rows, each with a label, one
line of explanation, a control and search words. The workspace builds a form
from its state in each frame and applies the events of a window by the key of
a row. A host shows the form with the controls of the platform: AppKit in
`arcforge-platform-macos`, Win32 in `arcforge-platform-windows`, and the
workspace renderer in a separate window on Linux. The search is part of the
model, so a query finds the same settings on every system. A host gets a new
form when something changed and after each event it reported, because a
control may show a text that the workspace refused or wrote in another way.
All but Activity hold the archive window on Windows, as dialogs do there; a
question over the archive window waits until such a window has closed.

On Linux and FreeBSD the document window receives the system theme from
the Settings portal. A secondary window can receive no theme from the
window system. Follow System Style uses the last theme reported by the
document as its fallback, including changes while Settings is open. An
explicit Light or Dark choice still takes precedence.

Every command is in a menu. A test goes through all commands and asks for a
reason when one has no menu item, and another compares the menus with
[commands.md](commands.md). The menus, the toolbar and the shortcuts use one
state, `ToolbarState`.

An operation that writes or checks an archive leaves an entry in the activity
log when it ends (`arcforge_core::activity`). The entry is made from the
operation's own report, without passwords, and without names when the archive
keeps them secret. A thread of its own appends it to `activity.jsonl` beside
`settings.json`, under a lock that another ArcForge window respects. The file
is bounded by the number of entries the user keeps; a damaged file is renamed
and its readable entries are kept.

On Mac the extraction worker records each regular file's relative name,
volume and file number from the open handle. A new file counts even if
the transfer stops halfway. A staged copy counts only after publication.
The optional `extracted` list in the local log uses the same limit of
500 names as the report, with at most 64 KiB of name bytes in total.
When a limit is exceeded the whole selection is omitted. Encrypted names
and archives inside encrypted parents never supply this list. File numbers
stay out of copied text and CLI reports. The Finder worker checks each
relative component and every file identity before requesting a selection.
This is a best-effort check at the time of the request. The filesystem
can change again before Finder displays the files.

A change of the settings reads `settings.json`, changes it and replaces it
under a lock of its own (`settings.lock`), so changes that two processes make
at the same moment are both kept.

`ProviderRegistry` supplies the capabilities for each format variant. When a file opens, the provider can narrow the capabilities for that document. The GUI uses the resulting snapshot to enable its controls, and the shared operations enforce the same capabilities before reading or writing. The CLI returns a structured `unsupported` error for an available command that the opened archive cannot perform.

Format capabilities include platform-specific metadata rules for supported
operations. Open snapshots remove the rules for disabled operations.
Creation, update, rewrite, extraction, and UTF-8 conversion expose those
rules through their plans and reports. Per-entry changes remain bound to
the operation's plan and source evidence. The ZIP policy also supplies the
rewrite extra-field classification and extraction permission rules.

ZIP rewrite previews share the writable-record and destination preflight
with Save. The reviewed-save API prepares and verifies a private stage,
then delivers the record changes and actual stage warnings to the
decision handler before publication. The approval applies to this stage.
The transaction rechecks the source, destination, and observed outer-file
metadata after the decision. Cancellation discards the stage.

| Scope | Source | Example |
| --- | --- | --- |
| Compiled variants | `ArchiveProvider::descriptor` in `doctor --json` | ZIP and ZIP64 advertise listing, metadata, name interpretation, preview, extraction and the CLI's integrity and hash operations. Classic ZIP adds rename, deletion and Save Copy. Each [single-file stream](streams.md) format is a variant of `stream-rs`, with creation where ArcForge writes it. The `rars` provider's RAR variant reads every RAR generation and creates RAR 5 and RAR 4. It adds rename, deletion, the archive comment and Save Copy for a RAR 1.5 to 5 archive that rars can write again. The `tar-rs` provider's USTAR, PAX and GNU variants read raw and compressed [TAR](tar.md), create files and folders, and add rename, deletion and Save Copy. `container-rs` reads AR, CPIO and XAR archives and `package-rs` DEB, RPM, macOS installer packages and [supported Windows installers](installer-files.md), read only, with listing, metadata, preview, extraction, test and hash ([packages](packages.md)). |
| Open archive | `ArchiveSnapshot::capabilities` in `list --json` and `info --json` | The ZIP adapter checks its actual footer, central records and layout size before enabling copy edits. |
| Support records | `archive::support` in `formats --json`, `doctor --json` and [docs/formats.md](formats.md) | Every format family in epic #6, with per-operation, per-feature and per-codec status, provider route, evidence and owning issues. Tests reject a record that disagrees with a compiled descriptor. |
| Selected entry or edit | `ArchiveSession` checks | ZIP checks the actual entry's codec and encryption for reads, and comment compatibility for a UTF-8 rename. Shared extraction and name checks validate paths and collisions. |

ZIP64 variant identity follows the ZIP64 footer or ZIP64 placeholders in the central directory. A classic directory can contain a record whose local header uses ZIP64. Save Copy checks retained local records during preflight. It can remove such a record when the remaining records can be verified and preserved.

Registry selection goes through structural detection, described in [sources, detection and nesting](#sources-detection-and-nesting). It reads at most 512 prefix bytes from the authorized regular file and charges them to the traversal budget. A signature at the start of the file decides its interpretation. Only when no adapter recognizes the content does the registry ask `recognizes_name`, for formats with no signature, such as Brotli; a suffix never overrides a signature. No match is `Unsupported`; more than one is `InterpretationRequired`, which lists them. Each adapter performs full validation after selection and receives its own handle to the file, opened again and checked against the identity and stamp detection read. Formats and codecs have string IDs owned by the adapter descriptor. The filename extension is a presentation hint.

```mermaid
flowchart TD
    Registry["Provider registry"] --> Snapshot["Opened archive"]
    Snapshot --> Check{"Operation available?"}
    Check -->|"Yes"| Session["Provider session"]
    Check -->|"No"| Unsupported["Unsupported error"]
```

`ArchiveSession` pins source state for the life of the snapshot, including during filename reinterpretation and staged renames. Entry IDs are dense and scoped to the snapshot. The host owns selection, edit history and extraction placement. Each `EntryStream` must implement selected-entry preflight; the host invokes it before returning an extraction plan and before creating a destination. Adapters validate their retained structure within the stream's limits and then write verified entry streams into host-owned sinks. A preflight error poisons the stream, and so does any copy error. A test reads entries through `verify_entry`, which also reads a symbolic link's target (extraction uses it only to read and check a target, never to write one as a file), and may call `resume_after_entry_error` to go on after damage in one entry's own data; a provider that cannot resume safely keeps the default, which refuses. The built-in ZIP adapter owns ZIP record validation, decoding, bounded reads and the verified Save Copy transaction. Save Copy keeps the provider and format variant and returns a new snapshot with the copy's capabilities.

### Sources, detection and nesting

On macOS, each open archive level keeps a separate scroll position
for the main view and the staged changes view. The window restores
the parent's view generation when returning from a child. If the
selected record was already visible, it stays at the previous offset.
Opening a different child at the same depth resets that level's view.

[Provider workflow checks](verification/provider-workflows.md) follow a file through different views, an image partition and two levels of edits.

`archive::source` (#53) owns the bytes a document chain reads, how they are recognized, and what one chain may use.

A `ReadSource` is an owned, positional, length-bounded source with a `SourceIdentity` and a `check_unchanged` that fails with `SourceChanged`. `HostFile` is the file the user selected. It keeps its handle, `same_file` identity and stamp, and checks that the path still names the same unchanged file. Every open of a path the user selected or ArcForge opened before goes through `open_for_reading`, `open_regular` or `identity_at`, which open without waiting on a FIFO or a device and, for `open_regular`, refuse anything but a regular file: the open itself, the diagnosis of a failed open, a split's input, a session or a provider opening its archive again, and a stamp or identity read from the path. A stamp (`archive::stamp`) is the length, the modification time, the change time and, on macOS, the volume's count of writes to the file. The change time is the inode's ctime on Unix and ChangeTime, read from an open handle, on Windows. Every write moves it, also one that puts the old modification time back, as `cp -p` and `rsync -t` do, and an application cannot set it (except on FAT and exFAT, which keep no change time: macOS reports one that follows the coarse modification time, so a rewrite there that keeps the length and restores the modification time is not seen until a CRC is checked, see [ZIP write limits](zip-browser.md#zip-write-limits)). But it also moves when only the permissions, an extended attribute, a Finder tag or a hard link change, and macOS writes attributes on its own: the date a file was last opened, the quarantine and the access of a sandboxed application, at any time while the archive is open (#1054). Such a change leaves the data alone, so it is no change of the file. The count of writes tells the two apart. `arcforge_platform_fs::data_write_count` reads `ATTR_CMN_GEN_COUNT` from the open handle: APFS raises it for every write, also through a mapped file, and leaves it when the status or the times change. When both stamps have a count for the same file, the count and the length decide, and the times are not compared, so a file that only got a new modification time is unchanged too. macOS gives no count while a program has the file mapped for writing, nor on exFAT and NTFS volumes, and Linux and Windows have none. There the length and both times are compared, and when only the change time moved, the contents decide (`SourceStamp::may_differ_in_status_only`): the session of a single-file ZIP compares its directory and end records with those of the open (`check_session_source`; a failure to read them, an exceeded read limit among them, leaves the change a change, and only a cancel is reported as one), and every other reader compares a digest of the first and last 32 KiB of the file, where an archive has its header or its list (`Evidence`). When they are the same, the new stamp becomes the kept one (`KeptStamp`), so the contents are read once for each such change. The trade-off without a count: a rewrite of the middle of a file that keeps the length and puts the modification time back passes the stamp. An entry's CRC still finds it for a format that has one. The same rule holds for the file an archive is opened from, the volumes of a set and the files beside an archive (`SidecarSeal`), while the archive opens and as long as it stays open. An added file must keep its length, its modification time and its identity from the review to the save (see [files that were closed](#files-that-were-closed) for disks that give a file another identity); while it is read, the count of writes, or else the change time, must stay the same too. A save over the archive compares the count and the attributes that it carries over, without those that macOS manages itself (`RewriteFileStamp`). A change while a file opens, such as of one still being written or one replaced, fails at once with `SourceChanged`, and the diagnosis of the failed open names the file as changed (`OpenFailure::Changed`), never as damaged. A ZIP save stamps the published file again after linking it into place. A pass over the entries, such as a test, an extraction or the read-back of a created ZIP, checks the path, the identity it names and the stamp where it starts and where it ends (`verify_source`); between entries it compares the stamp of the handle it reads with the kept one (`check_session_handle`), and only a stamp that differs takes that full check. The readers of disk images, mail and the other views of `archive/views` make the full check at the start and the end of a pass, and in between at most every tenth of a second, as opening the path takes longer than a small entry. A file moved away during a pass, with another put at its path, is therefore found where the pass ends, and the entries read until then came from the file that was opened and listed. The reader reads at an offset (`pread` on Unix, `ReadFile` with an offset on Windows), so it never seeks. It reads a local header's fixed part, name and extra field in one call, and a small entry's local header, data and data descriptor in one call of up to 64 KiB (`BudgetReader::prefetch`); the header is then read from the file again after the data, and every check of the source drops the bytes kept. The volumes of a split ZIP compare their own stamps, without that directory check; the source check that previews, streams and saves run (`verify_source`) still compares the directory and every local header, and an entry's CRC covers its data. `SourceSlice` is a window of another source. `SourceWindow::new` and `narrow` validate a window with checked `u64` arithmetic before any read, and a slice never reads outside it or accepts more bytes than it asked for. `Spool` is a private copy of an entry: a file created exclusively, mode 0600 on Unix, in a new `PrivateFolder` of the process session (`process_session().private_folder("spool", Sensitivity::Sensitive)`, see [temporary work](#temporary-work-and-crash-recovery)). The session folder is 0700 on Unix and has a protected access list that grants only its owner on Windows, which the copy inherits. The folder is recorded as sensitive, because the copy's name comes from an entry and its bytes may be decrypted, so a recovery scan counts it and never names its file. A crash leaves the folder in an abandoned session, which the startup scan offers to delete; it also still finds the `arcforge-spool-` folders that earlier builds made in the system temporary folder. The process lists every copy it holds with its shared `PrivateFolder`; a copy is created and listed under one lock, and `remove_private_copies` drops every listed folder, which closes its handle and removes it with the copy, and holds back new ones, for a process that is about to end on a signal. The folder of a large ZIP directory's copy is listed the same way (`ListedFolder`), and so is the session folder that holds an extraction's stages when the destination cannot hold them ([staging](zip-browser.md#extraction)). The CLI calls it, and then `temporary::end_process_session`, when a command returns, also after a signal canceled it: the first SIGINT or SIGTERM, or a Windows console control event, sets the flag of the command's `CancellationToken`, and the operation removes its stage and returns `Cancelled`. A second signal, or an operation still running two seconds after the first, makes the handler call both and end the process. The spool is named after the entry's last name component, made portable, so detection by name sees the entry's own name. It is removed when the last snapshot that reads it is dropped, and checks the source it was copied from whenever it is checked itself. `SpoolWriter` refuses a declared size over its limit before creating anything, and stops as soon as the bytes written pass the limit, the declared size, the traversal budget, the deadline or a cancellation. It keeps the free-space reserve of the spool's volume, as extraction does: 256 MiB, or a twentieth of a volume under 5 GiB, checked before writing from the declared size and every 32 MiB on the spool's own handle; `SpoolSpace` names the folder and the reserve. It owns the file until `finish` succeeds, so any failure removes the copy. A finished spool records its CRC-32 in its layer. `SourceCursor` gives `Read` and `Seek` over a source, charges every read and refuses a seek outside the source. `SourceIdentity` lists the layers from the selected file (its path and length) through slices, entries (with their parent snapshot, metadata revision, entry ID, provider and format) and spools (with their length and CRC-32). `repeats_copy` tells a copy that repeats one already in the chain.

A session checks its source at the start and at the end of a stream, so an error in between can come from a file that changed under it: a decoder only knows that its input makes no sense. `ArchiveSnapshot::or_changed` therefore looks at the source once more before an error about the data leaves the core (`ArchiveError::is_about_the_data`: damage, an unsupported method, a wrong password, a failed read), and turns it into `SourceChanged`. `source::FileState` does the same for an open, which has no session yet, from the length, the time and, where it lasts, the number that the file had before. Each open keeps its own list of these states for companion files. Retries and concurrent opens share the traversal counters, deadline and cancellation token. They never share the list of companion files. `OpenRequest::since` takes one from an earlier look, as `afc extract` has it after its attempt to extract while reading. A new operation that returns an error of a provider goes through one of them. When the second look fails as well, `source::look_failed` decides: a file that is gone while its folder is there was changed, and anything else is a disk or a connection that went away. That stays an I/O error, and the archive is not called damaged either, because nothing is known about it. `an_archive_that_changes_while_it_is_read_is_not_called_damaged` runs every fixture of the conformance manifest through eight operations and four kinds of change.

A question to the source, such as whether it has a trailer or a second table, has three answers: yes, no, and that it could not be read. Only the end of the source is a no. `a_disk_that_fails_does_not_change_what_a_file_is` lets each read of the detection fail in turn.

#### Files that were closed

A file is the same one when its identity is the same: its device and inode, or its volume and file ID on Windows. An open file keeps its identity, so two open files can be compared, and a name and an open file. A file that was closed can get another one. Linux makes up the inode numbers of FAT and exFAT, and of some volumes behind FUSE and SMB, and forgets them when memory is short (#1134).

`archive::stamp` has the rule for a file that ArcForge closes and then looks for again, and every part of the core uses it. `identities` finds the kind of the volume in the mount table:

- **The identities last** on most volumes. Only the identity counts.
- **They are made up, and so is the change time,** on FAT and exFAT: it is the time of the last write again after the system forgot the file.
- **They may be made up, and the change time stays,** for VirtualBox folders, for SMB without numbers of the server (`noserverino`), and for a FUSE volume that is numbered by libfuse, such as `sshfs` and `exfat-fuse`. Its root folder has the inode number 1. A program with numbers of its own has another one there (`ntfs-3g` 5, `bindfs`, `mergerfs`, `fuse-overlayfs` and `gocryptfs` that of the folder below), and its identities last. When only a part of a FUSE volume is mounted, its root folder cannot be asked, and it counts as such a volume too.

On the last two, another identity does not yet mean another file:

- `Facts` compares the volume, the kind, the length, the time of the last change to two seconds, which is how FAT keeps it, and the time of the creation to a hundredth of a second. Of a folder the creation counts, as the rest changes with what is put into it; it is opened again through the open folder that holds it, without following a link, so a link in its place is found on every volume. Where the volume keeps the change time, that has to be the same as well for the files to add to an archive, and for the folders if the volume has no creation times: no program can set it, so a copy with the times of the file is told from it. `sshfs` and `exfat-fuse` give the time of the last write for it, which such a copy can have. It is not compared for what ArcForge itself renamed, linked or filled meanwhile, as that moves it. The files an extraction wrote and the folder beside an archive are compared by `Facts` too. Nothing is read for it, so a plan with 100,000 files costs no more than before.
- `FileMark` and `Evidence` also compare a digest of the first and last 32 KiB. The parts of a new archive and the volumes of an open one are compared in this way. It is taken where the file was just written or opened, and compared only when the identity differs.
- An action that moves or removes sources after a create compares their SHA-256 with the archive when the identity differs. After an extraction it compares the ends of the archive, as for the parts of a set.

What stays open: on FAT, exFAT, `sshfs` and `exfat-fuse`, a file to add that was replaced by one with other contents and the same length and times is not noticed. Neither is a copy of a folder with its times on `sshfs`, on `exfat-fuse` and on FAT mounted as `msdos`, which have no creation times. On a volume of the third kind without creation times, such as `sshfs`, a planned folder that something was put into is refused once the system forgot it, also when that is the new archive itself. A record that another process reads, such as the receipt of a reviewed save, leaves the inode number out there. `cargo xtask check` has a list of the places that read an inode number, so that a new one is noticed.

The ZIP and [disk image](disk-images.md) providers advertise `reads_windows`. They open a file range with `open_window`, count offsets from its start and charge reads to a `ReadMeter`. A provider that requires a standalone file receives a spool containing just that range.

A [virtual disk](disk-images.md#virtual-disks-107) retains a checked map of logical runs. A provider with `reads_mapped` can open a `LogicalDisk` layer or a partition slice of that layer through the same source identity. The slice inherits the guest sector size and the source change check. A hole adds output bytes but no physical read. A short physical read is an error. Mapping a disk does not count unallocated bytes as temporary storage. A provider that needs a standalone file still uses the shared spool budget.

A map can also have compressed clusters. A read decodes the whole cluster, and the map keeps the last 8 MiB of them, which counts as memory of the document. A disk whose data is in several files ([VMDK and QCOW](disk-images.md#disks-in-several-files)) is one `SetSource`: the files one behind the other, with one map into them, so every read, limit and source check covers all of them. The map of an overlay copies the runs of the disk below wherever the overlay has nothing, so a read never walks a chain.

A full CD data track can supply the other data tracks of the same image to the [ISO 9660 reader](decisions/disc-tracks.md). The reader takes the volume descriptors from the selected track before switching to disc addresses. Directory records can reach only complete runs with the matching sector form. A partial slice never carries this capability. The physical input and payload map have separate roles. The input supplies the original file list and length, including every continuation header of a split ISZ image. The map locates data for reads and charges the underlying sectors to the shared budget.

A [UDIF image](disk-images.md#dmg-images-116) uses the same logical disk layer. The portable reader indexes a bounded resource list and checks the relationship between the block tables, physical ranges and logical sectors. It discards the first chunk's stream interpretation when the image trailer identifies the container. A nested open decodes only allocated sectors into a private spool and keeps the original source as a parent. The spool charges bytes as it accepts them. A checksum failure also charges decoded output left in the chunk buffer. A failed one-shot LZFSE decode charges the reserved chunk because the decoder cannot report partial output.

`detect` returns every valid `Interpretation` of a source and the one that opens by default. An interpretation has a stable ID (format and start, as in `zip@4096`), the format, provider, offset, length, `Confidence` and evidence in words. The rules:

- A signature at the start of the source decides. Nothing found inside it is offered, so an archive whose data holds another format's magic is still that archive.
- A format without a signature counts only without a signature match, and in one of two ways. Its whole index fits the file (`recognizes_index`), as for a Zanzarah PAK or a catalog of an X game: the first 512 bytes, and for the catalog also the name, rule out nearly every other file before more is read, and an index past a limit is no match. Or the name of the file names it (`recognizes_name`), as for a Brotli stream. The names count only when no index fits.
- A recognized disk image, partition table or file system can offer a second, explicit `raw-disk@0` interpretation. The registry asks the providers for the other views of the recognized format (`SourceView`). A view can carry a check that reads the source within the detection budget, and it is offered only when the check finds something to show: the [snapshots of an APFS container](disk-images.md#apfs-snapshots-979), the partition tables of a [hybrid image](disk-images.md#hybrid-images-and-boot-images-1103) and the boot images of a disc are views of this kind. A disc can also have [several file systems](disk-images.md#discs-with-several-file-systems-1104) for the same files. Its signatures alone do not say which one is the most complete, so the provider may look at them within the same budget (`settle`) and name the default; the others are views. Resolving the label, format or ID retains every choice. A bare `.img` suffix never makes an arbitrary file a disk. With no matching boot sector, the provider checks 104 bytes at offset 1,024 for the ext superblock within the same metered source window. [File system readers](disk-images.md#file-systems-108) retain logical holes as lengths and charge them against output when a user reads them.
- A compressed stream, recognized by its signature or name, whose first decoded block exactly one other provider recognizes opens as that format by default: a `.tar.gz` is a TAR, found with `Confidence::Payload`. Detection decodes only that block, through the traversal budget. The stream stays an alternative for Open As, and it opens instead, with a warning, when the start looked like the other format but the open finds no archive there.
- Inside a program or other content, an archive counts only when its structure checks out. For ZIP, an end record that ends the source, agrees with its central directory, and whose first local header and archive start are where the offsets say; an empty ZIP is not offered. In a signed Windows program the ZIP can also end where the certificates start, which the security directory of the PE header gives, with at most 7 zeros between them. The certificates have to end the file, and the end record of a ZIP that starts before them has to be before them as well. Only its comment can cover them (#1083). For 7z, the provider's search in the first 64 KiB after the program, whose end its headers give: the sections of a Windows program, the segments and the section table of a Linux program, or the segments of a macOS program. For RAR, the provider's own search after a program, in the first 8 MiB, with header checksums (`locate_after_program`). Magic bytes alone, as a program holds them as constants, are never offered. A ZIP whose offsets were adjusted to count from the start of the whole file is not offered either, because the ZIP provider reads archives that start with a local header.
- A recognized [installer](installer-files.md) at the PE boundary opens as its files, with the program as an explicit alternative. The reader rechecks the boundary when opening it. Errors in the installer stay visible. [Three kinds](setup-programs.md) are also found after a 16-bit Windows program or a shell script, which have no view of their own. Such an installer opens before the ZIP that it can end with. A [Godot PCK](game-engines.md#godot-pck) at the end of a program is found in the same way, by its last 12 bytes or by the section that the export made for it. The Inno Setup revision includes the loader and both decoded tables so that a change to the expected digest or file location invalidates a prior selection even at the same size and timestamp. External data uses resolver-bound volumes, and a chunk that runs from one into the next is read through a window for each. Each chunk has an independent checked window.
- Otherwise a supported [program view](object-files.md) at the start remains the default. Each checked archive is an alternative. A ZIP window retains the selected end record, so a second ZIP in a comment cannot change which central directory is read. A program stub with no matching outer view or a sectionless ELF opens its sole checked payload. Without a readable outer signature, several payloads or an archive inside other content require an explicit choice (`InterpretationRequired`).

The order is by offset, then confidence, then ID, so the same bytes always give the same result. `Detection::find` resolves a choice, ignoring case, by ID, or by a format, label or provider that names exactly one interpretation; when none of those match, by a format family, the start of the ID before the first `-` or `@` (`tar` for `tar-pax@0`, `Interpretation::family`), that names exactly one. Several matches are refused with `InterpretationRequired` listing them.

`OpenRequest` carries the filename policy, the per-call `ArchiveLimits`, the `TraversalBudget`, the chosen interpretation (`open_as`), a password, a spool limit, the decoder memory a nested copy takes when it differs from the limits (`copy_memory`) and the `OpenProgressSink` the open reports to. `ProviderRegistry::open_request` opens a selected file; `open_with_progress`, `open_with_password`, `open_archive_with_progress`, `open_archive` and `revalidate_archive_with_progress` create a budget for the one open from the caller's limits and use the same path, so detection, the provider's phases and a copy (`OpenPhase::Copying`, bytes of the declared length) all report to the caller's sink. `open_nested` opens an entry of an open snapshot as an archive. It checks the depth, the parent's backing sources and the entry. For a partition, `ArchiveSession::entry_window` supplies the exact validated range. Its length must match the entry and be less than the source length. A `SourceSlice` keeps the parent alive, records the entry and the range as identity layers and bounds detection as well as reading. Other entries go through the parent's ordinary stream into a spool within the budget. A spool for either path carries the enclosing file's download mark or reports a warning. It never unpacks the rest of the enclosing archive. A parent with no recorded source, such as a Scan for Entries listing or the copy a save wrote, gets its file opened before the entry is read and checked after the copy, so the child keeps that link. What the stream read and the bytes it decoded only to reach the entry, such as the members before it in a solid RAR, are charged even when the copy fails. A copy with the same length and CRC-32 as a spool in the chain is refused as a cycle: the entry holds an archive it is inside.

Every snapshot opened this way has a `SourceLocation`: the selected file and one `SourceLayerInfo` per layer, with the entry it came from (`LayerEntry`: entry ID, display name, parent snapshot, parent revision and provider), the interpretation, the format, alternatives, how many files beside it are named like parts of one file and why saving is off. Two entries with the same display path keep their own IDs in it. A nested layer's metadata revision binds its parent's revision, the entry and the interpretation. A layer inside another archive starts read-only in the shared resolver. The desktop enables staged edits for eligible whole ZIP and ZIP64 children and restricts publication to a new copy. An archive in part of a larger file remains read-only. A self-extracting RAR stays writable because its provider writes the program back in front of the archive. The ZIP save-back workflow uses the parent identity retained by the resolver (#54). The [nested archive decision](decisions/nested-archives.md) (#331) proposes how the desktop opens and leaves a nested layer and records what a chain of two and three layers reads, decodes and holds on disk.

A `TraversalBudget` is the session-owned budget of one chain: depth, bytes read, bytes decoded, retained metadata, memory held, temporary disk held, a deadline and the handles of files beside the archive held open, with the chain's cancellation token. A chain the user started, sees progress for and can cancel has no limits by default (`TraversalLimits::default`): only memory held at once is capped, at 64 MiB, and the spool's free-space reserve applies. A script can set explicit limits, such as `--max-spool-bytes`. Short budgets are for background work the user does not wait on, such as automatic previews and detection scans. Clones share its counters and nothing resets them, except that metadata charged for a layer whose open failed is given back (`MetadataCharge`): a split ZIP's rewritten directory counts once when the open reads the set again. Each provider call gets the caller's limits narrowed to what is left (`provider_limits`), and what it read is charged afterwards, whether it opened or failed. The ZIP, RAR, TAR, 7z and stream providers meter their reads (`ArchiveProvider::meters_reads`): each read from the file adds to the `ReadMeter` of the `ProviderSource`, or of the window, as it is made, and the attempt is charged that count. A provider that does not meter is charged what its session reports through `ArchiveSession::bytes_read_opening`, or one pass of its file, within what it was allowed. A retry, a fallback provider or a child therefore draws on what is left, and a failed attempt does not spend the rest of a script's read limit: a gzip of a cut-off TAR that fails as a TAR still opens as a stream, and a password retry still has the budget. Memory and temporary disk are RAII reservations, refused before anything is allocated or written. Every read, spool write and provider call checks the cancellation token and the deadline. The RAR stream checks the token every 20 ms while rars decodes the members before a wanted entry, and reports their size in `StreamProgress::bytes_discarded`.

`SidecarResolver` is the one resolver for files an archive needs beside it: volumes, cabinets, image extents and backing files (`SidecarKind`). It opens a file only when it is a plain file name in a root the `SidecarPolicy` names (`siblings_of` the selected file is the default root; backing files need `backing_files_in_roots`), or when the user chose that exact file for that reference (`approve`). The virtual disk reader sets that flag for the images it opens: it takes only the plain name of a backing file beside the image, and never the folder that an image names. Before it uses such a file, `named_file` looks where a relative path of the image leads: another file there makes the open ask for the right one, and otherwise a warning names both. The look reads no file, follows no link, enters no other volume and never touches an absolute path. A file the user chose for the name comes first, so an explicit choice wins over a wrong file beside the archive; `ResolvedSidecar::found` records whether the file was chosen or found in a root (`SidecarFound`). A chosen part that the provider finds is not the part it needs is reported as `SidecarDenied` with `selectable` and the chosen file named (`PartFile::refused_choice`), so the desktop forgets that choice and offers Choose File… again. It never searches. A name with a folder or `..`, an absolute, UNC, drive or device path, an alternate data stream, a reserved Windows device name or a character Windows refuses is `SidecarDenied` before anything is opened (`validate_sidecar_name`). A root is opened once, when the resolver first looks in it, so an archive that needs no file beside it opens without its folder being read: on macOS reading a folder such as Downloads makes the system ask the user for access (#685). The root's identity is taken when the resolver is made, and a folder that has taken its path since is `SourceChanged`, not followed; Windows opens the root at once, since a folder's identity needs a handle there and opening one asks nothing. A root that exists but may not be read, as when macOS privacy settings or permissions deny it, is `SidecarDenied` with `selectable` when nothing else resolves, not `MissingSidecar`. The file is opened without following a link and without blocking, so a FIFO or a device cannot stall the open, and anything but a regular file is refused, chosen or not. A `HostFile` opens its path again the same way, to check it (`check_unchanged`) or for a provider's handle (`host_window`), and requires the same identity and stamp: a FIFO put in its place is not waited on, and a link is followed only where the user selected or chose the path. A link, or a name in a root whose file has more than one link and so may be a file from another folder, is `SidecarDenied` with `selectable`, so the user can choose the file itself. A file whose identity (`FileKey`, device and inode or volume and file ID) is already in the request's chain is a cycle. `expect` requires the `SidecarSeal` a reference resolved to before, its identity and stamp, and a different or changed file is `SourceChanged`. A missing file is `MissingSidecar` with the folders looked in. `max_open_handles` bounds the resolved files held open at once, counted in the traversal's budget, so every resolver of a chain shares it, and the handle a provider reopens from a resolved file (`host_window`) takes a place for as long as the document keeps it. `OpenRequest::sidecars` carries a policy into the open, and providers receive it through `ArchiveProvider::open_with_sidecars` as a `SidecarAccess` (resolver, budget, the selected file's `FileKey`) for a file opened on its own, never for one inside another archive. `Parts` (`source/parts.rs`) is the pool of a set's files: each `PartFile` keeps its path, `FileKey`, stamp and length, at most `MAX_OPEN_PARTS` (32) handles stay open, least recently used first to close, and a closed part is opened again with `SidecarResolver::reopen` where it was found, the chosen path or the same name under the same root, never resolved anew, with `expect` set to the seal it resolved to, so a replaced or changed file is `SourceChanged`. A part opened again, even long after the open, takes a place in the open's count of handles (`TraversalBudget::for_reopening` shares the count without the open's limits or deadline), so the bound holds for the document's life. `Parts::check_unchanged` checks every part, and `JoinedSource` reads the parts as one run of bytes for numbered byte splits (`source/split.rs`). #84 resolves `name.partN.rar`, `name.rN` and SFX first volumes with it, in volume order (`rar/volumes.rs`). A split ZIP (#491, `source/split_zip.rs`) resolves its files with it too, `name.zip` as `SidecarKind::LastVolume` and the others as volumes, and reads them in place as an `InPlaceSet`: a `ReadSource` that maps every (disk, offset) to one checked `u64` address, the disks' bytes in order up to the central directory, followed by the directory rewritten for one disk and its end records. A rewritten directory that may pass 4 MiB is written to a `Spool` of the process session instead of memory, so its size is bound by the open's temporary disk and the volume's free-space reserve, not by the traversal's 64 MiB of memory; an open the user started has no limit on central-directory bytes (`max_central_directory_bytes`), as for a ZIP of one file. The ZIP provider opens it through `ArchiveProvider::open_set` with a `BudgetReader` over the source rather than a file. Numbered parts that ArcForge just wrote (#1125) are read the same way: `OpenRequest::in_place` asks for it, `JoinedSource::read_in_place` makes them an `InPlaceSet`, and the 7z, CAB, WIM, TAR and stream providers have an `open_set` of their own, the last two with a `SourceFile`, which is one file or a set. Such a snapshot is read only. Numbered parts that the user opens are joined into a private copy, from which Save As can write. A read goes to the handle held for the part that holds it, without a check of its own. A part's identity and stamp are checked when its handle is opened again, and wherever the provider checks a single ZIP's file, where `check_source_identity` calls the set's `check_unchanged`: before and after an open, a preview, a test or an extraction, and around each streamed entry. As for a ZIP of one file, a part rewritten in place between two checks is read as it is then, and the entry's CRC or the check that ends the operation fails it. The session reports the set's total length, the volume count and the files for Info; the snapshot is read only and checks the set with `check_unchanged` before each operation. A layout of several files that ArcForge recognizes and does not read is refused with `ArchiveError::UnsupportedLayout`, never read as another layout: when detection finds no format, `source/layout.rs` recognizes a split ZIP's file (the spanning signature without an end record, an end record or ZIP64 locator naming another disk, or a `.zNN` name with another `.zNN` of the set, or a `.zip` naming another disk, in the selected file's folder) and a RAR recovery volume (the RAR 5 signature, or a RAR 3 trailer or old-style name with a volume of the set in that folder); a name shows nothing for an entry of another archive; the ZIP provider's preflight and Scan for Entries refuse a split ZIP the same way. A split ZIP's file opened on its own goes to its set instead, and only a file whose set cannot be found by its name, inside another archive or named otherwise, keeps the refusal. The RAR provider refuses a volume opened without sidecar access, as inside another file.

`HostStream` (`source/host_stream.rs`, #94) is bytes a native preview host lends for one request, such as the `IStream` Explorer hands a preview handler. The host's `HostReader` translates its calls; ArcForge asks for at most 64 KiB per call and checks the traversal's deadline and cancellation between calls. A stream that cannot report its length is refused before any read, and one that ends before that length, or whose length or modification time (`HostStamp`) differs at a check, is `SourceChanged`. Its layer is `SourceLayer::Host`, with the host's name for display only. A lent source (`ReadSource::lent`) is read in place where the provider can: `ProviderRegistry::open_lent` runs detection over it, and a provider with `ArchiveProvider::open_lent` reads it there; the ZIP provider does so through a `BudgetReader` over the source, as for a split ZIP, with no file handle (`SourceState::identity` is `None`). For any other format the open copies the stream into a private spool of at most the request's copy limit (`OpenRequest::lent_copy`, from `PreviewLimits::lent_copy_bytes`, 256 MiB by default), under a budget of its own, and refuses a larger stream at that limit before copying; a limit of 0 refuses it as unsupported. An archive after a program is refused. The host's name is never opened and its folder is never listed. The snapshot offers listing and Info only, has an empty `path()`, cannot be revalidated, and checks the host's stamp before each operation. `preview_host.rs` gives each preview request a generation and a cancellation token (`PreviewRequests`, `PreviewTicket`), and `load_preview` opens a path (`open_archive_for_preview`: no temporary disk, so a byte split's parts are not joined) or a lent stream under `ArchiveLimits::default`, builds the [preview model](native-preview-model.md) and drops the source, and any copy, before it returns. A preview host that cannot write to the user's temporary folder starts its process session elsewhere with `temporary::use_process_root`. The [native preview hosts decision](decisions/native-preview-hosts.md) records the adapter boundaries.

#### Nested open measurements

Two ignored tests in `source/tests.rs` measure an entry opened as an archive, run in release with `cargo test --release -p arcforge-core --lib measure_ -- --ignored --nocapture --test-threads=1`. Each builds its fixture, then opens the entry in a child process of the test binary, so the child's peak resident set belongs to the opens: from `/proc/self/status` on Linux and from `/usr/bin/time -l` on macOS. The child opens the entry once in full and then again, canceled part way. `measure_sequential_nested_open` opens a 512 MiB ZIP of one stored entry inside a 2.4 MB gzip stream, which can only be decoded in order, and cancels during the copy, a quarter of the full open's time in. `measure_solid_rar_nested_open` opens a 128 MiB stored ZIP in an 85 MB solid RAR 5, written by ArcForge at level 1, after 256 MiB of text that rars decodes and discards first; it cancels halfway to the time the copy got its first byte, so rars is still decoding the text. Each ran three times; the table gives the median and the range.

| Fixture | Platform | Full open | Peak temporary disk | Child peak memory | Cancellation latency |
| --- | --- | --- | --- | --- | --- |
| 512 MiB ZIP in gzip | macOS | 0.26 s (0.26 to 0.41) | 536,871,032 bytes | 6.0 MiB (all three) | 2.1 ms (1.7 to 5.4) |
| 512 MiB ZIP in gzip | Linux | 0.21 s (0.21 to 0.22) | 536,871,032 bytes | 10.3 MiB (10.3 to 10.4) | 6.3 ms (6.0 to 6.6) |
| 128 MiB ZIP after 256 MiB in solid RAR | macOS | 0.40 s (0.30 to 0.43) | 134,217,848 bytes | 33.3 MiB (32.8 to 35.1) | 2.0 ms (1.9 to 3.0) |
| 128 MiB ZIP after 256 MiB in solid RAR | Linux | 0.60 s (0.58 to 0.70) | 134,217,848 bytes | 31.0 MiB (30.9 to 32.2) | 2.5 ms (2.2 to 7.0) |

The peak temporary disk is the private copy of the whole entry. The budget held 1 KiB of memory; the RAR's larger resident set is the rars decoder and its dictionary. In every run the canceled open returned `Cancelled` and held no temporary disk afterwards. On Linux the child's peak includes about 5.7 MiB the test harness holds before the opens; `/usr/bin/time -l` gives no such reading on macOS. macOS: Apple M3 Pro (11 cores, 36 GiB), macOS 27.2.1, internal SSD. Linux: a Debian bookworm container on a 6-core Intel Xeon E-2276G with 15 GiB of memory and a Linux 7.0 kernel, shared with other containers. Both ran `measure_sequential_nested_open` and `measure_solid_rar_nested_open` with Rust 1.100.1 on 2026-12-04.

### External provider boundary

An external integration can register a host-side `ArchiveProvider` adapter and return an `ArchiveSession` for each opened source. The adapter can translate the shared operations to a negotiated worker protocol. The protocol would carry stable IDs, capability declarations, bounded metadata and entry streams, limits, cancellation and typed errors. The host would own input authorization, destination placement, secret handling and publication. The in-process Rust interfaces are implementation contracts. The [plugin research](research/plugins.md) defines that protocol, its version negotiation and the isolation a worker needs; no plugin loads yet. The support records and container entry model below are the registry side of that boundary.

### Format support records

`archive::support` holds one record per format variant or epic #6 matrix row (`RECORDS`), the providers that implement them (`PROVIDERS`) and the matrix rows themselves. A record lists all ten support operations (detect, list, metadata, read stream, raw extract, transformed export, test, create, rewrite, repair), six features (content and header encryption, solid streams, volumes, comments, metadata preservation) and its codecs by direction. A format no provider ships yet has a pending record that names its owning issues and the boundary a future provider must keep. Aliases and extensions belong to a record and are never counted as formats.

The six statuses have fixed meanings, listed in [docs/formats.md](formats.md). A verified operation, feature or codec needs evidence: independent fixtures, named tests, the targets they ran on and the source revision. Partial needs a note naming the subset. Planned needs an issue. Unavailable is never written in a record: it is computed at run time when the codec of an offered operation failed its self-check, or when its provider is not built for the target. Every provider is part of ArcForge: [no format is read through another program](decisions/archive-helpers.md). `ArchiveError::ProviderUnavailable` and `OpenFailure::ProviderUnavailable` (exit code 13) keep that case apart from an unsupported format, corrupt input, a rejected password (`WrongPassword`, exit code 14), a password that was needed and not given (`PasswordRequired`, exit code 15, which the RAR provider reports for encrypted headers and entries) and a limit. The RAR provider produces `WrongPassword`, with `PasswordEvidence::CheckValue` when the archive's check value refused the password and `PasswordEvidence::Checksum` when only the decrypted data's checksum failed, which damage would also cause. The LHA reader opens the same checked file or lent source as the other built-in readers. It stores member offsets and checks decoded lengths and CRC-16 on open and again during Test. The [archive helper decision](decisions/archive-helpers.md) records the older libarchive adapter, now available only by explicit registration.

Every capability maps to one support operation (`SupportOperation::of`). `support::validate` checks the records against each compiled `ProviderDescriptor`: the operations a record offers must be exactly those the descriptor declares, and the same holds for content encryption, volumes, comments, metadata policies, the decoded codecs and the codecs the writer produces (`FormatCapabilities::write_compression`). Solid streams are declared by `FormatCapabilities::solid_streams`. Header encryption has no descriptor flag yet, so no compiled variant may claim it. Offered operations need a record provider; a bundled provider must be compiled and declare the variant. Validation also rejects duplicate identities, features or codecs, aliases or extensions that are another record's identity, missing operations or features, pending records with features or codecs, matrix rows without a record, verified claims without complete evidence and provider versions that differ from the compiled ones. Core tests run it, check that evidence paths, tests and targets exist and that provider dependency versions match `Cargo.lock`, and keep `docs/formats.md` equal to `support::render_markdown()`. The CLI's `formats`, `doctor`'s `format_support` summary, the desktop's Help diagnostics and the inspector's implementation row and disabled-operation reasons (`ArchiveCapabilities::unavailable_reason`) all read these records. A reason names a provider missing on this machine as unavailable, a capability the variant does not declare as not offered, and otherwise the record's unsupported or planned status with its note and issues. The format summaries in `formats` and `doctor` also count this machine's provider availability.

### Container entry model

`ArchiveEntry` keeps the ZIP-shaped fields the ZIP reader and writer use. Its `container` field (`EntryFacts`) carries what the provider actually recorded: size, packed size, check values and codec, each `None` (JSON `null`) when the format or the record does not state it. A provider without sizes or checks therefore never reports zero for them. Everything that shows or sums sizes reads these facts through `recorded_size`, `recorded_packed_size` and `recorded_crc32`: the desktop columns, inspector and totals, `list` text and CSV, entry properties and the preview totals. An unknown value is shown as Unknown, `?` or an empty field. A sum that leaves out unknown values is labeled "At least" and counted in `unknown_sizes`. An entry with no recorded size is never previewed automatically.

`container_listing` builds the provider-neutral listing (`list --container --json`): one node per record with its raw name bytes, display name, name state, provenance and encoding, and a parent. A path's parent is its first directory record; an ancestor without a record becomes an explicit synthetic folder with its own `synthetic` ID, no raw name and no recorded values. A synthetic folder that shares its path with a file record carries a warning. A record whose name is not resolved, or is not a plain relative path (an empty, `.` or `..` component, a leading slash, a backslash or a control character), has no path or parent; a resolved one says why in `warnings`. Duplicate records keep their own IDs.

Record IDs are scoped to a snapshot. `ArchiveSnapshot::entry_ref` binds an ID to the snapshot, its metadata revision and the provider version; `resolve` refuses a reference from any other snapshot with `StaleEntryReference`. Filename reinterpretation and display views keep the snapshot, so references stay valid; reopening, saving or a provider change makes a new snapshot and old references stop resolving instead of naming another record.

The [automation decision](automation.md#decision) describes the proposed operation and job boundary over these services. The headless CLI is the current automation entry point.

On Windows, attaching the integrated caption compensates for the newly extended client so the saved window size still applies when it opens normally or restores from maximized.

The Windows application reads the user’s text scale at startup and applies it to font metrics before constructing the workspace. It uses Segoe UI Variable when both the regular and semibold faces are available. The static pair remains the fallback. Monitor DPI and the application zoom factor remain independent. Caption search moves to the command area when the measured field is too tall. The Files pane uses the measured line height to decide when to give names priority over decoration.

## Document generations and background results

The Windows Inspector draft captures the prepared document, scope and effective output options. A read-only worker expands folders and evaluates filters with the shared extraction code. For search results or a filtered preset it derives placement and destination claims from the exact output IDs. A changed proposal requires a fresh preview before confirmation. Explicit placement takes precedence. It can return paths for new entries as well as existing-file decisions. A changed target cancels its read and suppresses the obsolete reply. A draft permits one outstanding read. Closing it signals cancellation. Document identity, selection, filter, destination and options are checked before the explicit action hands the reviewed IDs to the normal job queue. The write job still performs its own filesystem checks. A preview never reserves a path or authorizes a replacement.

On macOS, a member move conflict belongs to one edit request. A later
request invalidates the question. A verified copy of the archive file
whose original could not be removed is already on disk. Its warning
owns both paths across the reopen. Queue it after submitting the open
so the modal state cannot block that request. Installing the new document
may clear the old error but must keep the warning. Show in Finder uses
the original path even after the represented URL changes. Bind the
status to the reopen request. A failed or canceled open must never pass
its status to an unrelated archive.

The Mac extraction sheet gives each open Limits disclosure its own
response channel. The worker opens the chosen parent and reads the
volume's available space and reserve using the same calculation as
extraction. It holds no archive. Changing the parent, retrying after
a failed preflight or closing the disclosure retires the receiver.
The sheet stops waiting after five seconds. At most two queries per
workspace may remain in flight so an unresponsive mount can be
superseded without starting unlimited threads. If both are occupied,
the sheet reports the measurement as unavailable. The extraction
worker still checks the destination independently before and during
the write.

On macOS, Share can use one saved file. The preparation worker derives
its identity from the original host handle or the writer's retained file.
Undo and Redo must never adopt the file currently occupying a path.
The sharing worker binds a temporary system file reference and checks
both its resolved target and the document path against that identity.
The window discards a late result when the generation, prepared document
or eligibility changes. The picker receives the reference itself. A
replacement at the old path cannot take its place while the picker is up.

On macOS, Repair Copy retains the open RAR session while the save panel
is up. The worker reopens through that session and checks the same file
handle through publication. A failed open has no session. Its repair
starts from the selected path. Rebuild Volumes keeps the identities
of the checked parts through the question and any folder picker. Before
staging, compare those identities and the complete report with a fresh
check. Only that checked set can reach the writer. A different set needs
another decision, even if the missing filenames are identical.

When a Mac test report asks to select entries, keep the current selection
until the archive worker checks the tested session again. A new request
supersedes this check. Only a reply for the current request and document
generation can expand ancestors and move the Inspector. The saved archive
can include entries already staged for deletion. Keep them in the report
and exclude them from the reveal action.

The Mac extraction form's Show All command pins the full output review and
the outstanding metadata question to the queued extraction request. The
worker optionally retains the new paths from the same preflight as the
conflict rows. The list includes implicit parents and resolved ancestor
names. These paths are display data. The writer plans again against the
open destination and the selected source. Back from Activity parks the
preview and any waiting decoder with the same job. Cancel drops the
question and stops the job. A fresh destination form starts a new request.

On a preflight space or folder access refusal, the Mac can reopen the
folder panel for a foreground request. Recheck document identity, target
and selected entry and folder identities first. Discard the old request,
including target decisions. Canceling the panel returns to the editable
draft. A partial write has a report and cannot take this shortcut.

On macOS a path decision retains the entry ID and the target's device,
inode, kind, length, modification time and change time. The worker samples
the target without following links. A merged directory can gain children
without invalidating decisions for its siblings. The final output list
limits blanket replacement policies to the replacements shown. Preflight
checks the entry and the target again. The writer also checks the target
when placing a file, publishing a staged copy or creating a link. These
checks leave a short interval between the last inspection and the system
rename. They cannot exclude a concurrent change during that interval.

On macOS a change of view can interrupt the automatic preview on the same
worker. The layout request keeps the entry ID and the new filter ticket.
Only a successful reply for that ticket can visit the parent in Columns
or Icons and restart a bounded preview for a still-selected record.
Entering Outline opens the selected file's ancestors. Canceling the
transition preserves the previous Forward destination. Searching within
the same folder and filename policy keeps a visible selection and its
preview. A newer query can take over an interrupted automatic read only
for the same physical record. Hiding that record or changing documents
discards the retry. Explicit preview requests are never replayed
automatically.

After search narrows a range to one selected row, the Inspector, arrow
keys and next Shift selection follow that row. A staged copy retains its
staged key. A stored folder retains its own entry ID as well as its path.
Clearing search cannot select hidden rows again. A result list with no
surviving selection opens without an automatic first selection.

On the Mac, the job that builds the rows receives the visibility flag
with the list order. It drops hidden matches before building the outline
and marking a selection. The complete snapshot, edit history and archive
totals stay intact. The inspector counts identical full paths by searching
the sorted outline, independent of the visible sort. Only the record ID
within that document generation identifies a preview, checksum or edit.

The Mac folder Overview looks up the folder in that same sorted outline.
It samples up to four images from the first 64 rows in the subtree and
uses the existing thumbnail worker and preview limits. Hidden descendants
respect the current view. An image waiting for a password or a staged
replacement keeps its original bytes out of the sample. In Icons the
overview uses only cached pictures so it cannot replace the grid's queue.
Folder totals and extraction still include the complete subtree.

The Mac extraction sheet evaluates a preset or one-time filter on a
worker bound to the prepared document, scope and selected record IDs
and folders. A rule change drops the pending job and its private reply
channel. The workspace checks the document and scope again before
accepting a result and submitting an extraction. The worker expands
folders, removes overlapping IDs and intersects the result with the
filter. Only a nonempty answer can start path review or extraction.
Both consume the same exact IDs, including when a relative date rule
would yield different results if evaluated later. The extraction task
retains the Automation requirement and the count excluded for missing
metadata. Password checks use only the reviewed records. A destination
retry requires the original scope and a matching result in that document.

On macOS, releasing an archive drag while a folder opens can leave a
move or copy waiting for the list. Escape withdraws that edit before
the list can submit it. The folder can finish opening. Canceling the
worker or restoring the previous list also discards a pending drop.
The edit still validates all selected records together.

On macOS, Open Recent stages an inline rename before routing to an
existing window. If no window owns the path, the document worker checks
it under the usual access grants before a document transition. A check
queued behind a list or preview belongs to that ticket. The routing
request and the missing-file sheet both belong to the document
generation. Removing the recent record invalidates a late reply.

On macOS, reading a different archive into this window uses a new
request number in the current document generation. The old document
keeps its selection, reports, edits and temporary copies. The incoming
file uses the current entitlement and its own set of companion files.
The window claims both paths while reading or waiting for the matching
password, access, recovery or file choice. An unrelated panel cannot
claim a canceled path. A close request stops the replacement before
asking about edits. Only the current worker's successful listing
advances the generation, releases the old document and installs the new
one. A changed input during recovery cannot invalidate the old source.

For preview transitions, the document's AppKit observer listens only
to its registered preview. It records the document frame and display
on entry and uses them on exit. For up to two seconds the observer
can also correct one return to the exact launch frame on the same display
after the Space switch, even when Space closed the viewer and made the
document active. AppKit can first move the origin back to the launch
position and then signal a resize while the document still has its
chosen size. A move notification, a drag, another viewer or any other
resize cancels that correction. Closing the preview removes its observer registrations. A new
document that exceeds the display's usable area fits within that area.
Only the first document restores the main window's saved frame.

On Mac, each selected archive row retains its name and selection
attribute. Its accessibility help also says “Selected” before the path
and edit detail. VoiceOver can read a row under the pointer without
speaking its selection attribute.

The Mac path bar and selection overview total up to 512 selected records
from prepared metadata, counting each selected subtree once. The overview
samples at most four names beyond this limit and leaves out totals and
common properties. Pictures share the bounded Icons worker. While the
grid owns its queue the overview draws only cached results for that source.
Unconfirmed replacements and staged items use file icons.

The desktop implements this snapshot/generation approach adapted from [hiewbie](hiewbie-reuse.md). `ArchiveSnapshot` owns metadata and a provider session. Its per-open identity and entry IDs remain stable during reinterpretation. For ZIP, the reproducible metadata revision includes the central directory/footer and every bounded local header, original name and extra field. Reinterpretation, including explicit selection of a local or central filename representation, uses this retained evidence. It never discovers a new output path during streaming. The UI advances a checked generation on open, close, and interpretation changes, and gives each request a separate checked identity. It applies a completion only when the exact generation/request ticket is current, and preview results must also match the selected entry.

One persistent worker performs the jobs over an open document: archive reads, search/cache preparation, filename reinterpretation, bounded previews, staged editing and Save As. Testing, extraction, conversion and the writing of a new archive run as queued operations beside it (below). Request and reply channels are bounded; the UI retains at most one latest pending request and cancels superseded work. Preview rows have explicit limits. Prepared names and folder rows grow with the listing that opening holds; a folder row refers to the name that holds its path instead of copying it, so memory stays linear in the listing however deep the names are. Lists are rendered virtualized. Work the user starts over an opened document (a filename review, a UTF-8 conversion check, a listing export, a cleanup review, a save) reports through the same latest-progress slot: the core's `WorkProgressSink` passes a phase change on at once and other reports at most every 100 ms. A save reports through `ArchiveSession::save_copy_reviewed` as it checks the entries it keeps, writes them to its stage and reads the stage back, with the entries done and the bytes; the RAR provider forwards the entries rars has packed and the bytes it reports writing. PNG/JPEG pixel decoding runs on that worker after core payload verification, with input/dimension/output limits; the UI only uploads the prepared image texture. Opening and reopening an archive report their progress through the same latest-progress slot as extraction, tagged with the request's ticket: the core's `OpenProgressSink` passes a phase change on at once and other reports at most every 100 ms, and RAR header reads report from inside the reader rars keeps, which lets go of the sink once the headers are read. Read-only cancellation invalidates its ticket without blocking the UI. Each open (Open, Revert, Scan for Entries, an open with a chosen interpretation or password, and an archive inside another) runs on a thread of its own, so a canceled one whose read does not return, as on a share that stopped answering, does not hold up the next (#562). The canceled open ends by itself: its ticket makes its result stale, its progress reports are dropped, and it removes its private copy, spilled index and session folder when it returns. At most two canceled opens may still be ending when the next one starts. With more, the new open waits, the status line says "Stopping the previous open…", and it starts when one of them has ended. An open is refused like any other job while an exclusive ticket is held. A job that waits for a thread of its own, as the compressed TAR listing waits for its decoder and a RAR stream for its producer, waits in 20 ms steps that check cancellation and the deadline, and does not join a thread that may be blocked in a read: the job returns, and the thread ends after that read and releases its handle. A RAR producer that is no longer wanted is canceled, its channel closed, and left to end by itself (#564). The [open progress decision](decisions/open-progress.md) defines the stages, counters, totals and terminal states of an open and the measured gaps that remain. An extraction that holds the decoder of a solid archive for its review (#578, [solid archives](apple-double.md#solid-archives)) keeps its job while the review is open: the job sends the review through its progress slot with a channel for the answer, and waits on the channel in 100 ms steps that check cancellation, with the stream and the staged files on its own stack. The conflict list or the metadata review sends the answer to that job instead of submitting a new one. Closing the review drops the channel; the job then ends canceled. Quitting while the conflict list is open closes it the same way, and the window stays open until the job has ended and removed its stage. The source and resource limits are documented in [the ZIP contract](zip-browser.md).

Oversized JPEG previews use reduced-resolution decoding on the same worker.
ArcForge chooses the JPEG output scale before decoding. It budgets the
scaled sample planes, packed pixels, metadata, row scratch, and any
full-resolution coefficients required by progressive or multi-scan coding.
The decoded raster is capped to a final 2,048-pixel side before upload.
Cancellation checks run during the metadata scan and JPEG decode. The
verified original payload remains the source for Hex and file operations.

On macOS, the Inspector and the Preview window format a whole Hex copy
on a worker using the same immutable bytes as the preview. The Inspector
checks the generation, selected entry, active tab and payload identity
again before publishing. Closing the preview cancels its pending copy.
Both paths sample the pasteboard ownership count without reading its
contents. AppKit checks it again before preparing the text item and
immediately before clearing the pasteboard. This discards deferred results
when another app or document has copied in the meantime. The final check
and write are separate calls.

Each workspace can run a paged preview beside one canceled preview whose
read has yet to return. The bound also covers paged image decoding and
preparation for system Quick Look. At capacity the workspace keeps the
latest request and can cancel it while it waits. Archive opening has its
own limit. An exclusive operation submitted to the document worker waits
for these preview jobs to return and drops their canceled replies before
starting. Standalone compressed streams open a checked input cursor per
decode. A canceled read can keep its own cursor until it returns.
[Stream source checks](streams.md#reading-and-its-results).

On macOS, a worker that detects a changed source invalidates the displayed
preview even when the document is minimized. The background poll releases
the embedded viewer, drops the old thumbnail worker and cancels outstanding
preview reads. Neither the icon grid nor the selection summary starts a new
worker for that revision. Reopen validates the source and still asks about
staged changes. A renderer failure alone leaves verified bytes available.

Maintain a distinct document identity and a monotonically increasing generation. Advance the generation when staged contents change, including undo/redo, when the backing source changes or is replaced, and when provider selection or settings change the interpretation of the document. Never reuse a generation for the same document identity; handle counter exhaustion explicitly. Keep one document-wide generation until measurements justify finer invalidation.

Start each indexing, search, preview, metadata, or validation job against a defined snapshot. Capture the document identity, generation, backing-source identity, provider/configuration revision, and job/request identity. A snapshot may own immutable metadata and a bounded source reader; it does not imply copying the entire archive into memory. Describe the source's consistency guarantees, including how external writes, truncation, or replacement are detected. A pathname or timestamp alone is not proof that the bytes are unchanged.

Apply results only while the captured document generation and relevant request remain current. Perform that comparison at the state-update boundary, together with checking cancellation, so a result cannot pass an earlier check and then overwrite a later edit. Request identity also matters when a user changes a search query or selected preview without changing document contents. Ignore stale progress and completion events, release resources owned by that job, and leave current UI/document state untouched. Cancellation is cooperative; its arrival does not prove a worker has stopped or undo a completed filesystem write. The inspector's SHA-256 action uses the integrity worker with a single saved entry ID. Its result is shown or copied only for that selected entry and document generation while the source remains current.

When a recovery or watched-copy update needs the original archive reopened,
the workspace waits for the desktop to resolve its open request. The
request remains pending until it reaches its document window, another
window is found to own that source, or routing fails. When another window
owns the archive, ArcForge brings it forward and keeps the edited copy
available for recovery from the original workspace.

On macOS the startup scan can finish before the desktop routes a Finder
request. Delay the recovery question until routing and the first archive
read finish. An earlier sheet would reserve the empty window and cause the
requested document to open in another window above the question. Keep the
scan result pending and let Open use the window in the meantime.

The startup recovery scan classifies abandoned files before spending any
remaining budget hashing editor updates. An update from a dragged copy
requires its recorded payload path, the backing files of the original
archive, its metadata revision, and the original entry ID. Staging copies
the checked version into private working storage and compares its digest
again. If the editor or the archive changed during recovery, ordinary file
recovery remains available. Staging leaves both the archive and the file
held by the editor in place. After Save publishes the update at the
original path, ArcForge records the version written and the new archive's
file identities. A later scan keeps that version in the grace period
without offering it again. A new editor save remains recoverable as a
file. Save As to a different path leaves the original recovery decision
available.

The entries a [filter](filters.md) takes belong to one state of one document. `filter_archive` in the core runs the compiled rules over the archive's records and the staged changes, and its `FilterSelection` gives the entry IDs only for the `FilterScope` it was made for: the snapshot, the metadata revision and the caller's own count. Select by Filter raises that count whenever the workspace has another prepared document, which covers a staged change, an Undo, another reading of the filenames and a reload. It stops the run it had started, turns its buttons off and starts another one. Each run has a thread of its own and not the worker's, because the worker takes no such work during an operation, and the window must answer while one runs. A button uses the selection that was on screen: if the document changed since, `StaleSelection` refuses it, so nothing happens to entries the user has not seen. Select and Extract mark the rows once the list of the same request has arrived, and then compare the rows with the selection. If the list cannot show all of it, nothing is selected.

A nested layer (#53) is a snapshot of its own, with its own identity and entry IDs, opened from a parent snapshot and bound to it through its `SourceLocation`. Its slice or private copy checks the parent source, so once the selected file is replaced or changed, every operation on a nested snapshot that reads (`check_backing`, streams, previews, extraction, a test, reinterpretation) fails with `SourceChanged`, and so does opening another child from the parent. `check_entry` answers from retained metadata and reads no file, so the interface can ask it while drawing. Revalidating a nested snapshot by reopening its path is refused; the enclosing document reopens it. The budget belongs to whoever owns the chain: a desktop document or one CLI invocation. Neither a child nor a provider retry can reset it. The CLI keeps one budget for the whole invocation, across password retries, `--open-as` and every `--inner` layer. The desktop sets no traversal limits, so a later attempt, after a password or another choice, runs as a job of its own with its own budget and Cancel.

A desktop window shows one level of a chain at a time (#54, [archives inside the archive](zip-browser.md#archives-inside-the-archive)). The core's `nesting::Levels` keeps the levels behind the current one, outermost first, each with its folder history (`FolderHistory`), the entry the next level came from (`NestedEntry`: entry ID, display path, its place among the parent's entries with that path and their number (`NameOrdinal`), the chosen interpretation and the parent's metadata revision) and what the window keeps of it, an opaque value the core never reads. In one revision the entry ID alone names the entry, so a reinterpretation of the parent's filenames keeps it; a parent read again with other metadata must also show the same name under that ID, as the same one of as many entries with that name. A ZIP entry's ID is its record's index, so after an entry before two with the same name is removed, the ID names the other one, and Forward refuses it as no longer in the archive. It also keeps the child the current level left last, with that child's history and its own child, so Forward opens the chain again; showing a new folder or opening another entry drops it. The window opens a child with a job of its own (`Task::OpenNested`) against the parent document it captured, with blocking selection, and installs it only while that ticket is current. Until the job ends the window treats it as a file operation and starts no other job, since the single worker would cancel the copy for it; the controls that would start one are dimmed, and a drop, the Files sidebar or another open that reaches the window says to wait or request cancellation; the copy takes the decoder memory the user agreed to for the parent, through `OpenRequest::copy_memory`, and the child's own open takes only what the user agreed to for the child, which a new copy starts without. Installing the child advances the generation and gives it a document token of its own, so no job, copy or alert of the parent applies to it. Leaving a level advances the generation again, shows the kept parent as it was, with its folder, selection, inspector tab and preview, and releases the child's document, its decrypted copies and, once no snapshot reads it, its spool. Every copy from a level inside an encrypted one counts as decrypted: the child's `LayerEntry` records whether its entry or its parent's list of files was encrypted, and `ArchiveSnapshot::inside_encrypted_layer` asks every layer down to it; for the same reason such a level's filename choices stay in the session, and remembering them returns `PrivateArchive`. Opening another file, closing the window or reopening the file releases every level. A change found inside a level marks the parent's file as changed too. Back and the path bar keep a dirty child active until its edits have been saved or reverted.

The Windows Back and Forward menus read the current level’s bounded folder history. A choice identifies the starting visit and the target visit by position. The menu checks the document generation on return. The workspace also checks the current position, folder and navigation permissions before calling `FolderHistory::revisit`. Revisiting the same path at a different position keeps the intervening visits. Dismissal and invalid positions leave the cursor in place. Protected names do not enter the menu.

The macOS workspace commits a folder visit or a Back or Forward step
only when the matching filter result replaces the rows. It retains
one lead key, its selection state and the vertical position per
unfiltered visit, bounded by the same 128 steps as `FolderHistory`.
Repeated visits to a path have separate positions. Each parent keeps
its positions while a nested archive is open. An edit, a replacement
document or a visibility change that removes private history clears
the saved positions. A row number alone never restores selection.
Returning checks the entry ID or folder or staged path against the
current rows and requests a fresh preview where appropriate. A changed
layout can require revealing the lead instead of reusing the offset.
Archive Test supplies its own destination selection.

On macOS, entering full screen with a document records its frame and
display separately from the image viewer. At the document's exit
notification, AppKit can fill the original display's entire usable
area. In that case the observer restores the user's frame immediately.
After that notification only the exact launch frame on the same display
can trigger a correction. For list
and outline rows, a taller viewport can clip the requested scroll offset
at the last page. Shrinking the viewport recovers the offset while keeping
the current visible lead in view. Scrolling away from that limit or
replacing the rows supersedes the earlier position.

A child Save writes to a caller-owned new file using the already verified private copy. Before publishing, the ZIP writer computes SHA-256 from the verified stage on the worker, within the save's read and time limits. The saved-child receipt binds that digest to the opened parent's identity, revision and entry ID. A changed parent prevents staging even when the new child copy is intact. A parent Save compares the digest while reading the replacement and refuses to publish if the child's bytes differ. The UI applies the worker result only to the requesting document generation. A successful handoff restores the enclosing document with one undoable replacement and stops any pending document transition so the user can decide whether to save the parent. Published child files live outside the disposable spool and remain at the chosen path across cancellation, failure, close and restart.

What reading an AppleDouble member found (#553, [macOS metadata](apple-double.md)) is kept per document, not per generation: each snapshot builds its own index of names from its own entries, and shares the contents read with every snapshot that `with_origin_of` derives from it over the same provider session and with each clone, such as the snapshot that projects staged renames, since names do not change bytes. A clone never inherits an index: a staged rename to or from a `._` name changes which members are metadata, and Undo returns to the snapshot of the stored names. Building an index is a pass over every entry, so the desktop's worker builds it when it prepares a document, its staged names included, before the Kind column or the inspector asks on the interface thread. Only a result a later read would repeat is kept (metadata, not metadata, unreadable); a locked member is asked again once the password is given, and a canceled or failed pass, or one that finds the source changed, keeps nothing. A save or a reopen makes a new session and starts empty.

Key derived caches by the snapshot identity plus the operation's inputs, such as entry identity, search query, decoding choice, or preview limits. Stable entry identifiers alone are insufficient across generations. Do not retain references into provider-owned buffers after their snapshot/source is invalidated. Either own the needed metadata or keep an explicitly owned snapshot alive.

macOS file artwork keeps the nearest cached system texture for the same source while a new backing size loads on the icon worker. Disk artwork reuse includes the filesystem icon generation. A refresh invalidates all sizes from the previous generation. When the exact size arrives, the renderer uses it on the next frame.

Save and extraction have additional effects: bind each operation to its source snapshot, check source conflicts before a promised commit, and track the operation's staged and published outputs. If the document changes while saving, follow an explicit conflict/reconciliation policy instead of marking the new document generation as saved. Discarding a stale result must not silently delete already published extraction output; report partial results and preserve the existing source-preservation guarantees.

Document transitions (Open, Close Archive, Close Window or Quit, Revert to Saved) go through one pending-transition state in the workspace. A clean document runs the transition at once. With staged edits the transition waits in an `Ask` stage until the shell presents the native alert, then in `Asking` until the alert's future resolves. Save moves it to `Saving`; only a successful `Saved` reply moves it to `Continue`, and the next frame runs the transition once. A save that fails, is cancelled or never starts, or a cancelled Save panel, ends the transition and keeps the document. While a transition is pending, further transition requests and close events are held without a second prompt. Revert submits an ordinary open job but keeps the current document, its staged edits and its undo history; only the reply carrying the recorded Revert ticket replaces them, and any other reply, a cancel or a worker failure clears that ticket.

A disk drop into an editable archive uses the Add worker ticket to classify a single file before creating an input plan. Names of supported formats can reach Open recovery, and a bounded provider probe can identify content without an archive extension. A drop received while the current list is being rebuilt waits for the current generation. The native Open or Add choice holds workspace commands until it is answered. Its answer must belong to the same generation. Opening uses the document transition above, and adding starts a fresh, reviewed input plan for the original native path.

An archive password (#49) is session state, not document state. `ArchivePassword` keeps the UTF-8 bytes in one shared, zeroed-on-drop buffer; it has no `Display`, its `Debug` prints `<redacted>`, it does not implement `Clone` or `Serialize`, and the core shares it only inside the crate. The provider session keeps it behind a mutex for the life of the document, and `ArchiveSnapshot::password_status` reports `Missing`, `Checked` or `Unchecked` without exposing it. The desktop moves the prompt's text into an `ArchivePassword` on the UI thread and sends it to the worker in a `Task::Open` or `Task::Unlock` request; the key derivation that checks it runs there, never on the UI thread. An unlock is submitted only when no other job is current, so it cannot cancel one, and its reply is applied only for its own ticket. A read that finds the password wrong makes the workspace call `forget_password`, except for a password that opened encrypted headers. Revert takes the session's password through `password_for_reopen`, which shares the same buffer. Errors and reports carry the entry and the `PasswordEvidence`, never the password; a core test scans serialized reports, errors and debug output for a sentinel password.

Current headless tests cover stale read/preview completions, newer requests, cancellation, close, interpretation/search state, exclusive extraction, and retained terminal reports. Extend this coverage to edit/undo and provider replacement when those operations are implemented. Assert that current state and unrelated files remain intact, including when completion and invalidation race.

A staged edit uses original entry IDs and rebuilds the active view off-thread. A rename projects the effective name onto the view while retaining the source snapshot for verification and streaming. Undo and Redo move bounded rename, deletion, conversion or archive-comment batches between history stacks. Folder renames remap the selected folder, expanded paths and the folder history. Extraction expands the selection against the edited view and passes exact IDs to the core. Save and Save As reserve the exclusive worker ticket through publication and report their terminal result before the workspace adopts the clean saved snapshot. The writer shares the destination capability checks and CRC stream verifier with extraction. Its publication boundary and format limits are described in [the ZIP contract](zip-browser.md#staged-editing-save-and-save-as).

On macOS, deleting a selected file in a staged document records its
original entry ID with the history step. The workspace finds the next
row in display order, or the preceding one at the end of the list.
Only a successful reply to that edit ticket may follow the row and
start its normal preview. A neighboring folder takes keyboard focus
without becoming a target for another Delete. Undo follows the restored
ID if it is visible, including when removal also discarded a pending
editor replacement. Synchronization and cleanup can remove entries too,
so a difference in the number of records cannot identify the command.

### Queued operations

Work that a user starts and that can take long runs as an operation of the window's `queue::JobQueue` (#46): Test Archive, every extraction with its destination check and its review, the writing of a reviewed conversion, and the writing of a new archive. The reviews before a conversion or a new archive, saves, edits and opens stay on the worker. Each operation is a job with a thread of its own, so the window, its worker and its previews keep answering while it runs, and two unrelated operations run at once. The core's `jobs::Scheduler` decides when a job starts. It knows nothing of the UI: a job has a stable `JobId`, a kind, the paths it reads and writes (`Claims`) and a state (`Queued`, `Running`, `WaitingForInput`, `Cancelling` or one of the terminal outcomes). A terminal state is final, so a Stop that arrives after the result changes nothing.

- A window defaults to half of the available processor threads, rounded down and clamped to 1–4. A fixed `job_concurrency` setting accepts the integers 1–4. Missing, invalid and reset values select Automatic. The 64-place queue is independent of the worker limit. This setting counts operations. A 7z writer can use several [compression threads](verification/creation-settings.md#predict-resource-use) within one operation.
- A setting change runs the scheduler immediately. Lowering the limit never interrupts a job that already started. The combined budget for running and waiting jobs normally equals twice the limit. Until previously admitted jobs finish, it also accommodates their existing count. A destination recheck can reuse its place even when other questions fill the new budget. If a wider claim puts the recheck behind older queued writers, those writers may use its retained place in order. Other new jobs wait for the lower budget. A changed claim still has to pass the path checks.
- A job waiting for a memory limit, conflict choice, metadata review or background extraction password keeps its claims but frees a worker slot. A foreground action can ask for its password before a job starts. Automatic lets an answered job resume at once. A fixed limit holds the answer in `Resuming` (shown as Queued) if all slots are occupied. The queue either wakes the same decoder or restarts its request with the same job ID. A stop drops a held answer, signals a live worker or supplies one cancellation reply for a threadless retry. Memory alerts come one at a time. Later questions wait in `memory_questions` for their turn. A job asks about memory while its archive is open in the window, otherwise it ends failed with the reason.
- A presented extraction waiting for decoder memory stays in `WaitingForInput` on its original job and ticket. Its progress cannot be sent to the background while it asks. A held review copies the answered stage and options into the queued request before the user can detach it. Continue reruns that request with the document’s allowance. Cancel ends the job as canceled. If the alert cannot open, Activity records the decoder refusal as a failure. Only an extraction with no retained output can ask.
- Two jobs conflict when one writes a path that the other reads or writes, or a folder that holds it. Paths are compared as written, made absolute and with `.` and `..` resolved, without case on macOS and Windows. Links are not followed: two names of one folder through a symbolic link do not conflict. The later job waits until the earlier one has ended, in submission order; a job without a conflict may start before it. An extraction claims the archive for reading and its outputs for writing: the new folder, or the single item and `__MACOSX` it puts into an existing one under its own name. A flattened extraction, or one that keeps both on a conflict, claims the existing folder. A Keep Both chosen later in the review that holds the job's decoder keeps the narrower claim; Keep Both creates each new name exclusively, so another job's file under that name is never replaced. A conversion claims its archive and the new file, and a new archive its inputs and its destination. Save stays on the worker and refuses while an operation reads the archive.

The window keeps what each job is for in `operations::Operations`, with the ticket and generation of the document it was started for. Results apply only while that document and generation are still current: a test result of another document goes to the status line and the activity log, never to the document now shown. The extraction sheet presents one extraction. Starting another extraction while the first one writes moves the first to the background; its report then goes to the status line, the activity log and its actions after extraction, and the sheet presents the new one. New Archive presents the archive it writes and installs it when the job ends, as before; the window stays busy for document changes meanwhile, since the new archive replaces the open one. A conversion reports to the status line and the activity log, and asks for a password only while its archive is still the open one. Stop in the status bar and in Activity goes through `stop_operation`, which stops the presented extraction or new archive as their own Stop does, so that a held review, the actions after the operation and its stage end the same way. Closing the window stops every job this way and keeps the window open until they have ended. Several jobs can end in one poll, so their actions after the operation queue up in `actions_ready` and all start with the next frame. A job whose thread panics ends as interrupted.

Progress goes through a latest-report slot per job, read once a frame. `jobs::ProgressMeter` turns the reports into a `ProgressView` that says only what was measured: the bytes done, a fraction only when the total is known, the current entry, the throughput over the last 5 seconds once a second of reports exists, and a time left only when the total is known, the job does not read a solid stream, it has run 5 seconds in this phase, and the speed of the two halves of the window differs by at most half their mean. The status bar shows the one running operation, or "N Operations…", which opens Activity. Activity lists running and queued operations above the log, with Stop.

On macOS the job queue keeps the creation phase after the window
consumes a worker report. During `CreatePhase::Opening`, the parts are
already published and each read may restart its counters. Activity and
the status bar show the phase without a fraction, speed or estimate.
Closing withdraws any pending Stop Writing warning and waits for the
reader. The worker's final report decides the creation outcome.

Mac documents in the same desktop and settings profile share finished
Activity rows and one background writer. The first window contributes
the current history and writer when the next document joins. The shared
history assigns row keys, trims to the selected limit and publishes a
new revision after an operation, a load, a retention change or a clear.
Each window reads a snapshot of bounded reports and refreshes it before
handling a native table action. A stale Clear confirmation cannot
delete a later report. The choice of how long to keep history has a
separate revision so that an earlier settings reset cannot overwrite
a later decision to keep reports only until quit.

Only the originating document owns live jobs, Stop, outstanding questions
and links from its status bar. Closing that document waits for the worker
and leaves its final report available to other windows. A window that
could not read settings cannot join another window's disk writer.

For the Mac rate calculation, keep the initial point and the latest
sample in each tenth of a second within the rolling window. A burst of
updates cannot push the whole measured second out of the sample buffer.
The byte count and current member still follow every report. A change
of phase or a decrease in the byte count starts a new measurement.

On macOS the extraction sheet resolves a current entry against the
request's document. A background review without a request cannot borrow
the foreground document. Activity and the sheet use the prepared
document's cached name visibility. The worker computes it while preparing
the recent-file decision, since a header check can visit every record.
Private names stay out of progress, queued titles and Activity. The sheet
also withholds a folder derived from a decrypted child archive. Only the
running job with the matching ticket can supply the sheet's transfer rate
and estimated time during the write phase.

On macOS a planning pass counts entries after checking their proposed
names. It reports every 256 entries at most once per 100 ms and flushes
the last count for plans of at least 256 entries. A repeated naming pass
or automatic recheck of the same selection cannot decrease that count.
The worker checks cancellation after publishing and before proceeding.
A new review can change the inputs and start a fresh count. Checking
never reports a percentage. During writing, if any planned file lacks a
recorded size, the worker still enforces the byte budget but reports
an unknown total to the progress meter.

On macOS the Activity writer reads history before it appends new reports
or clears the log. The window reserves the first 1,000 keys for loaded
reports. A late read cannot redirect a pending Copy or Show in Finder to
an older operation. While clearing, the window discards the initial read
and waits for the writer's reply before reporting success. The writer also
checks for damaged copies when there are no readable reports. A running
job keeps its own ID and can still append its result after Clear Log.
The writer checks the file names again after acquiring the lock because
another window may have set an unreadable log aside. Without a writer,
the confirmation covers only reports in this session.

After **Continue in Background**, an extraction keeps its original source,
destination, choices, and job ID. A new conflict waits in Activity. Review
either uses the decoder already held by the extraction or puts the job back
in the scheduler with a claim on the destination folder before checking it
again. The broader claim covers the sibling names that Keep Both can create.
An extraction that can hold an AppleDouble decoder for review claims the
destination folder from the start. Replacing the document in the window
does not discard a review for a background job. A password refusal before
writing also waits in Activity. The same scheduler job checks the supplied
password against the original archive session before retrying the original
request. Canceling the prompt leaves the job waiting. A partial extraction
retains its report and the files it wrote.

On macOS, the conflict sheet and each page of the output list opened from
Activity name the archive from the waiting request. They keep that name
when Back returns the question to Activity and a later review checks the
paths again. The window can show another document throughout. The source
line uses the same protected archive names as the Activity report.

On macOS, a waiting extraction can consult Keychain for a single saved
archive when its provider verifies the submitted password during unlock.
For 7z the worker checks the encrypted member or its compression block
against a recorded checksum. A provisional unlock cannot authorize storage.
The job keeps its own store availability and a reference to the exact
candidate the user agreed to save. A later selection, another document's
preset and a previous prompt's Remember choice cannot supply that consent.
An automatic refusal returns to the same review if its window still owns
the request. Cancel leaves it in Activity. Stop discards pending consent.
The store worker binds the canonical account to the original file stamp
on both lookup and replacement. If that path now resolves to a different
file, the worker leaves Keychain unchanged.

Operations run in the process. They start no helper processes; programs that run after an operation are [post actions](post-actions.md), with their own cancellation. Pause and resume are not offered: no provider supports them under test. Queued and running operations do not survive a restart. Quitting stops them, and the activity log keeps the outcome of each one that ended.

### Post-actions

`archive::post_action` holds what may follow a successful operation ([contract](post-actions.md)). The caller gives a `PostActionPlan` and gets a `PreparedPostActions` before the work, which checks the plan, describes it in plain words and records the sources as they are. After the work it becomes a `PostActions`, which runs each action once, reports it apart from the archive's result and can retry one. Trash, file manager and notifications come through the `PostActionHost` trait, so the core has no UI dependency and the tests use a host that never touches the real Trash. The run blocks, so `ArchiveWorkspace::run_post_actions` gives each one a thread of its own: the window's worker has one job at a time and a new one replaces it, while a program may run for an hour. It passes a `CancellationToken`, shows the `PostActionProgress` it receives, and holds a closing window until the actions have ended. The actions start in `poll_background`, which eframe also runs for a minimized window, so a notification does not wait until the window is shown again. The desktop gives the host through `Desktop::post_actions`.

### Save transaction

`save_archive` takes a `SaveTarget`: a new file, the opened source, or an existing file that the user confirmed. Every target uses the same staged, verified archive. A new file is published with an exclusive hard link; on a file system without hard links, such as FAT and exFAT, with an exclusive rename (`RENAME_NOREPLACE`, or a rename through the handle without `ReplaceIfExists` on Windows), and where there is none either, as on macOS's FAT and exFAT, with a rename over an empty placeholder created exclusively under the name, once the name is checked through handles to still be that placeholder (`provider/rewrite/publish.rs`). A volume that gives each name of a file an identity of its own (`Identities::Unsure`, see [files that were closed](#files-that-were-closed)), such as `sshfs`, is taken for one without hard links, as the new name could not be compared with the staged file. The placeholder stays open until the rename is done: libfuse then moves it aside, which also works on an SFTP server that renames over no existing file. Listings and filename profiles are published the same way, and an entry export the same way without the hard link. The name is empty or complete at every moment, and the published file is the staged one, so a document opened from the stage reads it. A link or rename can report an error and still take effect, as when an NFS client loses the server's reply ([`link(2)`](https://man7.org/linux/man-pages/man2/link.2.html#BUGS)). After such an error ArcForge compares the name's file identity, without following a link, with the staged file it holds open: the same file is a published save, reported as one, and an archive of Separate Outputs counts among those written; another file, or none, keeps the original error, and a file under the name is left as it is (#227). Both outcomes are tested with injected failures; no real NFS server has been tried. No step replaces a file other than ArcForge's own placeholder; another program that puts a file under the name in the moment between that check and the rename would lose it. A replacement is published with one rename over the target, after checks for file type, link count, writability, ownership and an unchanged identity and stamp. The provider declares replacement as the separate `replace_archive` capability, so a provider that can only write copies keeps Save As and answers Save with the Save panel.

Every writer ends in `StagingZip::finish` (`provider/rewrite/finish.rs`), which removes the private folder. A client of NFS or FUSE keeps a file that is removed while it is open in its folder under a hidden name (`.nfs…`, `.fuse_hidden…`), so the folder would stay (#1063). Linux does this for a handle that was opened through the removed name, macOS for any handle to the file. So `finish` opens the published name, gives that handle to the document (`ArchiveSession::hold_file`), closes the handles of the save and removes the staged name. If something is left in the folder, the document closes its file for a moment too; then the file is opened by its name again and has to be the same by file number, size and modification time. If it is not, the save reports a warning and the document answers as for a changed archive. A failure or Cancel closes the writer's handles before the stage is dropped. The handle that wrote the file is closed and the file opened again before the document is stamped (`reopen_written`), because Windows and the client of SMB on Linux change its time at that close. The tests on Linux treat every volume as macOS treats NFS, and a private folder that stays fails the test.

```mermaid
flowchart LR
  A[Staged edits] --> B[Write private staging archive]
  B --> C[Reopen and verify CRC]
  C --> R{Desktop review needed?}
  R -- yes --> S{Approve this stage?}
  S -- cancel --> E
  S -- save --> D
  R -- no --> D{Stage, source and target unchanged?}
  D -- no --> E[Refuse; remove staging]
  D -- yes --> F{Target}
  F -- new file --> G[Exclusive hard link, rename or rename over a placeholder]
  F -- replace --> H[Atomic rename over target]
  H -- fails --> I[Keep verified output; report its path]
  G --> K[Document takes the published file; private folder goes]
  H --> K
  K --> J[Flush parent directory; warn on failure]
```

The native Save panel returns a path. The worker examines that path when it
starts the transaction. An existing target requires approval of the verified
stage, regardless of the picker's overwrite prompt. The same review appears
when a verified rewrite would lose stored metadata. The UI sends the decision
to the worker through a one-shot reply tied to its exclusive ticket. The
worker owns the stage during review and discards it if canceled or expired.
Each review has its own dismissal signal. The presenter closes that dialog,
and the workspace waits for dismissal before allowing another Save. An
expired review reports its outcome and keeps the staged edits. The CLI
replaces a file only with `--overwrite` or `--in-place`.

A provider can say that another program relies on the opened file, as an app
does on its ASAR archive. The text is a `ChangeWarning` in the core, so the
desktop and the CLI say the same. The desktop asks before the first save over
the opened file, before the worker starts, and remembers the answer for the
open document. Save As shows the text in the review above. The CLI prints it
on standard error before it saves, and in a dry run. Reports of a finished save
have another text, because the advice to keep a copy would come too late.

CLI rewrite previews can include a local review identifier. It binds the
prepared observation of the source and destination, the destination
directory identity, the filename policy, and the requested edits and disk
input observations. A later CLI save with that identifier asks the shared
rewrite transaction to compare it with the verified stage. Any newly
observed metadata loss rejects the approval. The transaction still
revalidates the stage and filesystem identities before publishing.

Before flushing the stage, the transaction attempts to carry forward the
replaced file's group, permissions and extended attributes, and preserves the
applicable download mark (macOS quarantine or Windows `Zone.Identifier`)
where the destination supports it. A touched source with the same metadata
revision can be retried once if the user has yet to approve a stage. An
approved stage and its decision are bound to the original verified identities.
A changed source stops publication and the workspace keeps the staged edits.
Reopen can rebind the document and keep its edits if the metadata revision is
unchanged. Otherwise it asks what to do with the edits.

Desktop opening takes an exact visible entry ID, plans it through the core extraction checks and streams it into a copy folder of the window's session (`arcforge_core::archive::temporary`). The same exclusive worker ticket spans extraction and OS dispatch, keeping the copy alive through the terminal result. The copy takes the decoder memory that the user agreed to for the document (`CopyOptions::decoder_memory`), and a copy that needs more is repeated once the user allows it. A double-click first detects what the file is with `ProviderRegistry::detect_entry`, which reads an entry in place and returns nothing for one that has to be decoded; the worker then looks at the copy. See [Files of another app](decisions/nested-archives.md#files-of-another-app-1057). Before dispatch, errors and cancellation drop the temporary copy, which removes it. After a successful dispatch, the workspace owns the copy: an ordinary copy until ArcForge quits, a decrypted copy until its document closes, another document opens, or its password is forgotten. Releasing, keeping and recovering copies run on a background thread; the workspace presents the native alerts and panels one at a time and only while it is otherwise idle. Quitting waits for that work and for the answers before it closes the window. macOS uses `/usr/bin/open`, Windows uses `ShellExecuteExW` through the `open` dependency, and Linux uses `gio open`. The launcher receives the absolute file path as a native argument.

Before **Close Archive**, Open or New Archive ends a document, the workspace asks about watched copies of that document with an undecided change: a settled version not yet offered, or one answered Not Now and not staged since. Only a change the document could stage now counts. The answer is bound to the document generation, so Don't Update lets that generation's next transition go on without asking again. Quitting asks with the release question instead, which offers Update in Archive for the first such copy and, when chosen, returns every copy of the question to the watches before staging.

For drag-out to an app, an ordinary editor copy from a writable archive carries the checked identities and stamps of the original backing files. A confirmed edit after **Close Archive** checks those stamps on a worker before reopening, then verifies the archive revision, entry, and backing again around staging. The staged input uses the exact editor version the user approved. Only the normal Save operation can publish it. After an in-place publication, the writer records the pinned version and the stamps of the published archive files. Releasing the active copy preserves that record, so startup leaves the saved version in place and offers a later editor write for recovery. Save As keeps the original copy available for recovery.

Copies for an app come from one plan in the workspace, `AppCopyPlan`, on every platform: it reserves session folder numbers and names the paths, and its write step makes the copies there and checks that they landed where they were named. `AppCopies::hand_off` records them as dragged out and gives them to the workspace, which watches them.

Every copy and extraction of a drag takes the decoder memory agreed for the document (`PreparedDocument::decoder_memory`). A host hands an error back as text when the drop has ended, so a refusal for memory is kept in the shared state of the drag (`MemoryRefusal`) and found by its message. The workspace then asks with the memory alert, once for each drag and about the largest need. An answer changes only the agreement: the user drags the item again. A canceled or refused drag asks nothing.

On macOS the source offers Finder an `NSFilePromiseProvider` for every
item. An app can also take a `public.file-url` for each file when the whole
selection qualifies. Files need recorded sizes, no links and a total of
at most `APP_DRAG_LIMIT` (128 MiB). Each file must also pass `preview_within`
at that limit, including the data a solid stream or compressed TAR decodes
before it.

An active in-window `MovePayload` gives one worker per workspace a chance to
prepare those URLs. Selection changes alone never start a copy. The worker
handles at most 32 regular files with both the total recorded input and
output bounded to 8 MiB each. It skips encrypted entries, encrypted names,
nested encrypted layers, solid streams and unknown lengths. Each entry must
pass the 8 MiB preview limit. Planning and writing share a two-second
deadline, checked during reads, with a 1 MiB allowance for archive structure
per entry and read phase. An internal move, cancellation, generation change
or an unready worker at the window boundary withdraws its batch. Losing the
gesture releases the worker even if it is waiting with finished copies.
The source window, immutable gesture, document and generation must all
match to consume a batch.

If the entire batch is ready, the promise advertises the URL immediately
on the same item. Two files then show a count of two. When an app accepts
the drop, the worker registers the published copies for recovery and the
workspace watches them for changes. Closing waits for this handoff or
withdrawal. The user can cancel the gesture with Escape. Registration
after acceptance has no Stop action.

If preparation was skipped or is incomplete, the drag starts immediately.
AppKit needs an extra `NSPasteboardItem` for a lazily supplied URL. That
second item doubles the badge count. Its data provider has to answer
synchronously when a receiver reads it, sometimes during hover. Writing
that copy on the main thread remains an exception to the background I/O
rule. Returning a path before the file exists would race the receiver.
Folders and files outside the app limit offer only the promise, which
Finder fulfills on the provider's queue with progress and Stop.

Finder asks for the promised name on the main thread before the drag
ends. Its write can run later on the provider's queue. The workspace
withdraws the app copies when Finder claimed the promise and the final
operation was a copy. Canceling or refusing a drop also withdraws them.
Other accepted drops hand the copies off to the app.

On macOS 15 and 26 a ready URL opened one document through the Dock
with no request to write a promise. With the two-item route the Dock
can also request a promise directly in the user's temporary folder
(`/private/var/folders/…/T`), even after the drag ends. Its generic
operation never counts as a Finder claim. The delegate declines such
writes with `NSUserCancelledError` to avoid opening two documents.
It recognizes the system path because a sandboxed app has a separate
temporary directory. This also silently refuses a drop directly into
that folder in Finder. The Dock checks used an unsandboxed build and
a short hover. After a longer hover the Dock can show app windows,
and releasing over the icon then opened nothing in the replay.

An error from an on-demand URL read is reported only when an app took
the drop. A successful read after that drop hands off its copy at once.

See the [macOS drag measurements and native captures](../screenshots/archive-app-drop/macos-one-item/README.md)
for the cost of preparing on selection and the Finder, Dock and app checks.

On Windows the OLE source chooses a receiver on button release. Before accepting a drop, a worker opens and finishes a stream against the original snapshot. During this check the receiver still sees a held offer. A changed source ends the gesture with an error before Explorer starts an asynchronous operation. The actual extraction checks the source again. If preparing paths fails before publication, the adapter can report that failure even when the Shell omits its receipt.

Another window that answered with the copy effect gets copies that are handed off before the paths are returned from `GetData`. Explorer gets the same recovery-folder paths for eligible regular files within `APP_DRAG_LIMIT`, but the source waits for the OLE drop result and Explorer's performed copy feedback. A folder copy releases the source files for cleanup on a worker; an accepted Copy without folder-copy feedback retains the source files and starts the watch, because Explorer can start an app with those paths. For Explorer's virtual file formats, the source describes only checked names and metadata during the held gesture. After release it decodes each requested file on a worker and verifies its recorded integrity checks before returning a read-only stream. The stream owns a separate, exclusively opened private handle until OLE releases it. Its path is never in the advertised file list. The stream serves reads in COM's multithreaded apartment. Explorer's performed-copy receipt can finish a virtual transfer when it omits EndOperation. Only one unmarked regular file is eligible. Explorer's virtual folder merge can replace a nested file after folder-level consent alone, so ArcForge uses ordinary files for folders and multi-item selections. Marked archives and selections the descriptors cannot represent also use ordinary files. The write checks the source again for a download mark. Explorer or an app can request an ordinary file list through CF_HDROP; folders and larger selections use private staging on that path. On Wayland, a receiver's `text/uri-list` request that comes before the drop, as GTK 3 file managers such as Thunar make it, is answered only when the workspace allows an early write (`LinuxArchiveDragRequest::early`, the same test as the macOS offer to apps). The drag's worker thread then writes the copies before it sends their paths, hands them off when the drop finishes, and drops them, which removes unmodified copies, when the compositor cancels. A failure of that early write is reported only if a drop follows.

Finder names each accepted promise before ArcForge writes it. The first
callback can review a visible conflict for a later item. Keep Both applies
to that destination name. A replacement confirmation binds a regular
file to its exact destination and holds its identity through verified
extraction. Each later callback uses only its own review. A failed
replacement cancels the remaining promises and retains its failure report.
A sandboxed callback uses the regular native folder grant before reviewing
or writing a promise. It holds that grant through extraction. Canceling
a queued request stops it before a folder panel can appear.

The Windows OLE source keeps its apartment-bound data object until the
receiver finishes an asynchronous extraction. The effect negotiated when
the gesture ends is separate from the receiver's performed effect. An
asynchronous performed Copy also confirms a folder copy for source
cleanup. Stop can detach the source from a receiver that has not finished.
If it has already published paths and has no confirmed copy receipt, it
retains those paths before releasing the transfer. Explorer copies have a
recovery grace marker before ArcForge publishes paths. After a confirmed
folder copy, the cleanup worker retries a bounded number of times if
Explorer still holds a reader. For an unclaimed recovery copy each attempt
rechecks the bytes and the source. It keeps an edited file, a copy whose
source has disappeared or changed, and any copy it can no longer verify.
The same short retry schedule applies to locked staging directories for
archive drops and virtual files.

A Wayland receiver may have read the URI list during motion. If the
compositor already reported a drop with the copy action and the list
was delivered, a late cancellation cannot retract those files. Canceling
before the drop still withdraws the offer. Linux feedback distinguishes
path delivery from confirmation by the destination. The
[receiver tests](../screenshots/drop-receivers/README.md) include a
sandbox that sees the name and cannot read the payload.

The X11 drag source in `arcforge-platform-linux` runs on a worker with an X connection of its own. winit keeps the implicit pointer grab of the press that started the gesture, so the worker never grabs the pointer: it follows it with `QueryPointer`, sends XDND messages to the aware window below it, skipping the ArcForge window, and owns `XdndSelection`. The workspace plans a drag in two steps. Planning reserves the session's folder numbers and names the final paths without writing anything, so a receiver that asks for the list during the hold gets them. Writing creates the copies at exactly those paths, refuses to hand over a list that differs, and records the copies as dragged out before any receiver reads a path. The worker writes after the release over an accepting window and only then sends `XdndDrop`, or, when no list was asked for during the hold, on the first request after the drop. The window's cursor, which X shows during the grab wherever the pointer is, reports whether the window below takes the files.

Linux Open With → Other Application prepares its window identifier on the
UI event loop. The worker keeps the export and private file alive until
the OpenURI portal reports the result. It subscribes before sending
OpenFile and accepts the response only from the same portal owner and
request path. Stop closes an outstanding portal request. If the desktop
already opened the file or the result is uncertain, ArcForge keeps the
copy so the external app can still use it. Windows recognizes
cancellation of its system chooser and releases the temporary copy.

The window watches its owned editor copies on the temporary-copy worker, one
probe at a time. ArcForge fingerprints the original copy before handoff.
Uncached probes read up to 32 MiB at a time and continue the fingerprint
on the next probe if the file stamp still matches. Two matching observations
with complete fingerprints qualify a saved version for review. Each probe
rechecks files up to 64 KiB. For larger files, a matching file stamp can reuse
a completed fingerprint. An uncached probe periodically reads the contents
again even when the stamp has not changed. The interval is at least five
seconds and grows by one second per 4 MiB. On a large file, a rare edit that
keeps the same stamp can take until the next complete fingerprint to appear.
A stamp or completion receipt change starts a fresh observation. A failed
version check at approval also starts a fresh observation. The review binds
the original document token, source path and metadata revision, and file
entry ID and kind. A staged rename or move changes the displayed path while
keeping that identity. Approval rechecks the bindings and pins the approved
file in an ArcForge-owned private folder. The normal edit worker
stages that input by entry ID and the ordinary writer consumes it on Save or
Save As. Undo history keeps the pinned input alive independently of the editor
copy. Source or entry conflicts leave the external copy available to save
separately. On macOS, canceling the Keep panel brings back that decision.
If another save has settled in the meantime, the newer version takes
precedence. Save As leaves this watch attached to the original archive.
After an in-place Save, the review follows the entry into the
saved archive: the new metadata revision and the ID of the one file at the
entry's name after staged renames and moves. The version that Save wrote
becomes the baseline, so the copy's original bytes count as a change. An
entry that was deleted, or replaced by another file, is not followed. For a
dragged copy, the file identities recorded after that Save stand in for the
drag's, so Update can reopen the saved archive once it has closed.

Automatic staging is per-copy and explicitly enabled in the row menu. The
editor's successful-save hook calls `afc editor-saved FILE SHA256`. The
command binds a receipt to the active session, the exact private relative
path, the native file stamp, and a complete content fingerprint. It writes the
receipt atomically in the private copy folder. The watcher requires a receipt
that matches its current observation, and the edit worker verifies the
fingerprint again while pinning the input. The mode still stages changes
through Undo and requires a separate archive save.

App preferences are keyed by extension and only store platform app identifiers.
The worker resolves the chosen identifier against the platform's currently
registered handlers before opening the prepared file. If an editor replaces
the copy with a document package, ArcForge reports the unsupported change and
keeps the editor's output available.

Filename review is a prepare/apply transaction on this same worker. The preview retains a private verified proposed source and a binding of the current source identity, reading policy and staged edit maps. Its public rows are descriptive. Apply validates the binding and source metadata again, then rebuilds the view and restores selection by entry ID under the current generation/request ticket. Changing a preview or cancelling it never changes active policy. Reset may restore unresolved browsing, while pathname operations still pass explicit resolution and extraction preflight. The user starts the review and can stop it, so it runs with `FilenameDecisionLimits::user_started()`: no count, byte, read or time budget, with progress and cancellation checks between entries. Explicit budgets still apply where a caller sets them.

Remember/Forget use explicit, bounded profile-store requests on the worker, with the exclusive operation ticket retained through atomic publication. A completed preference commit remains completed after a late cancel. Profiles contain provider/format, the full metadata revision, entry count and explicit choices, not source paths or payloads. Startup lookup diagnoses invalid stores without preventing browsing; the CLI reads a profile only when explicitly named. See [profile identity and retention](filename-profiles.md).

UTF-8 conversion is a distinct edit-map intent bound to the original snapshot/revision/entry ID. Its full intended name and comment survive later reading-policy changes; a later rename takes precedence over its name. Conversion confirmation adds one bounded Undo/Redo batch even when the visible name is unchanged. The provider validates EFS/comment/Unicode-extra consistency, and the ordinary Save As writer consumes those intents. This adds no second writer or publication boundary. Representation primitives support preserving metadata for future payload edits without advertising those future operations.

The disk-input review keeps the destination chosen when the native picker
opens. The worker builds the plan against the current original snapshot and
its edit history. The workspace shows the result only for its current ticket
and accepts confirmation only in the same document generation. Applying the
plan creates one edit batch with the staged file changes and any
synchronized deletions. Providers continue to receive real archive entry
IDs and do not see provisional list rows.

The macOS drag source uses AppKit file promises. The workspace attaches the
selection to its original immutable document. When a receiver requests a
copy, AppKit calls the extractor off the UI thread with the destination name.
The extractor rebases only the promised file or subtree, uses its existing
stream validation and cancellation, and pins the destination parent and the
promised subdirectories as it places their contents. The workspace retains
pending writers until AppKit releases them and cancels them when the window
closes. The receiver owns the output.

### File access in the App Sandbox

The editions of the Mac App Store run in the App Sandbox, where macOS gives an application only the files and folders the user names. [Their capabilities](mac-app-store-capabilities.md) list what that allows and the runs that show it. The other editions open paths as before: their `Access` is empty, allows everything, holds nothing and never asks.

`arcforge_core::access` has the part without AppKit. `Access` keeps the security-scoped bookmarks of the folders the user allowed, in `folder-access.json` beside the settings, the 128 used last. Each record identifies the directory that the user chose by its inode, creation time, and the UUID of its volume.
ArcForge declines to restore or reuse a bookmark for a different directory at the old path. A filesystem that cannot provide a reliable directory identity can still grant access through the selection panel. A record without a directory identity can be renewed through the selection panel when access is needed. `Access::hold` starts access to the kept folders that hold some paths and returns `Grant`s. The access ends when the last clone of a grant is dropped. The `Sandbox` trait is the system's side: whether a use of a path is refused, and the bookmarks. `apps/arcforge/src/folder_access.rs` connects it to `crates/platform-macos`, only where `BuildVariant::is_sandboxed` says so, and the tests use a sandbox that counts its starts and stops.

A grant belongs to what uses the files. A worker job holds the folders of its paths until it has ended, its cleanup included. An open document holds them until it is closed, so that its later reads, previews and volumes work. A listing in Files, a move, a copy kept from another application and the actions after an operation hold theirs on their own threads.

Before a command that needs more than the user has named, the window runs the access step (`crates/ui-egui/src/file_access.rs`): off the interface's thread it starts what is kept and asks the sandbox about each need, then asks the user for at most one file or folder at a time in a native panel, keeps the bookmark of a folder, and goes on with the command. A canceled panel ends the command before it has written anything; the sheet, the staged edits and the archive stay as they were. Opening an archive works the other way round: it is tried, and the worker's answer names the file or the folder that was refused, because only the reader knows that an archive has other volumes.

A save needs the archive file alone. `provider/rewrite` opens the folder for searching when it may not read it, so the checks through the folder's handle stay, and it writes the stage into the folder macOS makes for replacing that file (`URLForDirectory` with `NSItemReplacementDirectory`), on the same volume. The steps are the same as in the [save transaction](#save-transaction): write, verify, check the source, rename over the target. A checked archive that could not be published stays there and is offered at the next start, as in the other editions. macOS clears that folder after some days, so it does not wait for longer.

macOS gives every file of a sandboxed application's container a quarantine attribute, which is not a download mark, and does not let the application write the attribute itself. `provider/file_metadata.rs` tells the two apart by the flag that Launch Services sets for a download, and copies a real mark with `NSURLQuarantinePropertiesKey`. A rename out of the container takes the attribute away, so a file that was staged there gets its mark again in its place.

## Temporary work and crash recovery

`arcforge_core::archive::temporary` owns the private copies ArcForge writes for other programs, independent of the UI. A process has one `Session` folder in the user's recovery root; `process_session()` shares it between the desktop's copies and core components such as spools, which create a `PrivateFolder` in it. The session holds an exclusive file lock for its lifetime and writes its marker after taking it, so a marker without a held lock belongs to a process that ended. A copy's record is written after its payload; a copy folder without a record is partial output. Records hold the archive path, entry ID, generation and revision, never a password, and never an entry name for a sensitive copy. `TemporaryCopy::release` removes an unchanged copy and hands back a changed one or the only copy of a missing archive; dropping a copy without a decision removes it only when it is unchanged and its archive exists, and otherwise marks it retained, so a crash or a forgotten decision never deletes work. `Session::end` is the one release path of a session, used by the drop of its last holder, by the desktop once quitting has released every copy, and through `end_process_session` by the CLI: it tries the folders it could not remove before again and, when the session holds nothing but its marker and lock, closes its handles and removes the marker, the lock and its own folder, while other holders may remain; they then find it ended, and `process_session` starts a new one. A session that still holds a retained copy or a private folder keeps all three for the next startup scan. It removes only the folder it opened, checked against the entry of that name in the recovery root. The startup scan is bounded, takes the lock of each abandoned session it examines and holds it until the user decides, and deletes through handles opened inside the root without following links. Save stages live beside the target, outside the root, so a save records its stage in its session as `save-<n>.json` (#39): `writing` once the stage exists, with the target's path and the stage's name and identity; `verified` once the stage has been read back and checked, with each staged file, the name it is published under and its identity; `retained` when a checked stage could not be published, which keeps the session for the next start even after a normal exit; and `discarding` before a checked stage is removed. The record goes when the stage does. The startup scan opens the stage of a record it finds through a handle that does not follow links and checks it is the folder the save made, and decides by identity. On Unix an identity is the inode number with the birth time where the file system keeps one (statx on Linux, `st_birthtime` on macOS): ext4 gives a folder made again under the stage's name the number of the stage just removed, and the number alone would let the scan empty another program's folder. A `writing` stage was never checked, so nothing was published from it, and its files are partial output; a stage whose files all have their published names finished, and only its own names of those files go; a checked file that is in neither place in a `discarding` stage means the save failed while removing its stage. Those are cleaned with the session. In a stage that was not being removed, such a file was published and then moved away, as a volume published by rename on a volume without hard links can be, so the remaining files are the only copies and are offered as an incomplete set. A checked archive that is not in place is offered with the session's copies: Recover moves it, or each volume of a set, to a folder the user chooses under a name that replaces nothing there, and Discard deletes it. A record that is unreadable, names another folder, or names a file the save did not check is forgotten without touching anything beside the archive. The scan never finishes a publication and never touches the archive a save would have replaced, so no cleanup removes the only good copy: the archive on disk is the original, or the new one fully published, or the checked stage is kept until the user decides.

On macOS a [save offer](../crates/core/src/archive/temporary/save/offer.rs)
binds the startup review to the staged and already published volumes
in memory. A file at the intended path does not prove that the original
is unchanged. The recovery worker checks each volume against the journal
identity and its observed size, modification time and write count or change
time. A volume missing at review cannot silently rejoin the set. Recovery
uses free names, copies from an open file across volumes and verifies the
complete set before removing staged names. A failed operation retains the
journal. Rollback checks each new output before removing it. As with other
name-based operations, another process with the same permissions can race
the final check and unlink.

A transfer folder (`temporary::Outgoing`, purpose `transfer`, #55) holds the rows of one Cut or Copy for other windows and apps. Its record (`transfer.json`) holds the SHA-256 of the clipboard text, never a name, whether it is a cut, and the archive's file name; `wanted` is a request from another window, `ready.json` the extracted items below `items/`, `failed.json` why there are none, `live` marks a cut that may still move, and `moved.json` the items a target's save wrote. `names.json` holds the archive's names of the items that the disk could not hold, so that the target stores those names again when its format can. Another window finds a transfer by the text's hash (`Ticket::find_by_key`, the newest of the running sessions' transfers) or by a pasted path below `items/` (`Ticket::of_path`), and `temporary::import` copies what it pastes into a transfer folder of its own session, which the staged inputs keep (`InputPlan::keep_folder`), so they outlive the source. The target preserves each file's modification time and owns an independent copy. It checks free space on the destination volume, reads with Save's file identity, length and change checks, polls Stop between chunks and checks the path again at the end of the read. A failed transfer discards the private folder before any move can be reported. A hard link would share the change time that Save checks during a read. Closing the source window or pasting into a third window could then interrupt Save even if no bytes changed. Records are bounded, written atomically and read without following links. The source window binds a transfer to the archive snapshot it was cut from and computes entry IDs from the document it shows: a move is staged only while the window shows that snapshot, is idle and has no unsaved changes, and only for entry IDs below the reported paths. Each transfer's thread creates its folder and watches it every 200 ms; it stops, and withdraws `live`, when the transfer drops.

The transfer watcher schedules work for the viewport that owns the cut or
copy. It wakes that viewport when the transfer folder is created, another
window requests the extracted files, or a target reports a completed move.

On macOS, the source worker records the filesystem identity, size and
change time of the clipboard items before publishing them. The destination
records the same observations while copying. It checks its own private
copies against the Add review. For a regular file, Save also checks the
bytes it reads against the SHA-256 digest of the bytes Paste copied from
the source. Save As reports the name actually written. For each cut the worker
reports its random transfer ID and a digest over the ordered paths and
observations for the committed subset. This binds a move to one transfer
and lets the source detect substitutions even when the clipboard folder
has since been restored. These observations detect stale files. They do
not authenticate another process running as the same user.

Each inventory limits path and record data to 64 MiB. If a stamp cannot
be verified, the source keeps the group. Withdrawing the cut releases its
inventory even when Finder still needs the files. A separate source Save
is always required to write a staged removal.

## Remembered passwords

`arcforge_core::archive::credentials` keeps archive passwords the user chose to remember (#49) in the operating system's credential store; ArcForge has no password file, vault or master password of its own, and the store's own lock, unlock and biometric prompts protect what it holds. The core defines `SecretStore`, bytes in and out, and `RememberedPasswords`, which turns them into `ArchivePassword`s, so a password's bytes stay in the core and the adapter. The adapters live in the platform crates and are compiled into `arcforge-platform-fs`, the native layer below the core that needs no window system: the login keychain on macOS (`kSecClassGenericPassword`), Credential Manager on Windows (`CRED_TYPE_GENERIC`, `CRED_PERSIST_LOCAL_MACHINE`, so an item does not roam), and the default collection of a freedesktop Secret Service on Linux, over the session bus with `zbus` in a `plain` session, which the specification allows for a bus local to the user's session. The adapters are part of the feature `password-store` of both crates. The desktop application and `afc` turn it on. It is off by default, so that a program that uses the core or the SDK gets no D-Bus client, and `system_store` then answers as on a system without a store. `cargo xtask layers` looks at the dependencies of the libraries for that, each built alone. `MemoryStore` stands in for the user's store in tests and the native capture scenes. A store call may block on a disk, the bus or the store's unlock prompt, so the desktop makes each one on a thread of its own and polls the answer on the next frame.

Schema version 1, the same on every store:

| Field | Value |
| --- | --- |
| Service (Windows: target name prefix, then `/` and the account) | `org.stokaro.arcforge.archive-password` |
| Account | `v1:` and the lowercase hexadecimal SHA-256 of `ArcForge archive password v1`, a NUL byte, and the archive's canonical absolute path (`std::fs::canonicalize`, links resolved): its bytes on Unix, its UTF-16 code units little-endian on Windows |
| Label | `ArcForge archive password` |
| Secret | The password's UTF-8 bytes |
| Secret Service attributes | `xdg:schema` = `org.stokaro.arcforge.ArchivePassword`, `service`, `account` |

A [preset](presets.md#passwords) can name a password that belongs to no archive. Its account is `preset:v1:` and 32 random hexadecimal digits (`CredentialId`), which is all the preset holds; the other fields are the same. An extraction with the preset tries it after the archive's own one and before the prompt, once. The item goes with the last preset that refers to it.

The account of an archive does not show where it is: a store's own window, and other programs that may list its items, see only the digest. The digest has no secret salt, so a program that can list the items and guesses a path can confirm it; the store's own access control, not the digest, keeps the passwords. A moved or renamed archive is not found under its new path, and Forget All Remembered Passwords removes every item of the service, whatever its account. A secret that is not valid UTF-8 or is empty reads as no item. A later schema adds a new account prefix (`v2:`) and reads `v1:` items while it writes the new form; the service name stays, so Forget All keeps reaching old items. Removing a schema needs a release that deletes its items first.

## Archive folder indexes

The [read-only index](library.md#read-only-folder-index) projects one open
listing for Mac, Windows or Linux naming rules. It carries the snapshot ID
and metadata revision. Item IDs, aliases and directory positions only make
sense in that index. Rebuild on a different revision. Never pass an item
number or a displayed alias to an entry reader. Resolve the original source
or data entry first and still apply that reader's checks.

The builder validates complete names before inserting parent components.
A temporary ordered map groups children by parent and lookup key. The final
tree stores a flat array of child IDs and one range per directory. Pages use
direct indexing and lookup uses binary search. The key is kept only when
different from the displayed component. Each directory is identified by its
original name under its original parent. Distinct directories that collide on
the target keep separate children. This differs from the Windows prototype,
which merged them.

The builder visits ordinary entries before symbolic links. It can therefore
check a forward reference without following any link on the host. A link
cannot pick a generated alias, an ambiguous entry or another symbolic link.
Before resolving targets, the builder checks link names and their implied
parents for collisions with ordinary entries. A target must exist in the
tree of ordinary entries, regardless of link order. A trailing slash or
`/.` requires a directory. Rejected links create no directories.
A hard link or copy retains the earlier data entry's size and encryption
state. No metadata in this projection authorizes a file read.

### Positioned member reads

A worker creates a `PositionedReads` session from a live snapshot. It keeps
the provider, naming policy and source checks, without copying the list
of entries. Creating it for ZIP verifies all retained metadata. Each stored
member then checks its own header and optional descriptor. The ordinary
preview, test and extraction paths retain their existing checks. A raw TAR
seeks to the member's header and verifies its recorded extent. Compressed
TAR and sparse members have no direct representation.

Each read has its own offset, deadline, cancellation token and input budget.
The member uses a checked window on the source, without a shared cursor.
Keep the full source stamp for local files during the session, even when
an individual provider checks only the file identity, length and modification
time. For a newly published file, match its retained identity before taking
the stamp. Check the source for an empty read and before returning a request
for decoding to the caller. Prepare the bytes privately
until all checks succeed, then return them. These bytes have partial
integrity, even if a caller assembles the entire file across several
requests. The source must stay available under its original name. No
filesystem module, OS registration or mount command is part of this API.

### Private copies of compressed members

A `DecodedCache` holds a checked read session. The SDK keeps the shared
snapshot, so its callers can keep using the listing. The Linux archive
folder builds the directory index first. `DecodedCache::for_folder` then
consumes the listing, keeping the snapshot ID, revision, provider, format
and one row per entry in original order. Each row gives the read capability,
the file size when known and the end of its name in one string of names.
Payload IDs still identify duplicate names independently. The provider
rechecks the requested entries against the current source on every read.
The folder does not need the editable listing after this step.

The worker supplies both a live file count and a live payload byte limit.
Use it only for requested payload IDs. A read reports a miss without
starting a decoder. Preparation checks the whole group, including hits,
then preflights new entries in source order. The ZIP provider reuses the
session's checked directory, still checking each local record. For a solid
archive, one stream can serve several requested entries. The provider
owns any work needed to pass over unrequested data.

Before writing, evict unrequested files in least recently used order
until both limits can accommodate the entire batch. Each missing file
gets a private spool subject to the temporary storage reserve. Check
entry identity, byte count, provider completion, the source stamp and
cancellation before publishing the group. Recheck each private file at
publication, including hits. A rejected read leaves the eviction order
unchanged. Failure drops every new spool
and leaves earlier evictions in effect. Touch successful entries in
request order. Borrow a range only while the cache owns its slot, and
return copied bytes across the SDK and C boundaries. No caller receives
a temporary path. Clear or drop the cache when leaving the archive.

`FolderReaders` runs a few decoders over one shared listing. Each starts with
an empty cache. A finished copy moves to a store that all readers share, so
no decoder keeps a ready file from another program, however long its own
program pauses. A reader waits only for a worker that is about to deliver the
same file, or for a free decoder. It starts its own decode if that is shorter
by more than one read-ahead batch.

The limits of the store hold for copies that no program is using. A copy
counts as in use for a second after its last read. A larger one that was not
read to its end stays longer, one second for each 4 MiB and at most five
minutes, because a player that goes on after a pause would otherwise wait for
another decode. A copy over the whole byte limit does not push out the small
ones. The disk keeps its free space reserve in any case: if a new copy does
not fit, every copy that no program read within the last second goes, and the
decode runs again. A copy that something else deleted is made again.

`prepare_folder_read_with` reports the decoded bytes and the total
for each attempt, including the data before the file in a solid block or
a compressed TAR. The total grows when a damaged neighbor forces a
second attempt. The reported count never goes back. When the second attempt
of a streamed file skips what the program has already, it compares the
checksum of that part.

### Read-only archive folders on Windows

The [desktop action](automation.md#read-an-archive-as-a-folder-on-windows)
asks a separate `arcforge.exe` process to reopen a saved top-level archive.
The platform adapter owns the [Cloud Files registration](https://learn.microsoft.com/en-us/windows/win32/api/cfapi/nf-cfapi-cfregistersyncroot),
callbacks, permissions and Explorer launch. The desktop entry point maps
core folder items and checked reads onto that boundary. The CLI, shell
command DLL and Explorer process do no work for the reader.

- **Session.** Each app process starts its helper on demand. A lock under
  the user's LocalAppData ArcForge directory excludes a second registration.
  The parent sends bounded, line-delimited JSON over private standard pipes.
  Opening carries an absolute path, metadata revision and interpretation.
  The helper reopens the source and checks both identifiers. Subsequent
  commands use opaque view IDs. An input worker can signal cancellation
  while the command worker is building a folder. The UI displays snapshots
  of live views and does no synchronous pipe or directory reads in the menu.
- **Namespace.** One root (`Archive folders`, numbered on collisions)
  holds up to 32 live or retiring views. Each one uses the core Windows
  folder index. It resolves safe hard links to their data entry. Empty files
  and directories are distinct. Each identity carries a version, view and item. Directory ACLs restrict
  ordinary user access to reading and traversal, including on the parent
  where delete-child permission would allow renames. This prevents accidental
  edits. The owner can still change permissions independently.
- **Listing.** Before Explorer opens, the helper creates the
  [placeholders](https://learn.microsoft.com/en-us/windows/win32/api/cfapi/nf-cfapi-cfcreateplaceholders)
  of the first folder in batches of 1,024 and reports each batch to the
  window. It passes through folders that hold nothing but one folder. Every
  other folder fills when a program looks into it. Windows holds that
  listing back until the last batch, so a program sees all entries or none.
  Requests for the same folder take turns, because Windows loses track of
  them otherwise. A cancellation does not end a request, because Windows can
  attach the next program to it without a word. The helper offers a refused
  batch again until Windows takes it, sends a new request or the view
  closes. At most 32 requests wait like this, because each holds a thread of
  Windows. If a folder cannot be filled for another reason, Windows shows it as
  empty and reports no error. The helper then closes the whole view.
- **Reads.** Full hydration lets Windows keep local file data. For that
  reason the helper accepts no passwords and skips encrypted entries.
  Each view decodes up to three files at the same time and hands the data to
  Windows as it comes, without a copy of its own. Windows lets no program
  read a byte before it has the whole file. The helper holds back the last
  piece until the decoder has checked the file, so a wrong checksum fails the
  read. Windows keeps the pieces of an attempt that ended early. The helper
  has it drop them and starts the next attempt from the beginning.
  [The decision](decisions/archive-folder-streaming.md) has the evidence.
  Small neighbors in a solid block still get private copies, at most 128 MiB
  together. A file has no size limit, but its volume must keep 256 MiB free. The helper
  looks again after every 32 MiB. A read has no time
  limit. A decoder takes at most the memory of background work, because
  thumbnails also cause reads. Windows' own disk use for files and
  thumbnails is separate. Even stored ZIP members go through the checked decode path.
  A callback transfers up to 1 MiB at a time, checking
  cancellation and source identity. Windows gives all requests of one file
  the same key, even when a new reader follows a canceled one. The helper
  therefore tracks each request on its own and applies a cancellation to
  the oldest live one. It answers a request at most once. As soon as it
  learns of a cancellation it sends nothing more, because the next reader
  would get that answer. Windows can refuse a transfer as canceled before
  the callback arrives. That is no failure and does not close the view.
  Progress counts decoded and transferred bytes against their sum. The
  helper reports it at most four times a second, and at least every five
  seconds to renew the timeout of a waiting request.
- **Lifetime.** A monitor checks backing files every 250 ms. Detaching a
  view removes it from the menu and cancels outstanding requests before
  cleanup. A separate worker removes the files. It gives each closed view a
  second at a time, so a large one does not hold up the others. Closing
  waits for it for two seconds at most. A reader
  without delete sharing can delay removal. A busy view stays in the cleanup
  queue with growing pauses between attempts. A program with the backup
  privilege can change a file despite the permissions. That file stays with
  the folders above it, everything else goes, and the error names both. Previously delivered bytes, copies held by another
  process and external indexes cannot be recalled.
- **Recovery.** The helper closes on pipe EOF and first finishes the
  removal. If another helper waits for the root, it stops there and leaves
  the rest to that one. It disconnects before
  unregistering its last empty root. On the next open, recovery uses the
  provider identity on the pinned root. It removes the old views in the
  background and checks the placeholder identity
  and modification state before deleting each entry. A different file ID,
  a foreign entry or a nonempty root prevents destructive cleanup. An
  ordinary directory left by a crash during setup keeps its name and data.
  The MSI never walks user profiles to remove these folders.

See [why folders fill on demand](decisions/windows-folder-listing.md),
[why they are read-only](decisions/windows-folder-edits.md),
[installer choices](decisions/windows-installer.md#archive-folders)
and [desktop verification](development.md#windows-archive-folders).

### Read-only archive folders on macOS

A separate `arcforge` process shows an archive as a read-only disk image
([why an image](decisions/finder-archive-volume.md#which-volume)). The
direct download and the free build can do this on macOS 13 and later. The
App Sandbox forbids it. The helper takes the same commands over its private
pipes as on Windows. **File › Open as Folder in Finder** starts it, as does
an archive opened from Finder when the user has
[turned that on](automation.md#read-an-archive-as-a-folder-on-macos).

```mermaid
flowchart LR
  P[Program] --> K[macOS, HFS+]
  K --> I[diskimagesiod]
  I -->|HTTP on 127.0.0.1| S[Server in the helper]
  S -->|catalog| V[FolderVolume computes it]
  S -->|file data| R[FolderReaders, FolderStreams]
```

- **Volume.** `FolderVolume` in the core lays an HFS+ volume over the folder
  index. It keeps a row for each item and computes every part of the volume
  when macOS reads it, so no catalog and no file has to exist. Names that
  HFS+ cannot hold are left out and counted. Names that differ only in case
  stay apart, and one that differs only in Unicode form gets a number. A file needs its exact
  size, so an archive that does not record it has to be measured first.
  Encrypted files are left out, because every program could read them later.
  `.metadata_never_index` keeps Spotlight away.
- **Server.** `crates/platform-macos` answers byte ranges on a random
  loopback port and a random path. Every program on the Mac can connect, and
  the path is no secret. So the server looks up who is at the other end with
  `nettop` and `ps`. It answers the first `diskimagesiod` process after
  it asked macOS to attach the image, and nobody else. If another account
  attached the same address first, the image would not open. The mount point lies
  in a folder with mode 700, and the device files get mode 400.
- **Reads.** macOS asks for at most 1 MiB at a time, up to 12 MiB away from
  the last request, and does not say which program reads or when a file is
  closed. Stored ZIP and TAR members come straight from the archive. Compressed
  files over 8 MiB come from a decoder with a window of 32 MiB, and from a
  private copy after a longer jump. The window moves along when the archive is
  renamed. Three files decode at the same time. A
  wrong checksum fails the last read of a streamed file and the first read
  of a smaller one.
- **Slow reads.** macOS drops a request after 30 seconds, tries once more and
  then reports an error. The server therefore answers a request that takes
  long with a redirect to the same address, and the decoder goes on meanwhile.
  macOS follows 20 of them, so a program waits up to ten minutes. After that it
  gets an error, but the decoder still finishes and the next attempt finds the
  data ([measurements](decisions/finder-archive-volume.md#slow-answers)).
- **Moved archives.** The helper holds the archive file open. When its path no longer
  leads to it, `F_GETPATH` tells the new one. The helper opens the archive
  there and compares the listing before it goes on. This also covers the
  Trash. If somebody changes or deletes the archive, reads fail. After about ten
  seconds the helper ejects the volume, as soon as no program uses it.
- **Lifetime.** Closing first asks `lsof` for a program that uses the volume,
  and names it instead of ejecting. So a copy goes on when an eject is
  refused. The user can take the volume away by force. Quitting does that too.
  During an eject all reads fail, because macOS cannot eject a volume while
  one waits. Before the helper detaches a disk it checks that the number
  still belongs to its image, because the next disk gets a free number. A
  canceled attach can leave an image without a volume, so the helper looks
  for its image after every attempt and detaches it. The next helper finds
  what a killed one left by the address of the image, and never touches the
  images of a running one.

- **What the desktop shows.** The helper sends a list of the folders, the
  reads that a program has waited for some seconds already, and one message
  for each archive that changed. Every window shows them. **Stop** goes to the
  helper past a command that is still running, because that command may be
  what waits.
- **Quitting.** The last window asks the helper who uses the volumes before
  it closes. If a program does, the user decides. Otherwise the window closes
  at once. If the desktop crashes, the helper sees its pipe close and
  ejects everything.

See [the check in virtual machines](development.md#macos-archive-folders).

### Read-only archive folders on Linux

`afc mount` owns one foreground FUSE session. It lives in the CLI so
the headless package can use the same readers without depending on the
desktop shell. The archive core has no FUSE types or mount operations.
The [script contract](automation.md#read-an-archive-as-a-folder-on-linux)
covers startup, limits and exit. This command is separate from
[opening a selected file in another app](decisions/open-related-files.md).

The desktop reads the provider's fixed positioned-read capability and the
prepared document properties to build **File › Open as Folder**. Building a
menu must never scan an archive. A worker validates the saved top-level
source, starts the sibling `afc mount --json` without a shell and compares
the ready line's listing revision and format interpretation against the
workspace. It rechecks the mount and source before asking the file manager
to show the folder. Canceling during startup stops this child. Close and
Quit leave a folder that was handed off in place. Completion from an older
document generation cannot replace the current status.

For a protected folder, an [explicit choice](automation.md#choose-whether-to-share-protected-files)
belongs to the current document generation and exactly one mount.
Only the unlock action opens the password field. The worker sends a
single line and the expected revision and interpretation to the child
through its private stdin pipe. The child checks the expected view
before mounting. The normal CLI password input reads only one line.
No secret goes into a command argument, environment variable or saved
setting. Wrong credentials can return to the foreground prompt. FUSE
requests can never open a prompt. A protected mount cannot rebind on a move.

`ProtectedFolderReads` keeps the positioned handles private. Before
publishing it, check a supported protected member when available.
ZIP checks each stream with its normal CRC or authentication code.
A solid 7z member without a file CRC requires a covering block CRC.
Continue to the last member on the same decoder, charging the same
budget, or refuse the read. A cache miss checks the complete stream
before exposing bytes. The one 16 MiB window per mount is cleared on
replacement and teardown. Hits still check cancellation and the source.
Never spool or prefetch these members. Apply the same rule to every
member if the names are encrypted. The operating system and other apps
can keep copies, including thumbnails, after unmounting.

The File menu and Find a Command request a fresh list on a worker.
The CLI and desktop use the same session discovery in
[platform-fs](../crates/platform-fs/README.md#linux-archive-folders).
Each command carries both the mount ID and its path. Refreshing a menu
discards old entries. A new mount with the same label does not inherit
the old search result. Showing a mounted folder uses the existing
mount. Unmount requests a normal, non-forced unmount.

The command creates a new mount point in the user's private runtime
directory. The connection restricts the session to its owner, requests
kernel permission checks and mounts read-only with `nodev`, `nosuid` and
`noexec`. It exposes regular files, folders and checked internal links.
Use the archive's modification time when no UTC time is available.
A position in a directory listing resumes at the next child in the
folder index. A file handle keeps the data entry and its checked direct
reader, if available. Request direct I/O so that cached kernel pages
cannot outlive the reader's source checks. Applications that require
memory mapping may need a separately extracted file.

Four FUSE dispatch threads serve metadata and direct reads. Sixteen other
workers take the reads of compressed files, with at most 128 queued jobs.
Reads of one file follow one another on one worker, and so do all reads of
protected files. Most workers only wait for data: `FolderReaders` decodes up
to three files at the same time. Interrupting a pending request replies without waiting for
the current decode. The worker checks cancellation for an active job. No
time limit ends a decode. A read holds no lock on the mounted view, so a
moved archive can reopen during a long decode. That read then starts again
on the new path.

A program that reads a compressed file over 8 MiB from its start gets the
data as it is decoded. The decoder has its own thread. It works up to 8 MiB
ahead and then waits for the program. The last 1 MiB stays for reads that
arrive out of order. This is the only case in which a program sees data before
its checksum is verified. The last read of the file waits for the check and
fails if it is wrong. A jump ends the stream, and this open file uses a
private copy from then on. Two files can stream at the same time, which leaves
one decoder for others. A third one uses a copy, or takes the place of a
stream that nobody has read for a second.

The copies of one mounted archive that no program is using share 1 GiB. A
file of any size gets a copy, if the disk keeps 256 MiB free.
The copies are in a private folder below `/var/tmp` unless `TMPDIR` names
another place. `/tmp` is in memory on Fedora, Arch and Debian 13, and
[systemd](https://github.com/systemd/systemd/blob/main/docs/TEMPORARY_DIRECTORIES.md)
reserves it for small files. If `/var/tmp` is unusable, the usual temporary
folder serves. The desktop's startup scan does not look there, so each mount
removes what a killed one left.
A cache miss on an ordinary mounted file may request a short run of
neighbors in the same directory. Listing and opening do no read-ahead.
Reading a hard link only requests its target file. The core checks that
the mounted item belongs to the compact listing. A provider must confirm
that consecutive entries share one bounded stream. This covers solid
7z files in the same block and adjacent, nonsparse files in a compressed
TAR. Stop at a different parent, a link, a locked, omitted or empty
file, or a stream boundary. For a request of up to 512 KiB, try later
members first. A larger member, an existing hit or insufficient space
ends that forward scan.

The decoder already traverses the prefix on the way to the request.
Look back at most 64 entries in that stream. Skip files that are
already cached or too large to keep. This allows a [return across a
large member](../research/linux-archive-folder/cache.md) without
repeating the decode. The batch includes at most 16 files and 4 MiB
of payload combined, including the requested file. Reading ahead can
replace unused neighbors. It cannot evict an extra client hit to make room.
Unread neighbors are the first candidates for eviction. A range read
promotes one to a normal client hit. The SDK's explicit batches keep
their existing order and membership.

A group can spend up to one eighth of the default stream byte budgets
and 30 seconds. Publishing all members still requires a successful
stream finish, source comparison and cancellation check. Cancellation
and source replacement end the request. After another batch error,
drop all new copies, disable read-ahead for this mount and try the
requested file alone. Charge the group's full read and decode budgets
and elapsed time against the original request first. This limits work
independently of which process asked for the file. Large streams and
cache misses in different groups can still require repeated decoding.

A locked or ordinary Linux mount can follow a local rename without changing how other
clients check their sources. The helper holds the original regular file
and watches that inode before opening the provider. A move requires an
unambiguous move event, a single link, the same device, inode, owner,
group, mode, size and modification time, and an empty previous name.
A write, attribute event, lost watch or queue overflow disqualifies the
move. Check the descriptor and both names again after reopening. Keep
the initial name reserved so a replacement at that name stops the mount.

The new provider must still have one source file, the same interpretation,
metadata revision and complete folder index (including omissions, names,
ordinal mapping, attributes and directory cookies). The mount serializes
a rebuild and retries an interrupted request at most once. Retire the
previous decoded copies and the table of direct readers together. Open
handles keep their ordinals and take a fresh reader on the next request.
Even a handle left idle across several moves cannot keep old generations
alive. An unverified change permanently invalidates the session. See the
[limits and native checks](../research/linux-archive-folder/README.md#when-the-archive-changes-or-moves).

The controller checks for cancellation, a changed source or an idle
session every 250 ms. Source changes invalidate metadata as well as file
reads. A busy client can delay teardown. The command keeps the original
reason for stopping and reports a teardown failure as a warning when both
occur. Cleanup only attempts to remove the original, empty directory.
It never recursively removes a mount point.

#### Nested folders in a Linux mount

Only a lookup such as `Library/Atlas.zip!` asks for a nested folder.
Check the projected names first. Reserve real names even when the index
left a link out. Reject duplicates, renamed entries, hard links and
protected data. Listing, reading and copying `Atlas.zip` still use its
regular inode. No recursive listing enters a nested folder.

On first access, reopen the outer archive through the registry. Match
the metadata revision, interpretation and entry ID at each step. The
registry checks the source chain and the traversal budget. A new path
may descend four levels. Allow 15 seconds, 256 MiB each of reads and
decoding, 32 MiB of metadata and 64 MiB of temporary storage per traversal.
Limit the final index to 100,000 items and pass the remaining time and
read allowance to positioned validation. Check the deadline and the
request's cancellation token before publishing a view.

At most eight nested views share the mount's lifetime. Each view has
its own inode range and three decoded caches of up to 16 files each and
64 MiB together.
A new path can return `EAGAIN` while another opens. Ordinary reads
continue. At capacity, a new nested path returns `ENOSPC`. The original
files and the existing views remain accessible. A verified move must
rebuild every view with the same listing before any handle resumes.
Replacement invalidates the entire mount. Unmounting releases all views.

## Large files and checked offsets

The [SDK ZIP writer](library.md) writes a Zstandard frame for each
method 93 entry. It checks the encoder budget before emitting the entry
header. The budget covers the match tables, two windows of input and
one block. It stays fixed when the input length is unknown.

On macOS, opening a newly written split ZIP permits the same private
central directory file as opening the saved set later. The split reader
checks the directory size and offsets and charges its rewritten records
to the traversal budget. The session owns this file for the lifetime of
the snapshot. The payload copy limit remains zero. Opening a set for a
preview retains its separate zero temporary disk limit.

The following boundaries apply to the current ZIP reader and future providers:

- Represent archive sizes and offsets with checked `u64`-based types. Distinguish physical archive offsets, uncompressed entry offsets, and in-memory slice offsets at interfaces where mixing them is possible. Do not make the host pointer width the file-size limit.
- Use checked arithmetic for range ends, entry counts, accumulated sizes, and compression limits. Validate a range against the relevant source or entry length before reading. Reject overflow, truncation, and inconsistent metadata with a useful error; do not wrap or silently clamp them into apparently valid positions.
- Convert a length or offset to `usize` only after selecting a bounded buffer/slice and checking conversion. An archive-supplied length is not permission to allocate that amount of memory. Bound individual buffers, total memory, output expansion, metadata counts, and work independently.
- Stream or page data as the provider allows. Report seek/preview capabilities truthfully: compressed or solid archives may require sequential decoding or a bounded temporary spool. Do not assume constant-time random access or import a hex editor's piece-table model into compressed archive storage.
- Keep metadata and read handles associated with the source snapshot above. Handle an external truncate/replace as a source consistency event rather than continuing with offsets derived from different bytes.
- [Intel HEX and UEFI](firmware-files.md) use the object provider. Intel HEX indexes only the populated address ranges. The UEFI index charges the volume once and retains a decoded section once for all of its children. Each memory refusal includes the live index, output and decoder under the original policy. Child offsets stay relative to the decoded buffer and retain the enclosing physical source offset.
- [Compound storage](compound-storage.md) maps regular sectors and mini sectors to logical stream extents using checked 64-bit offsets. Listing charges directory, allocation and path bytes. The allocation tables and retained run index share the memory limit. Reads recheck the held file and its name before exporting data.
- The [Windows Installer view](compound-storage.md#windows-installer) keeps a read-only projection of an MSI database or MSM module alongside its raw streams. Cabinet metadata and database tables share the opening limits. A sidecar used by an entry stays protected against overwrites and excludes automatic relocation. A rejected candidate is released. The desktop replaces a partial listing only after the chosen file supplies the requested entry.
- A split ZIP's disks map to one address space by checked sums of their lengths (`DiskMap`); a set past 2^64 bytes is refused, an offset is checked against its disk's length before it is mapped, and a rewritten directory record takes a ZIP64 offset only when its address needs one.
- A source window (`SourceWindow`, `SourceSlice`) is validated before any read: its end is a checked sum, a narrower window must lie inside its parent, and a read is clamped to the window. A windowed ZIP keeps logical offsets from the window's start and turns them into file offsets with a checked addition. A spool is bounded by its own limit and by the traversal's temporary disk, both off by default, and by the free-space reserve of its volume; a declared size over any of them is refused before anything is written.

Provider acceptance tests must include files/ranges beyond 4 GiB, boundary arithmetic near `u64::MAX`, malformed declared lengths, truncated sources, and cancellation/resource-limit exits. Use sparse files or synthetic bounded readers where appropriate; test streaming memory behavior without requiring enormous committed fixtures. ZIP64 metadata support does not imply an unbounded preview: the preview reads complete Stored or Deflate entries and verifies CRC32. The desktop caps the uncompressed entry at 25 MiB and compressed input at 26 MiB. It shares the verified bytes across preview modes and formats visible Hex rows on demand. Text highlighting and image/PDF rendering have separate presentation limits. Extraction and Test are started by the user and can be stopped, so by default they have no output, read or time budget ([size and work limits](reference/limits.md)); extraction stops while 256 MiB, or a twentieth of a smaller volume, are still free on the destination, and refuses up front when recorded sizes would not fit ([extraction limits](zip-browser.md#default-extraction-limits)), except for a whole TAR that `afc extract --output` writes as it reads it, whose sizes are known only as its members arrive ([TAR](tar.md#extract-all-into-a-new-folder)). A ZIP create or save takes its `StreamLimits` from the user's `ZipWriteProfile`: No Limits (`StreamLimits::user_started`) unless the user chose Standard or Large Archives in the desktop or with `--zip-write-limits`. `Settings::zip_write_profile` reads a missing value as No Limits and keeps a saved Standard, which only an explicit choice writes. The ZIP stage, like a TAR, 7z or single-file stream stage, is written through `SpaceChecked`, which stops the write while the volume's free-space reserve is still free. Explicit limits still apply where a caller sets them. A time limit of `Duration::MAX` means none, and code turns a limit into a deadline only with an overflow check (`StreamLimits::deadline`). The [stream decoders](streams.md#budgets) enforce the same budgets while decoding, cap a decoder's window or dictionary at 256 MiB, and refuse a recorded size over the limit before writing. When adding files from disk, the plan and save enforce the configured entry and byte limits. The writer reads each file with a length bound one byte past its planned size and checks cancellation and the deadline between reads. New local headers reserve ZIP64 sizes only when the staged file's uncompressed size requires them. The rewrite retains verified local headers and descriptors, recalculates central ZIP64 sizes and offsets as needed, and verifies the entire staged archive under the remaining read and time budgets before publishing. The creation and rewrite writers publish through the same staging transaction. Opening an archive the user chose uses `ArchiveLimits::user_started()`: no entry, metadata, read or time limit, with progress and Cancel, while an automatic preview keeps the short `ArchiveLimits::default()` budget ([bounded format support](zip-browser.md#bounded-format-support)); `ArchiveLimits::deadline` turns its time limit into a deadline with the same overflow check. Work over an opened archive that the user starts uses the `user_started()` limits of `FilenameDecisionLimits`, `ListingLimits`, `ArchiveLimits` and `StreamLimits` in the same way ([work over an opened archive](zip-browser.md#work-over-an-opened-archive)); the decoder memory cap, path rules, free-space reserve and the background budgets stay. Before an automatic preview, a session says whether the preview's own checks fit a budget (`ArchiveSession::preview_within`): a ZIP preview rechecks every central and local record, and a file in a solid RAR decodes the files before it, so the largest of those must fit the preview output limit; a member of a compressed TAR decodes the stream from the last [place to start](tar.md#places-to-start) before it, so the data from there must fit that limit and the compressed bytes from there to its end the read limit; a member of a solid 7z decodes the members before it in its block, so those with the BCJ filter's lookahead must fit the output limit, the packed bytes to its end, estimated from the block's ratio, the compressed and read limits, and the header what an open under the preview's limits accepts. A session also reports how many bytes its open read (`bytes_read_opening`), so a caller can charge the open and the operation that follows to one read budget. A snapshot opened through detection reports the whole open, including detection and private copies, and one inside another archive adds the opens of every archive around it; the traversal charges each provider attempt what that count says. Local headers must not share or overlap: the ZIP provider refuses a header that runs into the next one before it copies its name or extra field. While a ZIP opens, a directory and footer copy larger than 64 MiB goes to a file in a private folder of the process's temporary session (`Session::private_folder`) instead of memory. The copy keeps the extraction free-space reserve, no other handle can open it (it has no name on Unix; on Windows it is open without sharing and deleted on close), and it is removed with its folder when the open has read the directory, fails or is canceled, or when the CLI ends on a signal: the folder is listed with the private copies. On Windows the folder of a copy still open stays until the next start offers it. A TAR's listing reads every header, so its open reports how far into the file it has come and moves a member index over 64 MiB to a file in a private folder of the process's session that keeps the volume's free-space reserve and is listed with the private copies, like the ZIP directory's ([TAR archives](tar.md#opening)). A program that no provider claims by its first bytes is searched for a self-extracting RAR in its first 8 MiB: the search reads in 1 MiB pieces under the open's read budget, if any, and cancellation, and parses at most 32 candidate starts under rars's limits; the archive is then read through a view that starts at its offset, so rars's offsets stay relative to the archive. Detection runs that search once to list the archive, and the open runs it again; both reads are charged to the traversal. The ZIP check after a program reads the last 64 KiB and at most 16 end-record candidates, each checked with three small reads. Broader providers remain future work.


For a direct Stored ZIP preview, the provider checks the directory,
selected local header and descriptor before opening an entry-relative
byte view. Each page holds up to 4 KiB of original bytes. Its request reads
up to three bytes of UTF-8 context on each side under the same cancellation
token and read budget. It checks the provider file and any outer backing source
around the read. The view owns the source session without copying its
index. Each window is partial and carries no checksum result. The preview
window applies it only to the same selection and request, and releases
the view on close. [Large preview acquisition](decisions/large-preview-acquisition.md).

Sequential preview preparation uses the existing private `SpoolWriter` and
the provider's checked stream. It keeps scratch space above the
free-space reserve, reports predecessor and output bytes on the preview
ticket, and honors its cancellation token. The result retains the spool
and its backing source for that window. Page reads use their own budget
and revalidate the private file and the original source. Direct windows
carry a partial integrity state, and a prepared view reports the complete
entry's provider verification result.

## Creating ZIP and TAR archives

### Plan once and verify the stage

The desktop and the CLI share the core's input checks, writers and verification
rules. The desktop needs a document it can keep browsing after creation. So do
callers that ask for one. The ordinary text command for a new TAR needs only a
report. `afc create` calls `create_tar_report` for one combined TAR when there
is no dry run, JSON, filter, preset, follow-up action or password option. The
report keeps counts and warnings. It never needs a second index of the new
document.

The report path starts its deadline before walking the inputs. The scanner
records the original native spelling, link targets, file identities, change
and modification times, sizes and permissions. When a directory is wide,
sorted runs group conflicting names by the archive collision key. A second
sort restores input order with every participant in a collision marked.
A large link set uses a sorted join with the set of archive names. The
writer rechecks each planned input through its parent directory and records
the member and its expected checksum in order. Consuming a plan releases its
records. Verification consumes the second sequence, in the same order.

Each sequence keeps short runs in memory and can spill pages to a private
file. A page targets 1 MiB of records and allows at most 8 MiB serialized.
A page's seal stays in memory. It holds a length and SHA-256 digest that
must match before any record from disk is used. Each tape limits its seal
table to 8 MiB. The merge keeps at most one run at each level and reads two
runs at a time. A storage error, failed limit check or bad page aborts the
operation before publication. The free-space reserve also applies to scratch
storage.

The working set depends on nesting depth, retained warnings, merge levels,
codecs and the number of page seals. The page limits apply to these
sequences individually. When a scratch root could be inside a selected
directory or its location cannot be established, the plan stays in memory
to avoid changing an input. An unusually deep tree, many warnings or this
fallback can still grow with the input. [Measurements up to one million
entries](verification/ouch-comparison.md#tar-creation-memory) include the
temporary storage cost.

The TAR report verifies the container and outer stream on the read-back
pass. It checks every header, member and end marker, including the checksum
of each file's data against the input read. It enforces read limits and the
cooperative deadline. The document path additionally opens the result as a
document. Both paths flush the stage, retain the final identity checks and
publish without replacing an existing destination.

### ZIP compression in input order

Only unencrypted ZIP creation with Deflate can dispatch work. The core
requires at least two nonempty eligible files and 128 KiB of eligible data.
It chooses the smallest of the eligible count, available parallelism, eight
and an optional lower `ARCFORGE_ZIP_THREADS` cap. Fewer than two workers, a
failed pool start or an insufficient memory allowance selects serial
compression. The shared memory check allows 4 MiB per worker for its stack,
compressor and overhead in addition to the 16 MiB buffer budget.

The writer alone owns input and output handles. Workers accept verified
bytes of one regular file of at most 2 MiB. A job reserves its input and the
full bounded output capacity until the writer consumes the result. The
window holds at most three rows per worker and at most 16 MiB of these
reservations in total. The writer drains the oldest row to make room. It
drains preceding rows before streaming a larger file directly. No worker
writes temporary files. This bounds compression buffers separately from the
ZIP inventory, central directory and verification records.

The vendored writer's prepared entry owns the compressed bytes, compression
level, checksum and uncompressed length. The writer checks the options and
uses its ordinary header, descriptor, offset and ZIP64 handling. Only the
writer advances the archive or reports progress. It checks cancellation and
the deadline while waiting and again after draining. On exit it stops the
workers, closes the queue and joins them. Entry verification, storage
flushes and publication use the same path for both modes.

## Extraction placement and partial outcomes

The core validates the entire selected set before creating output. Path checks against the names that the destination can hold, and collision keys that follow its volume, use the resolved names from the snapshot, including explicit representation choices and staged renames. The plan gives a [new name](zip-browser.md#names-the-destination-cannot-use) to an entry whose name the destination cannot hold or that is taken. It knows all names of the selection and lets an entry keep its own when that fits. For a whole TAR into a new folder it gives the names in the order of the archive (`extraction_order.rs`), because the streamed extraction does the same without knowing what comes later. A name that was given is claimed again at the exclusive create, which goes on to the next number when something appeared there. Before returning a public extraction plan or creating the destination directory, it verifies source identity, rehashes the original central and local metadata extents, and validates each selected entry's local structure and descriptor. Changed local names or Unicode fields invalidate the source even if its central directory, length and timestamp are unchanged. These reads share operation byte/time/cancellation budgets. The selected parent is opened as an explicit ambient capability; all new-root and child operations use capability-relative `cap-std`/`cap-fs-ext` handles, no-follow directory opens, and exclusive file creation. Source/session identity is checked before writes, per entry, and at finalization.

A preflight failure returns an error without creating a destination. Once the new directory exists, or once writing into an existing folder begins, the operation returns a report for completion, failure, or cancellation, including completed entry IDs, written bytes, replaced, kept-both and skipped outputs, and any current incomplete file. It retains output and never recursively deletes paths after a failure. An entry whose data is damaged is no failure of the operation: its unfinished copy is removed, the report has it in `skipped` with the reason `damaged` and in `damage`, and the next entry follows, as long as the stream says that it can go on ([damaged files](zip-browser.md#damaged-files)). Existing files are never truncated or written through: a replacement is a complete temporary copy renamed over the old name, links are replaced rather than followed, and folders are never replaced. An entry's `link` says what a link refers to: a symbolic link's target, or the earlier entry a hard link or file copy names. The generic extraction creates links after the files, or before the metadata of the folder holding them, never writes an entry below a link, and refuses targets that leave the destination ([link rules](zip-browser.md#links)). Every existing path is decided again as it is written. Parent/root identity checks detect observed replacement; handles and no-follow opens do not establish exclusive ownership against a process with the same filesystem permissions.

Extraction commits each output as it completes. Requested metadata restoration uses the held handles of verified files and the directories this operation created. On Unix a stage is made, used and removed only under a parent that protects its entries, so a shared destination never holds one; the stage goes in a protected folder on the same mount, and when none exists only the entries that need a stage are skipped. On a volume that keeps no owners, where no folder is private, a replaced file or link and the export of one entry wait under a hidden name in the destination folder, as on Windows (`ReplacementStage::Beside`). A stage's lock lets a later run remove what a crashed run left. An extraction that reads the `._` members of a solid archive first keeps the files it decodes on the way in a stage on the destination's volume (`.arcforge-spool-…`): on Unix such a protected stage, on Windows a hidden folder beside the destination's files whose handle no other program can rename or delete it through, with files open for exclusive writing and renaming. It moves them into place by rename where that gives the file what one created in its folder gets (the group, default ACL, fscrypt policy and project quota inheritance on Unix, the access entries and integrity label a folder passes to files and its encryption and compression on Windows). Where a folder would not take a rename, the read lets go of its stage before the free-space check, and the extraction decodes from the start, so that no staged file needs room twice; only a folder that changes after that check, or a rename the system refuses, gets a checked copy. The read-only review and execution both validate the source's bounded download mark. Keep Both renames only on request, and so does the choice to change [names the destination cannot use](zip-browser.md#names-the-destination-cannot-use). See [extraction contracts](zip-browser.md#extraction) for limits and failure outcomes.

### ZIP extraction read-ahead

When extracting at least 128 entries to a new directory, the placement
loop may tell the stream which file it will need 12 positions later.
Providers can ignore the hint. Only file-backed ZIP streams with no read,
entry, output or time limit and the default available-memory policy act
on it. The stream needs two logical processors and checks for 8 MiB of
available decoder memory before starting one worker.

Only unencrypted Deflate files with 4–128 KiB of output and a local
record that fits the 64 KiB prefetch window qualify. The foreground
reader charges the extra compressed read to its budget. It skips work
when the queue is full. There are at most 12 outstanding tasks and
13 result slots. The worker has no file handle. It inflates into a fixed
buffer and checks the end of the stream, decoded length and CRC.

At the normal position the foreground reader rechecks the source and
the local record. It can reuse a ready result only if the entire current
compressed payload matches the bytes the worker decoded. A missing,
late or invalid result falls back to the usual decoder. Placement,
descriptor checks, cancellation and progress follow the plan.
Dropping the stream cancels outstanding work and joins the worker.
[The extraction measurements](verification/ouch-comparison.md#extracting-with-read-ahead)
include the cost of the additional reads.

## UI and platform decisions

The desktop uses egui/eframe as the initial Rust UI implementation and follows the [BetterZip 6 design contract](reference/betterzip-6.md), with OpenZip as the approved fallback for unresolved details. It accepts one startup path, a path entered in the Open window, a native file drop, or, on macOS, the files of an open-documents event. File panels, menus, accessibility, input methods and HiDPI behavior are checked on the desktops themselves, with native Wayland and X11 apart. [The desktop feasibility record](verification/desktop-feasibility.md) lists what is verified on each system and what is still open. The [native capture gates](native-captures.md#zip-editing-acceptance-gates) exercise outbound archive drops to Finder, File Explorer and Nautilus on Wayland.

The archive workspace exposes operation status in a stable AccessKit live region, including when macOS hides the visual status bar. Running work samples the latest status at most once every two seconds for the same job. A new job, completion, or an actionable error updates the region immediately, and errors use assertive priority. On macOS a preview that starts with the selection changes the region without an announcement, because VoiceOver would drop the name of the file for it (#755). Retrying a failed native file chooser produces a fresh announcement if the same failure recurs. The visual status also remains available while the user is reading an error. AccessKit tree tests cover the updates and focus. [The desktop feasibility record](verification/desktop-feasibility.md) tracks the tested operating systems, input methods, and screen reader scenarios for [#41](https://github.com/stokaro/arcforge/issues/41).

### macOS workspace control placement

Keep the native controls beside the renderer for now ([#714](https://github.com/stokaro/arcforge/issues/714)). The split view below the renderer supplies the sidebar material. Above it sit the two startup buttons, Search Files, Refresh, the path bar, the Inspector page control and Open Preview Window. All eight views depend on an undocumented property of the window's frame. AppKit can warn about the first addition in a process and stay silent for the rest. The number of warnings does not measure how many views a system update could displace.

Apple describes [`contentView`](https://developer.apple.com/documentation/appkit/nswindow/contentview) as the top of the accessible view hierarchy. Two dependencies prevent moving the controls there today.

- [The pinned winit window delegate](https://github.com/stokaro/winit/blob/a8e80ee37c7b031f1a2a3bebd4dd7d92187cd61e/src/platform_impl/macos/window_delegate.rs#L829-L833) casts that view back to its own type. Installing a split view or another container in its place breaks that assumption.
- [The active AccessKit adapter](../vendor/accesskit_macos/src/subclass.rs#L121-L150) answers requests for children, focus and hit tests from its own tree. Native subviews disappear from that tree (#705). Another runtime subclass also interferes with AppKit's observation of the first responder.

The [placement comparison](../screenshots/macos-accessibility-tree/README.md#placement) tested one transparent container that passes clicks between controls to the renderer. It reduces eight direct additions to two, but both still rely on the same frame and sit outside the window's automatic key loop. The container left every measured frame and the accessibility order unchanged. It retained the warning on macOS 15 and the full-screen path bar hit-test exception on macOS 26. It also introduced a second coordinate space and a custom `hitTest:` override. We found no reduction in placement risk.

A [child window](https://developer.apple.com/documentation/appkit/nswindow/addchildwindow%28_%3Aordered%3A%29) would split focus and accessibility between windows. A [title bar accessory](https://developer.apple.com/documentation/appkit/nstitlebaraccessoryviewcontroller) cannot follow the bottom of Files or the Inspector when the toolbar is hidden. Revisit this decision if winit can host its view inside a public container or AccessKit can merge native children, focus and hit tests. Before switching, repeat the seven placement states, native clicks, both keyboard loops and the VoiceOver checks.

AppKit's own key view loop covers only the content view, so Tab would stay on one of these controls (#718). The shell turns off the automatic loop of the window and links the content view and the controls into one ring. AppKit passes over hidden controls in it, and a control that is hidden while it has the keyboard gives it back along the ring. Tab itself does not use the ring, because the workspace is a single view to AppKit with many stops of its own. A key event monitor takes Tab and Shift-Tab from a focused control and hands them to the workspace, which keeps a place for each control in its own Tab order (`native_stops.rs`) and goes on from there. Entering works the same way in the other direction.

### Desktop announcement checks

On Ubuntu 24.04 with Openbox/X11, ArcForge announced the missing file chooser after each of two Ctrl+O presses. Both assertive announcements reached Orca 46.1, and Speech Dispatcher acknowledged each with a separate message ID. The archive window kept focus throughout. Ctrl+W then cleared the previous error and delivered the polite `Archive closed.` announcement through the same speech path. The original ZIP stayed byte-identical. The runner used an isolated PulseAudio null sink. [Native replay and reports](https://github.com/stokaro/arcforge/actions/runs/48065990858/artifacts/16168904324)

The same keyboard replay passed on Ubuntu 24.04 with nested GNOME Shell
46.0 and Orca 46.1 as native Wayland clients. The Wayland trace recorded
the same ArcForge surface holding keyboard focus before each command.
Orca passed both assertive chooser failures and the polite close result
to Speech Dispatcher, which returned three different message IDs.
ArcForge ran without an X11 display. The outer Xvfb drove input to the
nested compositor and supplied Orca's keyboard map. The original ZIP
stayed byte-identical. [Wayland replay and reports](https://github.com/stokaro/arcforge/actions/runs/48070301974/artifacts/16171874389)

Orca also announced progress for a real archive test on both sessions.
The replay opened the File menu with Alt+F and invoked Test Archive
through AT-SPI. While ArcForge verified the two entries of a synthetic ZIP,
the live region announced the first sampled progress about two seconds
after the test started. Speech Dispatcher accepted the intermediate
status and the completion result as separate messages. The test read
a 2 GiB logical Deflate entry and kept the original ZIP byte-identical.
[X11 progress](https://github.com/stokaro/arcforge/actions/runs/48072888553/artifacts/16173981641) ·
[Wayland progress](https://github.com/stokaro/arcforge/actions/runs/48072888553/artifacts/16174190350)

On hosted Windows x64 and ARM64, Ctrl+W delivered exactly one UI
Automation live-region event named `Archive closed.` with polite
priority. The same ArcForge window kept keyboard focus while the status
element never took it. The original ZIP stayed byte-identical.
[X64 UI Automation report](https://github.com/stokaro/arcforge/actions/runs/48073878911/artifacts/16175110173) ·
[ARM64 UI Automation report](https://github.com/stokaro/arcforge/actions/runs/48073878911/artifacts/16174795855)

On Windows 11 ARM64 build 26200, the follow-up replay calibrated Narrator
by asking it to read the synthetic archive's window title. Narrator's
Speech recap contained both that title and the automatic archive close
announcement after Ctrl+W. The same replay observed one polite UI
Automation live-region event, stable window ownership, and an unchanged
source archive. In the first attempt, which omitted the title control,
the observer found the Speech recap window and the UI Automation event.
The automatic result was absent from the fields read in that attempt.
[Calibrated Narrator report](https://github.com/stokaro/arcforge/actions/runs/48083010506/artifacts/16177323559) ·
[First attempt](https://github.com/stokaro/arcforge/actions/runs/48077421862/artifacts/16176066560)

On Windows Server 2025 x64 build 26100, the same replay ran the unpacked
application from clean source `1daac7f2`. Narrator's Speech recap recorded
the control reading and the automatic archive close announcement. The
window kept focus after Ctrl+W, exactly one polite live-region event
arrived, and the archive was byte-identical.
[Capture provenance](verification/windows-x64-narrator-close.json) ·
[Original report](https://github.com/stokaro/arcforge/actions/runs/48144279748/artifacts/16206158062)

The same ARM64 package built with the macOS 26 SDK passed on macOS
15.8.2 (24H232) and 26.7.2 (25G332). On each desktop, an independent
Accessibility client first found the synthetic ZIP's `notes.txt` entry.
Command-W changed the window title to `Untitled` and posted one
`AXAnnouncementRequested` notification with polite priority (50) and the
text `Archive closed.` The ArcForge window kept focus and the ZIP stayed
byte-identical. An AppKit reference app exercised the observer APIs
before each ArcForge replay. In a later replay VoiceOver said this
announcement on both systems; the
[VoiceOver record](../screenshots/macos-accessibility-tree/README.md#voiceover)
has its phrases.
[macOS 15 AX report](https://github.com/stokaro/arcforge/actions/runs/48082068242/artifacts/16178736153) ·
[macOS 26 AX report](https://github.com/stokaro/arcforge/actions/runs/48082068242/artifacts/16177708902)

### Platform boundaries

Keep OS integrations in their platform adapters. The [desktop targets](release.md#desktop-requirements)
are Windows, macOS, and Linux on x86-64 and ARM64. [FreeBSD core and CLI
portability](freebsd.md) is secondary.

On Windows, [`arcforge.exe`](../apps/arcforge/src/main.rs) uses the GUI
subsystem. `afc.exe`, `arcforge-sfx.exe` and the Arm64 bundle's additional
`arcforge-sfx-x64.exe` use the console subsystem so
terminal users and scripts can read their output and exit status. The
[package verifier](../xtask/src/package.rs) checks the PE subsystem of
each executable.

Browser and WebAssembly support are future work. A browser adapter would
need a separate capability contract for reading user-selected files,
seeking, writing a chosen destination, and retaining or losing access
across sessions. It must report each capability independently. Desktop
file associations, external editors, and mounted folders require their
own integrations. A working decoder alone establishes none of them.

## ArtCraft influence

The `crates/` + `apps/` + `xtask` organization, engine-first interfaces, executable dependency checks, and reference-comparison workflow follow patterns studied in PhotoCraft and Craft Anything. The exact copied/adapted files, revisions, and license choices are documented in [artcraft-reuse.md](artcraft-reuse.md). The entire ArtCraft framework is not a dependency of this scaffold.

[hiewbie-reuse.md](hiewbie-reuse.md) records the additional workflow, release-verification, and document-contract adaptations. Its platform roadmap does not expand ArcForge's six primary native targets.
## Property projections and listing publication

Shared archive/entry properties derive from the bound provider's capabilities,
retained metadata and per-entry access checks. Optional layout/comment details
come from the provider; unknown fields remain unknown. A dedicated bounded
`ArchiveSession::verify_metadata` hook protects metadata export independently of
payload extraction. See the [listing contract](archive-listings.md).

The GUI prepares document and selected-record totals on its existing worker.
Listing options retain that immutable `PreparedDocument`; the native chooser's
generation and document identity must still match when its destination returns.
The export worker serializes the exact request IDs and projected names, checks
the source again, and publishes an exclusively created destination. Late cancel
does not erase a committed success. No provider or UI code silently exports
private names on open.
