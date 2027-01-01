# Decision: Shortcuts actions in an App Intents extension

Status: implemented for #73, 18 December 2026.

## Problem

Shortcuts on the Mac should offer ArcForge's archive work as actions: make an
archive from files, extract an archive into a folder, test an archive. A
shortcut passes files and folders in and gets files, folders or a result
out, so a run can go on from one action to the next. The work must be the
same as in the desktop and the CLI, must end in a result the shortcut can
check, must stop when the user stops the shortcut, and must never ask a
question in a window nobody sees.

## Options

- **Intents in the application's own process.** App Intents can live in the
  app. Shortcuts then starts ArcForge to run an action. On macOS 26.6 the
  system's `linkd` refused the actions of an ad hoc signed app ("Failed to
  generate bundleIdentity", `requiresValidatedBundle`): they need a team
  signature, which the free edition never has. A run would also start the
  whole desktop app with its window, and the app's main executable is Rust
  with an AppKit shell; App Intents need Swift in it.
- **An extension that runs the bundled CLI.** The CLI already creates,
  extracts and tests. But a child of a sandboxed extension inherits the
  sandbox, so the CLI gains nothing over the library; the extension would
  have to read the CLI's JSON back, forward a stop as a signal, and tell a
  started process from a finished job. Two processes would hold the same
  sandbox access to the user's files.
- **An App Intents extension linked with the core.** An extension
  (`com.apple.appintents-extension`, macOS 13 and later) is a small sandboxed
  process that Shortcuts starts on demand, without the app. Its Swift part
  declares the actions; a static library built from
  `crates/shortcuts-macos` does the work with `arcforge-core`. It works
  with an ad hoc signature.

## Decision

An App Intents extension, `ArcForge.app/Contents/Extensions/ArcForgeShortcuts.appex`
([crate README](../../crates/shortcuts-macos/README.md)). The Swift code only
turns parameters into a request and the outcome into a result; resolving
presets, refusing what the edition or the request cannot do, and the archive
work are in Rust, with unit tests.

### Actions

| Action | Takes | Returns |
| --- | --- | --- |
| Create Archive | Files and folders; the folder for the archive; Format and Level, or a Preset; Archive Name; Keep Both | The archive, or its volumes |
| Extract Archive | An archive; the folder to extract into; Folder Name; Preset; Keep Both; Keep Partial Result | The new folder |
| Test Archive | An archive; Stop If Damaged | An Archive Test Result: Status (Intact, Damaged, Not Checked, Incomplete), Message, Damaged Items, Checked Items, Damaged Item Count |

The results are `IntentFile` values, which the next action takes as files.
On macOS 26.6 a result entity with file properties failed when a later action
read them: Shortcuts' runner crashed (`WFPropertyVariableAggrandizement`) or
could not convert the value. Text and number properties work, so the test
result is an entity and the archive and folder are files.

The choices are strings and switches, not `AppEnum` types. With an `AppEnum`
Format and If It Exists, the Shortcuts editor on macOS 26.6 listed the cases
and saved the choice, but a run passed the extension no value: the log of
the extension showed both as empty, every archive became a ZIP, and Keep
Both never applied. Format is therefore a string whose menu
(`DynamicOptionsProvider`) the library fills with the formats the edition
writes, under the names of ArcForge's menus ("ZIP", "TAR, gzip"); the value
is the word that presets and `--format` use (`zip`, `tar.gz`), and the
library checks it like any other request. Keep Both is a switch. The test
result's Status is text for the same reason.

Format has an empty static default. Without it, Shortcuts on macOS 26.6 never
ran the first Create Archive of a shortcut whose Format was left empty, from
the `shortcuts` command or the Shortcuts app: it logged that the action
started, asked for no access, started no extension, and after 10 seconds
logged "Action timed out, and did not report whether or not it wants
progress"; the run then waited until it was stopped. Runs in fresh macOS 26.6
VMs on 2026-12-19, one change at a time, located the cause in a parameter
with an options provider that has neither a value nor a static default.
Leaving Format out of the action's summary, a fixed list of options, a
provider whose `defaultResult()` gives nil or "zip", or a non-optional Format
without a default still waited, and the provider was never called; a static
default ("zip" or empty) or no options provider ran. macOS 15.7 ran the action
without the default. Swift declares a default beside an options provider only
from macOS 26 on, so `cargo xtask package` compiles the Swift files a second
time, for macOS 26 and only for the metadata, and the extension still runs on
macOS 15. The default is empty, not "zip", so that a preset's format still
applies: the library reads an empty Format, Archive Name, Folder Name or
Preset as one left empty.

### Results and failures

A completed action returns its result. Every other outcome stops the
shortcut with a readable message, as Shortcuts shows any thrown error: the
cause, what was kept, and what to change. The library gives each one a
stable code (`destination_exists`, `password_unavailable`, `edition`,
`preset`, `invalid_archive`, `canceled` and the SDK's other error codes); the
extension's log records the code, never a name or path.

- **Nothing is overwritten.** Keep Both is off by default: the action fails
  before writing and names the existing item. Keep Both adds a number
  ("Photos 2.zip", "Photos-extracted 2"), as Finder does. There is no
  Replace.
- **Extraction is all or nothing by default.** The archive is extracted into
  a hidden folder (`.arcforge-shortcuts-…`) in the destination and moved to
  its name only when it is complete; the move refuses to replace anything.
  A canceled or failed extraction removes the hidden folder. With Keep
  Partial Result, a failed extraction keeps the complete files under the
  final name, removes the file it was writing when it failed, and the
  shortcut still stops with a message that names up to 50 missing items and
  their count.
- **Creation publishes complete archives only.** The core writes beside the
  destination and renames at the end; a stop or a failure removes the
  temporary file.
- **Unsupported choices fail before anything is written:** a format or level
  the core does not know, a name with a path in it, a preset that is not a
  creation or extraction preset, a preset or format the edition does not
  have, a preset with a password, a filter, a post-action, or one archive per
  item.

### Long jobs and stopping

Shortcuts waits for the action. A job runs on its own thread; the extension
reports progress, which Shortcuts shows on the action. Two measured limits
shaped the rest:

- **Without an activity, macOS ends the extension after about 65 seconds**
  (LNConnectionErrorDomain 1003 on macOS 26.6 and 15.7), even while the
  shortcut waits. The action holds a user-initiated activity
  (`ProcessInfo.beginActivity`) for the job; 100-second jobs then finished on
  both systems.
- **Some systems do not forward a stop directly.** Neither Swift task
  cancellation, nor the progress's cancellation handler, nor macOS 26.4's
  `CancellableIntent` was called on macOS 26.6. What does change is the
  extension's scheduling: RunningBoard lowers its threads' base priority from
  the user-initiated band (31 to 37) to 4 within about 0.3 seconds of the
  stop, on macOS 15.7 and 26.6, and it never fell during 105-second runs.
  The extension samples that priority four times a second; once it has been
  at most 4 for a second, after it was seen at 20 or more, the job's
  cancellation token is set and the job stops at the core's next check. A
  canceled job leaves no archive and no folder. The extension also
  records a direct cancellation request when the system delivers one.
  The VM check requires a request from either route and a canceled
  result for the same operation.

One extension process serves concurrent shortcuts, so a stop that lowers the
process lowers every job in it. Two shortcuts running ArcForge actions at once,
one of them stopped, therefore stop both. This is recorded as a limit.

### Files and sandbox

The extension is sandboxed. Shortcuts gives it read and write access to each
file or folder passed in a parameter, for the run, and to nothing else: not
the parent folder, not the siblings (error 513 on both systems). Therefore:

- The library works as in the sandboxed editions
  (`arcforge_core::archive::assume_files_only`): it opens an input file or
  folder by its own path and never the folder above it, which the core
  otherwise does to read an input without following links.
- The archive and the extracted folder go to a **Folder** parameter, never
  beside the input.
- The other volumes of a multi-volume archive are not reachable through the
  first one, so such an archive cannot be extracted or tested by an action.
- A temporary exception lets it read
  `~/Library/Application Support/ArcForge`, for the presets of the settings
  file. It writes nothing there.
- The file URLs live as long as the action. The extension takes the sandbox
  access when the job starts and gives it back at the end.
- macOS marks each file the extension writes with `com.apple.quarantine`,
  as for any sandboxed program. Documents open as usual; a program from an
  extracted archive gets the first-start check of a downloaded one.

### Passwords

No action has a password parameter, and a request with a password field is
rejected. The extension does not read the keychain either. A sandboxed,
ad hoc signed extension gets `errSecAuthFailed` for ArcForge's saved
passwords, even for an item made with access for every application; asking
would mean a keychain dialog, which the extension must not show. An
encrypted archive, or a preset that sets a password, therefore fails with
`password_unavailable` and a message that the actions cannot ask for a
password or read saved ones yet; the desktop opens the archive. A team-signed edition with a shared
keychain access group can lift this; see Follow-up.

### Editions and systems

- The **free and paid direct downloads** have the actions, with the
  [level](levels.md) of the desktop. The free level creates ZIP and TAR, TAR.GZ
  and TAR.XZ, lists no other format, and has no presets. An archive or a choice
  above the level is refused with `edition` before anything is written.
- The **App Store editions** leave them out until their signing is checked
  with the extension, as for the Share extension (#640). Their entitlements
  would also have to drop the temporary exception. **Unpacker** creates
  nothing and has no actions.
- The extension needs **macOS 15** (`LSMinimumSystemVersion` 15.0, its own):
  the file parameters use `supportedContentTypes`, and 15 and 26 are the
  systems it was tested on. The app keeps its own minimum, macOS 11; on 11
  to 14 the extension is not loaded and the app is unchanged.
- **Windows and Linux** have no Shortcuts. Their scripts use the CLI.

### Build

`cargo xtask package` compiles the three Swift files with the selected Xcode
(`DEVELOPER_DIR`; CI uses Xcode 26.3), links them with the static library,
and runs Apple's `appintentsmetadataprocessor` to write
`Contents/Resources/Metadata.appintents`, which Shortcuts reads to list the
actions. The processor reads the constant values of a second compilation of
the same files for macOS 26 with `ARCFORGE_SHORTCUTS_METADATA`, which only
adds Format's empty default ([Actions](#actions)); its objects are not
linked. The compiler and the processor run with deterministic Swift hashing,
so the metadata is the same on every build and on both architectures, as the
universal merge requires. No Xcode project and no new dependency are added.
Signing seals the extension after the Share extension and before the app, with
hardened runtime and its committed entitlements; `verify-package` checks the
Info.plist, the executable's architecture and macOS 15 deployment target,
the variant marker, the three actions in the metadata and Format's empty
default.

## Evidence

On macOS 26.6.2 (25G83) and 15.7.7 (24G720), arm64 Tart VMs, with probe
extensions built the same way: registration after one launch, the action
list under Apps, file access per parameter, the 65-second end without an
activity, the priority drop after a stop, the result shapes and the keychain
refusal above.

The free package of `29324f05c` (Xcode 27.2), installed on both systems, ran
every case of the [screenshots](../../screenshots/shortcuts/README.md) from the
editor and from the `shortcuts` command: make and check in ZIP and `.tar.gz`,
extraction, Keep Both, an existing name, a damaged archive with and without
Keep Partial Result, an encrypted archive, choices the free edition does not
have, a name with a path, a stop during creation and during extraction (no
output and no hidden folder left), a 195-second job, removal and reinstall.
Its archives were byte-identical to those of the same package's CLI, and the
extracted files matched the CLI's and the sources.

The build was checked with Xcode 27.2 only. CI builds with Xcode 26.3, which
was not available on the build or VM hosts; the CI package job is the check
of its compiler and metadata processor.

## Follow-up

- Passwords from the keychain, once a team-signed edition can share a
  keychain access group with the extension.
- The App Store editions, after #640.
- A stop that reaches the job directly, if a later macOS calls
  `CancellableIntent` or the task's cancellation for an extension.
