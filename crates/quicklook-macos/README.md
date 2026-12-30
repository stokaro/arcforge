# Quick Look preview extension

License: [PolyForm Strict 1.0.0](LICENSE), unlike the rest of ArcForge
([licensing](../../docs/decisions/licensing.md)).

`arcforge-quicklook-macos` builds `arcforge-quicklook`, the executable of
`ArcForge.app/Contents/PlugIns/ArcForgeQuickLook.appex`. Finder Quick Look
runs it to show an archive's folder outline (#96), for every format the core
opens by path. The decisions it
follows are in [native preview hosts](../../docs/decisions/native-preview-hosts.md);
the model rules are in the [shared preview model](../../docs/native-preview-model.md).

## Extension contract

| Item | Value |
| --- | --- |
| Extension point | `com.apple.quicklook.preview`, view-controller based (`QLIsDataBasedPreview` false) |
| Principal class | `ArcForgeQuickLookPreviewController`, an `NSViewController` defined in Rust that adopts `QLPreviewingController` |
| Entry point | `main` registers the class, then calls Foundation's `NSExtensionMain` |
| Bundle ID | `com.stokaro.arcforge.quicklook` (the app is `com.stokaro.arcforge`) |
| Content types | 35 types of ZIP, 7z, RAR, TAR and its compressed forms, gzip, bzip2, XZ, LZMA, Zstandard, LZ4, Brotli, lzip, compress and zlib streams, CPIO, XAR, CAB, WIM, LHA, ARJ, StuffIt, BinHex, CHM, and macOS, RPM, Debian and Android packages; see below |
| Searchable items | Not supported (`QLSupportsSearchableItems` false) |
| Minimum system | macOS 11, the app's published minimum and every executable's deployment target ([#58](../../docs/decisions/macos-dmg.md#minimum-macos)) |
| Entitlements | [App Sandbox and read-only access to files the user selects](ArcForgeQuickLook.entitlements), plus one temporary exception, `com.apple.security.temporary-exception.sbpl` with `(allow lsopen)`, for Open in ArcForge ([decision](../../docs/decisions/native-preview-hosts.md#open-in-arcforge)). The App Store variant has [no exception](../../release/app-store/ArcForgeQuickLook.entitlements). The Developer ID extension also reads the Not Archives policy from its [App Group](../../release/developer-id/ArcForgeQuickLook.entitlements). The extension has no network access and writes preferences only in its own container. |
| Signing | Ad hoc in the development bundle; the Developer ID identity, hardened runtime and a timestamp in the signed bundle |
| Frameworks | AppKit, Foundation, QuickLookUI, UniformTypeIdentifiers |

`cargo xtask package` writes the extension's Info.plist and signs the
development bundle ad hoc, inside out: the bundled CLI, the extension with
its entitlements, then the app. An app extension must be sandboxed, and the
entitlement is part of the signature, so an unsigned extension would not
load. `cargo xtask verify-package` checks the Info.plist, the architecture,
`codesign --verify --deep --strict`, the sandbox entitlement, and that the
`lsopen` exception is the only temporary exception, or that there is none in the
[App Store variant](../../docs/decisions/build-variants.md).
`scripts/macos_sign.py sign` applies the Developer ID template to the
extension before signing the app with its matching App Group entitlement.
Notarization covers both signatures. See [release](../../docs/release.md#quick-look-extension).

## Content types

`QLSupportedContentTypes` names a type for each readable format that
`afc formats` lists. Fifteen are declared by macOS; their
extensions were checked with `mdls -name kMDItemContentType` on real files
on macOS 27.2:

| Type | Extensions |
| --- | --- |
| `public.zip-archive`, `com.pkware.zip-archive` | `.zip` |
| `org.7-zip.7-zip-archive` | `.7z` |
| `public.tar-archive` | `.tar` |
| `org.gnu.gnu-zip-archive` | `.gz`, and `.tar.gz` by its last suffix |
| `org.gnu.gnu-zip-tar-archive` | `.tgz` |
| `public.bzip2-archive` | `.bz2`, and `.tar.bz2` |
| `public.tar-bzip2-archive` | `.tbz`, `.tbz2` |
| `org.tukaani.xz-archive` | `.xz`, and `.tar.xz` |
| `org.tukaani.tar-xz-archive` | `.txz` |
| `public.z-archive` | `.Z`, and `.tar.Z` |
| `public.cpio-archive` | `.cpio` |
| `com.apple.bom-compressed-cpio` | `.cpgz` |
| `com.apple.xar-archive` | `.xar` |
| `com.apple.installer-package-archive` | `.pkg`, `.mpkg` |

macOS gives `.rar`, `.zst`, `.tzst`, `.lz4`, `.tlz4`, `.br`, `.lz`, `.lzma` and `.zz` a
dynamic type (`dyn.…`), which an extension cannot name. ArcForge.app
imports them in `UTImportedTypeDeclarations`, without claiming them as
documents: `com.rarlab.rar-archive`, `com.facebook.zst-archive`,
`com.facebook.tar-zst-archive`, `public.lz4-archive`,
`public.lz4-tar-archive` and `com.google.br-archive`, as other archive
apps import them, and `org.nongnu.lzip-archive`, `org.tukaani.lzma-archive`
and `net.zlib.zlib-archive`. `.rpm` and `.deb` are imported the same way, as
`com.redhat.rpm-archive` and `org.debian.deb-archive`. Android packages have
two such types: `com.android.package-archive` for `.apk`, as other archive apps
import it, and `com.android.package-set-archive` for `.xapk`, `.apks` and
`.apkm`. They are ZIP files, and the preview shows them as such. An imported
declaration yields to an exported one from another app.

Packages are declared at the `Alternate` rank like every other type.
Installer remains the default for `.pkg`. macOS versions that reserve
`.pkg` for Installer may omit ArcForge from Open With. ArcForge can open flat
installer packages from its file picker. Archive Utility remains the
default for `.cpio` and `.cpgz` when it already holds those defaults. A static
library (`.a`) has no type in macOS and gets none from ArcForge; it opens from
the open panel by content.

Not declared: `.zip.001` and `.7z.001` parts, because a preview opens a
path without joining a byte split's parts; `.r00` and `.z01` continuation
parts, which are not the first part of a set; `.taz` and `.tlz`; and files
that are ZIP inside but have their own type (`.jar`, `.ipa`, `.docx`),
which keep their own preview.

A RAR volume set is previewed from its first part. Quick Look grants the
extension read access to the previewed file only, so the core cannot open
the other parts and the view shows Can’t Read Archive with the core's
reason; outside the sandbox the same file lists the whole set.

Declaring a type does not make macOS choose ArcForge over another installed
preview of it; see Activation.

## Behavior

`preparePreviewOfFileAtURL:completionHandler:` starts a request using the
core's `PreviewRequests`. Its worker checks the requested file against Not
Archives before reading any archive bytes. For a listed extension, it replies
with Cocoa's feature-unsupported error so Finder can present its own preview.
For other files it returns success immediately after that decision. The view
then shows “Loading Archive Contents…” while the worker opens the archive.
Damaged or unreadable archives, encrypted lists, and read limits still show
their typed explanations in the ArcForge view.

The worker uses `arcforge_core::archive::load_preview` under the short
background budget. The core drops the open file before returning, as Quick
Look asks. The result goes to the main queue and is applied only if
`PreviewTicket::accept` still finds the request current.
Dropping the controller drops the only strong reference to its
`PreviewRequests`, which cancels the token; a late result is then dropped.

The view is native AppKit:

- an `NSOutlineView` in an `NSScrollView`, full-width style, alternating
  rows, 13-point system text, 16-point system icons for each item's type
  (`NSWorkspace` icon for the content type of the extension; the folder icon
  for folders);
- columns Name, Date Modified and Size by default, and Packed Size, Ratio
  and Kind from the header's context menu, as in Finder; Name takes up or
  gives back the panel's width, down to its minimum, after which the
  outline scrolls sideways; dragging a divider takes the difference from
  the last column or gives it to it, as in the list view the open and save
  panels share with Finder, so the columns end at the panel's edge; a
  truncated name, date or kind shows in full in an expansion tooltip;
- Date Modified in the longest date style that fits the column, as
  Finder's list view does: long ("December 8, 2026 at 12:14 PM" in US
  English), then medium ("Dec 8, 2026 at 12:14 PM"), then short ("12/8/26,
  12:14 PM"), each in the user's locale through `NSDateFormatter` styles.
  The style is chosen again whenever a column resizes, which a panel resize
  causes too. The column starts wide enough for the medium style in US
  English;
- Size and Packed Size in `NSByteCountFormatter`'s file style, with an
  empty file's size written "Zero bytes", as Finder's list view writes it;
- Kind as Finder writes it: LaunchServices' kind string for the extension
  ("Plain Text Document", "ZIP archive"), "Folder" and "Alias" for folders
  and links, then the content type's description, then "Document";
- a lock after an encrypted entry's name, on the name's baseline;
- disclosure triangles for every folder, Option-click to expand or
  collapse recursively, arrow keys, type-to-select on names, and multiple
  selection;
- a status line with the visible items and their original size from the
  shared model, in the same file style but always as a number, since the
  size sits inside a sentence ("110,000 items, 0 bytes. Incomplete: …"),
  "at least" when some sizes are unknown and "size unknown" when none is
  known (a gzip or Brotli stream records none), hidden and encrypted counts,
  and "Incomplete" with the reason for a partial model; a truncated line
  shows in full in an expansion tooltip;
- Show Hidden Items, which refilters the same model and keeps expansion and
  selection by node ID;
- Open in ArcForge, which asks the containing app to open the previewed
  file (see [Open in ArcForge](#open-in-arcforge)). Under an encrypted
  list, a limit or missing volumes it moves from the status bar to below
  the message, where it is the way on.

A time that the archive records in UTC shows on the user's clock, as Finder
shows a file's. A ZIP entry with only an MS-DOS time shows it as recorded: it is
the clock of whoever made the archive, in a zone the archive does not name. For
that reason the column never says "Today" or "Yesterday", as Finder can for
files on disk: the day could be wrong.
Every message is written in full sentences that end with a period, as
Finder and macOS alerts write theirs. A damaged, unsupported, unreadable or
changed file shows the core's reason under the explanation, as a sentence;
an encrypted list, a limit or missing volumes does not, because the
explanation already says what to do. Quick Look lets the extension read the
previewed file only, so a multi-volume RAR or split ZIP shows Other Volumes
Needed even when the other volumes sit beside it.

There is no toolbar, password prompt, extraction, write or network access.

## Settings

The extension reads three keys from its own defaults domain,
`com.stokaro.arcforge.quicklook`, at start:

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `Columns` | array of strings | `["name", "modified", "size"]` | Shown columns: `name`, `modified`, `size`, `packed`, `ratio`, `kind`. Name is always shown |
| `ShowHiddenItems` | boolean | false | Show Hidden Items starts selected |
| `ExpandFolders` | boolean | false | Every folder starts expanded, for outlines of at most 5,000 rows |

Choosing columns in the header menu writes `Columns`. The sandbox keeps the
domain in the extension's container,
`~/Library/Containers/com.stokaro.arcforge.quicklook/Data/Library/Preferences/`.
Sharing settings with the app needs an App Group, whose identifier starts
with the Developer ID team (`G663WAP3L2`) and which only a team-signed build
can use. When the signed packages of #98 exist, the app and the extension
can read one group suite; until then the app does not write these keys.

The Developer ID app publishes its **Not Archives** list to an App Group
shared with the preview extension. The extension reads the list for each
new request, before opening the selected file. The shared file contains
only the normalized list. Ad-hoc builds use the built-in defaults, and a
portable ArcForge session never publishes its preferences. Finder still
chooses which extension to invoke from the types each extension declared
at installation. If ArcForge receives a listed file, it
declines before decoding. On hosted macOS 15.8.3, a test provider returned
the same Cocoa error for a ZIP. Finder displayed the same generic ZIP card
as it did without that provider. This checks Finder's fallback for that
error.
[System, accepted, and declined previews](https://github.com/stokaro/arcforge/actions/runs/49128690358/artifacts/16681764890).

A Developer ID package built from `055ba6162` also passed the signed App
Group replay on macOS 15.8.3 ARM64. After the desktop excluded ZIP, Finder
showed its system ZIP card and ArcForge still previewed 7z. Restoring ZIP
brought back the ArcForge preview from the same installed extension.
[Signed Finder report and captures](https://github.com/stokaro/arcforge/actions/runs/49208565847/artifacts/16715938396).

## Activation

The extension ships inside the app and has no installer of its own. macOS
registers it when the user opens the app for the first time; copying the
app to `/Applications` alone does not, and until then Quick Look shows the
system's generic preview. macOS then posts "Quick Look Previewer Extension
Added". `pluginkit -a` registers an extension explicitly during
development. `pluginkit -m -v -i com.stokaro.arcforge.quicklook` prints
the registration: version, UUID, time and path.

The user turns it on or off in System Settings → General → Login Items &
Extensions, under Extensions: on macOS 15 with the ⓘ button of Quick Look,
which opens a sheet with a switch per app; on macOS 26 with the ⓘ button of
ArcForge, or in the By Category view as on macOS 15. A switch sets the same
election as `pluginkit -e use` (on, mark `+`) or `pluginkit -e ignore`
(off, mark `-`), and the two routes leave identical states. On macOS 15 the
switch shows off for an extension at the default election, which Quick
Look uses, so turning ArcForge's off from the default takes on, then off;
macOS 26 shows it on. macOS keeps the election by bundle ID: it outlasts an
upgrade, a reinstall, and moving the app to the Trash and emptying it. The
[lifecycle check](#native-evidence) automates both routes and requires
them to agree.

### If another app's preview appears

macOS uses one Quick Look extension per file type. When two enabled
extensions declare a type, Quick Look picks one and keeps it until
something changes its choice. In the lifecycle check, neither the order
of installation, nor the registration time `pluginkit` prints, nor an
explicit `+` election decided it the same way on every run; switching the
other extension off (`-`) always gave the type to ArcForge. So installing
another archive app, such as BetterZip, can take ZIP, RAR, 7z, TAR or a
compressed stream away from ArcForge. Turn the other app's extension off
in System Settings as above.
`pluginkit -m -A -D -v -p com.apple.quicklook.preview` lists every
candidate and its election; [docs/install-macos.md](../../docs/install-macos.md#if-another-apps-preview-appears)
is the user's route. The preview check never changes another app's
setting: when another provider serves a fixture, it fails and names that
provider's bundle ID. Only the lifecycle check switches extensions, its own
test competitor included, and only on a disposable Mac.

## Native evidence

`scripts/check_macos_quicklook.py --app <ArcForge.app> --output <dir>`
installs the app in `~/Applications`, registers it with LaunchServices and
pluginkit, lists the preview providers of each declared type, writes one
small archive of every format with the bundled CLI, records the content
type macOS assigns it, opens it with `qlmanage -p`, captures the panel,
reads the state the extension logged and how many seconds after the
launch it logged it, writes `report.json` and removes what it installed.

The package manifest selects the expected results. Free previews ZIP, TAR,
TAR.GZ and TAR.XZ. A single gzip stream and a compressed TAR exercise
different decisions. For each recognized format above Free, the same
extension process must prepare the request and explicitly decline that
request by level. A settings exclusion, silence, another build or a visible
outline fails the check. The [Free corpus cases](../../tests/fixtures/quicklook-free-declines.txt)
are checked against the core detector on the actual fixture bytes. The
full edition must show every expected state. Finder must also report the
close when automation is requested. The second item after ZIP in the
reselect check is TAR.GZ for Free and 7z for the full edition.

During rapid selection the panel prefetches adjacent files. Multiple
controllers in one extension process can each start at request 1 before
either replies. Count each preparation once and consume it on the matching
response. A single-file check still rejects overlapping identical request
numbers. The final panel must show Trip Photos.zip, a separate Trip Photos
folder, the empty folder and Readme.txt. An outline in the log alone could
be a prefetched file.

The driver sends the Right arrows 80 ms apart. When the observed title
is one or two files short, bring the panel forward and read the same
window again before each extra key. Stop if it already shows the target.
Require the distance to decrease and the panel to have focus before
sending another key. In the [Intel replay](https://github.com/stokaro/arcforge/actions/runs/52831473334/job/163543972300)
the title was Weather.xapk before a correction, but the final frame
showed the first file, Compressed.tar.gz. This result still fails even
when the extension logged an 11-row response.

On a 1× display Vision sometimes reads the folder icon as a leading
digit. If the title is right but the outline check fails, the capture
helper reads the same PNG again with its small-text mode. Keep both
readings in the report. One reading must contain all four labels.

Before the judged previews it previews a copy of one fixture that is not
judged: the first preview after registration starts Quick Look in the
host and the extension for the first time and is the slowest, in Finder
too. It keeps the system log of that preview and of any preview that
does not show. A qlmanage preview that stalls before Quick Look enters
the extension's code, with no extension line at all (not even "building
the view"), no crash report and qlmanage running without a window, is
started once more and both attempts are recorded; a preview that reached
the extension without a matching response fails the check. With `--automation` it
also presses Space on each fixture in Finder and Escape to close the
panel, and requires the expected state and the extension's "preview
closed" line for each; it moves to the next file inside one qlmanage
panel with the right arrow key and reads the panel's title from its
capture with text recognition: the panel draws its title, its
window-server name is empty, and System Events read no title or text
from it on the CI runners. The move
fails when the title named the first file and not the next one after
the key. A qlmanage panel ends when the
script terminates qlmanage, which often removes the extension without the
close step, so there the close is recorded but not required. A capture
needs an unlocked console session; a refused capture is reported as
unavailable, and the logged state is still checked.

With `--open-in-app` as well, which needs `--automation`, the check
clicks Open in ArcForge in Finder's panel twice: on a ZIP while ArcForge
is not running (a cold open), then on a gzip TAR while ArcForge runs with
the ZIP open (a warm open). ArcForge reads a gzip TAR through a private
copy of the decompressed TAR. The panel is the window that appeared
after Space. The button is found by text recognition in a capture of the
panel's bounds (`capture_macos_window.swift --find-text`, which reads
text smaller than Vision's default minimum height) and in the
accessibility tree of the panel's process (`--find-button`). The click
is a posted mouse event (`--click`), sent only on a GitHub-hosted runner,
only when the panel is on screen at the point and only when the
accessibility hit test there finds a button with the title; window order
does not tell, because the Dock keeps a transparent full-screen window
above the panel. ArcForge must
start (cold) or keep its one process (warm), be the active application
in front, and hold the clicked file open, matched by device and inode
with `lsof` as in the
[open-documents check](../../docs/development.md#macos-open-documents-check),
for two seconds; the warm open must also let go of the ZIP. The check
records whether the panel is on screen after the click and after Finder
comes back to the front, presses Escape and requires the panel to close
and the extension to log "preview closed", then asks ArcForge to quit as
the Dock's Quit does. Launch Services starts ArcForge with the system's
environment, so it uses the account's settings folder, which the check
removes if it created it. A failed step keeps a screenshot on CI only,
the button's rectangle, the front application and ArcForge's open files.
The button opens the file itself, so the check also requires that the
installed ArcForge's Info.plist declares no URL type
(`CFBundleURLTypes`): no web page or other process can send ArcForge a
URL that names a file.

CI runs the check with `--automation --open-in-app` on the package of
each macOS native leg, on macOS 15 for Apple silicon and for x86_64 under
Rosetta 2. On main only, it runs once more on macOS 26 with the Apple
silicon package in the Quick Look macOS 26 ARM64 job; pull requests skip
that job because it adds about eight minutes. The output is uploaded as
`quicklook-evidence-<target>` and
`quicklook-evidence-macos-26-aarch64-apple-darwin`.

`python3 -B -m unittest discover -s scripts -p
test_check_macos_quicklook.py` tests its log and provider parsing, the
timings, the retry rule, the move decision, and for Open in ArcForge the
panel and label lookup, the mapping to screen points, the open-file
listing, the step's verdict, and the reading of ArcForge's URL types.

`scripts/check_macos_quicklook_lifecycle.py --dmg <image> --older-app
<ArcForge.app> --output <dir>` follows the extension through a user's
installation from the disk image (#98): clean install, Finder's Replace,
the System Settings switch and `pluginkit -e`, an interrupted copy and a
damaged extension recovered by Replace, an upgrade, and uninstall through
the Trash, with a test-only competing extension for ZIP and 7z
(`scripts/macos_quicklook_competitor.swift`). Which extension served a
preview comes from the Quick Look host's log and the extensions' own
lines, and `lsof` ties the extension process to the installed executable.
It runs only on a disposable Mac; the
[release contract](../../docs/release.md#quick-look-extension-lifecycle)
describes its scenes, requirements and evidence, and
`test_check_macos_quicklook_lifecycle.py` tests its parsing.

`cargo run -p arcforge-quicklook-macos --features render-scenes --example
render_scenes -- <fixtures> <output>` draws the real controller into PNG
files at 2× without a screen. The packaged extension is built without the
`render-scenes` development feature. These are client-area frames: no Quick
Look panel, no window chrome, and an inactive window, so selections are
gray. They show the outline, columns, states and appearance, not that
Quick Look hosts the extension.

The extension logs when Quick Look first asks it for its view, its
version with each request, then the request's resulting state, row
count, time and where the keyboard focus went, and
Open in ArcForge results as the error's domain and code and those of the
errors under it, never file names or error descriptions, with `syslog(3)`:
the unified log shows `NSLog` text from a sandboxed extension as
`<private>`. Read it with
`log show --predicate 'eventMessage CONTAINS "ArcForge Quick Look:"'`.

## Open in ArcForge

The Quick Look sandbox denies Launch Services opens (`lsopen`), so an
extension cannot open a file or an application. The direct edition's
extension carries one temporary exception for this,
`com.apple.security.temporary-exception.sbpl` with `(allow lsopen)`, which
the owner decided on 2026-12-09; the
[decision](../../docs/decisions/native-preview-hosts.md#open-in-arcforge)
records the diagnosis, the risk and the precedent. The App Store variant
has neither the exception nor the button: `macos/no_open_in_app.rs` takes the
place of `macos/open_in_app.rs`, so the code is not in its executable.

The button, on a background queue rather than the main thread, opens the
previewed file with the ArcForge.app around the extension
(`openURLs:withApplicationAtURL:configuration:completionHandler:` with the
file's URL), as Open With in the Finder does. Even with `lsopen`, Launch
Services opens a document from a sandboxed caller only with an application
that claims its type (`-10820` otherwise, with a "cannot open" alert from
CoreServicesUIAgent); since #58 ArcForge claims every type the extension
previews, at rank Alternate. Naming the application keeps the file from
another copy of ArcForge. The application must hold the extension in its
`Contents/PlugIns`, and Launch Services must list it under the bundle
identifier `com.stokaro.arcforge`. The extension asks Launch Services
rather than reading the application's Info.plist: a build that read it
from the extension's sandbox opened nothing on a click in the SIP-on
test VMs, and logged no hand-over. On macOS 11, where Launch Services
names only the copy it prefers, a second copy of ArcForge shows the
button off. A copy of the extension installed anywhere else shows the
button off, with the reason as its tooltip, and opens nothing.
`promptsUserIfNeeded` is off, so Launch Services shows no alert of its
own. A failure shows under the outline, and the log
records the error chain.

ArcForge receives an ordinary open-documents event and handles it as one
from the Finder. The event names the file with a bookmark that carries the
extension's access to it, so ArcForge reads a file in a protected folder
such as Downloads without asking for the folder. ArcForge declares no URL
scheme.

An earlier version opened a request URL,
`com.stokaro.arcforge://quick-look-open?path=<path>`, of a scheme ArcForge
registered, because the direct open had failed with `-10820` before
ArcForge claimed any type. ArcForge checked through the Security framework
that its own extension sent the URL, then opened the path itself. A path
carries no access, so for a file in a protected folder such as Downloads
macOS asked for the whole folder at the first click, and Don't Allow left
the archive unopened. The direct open replaced the scheme, the sender check
and the parser; the
[decision](../../docs/decisions/native-preview-hosts.md#open-in-arcforge)
compares the two.

## Audited unsafe scope

All unsafe code is in the private `macos` module; the rest of the crate
denies it.

- `NSExtensionMain` is declared from Foundation with its C signature and
  called once with a null-terminated `argv` that outlives the call.
- `syslog` is declared from libc with its C signature and always called
  with the constant format `%s` and a NUL-terminated message.
- `LSCopyKindStringForTypeInfo` is declared from CoreServices with its C
  signature, `CFStringRef` written as the toll-free bridged `NSString`. It
  gets a live string or null for the extension and a valid out slot; a
  string it returns on success is owned (Create rule) and taken with
  `Retained::from_raw`. It is deprecated, and the only interface that gives
  Finder's kind string without a file on disk; if it fails, Kind falls
  back to the content type's description.
- `QLPreviewingController` is declared with `extern_protocol!` from the
  public QuickLookUI header, because objc2 0.3.2 has no QuickLookUI crate.
  Linking QuickLookUI makes the protocol available to the runtime.
- The two classes (`ArcForgeQuickLookPreviewController`,
  `ArcForgeQuickLookNode`) are `MainThreadOnly`, have no custom `Drop` and
  override the designated initializers, so their ivars are set before any
  other method runs. Method signatures match the AppKit headers of pinned
  objc2-app-kit 0.3.2.
- Outline items are `ArcForgeQuickLookNode` objects that the controller
  keeps for the model's lifetime. `NSOutlineView` retains the items it shows
  (`stronglyReferencesItems` is YES since macOS 10.12) and finds them again
  by identity, so expansion and selection after a reload need the same
  objects. Items are recognized by downcast.
- Data source, delegate, button and menu targets are weak in AppKit. The
  controller's `Views` clears them when the controller goes away.
- `NSTableCellView`'s `textField` and `imageView` outlets are unretained;
  they point to the cell's own subviews.
- The background result, and the failures of Open in ArcForge, cross to
  the main queue through dispatch2's `MainThreadBound`, which holds a weak
  reference to the controller and is only read on the main thread. Open in
  ArcForge runs on a global dispatch queue and uses only what objc2 marks
  usable from any thread there: `NSBundle`, `NSURL`, `NSArray`,
  `NSWorkspace` and its open configuration.
