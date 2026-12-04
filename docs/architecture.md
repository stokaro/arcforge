# Architecture

## Current scope

The Rust workspace provides ZIP/ZIP64 metadata, bounded Stored/Deflate previews, and extraction into a new or an existing folder through shared core operations, a desktop browser, and a standalone CLI. Filename interpretation retains original bytes and supports explicit fallback/recovery choices. The desktop uses one bounded worker for archive I/O and prepared views. See [current ZIP contracts](zip-browser.md). Archive creation, transactional editing, additional providers, and the complete reference UI remain implementation work in [issue #1](https://github.com/stokaro/arcforge/issues/1).

## Workspace

| Location | Package | Responsibility |
| --- | --- | --- |
| `crates/core` | `arcforge-core` | UI-independent models, operation/capability registry, and shared command behavior |
| `crates/ui-egui` | `arcforge-ui-egui` | Rust desktop presentation and interaction over the shared core |
| `crates/platform-macos` | `arcforge-platform-macos` | macOS AppKit toolbar, menus and typed native command/state boundary |
| `crates/platform-windows` | `arcforge-platform-windows` | Windows task dialog for document alerts, Win32 context menus and their appearance, behind typed request/answer boundaries |
| `crates/platform-fs` | `arcforge-platform-fs` | Headless filesystem operations that require macOS or Windows system calls on an already-open handle |
| `crates/platform-linux` | `arcforge-platform-linux` | The Linux desktop's light or dark preference from the XDG Settings portal over D-Bus, and the window identifier another process uses to attach a dialog to the ArcForge window, without unsafe code |
| `crates/alert-gtk` | `arcforge-alert-gtk` | Linux-only helper executable that shows a document alert as a libadwaita message dialog, transient for the window it is given |
| `apps/arcforge` | `arcforge` | Desktop executable and platform entry point |
| `apps/arcforge-cli` | `arcforge-cli` | Headless command-line interface over the same core |
| `xtask` | `xtask` | Checks, builds, tests, and portable development packaging |

```mermaid
flowchart TD
    G["Desktop executable"] --> U["Rust UI"]
    G --> N["AppKit shell on macOS"]
    U --> C["Shared core and commands"]
    L["Standalone CLI"] --> C
    X["xtask boundary checks"] -.-> C
```

The core must not depend on `egui`, `eframe`, windowing, or native dialog libraries. The CLI depends on shared core behavior without importing the UI. The desktop executable connects platform startup to the UI. `cargo xtask check` enforces the configured workspace boundaries alongside the other development checks.

### Native presentation boundary

On macOS, the desktop entry point attaches an actual `NSToolbar` and `NSMenu` to its own `NSWindow`. AppKit owns window controls, toolbar layout/materials, menu interaction, search and overflow; egui renders the document contents below it. The adapter has no core or egui dependency. The executable maps its typed commands to the same UI command dispatcher used by portable controls, and mirrors availability, selection, navigation and search state back to AppKit. Unsupported operations remain disabled. The portable toolbar remains available on Windows/Linux and as an explicit attach-failure fallback; a fallback cannot pass macOS native-shell capture acceptance.

The macOS presentation module uses typed `objc2` bindings and main-thread-only retained objects. Its [safety contract](../crates/platform-macos/README.md) covers target/action ABI, weak native delegate ownership, teardown and owned-window identification. Windows presentation keeps its Win32 calls in its private module and records their [audit](../crates/platform-windows/README.md). The separate headless filesystem crate compiles the private filesystem modules under the respective platform directories. Its [safety contract](../crates/platform-fs/README.md) covers borrowed handles, the Win32 rename buffer and the Darwin ACL lifetime. The archive core, CLI and renderer retain the unsafe-code prohibition.

Document alerts go through `NativeAlert`, a toolkit-free description of the question, the consequence and the buttons, and a presenter the desktop installs. On Windows the presenter shows the task dialog through `arcforge-platform-windows`. On Linux the presenter supplies an X11 window ID or a Wayland `xdg-foreign` handle to a separate helper process. The portable helper, `arcforge-alert-gtk`, shows an owned libadwaita dialog. Plasma can use the [optional Qt companion](../crates/platform-linux/README.md#plasma-document-alerts) to preserve the same defaults and report actions in the desktop style. If it is unavailable, KDialog handles the prompts it can express exactly. The GTK and Zenity routes remain available according to the alert's requirements. Each dialog runs on a worker and answers through a future that the UI polls, so the event loop keeps running. macOS uses rfd's AppKit sheet. A dialog that cannot be shown is logged and reported as unavailable, which keeps the document.

Settings that persist between launches live in `arcforge_core::settings`: a versioned, bounded JSON object in the user configuration folder. Saving reads the current file, changes its keys and replaces the file in one rename, so keys and schema versions from a newer version and changes from another window are kept; a file that cannot be read is never overwritten. The desktop saves on a thread of its own, collapsing quick changes into the newest. The settings include appearance, hidden files and custom places in Favorites, pane visibility and preferred widths, and the list view. Windows and Linux also save the window size, toolbar visibility, and toolbar layout. Toolbar visibility is saved independently of individual button settings. macOS keeps the window frame and toolbar configuration with AppKit's autosave in the user defaults. Native Favorite paths use a platform-tagged, reversible representation separate from their display labels; a settings file copied to another OS ignores only the foreign paths. **Reset Workspace Settings** asks in the platform alert and removes only keys this version owns. `ARCFORGE_PORTABLE_HOME` selects an explicit absolute portable settings directory; an invalid relative value disables persistence instead of falling back to the user profile. egui applies a chosen appearance to the window through winit (`NSWindow.appearance` on macOS, the dark title bar on Windows). The desktop entry point adds what winit leaves out: the Linux portal's color scheme as egui's system theme, and the Win32 menu appearance.

Normal Open and extraction-parent selection use `rfd` native asynchronous panels parented to the real application window. The UI starts and polls the future on its main thread; it retains native `PathBuf` values independently of display text. Native path labels use the UI's `native_path` formatter: Windows separators remain single, controls and invalid native units remain escaped, and labels are never reopened. Extraction result displays keep the chosen native destination, and saved completions carry the published native path even if preparing its view fails. One pending picker prevents duplicate panels. A document generation guards each result, so cancellation or a stale completion cannot replace a newer document. An extraction parent choice is followed by a compact scope/new-folder review; final placement still uses the core's exclusive new-directory contract. A deliberate advanced Open-by-path action remains secondary.

Filesystem Favorites use a separate worker for actual platform Desktop, Documents and Downloads locations, falling back to an existing Home directory when none are available. Users add a real folder through the platform folder panel, then remove, rename its display label or reorder it in the sidebar. Temporary and recovery locations are excluded. Discovery, availability checks and directory reads happen off the UI thread and cannot cancel an archive job. Scans inspect immediate children only, limited to 512 entries, 1 MiB of retained metadata and 500 ms checked between filesystem calls. OS-blocked calls are not preemptible. The cache holds at most 32 directories with 16 pending requests; per-path generations reject superseded results. A one-second, nonrecursive metadata observer covers custom roots and expanded folders. A change discards the exact cached generation and queues a fresh bounded scan; missing, removable and inaccessible roots keep their native path with an explicit status. Display labels are separate from native paths. A ZIP badge reports a complete immediate scan of regular `.zip` candidates, not recursive totals or proven-valid archives; partial/error listings have no complete-count badge and say that more items are not shown. Entries the platform's file manager hides are left out, as Finder, Explorer and GNOME Files do: a leading dot and the `UF_HIDDEN` flag on macOS, a leading dot, a trailing `~` and the folder's `.hidden` list on Linux, and the Hidden attribute on Windows. View > Show Hidden Files (Shift-Command-Period on macOS, Ctrl+H on Linux, Explorer's "Hidden Items" wording on Windows) lists them and is saved in `settings.json`; switching it scans the cached folders again, so a hidden entry counts toward the 512-entry limit only while it is shown. Windows files that are both Hidden and System stay out of view, as Explorer keeps protected system files under a separate option. There is no recursive filesystem index.

## Shared operations

Native preview adapters can consume the UI-independent, bounded
[archive hierarchy model](native-preview-model.md). It preserves original record
identities, inferred directories, hidden-item summaries and explicit partial
states while keeping metadata availability separate from provider-approved
payload reads. It performs no payload I/O or filesystem mutation; native host
extensions remain separate work.

The command catalog reports features implemented by ArcForge. `ProviderRegistry` supplies the capabilities for each format variant. When a file opens, the provider can narrow the capabilities for that document. The GUI uses the resulting snapshot to enable its controls, and the shared operations enforce the same capabilities before reading or writing. The CLI returns a structured `unsupported` error for an available command that the opened archive cannot perform.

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
| Compiled variants | `ArchiveProvider::descriptor` in `doctor --json` | ZIP and ZIP64 advertise listing, metadata, name interpretation, preview, extraction and the CLI's integrity and hash operations. Classic ZIP adds rename, deletion and Save Copy. Each [single-file stream](streams.md) format is a variant of `stream-rs`, with creation where ArcForge writes it. The `rars` provider's RAR variant reads every RAR generation and creates RAR 5 and RAR 4. It adds rename, deletion, the archive comment and Save Copy for a RAR 1.5 to 5 archive that rars can write again. |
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

`archive::source` (#53) owns the bytes a document chain reads, how they are recognized, and what one chain may use.

A `ReadSource` is an owned, positional, length-bounded source with a `SourceIdentity` and a `check_unchanged` that fails with `SourceChanged`. `HostFile` is the file the user selected. It keeps its handle, `same_file` identity and length/modification stamp, and checks that the path still names the same unchanged file. `SourceSlice` is a window of another source. `SourceWindow::new` and `narrow` validate a window with checked `u64` arithmetic before any read, and a slice never reads outside it or accepts more bytes than it asked for. `Spool` is a private copy of an entry: a file created exclusively, mode 0600 on Unix, in a new 0700 folder with a random name under the system temporary folder. The spool is named after the entry's last name component, made portable, so detection by name sees the entry's own name. It is removed when the last snapshot that reads it is dropped, and checks the source it was copied from whenever it is checked itself. `SpoolWriter` refuses a declared size over its limit before creating anything, and stops as soon as the bytes written pass the limit, the declared size, the traversal budget, the deadline or a cancellation. `SourceCursor` gives `Read` and `Seek` over a source, charges every read and refuses a seek outside the source. `SourceIdentity` lists the layers from the selected file (its path and length) through slices, entries (with their parent snapshot, metadata revision, entry ID, provider and format) and spools, and has a stable SHA-256 fingerprint.

Providers keep opening files. A provider that reads a window of a file, so far the ZIP provider, says so with `reads_windows` and opens it with `open_window`; its offsets then count from the window's start and its reads are counted in a `ReadMeter`. Any other provider gets the window copied into a spool first.

`detect` returns every valid `Interpretation` of a source and the one that opens by default. An interpretation has a stable ID (format and start, as in `zip@4096`), the format, provider, offset, length, `Confidence` and evidence in words. The rules:

- A signature at the start of the source decides. Nothing found inside it is offered, so an archive whose data holds another format's magic is still that archive.
- A name match counts only without a signature match.
- Inside a program or other content, an archive counts only when its structure checks out. For ZIP, an end record that ends the source, agrees with its central directory, and whose first local header and archive start are where the offsets say; an empty ZIP is not offered. For RAR, the provider's own search after a program, in the first 8 MiB, with header checksums (`locate_after_program`). Magic bytes alone, as a program holds them as constants, are never offered. A ZIP whose offsets were adjusted to count from the start of the whole file is not offered either, because the ZIP provider reads archives that start with a local header.
- A program with exactly one such archive opens it by default, as a self-extracting archive. More than one, or an archive inside other content (an image with a ZIP appended), opens only when the caller names one: `InterpretationRequired` carries the list.

The order is by offset, then confidence, then ID, so the same bytes always give the same result. `Detection::find` resolves a choice by ID, or by a format, label or provider that names exactly one interpretation.

`OpenRequest` carries the filename policy, the per-call `ArchiveLimits`, the `TraversalBudget`, the chosen interpretation (`open_as`), a password and a spool limit. `ProviderRegistry::open_request` opens a selected file; `open_with_password` and `open_archive` create a budget for the one open from the caller's limits and use the same path. `open_nested` opens an entry of an open snapshot as an archive. It checks the depth, the parent's backing sources and the entry, decodes that one entry into a spool through the parent's ordinary stream within the budget, carries the enclosing file's download mark to the spool, and detects and opens the spool. It never unpacks the rest of the enclosing archive.

Every snapshot opened this way has a `SourceLocation`: the selected file and one `SourceLayerInfo` per layer, with the entry it came from (`LayerEntry`: entry ID, display name, parent snapshot, parent revision and provider), the interpretation, the format, alternatives and why saving is off. Two entries with the same display path keep their own IDs in it. A nested layer's metadata revision binds its parent's revision, the entry and the interpretation. A layer inside another archive, or an archive in part of a larger file, is read-only: `ArchiveCapabilities::read_only` removes every operation that changes the archive and records the reason, which `require` and `unavailable_reason` report. A self-extracting RAR stays writable, as before, since its provider writes the program back in front of the archive. Saving through an enclosing archive is #54.

A `TraversalBudget` is the session-owned budget of one chain: depth, bytes read, bytes decoded, retained metadata, memory held, temporary disk held and a deadline, with the chain's cancellation token. Clones share its counters and nothing resets them. Each provider call gets the caller's limits narrowed to what is left (`provider_limits`), and what it read is charged afterwards: what the meter counted, what the session reports through `ArchiveSession::bytes_read`, the file's length for a provider that opened and cannot say, or everything it was allowed for one that failed. A retry, a fallback provider or a child therefore draws on what is left. Memory and temporary disk are RAII reservations, refused before anything is allocated or written. Every read, spool write and provider call checks the cancellation token and the deadline.

`SidecarResolver` is the one resolver for files an archive needs beside it: volumes, cabinets, image extents and backing files (`SidecarKind`). It opens a file only when it is a plain file name in a root the `SidecarPolicy` names (`siblings_of` the selected file is the default root; backing files need `backing_files_in_roots`), or when the user chose that exact file for that reference (`approve`). It never searches. A name with a folder or `..`, an absolute, UNC, drive or device path, an alternate data stream, a reserved Windows device name or a character Windows refuses is `SidecarDenied` before anything is opened (`validate_sidecar_name`). Roots are opened once; the file is opened without following a link, and a link is `SidecarDenied` with `selectable`, so the user can choose the file itself. A file whose identity (`FileKey`, device and inode or volume and file ID) is already in the request's chain is a cycle. `expect` requires the identity a reference resolved to before, and a different file is `SourceChanged`. A missing file is `MissingSidecar` with the folders looked in. `max_open_handles` bounds the resolved files held open at once. #84 resolves `name.partN.rar`, `name.rN` and SFX first volumes with it, in volume order, keeping each volume's `FileKey`.

### External provider boundary

An external integration can register a host-side `ArchiveProvider` adapter and return an `ArchiveSession` for each opened source. The adapter can translate the shared operations to a negotiated worker protocol. The protocol would carry stable IDs, capability declarations, bounded metadata and entry streams, limits, cancellation and typed errors. The host would own input authorization, destination placement, secret handling and publication. The in-process Rust interfaces are implementation contracts. [Issue #114](https://github.com/stokaro/arcforge/issues/114) tracks version negotiation, execution isolation and loading. The support records and container entry model below are the registry side of that boundary.

### Format support records

`archive::support` holds one record per format variant or epic #6 matrix row (`RECORDS`), the providers that implement them (`PROVIDERS`) and the matrix rows themselves. A record lists all ten support operations (detect, list, metadata, read stream, raw extract, transformed export, test, create, rewrite, repair), six features (content and header encryption, solid streams, volumes, comments, metadata preservation) and its codecs by direction. A format no provider ships yet has a pending record that names its owning issues and the boundary a future provider must keep. Aliases and extensions belong to a record and are never counted as formats.

The six statuses have fixed meanings, listed in [docs/formats.md](formats.md). A verified operation, feature or codec needs evidence: independent fixtures, named tests, the targets they ran on and the source revision. Partial needs a note naming the subset. Planned needs an issue. Unavailable is never written in a record: it is computed at run time when an offered operation's provider is missing on this machine, such as an optional helper that is not installed, or a bundled provider that is not built for the target. `ArchiveError::ProviderUnavailable` and `OpenFailure::ProviderUnavailable` (exit code 13) keep that case apart from an unsupported format, corrupt input, a rejected password (`WrongPassword`, exit code 14), a password that was needed and not given (`PasswordRequired`, exit code 15, which the RAR provider reports for encrypted headers and entries) and a limit. The RAR provider produces `WrongPassword`, with `PasswordEvidence::CheckValue` when the archive's check value refused the password and `PasswordEvidence::Checksum` when only the decrypted data's checksum failed, which damage would also cause. No shipped provider produces `ProviderUnavailable` yet; it is the contract for optional helpers (#76).

Every capability maps to one support operation (`SupportOperation::of`). `support::validate` checks the records against each compiled `ProviderDescriptor`: the operations a record offers must be exactly those the descriptor declares, and the same holds for content encryption, volumes, comments, metadata policies, the decoded codecs and the codecs the writer produces (`FormatCapabilities::write_compression`). Solid streams are declared by `FormatCapabilities::solid_streams`. Header encryption has no descriptor flag yet, so no compiled variant may claim it. Offered operations need a record provider; a bundled provider must be compiled and declare the variant. Validation also rejects duplicate identities, features or codecs, aliases or extensions that are another record's identity, missing operations or features, pending records with features or codecs, matrix rows without a record, verified claims without complete evidence and provider versions that differ from the compiled ones. Core tests run it, check that evidence paths, tests and targets exist and that provider dependency versions match `Cargo.lock`, and keep `docs/formats.md` equal to `support::render_markdown()`. The CLI's `formats`, `doctor`'s `format_support` summary, the desktop's Help diagnostics and the inspector's implementation row and disabled-operation reasons (`ArchiveCapabilities::unavailable_reason`) all read these records. A reason names a provider missing on this machine as unavailable, a capability the variant does not declare as not offered, and otherwise the record's unsupported or planned status with its note and issues. The format summaries in `formats` and `doctor` also count this machine's provider availability.

### Container entry model

`ArchiveEntry` keeps the ZIP-shaped fields the ZIP reader and writer use. Its `container` field (`EntryFacts`) carries what the provider actually recorded: size, packed size, check values and codec, each `None` (JSON `null`) when the format or the record does not state it. A provider without sizes or checks therefore never reports zero for them. Everything that shows or sums sizes reads these facts through `recorded_size`, `recorded_packed_size` and `recorded_crc32`: the desktop columns, inspector and totals, `list` text and CSV, entry properties and the preview totals. An unknown value is shown as Unknown, `?` or an empty field. A sum that leaves out unknown values is labeled "At least" and counted in `unknown_sizes`. An entry with no recorded size is never previewed automatically.

`container_listing` builds the provider-neutral listing (`list --container --json`): one node per record with its raw name bytes, display name, name state, provenance and encoding, and a parent. A path's parent is its first directory record; an ancestor without a record becomes an explicit synthetic folder with its own `synthetic` ID, no raw name and no recorded values. A synthetic folder that shares its path with a file record carries a warning. A record whose name is not resolved, or is not a plain relative path (an empty, `.` or `..` component, a leading slash, a backslash or a control character), has no path or parent; a resolved one says why in `warnings`. Duplicate records keep their own IDs.

Record IDs are scoped to a snapshot. `ArchiveSnapshot::entry_ref` binds an ID to the snapshot, its metadata revision and the provider version; `resolve` refuses a reference from any other snapshot with `StaleEntryReference`. Filename reinterpretation and display views keep the snapshot, so references stay valid; reopening, saving or a provider change makes a new snapshot and old references stop resolving instead of naming another record.

The [automation decision](automation.md#decision) describes the proposed operation and job boundary over these services. The headless CLI is the current automation entry point.

On Windows, attaching the integrated caption compensates for the newly extended client so the saved window size still applies when it opens normally or restores from maximized.

## Document generations and background results

The desktop implements this snapshot/generation approach adapted from [hiewbie](hiewbie-reuse.md). `ArchiveSnapshot` owns metadata and a provider session. Its per-open identity and entry IDs remain stable during reinterpretation. For ZIP, the reproducible metadata revision includes the central directory/footer and every bounded local header, original name and extra field. Reinterpretation, including explicit selection of a local or central filename representation, uses this retained evidence. It never discovers a new output path during streaming. The UI advances a checked generation on open, close, and interpretation changes, and gives each request a separate checked identity. It applies a completion only when the exact generation/request ticket is current, and preview results must also match the selected entry.

One persistent worker performs archive reads, search/cache preparation, filename reinterpretation, bounded previews, extraction, staged editing and Save As. Request and reply channels are bounded; the UI retains at most one latest pending request and cancels superseded work. Prepared names, folder paths, and preview rows have explicit limits and are rendered through virtualized lists. PNG/JPEG pixel decoding runs on that worker after core payload verification, with input/dimension/output limits; the UI only uploads the prepared image texture. Opening and reopening an archive report their progress through the same latest-progress slot as extraction, tagged with the request's ticket: the core's `OpenProgressSink` passes a phase change on at once and other reports at most every 100 ms, and RAR header reads report from inside the reader rars keeps, which lets go of the sink once the headers are read. Read-only cancellation invalidates its ticket without blocking the UI. Extraction keeps an exclusive ticket until its terminal report arrives: Open, Close, reinterpretation, and superseding reads cannot discard a job that has published files. Cancel requests cooperative termination and keeps progress/report state attached; a completed extraction is not changed to cancellation by a late request. The source and resource limits are documented in [the ZIP contract](zip-browser.md).

Maintain a distinct document identity and a monotonically increasing generation. Advance the generation when staged contents change, including undo/redo, when the backing source changes or is replaced, and when provider selection or settings change the interpretation of the document. Never reuse a generation for the same document identity; handle counter exhaustion explicitly. Keep one document-wide generation until measurements justify finer invalidation.

Start each indexing, search, preview, metadata, or validation job against a defined snapshot. Capture the document identity, generation, backing-source identity, provider/configuration revision, and job/request identity. A snapshot may own immutable metadata and a bounded source reader; it does not imply copying the entire archive into memory. Describe the source's consistency guarantees, including how external writes, truncation, or replacement are detected. A pathname or timestamp alone is not proof that the bytes are unchanged.

Apply results only while the captured document generation and relevant request remain current. Perform that comparison at the state-update boundary, together with checking cancellation, so a result cannot pass an earlier check and then overwrite a later edit. Request identity also matters when a user changes a search query or selected preview without changing document contents. Ignore stale progress and completion events, release resources owned by that job, and leave current UI/document state untouched. Cancellation is cooperative; its arrival does not prove a worker has stopped or undo a completed filesystem write. The inspector's SHA-256 action uses the integrity worker with a single saved entry ID. Its result is shown or copied only for that selected entry and document generation while the source remains current.

A nested layer (#53) is a snapshot of its own, with its own identity and entry IDs, opened from a parent snapshot and bound to it through its `SourceLocation`. Its private copy checks the source it was copied from, so once the selected file is replaced or changed, every operation on a nested snapshot (`check_backing`, entry checks, streams, previews, extraction, reinterpretation) fails with `SourceChanged`, and so does opening another child from the parent. Revalidating a nested snapshot by reopening its path is refused; the enclosing document reopens it. The budget belongs to whoever owns the chain: a desktop document or one CLI invocation. Neither a child nor a provider retry can reset it.

Key derived caches by the snapshot identity plus the operation's inputs, such as entry identity, search query, decoding choice, or preview limits. Stable entry identifiers alone are insufficient across generations. Do not retain references into provider-owned buffers after their snapshot/source is invalidated. Either own the needed metadata or keep an explicitly owned snapshot alive.

Save and extraction have additional effects: bind each operation to its source snapshot, check source conflicts before a promised commit, and track the operation's staged and published outputs. If the document changes while saving, follow an explicit conflict/reconciliation policy instead of marking the new document generation as saved. Discarding a stale result must not silently delete already published extraction output; report partial results and preserve the existing source-preservation guarantees.

Document transitions (Open, Close Archive, Close Window or Quit, Revert to Saved) go through one pending-transition state in the workspace. A clean document runs the transition at once. With staged edits the transition waits in an `Ask` stage until the shell presents the native alert, then in `Asking` until the alert's future resolves. Save moves it to `Saving`; only a successful `Saved` reply moves it to `Continue`, and the next frame runs the transition once. A save that fails, is cancelled or never starts, or a cancelled Save panel, ends the transition and keeps the document. While a transition is pending, further transition requests and close events are held without a second prompt. Revert submits an ordinary open job but keeps the current document, its staged edits and its undo history; only the reply carrying the recorded Revert ticket replaces them, and any other reply, a cancel or a worker failure clears that ticket.

An archive password (#49) is session state, not document state. `ArchivePassword` keeps the UTF-8 bytes in one shared, zeroed-on-drop buffer; it has no `Display`, its `Debug` prints `<redacted>`, it does not implement `Clone` or `Serialize`, and the core shares it only inside the crate. The provider session keeps it behind a mutex for the life of the document, and `ArchiveSnapshot::password_status` reports `Missing`, `Checked` or `Unchecked` without exposing it. The desktop moves the prompt's text into an `ArchivePassword` on the UI thread and sends it to the worker in a `Task::Open` or `Task::Unlock` request; the key derivation that checks it runs there, never on the UI thread. An unlock is submitted only when no other job is current, so it cannot cancel one, and its reply is applied only for its own ticket. A read that finds the password wrong makes the workspace call `forget_password`, except for a password that opened encrypted headers. Revert takes the session's password through `password_for_reopen`, which shares the same buffer. Errors and reports carry the entry and the `PasswordEvidence`, never the password; a core test scans serialized reports, errors and debug output for a sentinel password.

Current headless tests cover stale read/preview completions, newer requests, cancellation, close, interpretation/search state, exclusive extraction, and retained terminal reports. Extend this coverage to edit/undo and provider replacement when those operations are implemented. Assert that current state and unrelated files remain intact, including when completion and invalidation race.

A staged edit uses original entry IDs and rebuilds the active view off-thread. A rename projects the effective name onto the view while retaining the source snapshot for verification and streaming. Undo and Redo move bounded rename, deletion, conversion or archive-comment batches between history stacks. Folder renames remap the selected folder, expanded paths and navigation history. Extraction expands the selection against the edited view and passes exact IDs to the core. Save and Save As reserve the exclusive worker ticket through publication and report their terminal result before the workspace adopts the clean saved snapshot. The writer shares the destination capability checks and CRC stream verifier with extraction. Its publication boundary and format limits are described in [the ZIP contract](zip-browser.md#staged-editing-and-save-as).

### Save transaction

`save_archive` takes a `SaveTarget`: a new file, the opened source, or an existing file that the user confirmed. Every target uses the same staged, verified archive. A new file is published with an exclusive hard link. A replacement is published with one rename over the target, after checks for file type, link count, writability, ownership and an unchanged identity and stamp. The provider declares replacement as the separate `replace_archive` capability, so a provider that can only write copies keeps Save As and answers Save with the Save panel.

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
  F -- new file --> G[Exclusive hard link]
  F -- replace --> H[Atomic rename over target]
  H -- fails --> I[Keep verified output; report its path]
  G --> J[Flush parent directory; warn on failure]
  H --> J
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

Desktop opening takes an exact visible entry ID, plans it through the core extraction checks and streams it into a copy folder of the window's session (`arcforge_core::archive::temporary`). The same exclusive worker ticket spans extraction and OS dispatch, keeping the copy alive through the terminal result. Before dispatch, errors and cancellation drop the temporary copy, which removes it. After a successful dispatch, the workspace owns the copy: an ordinary copy until ArcForge quits, a decrypted copy until its document closes, another document opens, or its password is forgotten. Releasing, keeping and recovering copies run on a background thread; the workspace presents the native alerts and panels one at a time and only while it is otherwise idle. Quitting waits for that work and for the answers before it closes the window. macOS uses `/usr/bin/open`, Windows uses `ShellExecuteExW` through the `open` dependency, and Linux uses `gio open`. The launcher receives the absolute file path as a native argument.

Linux Open With → Other Application prepares its window identifier on the
UI event loop. The worker keeps the export and private file alive until
the OpenURI portal reports the result. It subscribes before sending
OpenFile and accepts the response only from the same portal owner and
request path. Stop closes an outstanding portal request. If the desktop
already opened the file or the result is uncertain, ArcForge keeps the
copy so the external app can still use it. Windows recognizes
cancellation of its system chooser and releases the temporary copy.

Filename review is a prepare/apply transaction on this same worker. The preview retains a private verified proposed source and a binding of the current source identity, reading policy and staged edit maps. Its public rows are descriptive. Apply validates the binding and source metadata again, then rebuilds the view and restores selection by entry ID under the current generation/request ticket. Changing a preview or cancelling it never changes active policy. Reset may restore unresolved browsing, while pathname operations still pass explicit resolution and extraction preflight. The prepared snapshots/evidence/rows and full retained-path collision index have separate checked count/byte/read/time budgets.

Remember/Forget use explicit, bounded profile-store requests on the worker, with the exclusive operation ticket retained through atomic publication. A completed preference commit remains completed after a late cancel. Profiles contain provider/format, the full metadata revision, entry count and explicit choices, not source paths or payloads. Startup lookup diagnoses invalid stores without preventing browsing; the CLI reads a profile only when explicitly named. See [profile identity and retention](filename-profiles.md).

UTF-8 conversion is a distinct edit-map intent bound to the original snapshot/revision/entry ID. Its full intended name and comment survive later reading-policy changes; a later rename takes precedence over its name. Conversion confirmation adds one bounded Undo/Redo batch even when the visible name is unchanged. The provider validates EFS/comment/Unicode-extra consistency, and the ordinary Save As writer consumes those intents. This adds no second writer or publication boundary. Representation primitives support preserving metadata for future payload edits without advertising those future operations.

The disk-input review keeps the destination chosen when the native picker
opens. The worker builds the plan against the current original snapshot and
its edit history. The workspace shows the result only for its current ticket
and accepts confirmation only in the same document generation. Applying the
plan creates one edit batch with the staged file changes and any
synchronized deletions. Providers continue to receive real archive entry
IDs and do not see provisional list rows.

## Temporary work and crash recovery

`arcforge_core::archive::temporary` owns every file ArcForge writes for another program, independent of the UI. A process has one `Session` folder in the user's recovery root; `process_session()` shares it between the desktop's copies and core components such as spools, which create a `PrivateFolder` in it. The session holds an exclusive file lock for its lifetime and writes its marker after taking it, so a marker without a held lock belongs to a process that ended. A copy's record is written after its payload; a copy folder without a record is partial output. Records hold the archive path, entry ID, generation and revision, never a password, and never an entry name for a sensitive copy. `TemporaryCopy::release` removes an unchanged copy and hands back a changed one or the only copy of a missing archive; dropping a copy without a decision removes it only when it is unchanged and its archive exists, and otherwise marks it retained, so a crash or a forgotten decision never deletes work. The startup scan is bounded, takes the lock of each abandoned session it examines and holds it until the user decides, and deletes through handles opened inside the root without following links. Save stages live beside the target, outside the root, so the scan cannot reach an uncommitted save.

## Large files and checked offsets

The following boundaries apply to the current ZIP reader and future providers:

- Represent archive sizes and offsets with checked `u64`-based types. Distinguish physical archive offsets, uncompressed entry offsets, and in-memory slice offsets at interfaces where mixing them is possible. Do not make the host pointer width the file-size limit.
- Use checked arithmetic for range ends, entry counts, accumulated sizes, and compression limits. Validate a range against the relevant source or entry length before reading. Reject overflow, truncation, and inconsistent metadata with a useful error; do not wrap or silently clamp them into apparently valid positions.
- Convert a length or offset to `usize` only after selecting a bounded buffer/slice and checking conversion. An archive-supplied length is not permission to allocate that amount of memory. Bound individual buffers, total memory, output expansion, metadata counts, and work independently.
- Stream or page data as the provider allows. Report seek/preview capabilities truthfully: compressed or solid archives may require sequential decoding or a bounded temporary spool. Do not assume constant-time random access or import a hex editor's piece-table model into compressed archive storage.
- Keep metadata and read handles associated with the source snapshot above. Handle an external truncate/replace as a source consistency event rather than continuing with offsets derived from different bytes.
- A source window (`SourceWindow`, `SourceSlice`) is validated before any read: its end is a checked sum, a narrower window must lie inside its parent, and a read is clamped to the window. A windowed ZIP keeps logical offsets from the window's start and turns them into file offsets with a checked addition. A spool is bounded by its own limit and by the traversal's temporary disk, and a declared size over either is refused before the file is created.

Provider acceptance tests must include files/ranges beyond 4 GiB, boundary arithmetic near `u64::MAX`, malformed declared lengths, truncated sources, and cancellation/resource-limit exits. Use sparse files or synthetic bounded readers where appropriate; test streaming memory behavior without requiring enormous committed fixtures. ZIP64 metadata support does not imply an unbounded preview: the preview reads complete Stored or Deflate entries and verifies CRC32. The desktop caps the uncompressed entry at 25 MiB and compressed input at 26 MiB. It shares the verified bytes across preview modes and formats visible Hex rows on demand. Text highlighting and image/PDF rendering have separate presentation limits. Extraction and Test are started by the user and can be stopped, so by default they have no output or time budget, and extraction no read budget (Test reads at most four times the archive plus 8 GiB); extraction stops while 256 MiB, or a twentieth of a smaller volume, are still free on the destination, and refuses up front when recorded sizes would not fit ([extraction limits](zip-browser.md#default-extraction-limits)). Explicit limits still apply where a caller sets them. A time limit of `Duration::MAX` means none, and code turns a limit into a deadline only with an overflow check (`StreamLimits::deadline`). The [stream decoders](streams.md#budgets) enforce the same budgets while decoding, cap a decoder's window or dictionary at 256 MiB, and refuse a recorded size over the limit before writing. When adding files from disk, the plan and save enforce the configured entry and byte limits. The writer reads each file with a length bound one byte past its planned size and checks cancellation and the deadline between reads. New local headers reserve ZIP64 sizes only when the staged file's uncompressed size requires them. The rewrite retains verified local headers and descriptors, recalculates central ZIP64 sizes and offsets as needed, and verifies the entire staged archive under the remaining read and time budgets before publishing. The creation and rewrite writers publish through the same staging transaction. Opening an archive the user chose uses `ArchiveLimits::user_started()`: no entry, metadata, read or time limit, with progress and Cancel, while an automatic preview keeps the short `ArchiveLimits::default()` budget ([bounded format support](zip-browser.md#bounded-format-support)); `ArchiveLimits::deadline` turns its time limit into a deadline with the same overflow check. Before an automatic preview, a session says whether the preview's own checks fit a budget (`ArchiveSession::preview_within`): a ZIP preview rechecks every central and local record, and a file in a solid RAR decodes the files before it, so the largest of those must fit the preview output limit. A session also reports how many bytes its open read (`bytes_read_opening`), so a caller can charge the open and the operation that follows to one read budget. A snapshot opened through detection reports the whole open, including detection and private copies, and one inside another archive adds the opens of every archive around it; the traversal charges each provider attempt what that count says. Local headers must not share or overlap: the ZIP provider refuses a header that runs into the next one before it copies its name or extra field. While a ZIP opens, a directory and footer copy larger than 64 MiB goes to a file in a private folder of the process's temporary session (`Session::private_folder`) instead of memory. The copy keeps the extraction free-space reserve, no other handle can open it (it has no name on Unix; on Windows it is open without sharing and deleted on close), and it is removed with its folder when the open has read the directory, fails or is canceled. A program that no provider claims by its first bytes is searched for a self-extracting RAR in its first 8 MiB: the search reads in 1 MiB pieces under the open's read budget, if any, and cancellation, and parses at most 32 candidate starts under rars's limits; the archive is then read through a view that starts at its offset, so rars's offsets stay relative to the archive. Detection runs that search once to list the archive, and the open runs it again; both reads are charged to the traversal. The ZIP check after a program reads the last 64 KiB and at most 16 end-record candidates, each checked with three small reads. Broader providers remain future work.

## Extraction placement and partial outcomes

The core validates the entire selected set before creating output. Portable path checks and Unicode case/canonical-normalization collision keys use the resolved names from the snapshot, including explicit representation choices and staged renames. Before returning a public extraction plan or creating the destination directory, it verifies source identity, rehashes the original central and local metadata extents, and validates each selected entry's local structure and descriptor. Changed local names or Unicode fields invalidate the source even if its central directory, length and timestamp are unchanged. These reads share operation byte/time/cancellation budgets. The selected parent is opened as an explicit ambient capability; all new-root and child operations use capability-relative `cap-std`/`cap-fs-ext` handles, no-follow directory opens, and exclusive file creation. Source/session identity is checked before writes, per entry, and at finalization.

A preflight failure returns an error without creating a destination. Once the new directory exists, or once writing into an existing folder begins, the operation returns a report for completion, failure, or cancellation, including completed entry IDs, written bytes, replaced, kept-both and skipped outputs, and any current incomplete file. It retains output and never recursively deletes paths after a failure. Existing files are never truncated or written through: a replacement is a complete temporary copy renamed over the old name, links are replaced rather than followed, and folders are never replaced. An entry's `link` says what a link refers to: a symbolic link's target, or the earlier entry a hard link or file copy names. The generic extraction creates links after the files, or before the metadata of the folder holding them, never writes an entry below a link, and refuses targets that leave the destination ([link rules](zip-browser.md#links)). Every existing path is decided again as it is written. Parent/root identity checks detect observed replacement; handles and no-follow opens do not establish exclusive ownership against a process with the same filesystem permissions.

Extraction commits each output as it completes. Requested metadata restoration uses the held handles of verified files and the directories this operation created. On Unix a stage is prepared under a protected parent before it can enter a shared destination. The read-only review and execution both validate the source's bounded download mark. Keep Both renames only on request. See [extraction contracts](zip-browser.md#extraction) for limits and failure outcomes.

## UI and platform decisions

The desktop uses egui/eframe as the initial Rust UI implementation and follows the [BetterZip 6 design contract](reference/betterzip-6.md), with OpenZip as the approved fallback for unresolved details. It accepts one startup path, a path entered in the Open window, or a native file drop. A native file picker, drag-out, menus, accessibility, input methods, multiple windows, and HiDPI behavior still require implementation or verification on the supported desktops, including native Wayland and X11. Headless rendering tests do not complete toolkit feasibility work.

OS integrations and any narrowly required native glue must be isolated. The primary targets are Windows, macOS, and Linux on x86-64 and ARM64. FreeBSD core/CLI portability is secondary; browser/WASM support is future work.

The current Windows desktop executable uses the console subsystem, so launching it may also open a console window. A production GUI-subsystem entry point and its diagnostics behavior remain platform integration work; the standalone CLI must retain normal console output and exit codes.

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
