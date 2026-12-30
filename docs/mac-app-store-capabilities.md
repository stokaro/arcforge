# What the Mac App Store variant can do

The `app-store` [build variant](decisions/build-variants.md) is the paid ArcForge
in the Mac App Store. It leaves out only what Apple's rules or the App Sandbox
forbid. This page compares it with the `full` variant, names the issue that
adapts each difference, and gives the reason for every omission and entitlement.

State of December 27, 2026 ([#634](https://github.com/stokaro/arcforge/issues/634),
[#639](https://github.com/stokaro/arcforge/issues/639)):
ArcForge asks for the files and folders an operation needs and keeps the folders
for later runs. [How it works](architecture.md#file-access-in-the-app-sandbox).
The system integrations are [#635](https://github.com/stokaro/arcforge/issues/635):
since December 17, 2026 the store application registers the Finder Services of
the full variant, and the store editions have rules for updates and outside code
([below](#updates-and-code-from-outside)).

"Seen" in the tables records observations of the packaged application signed
ad hoc with the entitlements below. Earlier runs used disposable macOS 15.7.7
and 26.6.2 virtual machines. The [hosted diagnostic run](https://github.com/stokaro/arcforge/actions/runs/48869208576)
used source `998df49d` on Apple silicon with macOS 15.8.3 and 26.7.3. On both
runners a failed save preserved the source, reopening offered recovery, and a
retry wrote the renamed entry. Canceling the folder grant left the source and
destination unchanged. Allow advanced to Review Extraction Metadata, where the
diagnostic stopped. The [macOS 15 report](https://github.com/stokaro/arcforge/actions/runs/48869208576/artifacts/16566669964)
and [macOS 26 report](https://github.com/stokaro/arcforge/actions/runs/48869208576/artifacts/16568480745)
contain the reports and panel captures.

The [installed App Store replay](https://github.com/stokaro/arcforge/actions/runs/49010337046)
repeated the failed save, recovery offer, and successful retry on the same two
macOS versions. It completed Extract Beside after Allow and compared both
extracted files byte for byte. It repeated extraction after restarting without
another grant panel. Cancel left the archive and folder unchanged. See the
[native captures and fixture](../screenshots/mac-app-store-access/README.md).

"Test tool" refers to a separate program with the application's entitlements.
"Not tried" is an open question.

The full variant does everything in the tables without a question, also after
these changes: it never asks for access, and its paths, discovery of folders and
operations are the same as before.

## What is left out

| Capability | Reason | Instead |
| --- | --- | --- |
| Open in ArcForge in the Quick Look preview | An extension may open its application only with a temporary sandbox exception, and App Review asks for a justification of every one ([decision](decisions/native-preview-hosts.md#open-in-arcforge)) | Open the file in Finder |
| Command-line and Midnight Commander integration | Terminal cannot start the CLI under inherited App Sandbox entitlements | Use the CLI from a [direct distribution](#the-command-line-tool) |
| Share → ArcForge | The extension calls the Compress service, which works from the sandbox in the direct downloads; the App Store edition's signing is not yet checked with it ([#640](https://github.com/stokaro/arcforge/issues/640), [decision](decisions/share-extension.md)) | Compress with ArcForge in Finder's Services menu |
| Shortcuts actions | The extension's signing in this edition is not checked yet (#640), and it reads presets through a temporary sandbox exception that App Review would have to accept ([decision](decisions/shortcuts.md)) | Compress, Extract and Test with ArcForge in Finder's Services menu; the direct downloads have the actions |
| Spotlight search for the files inside an archive | A sandboxed app cannot install the importer in `~/Library/Spotlight`, and one inside the app would be on without the user's choice ([decision](decisions/spotlight-importer.md)) | macOS still indexes the names inside ZIP and TAR archives; the direct downloads have the importer |
| Open as Folder in Finder | The volume is a disk image that a local server feeds. The App Sandbox lets no application attach one, and it would need a network permission | Browse the archive in the window |
| Programs that a preset runs after an operation | The sandbox refuses a program the user installed, and choosing it in a panel does not change that ([Apple](https://developer.apple.com/documentation/security/accessing-files-from-the-macos-app-sandbox)). A program of macOS runs, but only inside the sandbox | The other actions afterward: the Trash, a folder for the sources, Show in Finder and the notification. A preset with programs keeps them in its file, and its window offers Remove Programs; [#635](https://github.com/stokaro/arcforge/issues/635) may bring scripts back from `~/Library/Application Scripts` |

The code of what is left out is not in the executable either, as far as App Review
would object to it: the installer of the command-line tool with its question for
an administrator, the installer of the Spotlight importer, and the server and the
disk images of archive folders. Packaging fails if a trace of them comes back
(`check_direct_code` in `xtask/src/release/exclusions.rs`).

Nothing else is left out: no format, no encryption and no other command of the window.
[#637](https://github.com/stokaro/arcforge/issues/637) reviews the encryption and
has not asked for an exclusion.

## Archives

Paid ArcForge uses the full variant's format registry and codecs. The App Store
variant supplies its sandbox file authorization and the integration choices
below. Unpacker has its own compile-time format and command support.
[Unpacker capabilities](unpacker.md)

| Capability | App Store | Adapted by |
| --- | --- | --- |
| Browse, preview, test, hash and extract the formats in [formats](formats.md), including supported encrypted entries | On the installed development app, the [ZIP replay](https://github.com/stokaro/arcforge/actions/runs/49656119867) browsed, previewed, extracted a selected entry and verified the edited copy with Test Archive. The [Keychain replay](../screenshots/mac-app-store-access/README.md#remembered-zip-password) tested the encrypted fixture ZIP. | None |
| Create and edit ZIP, including Save As | On the installed development app, the [ZIP replay](https://github.com/stokaro/arcforge/actions/runs/49656119867) created a ZIP, renamed an entry, exercised Undo and Redo, and verified the saved copy and preserved original. | None |
| Create, edit, encrypt, split, repair | Seen: edits saved in place and under a new name, a RAR set with volumes created, a missing volume rebuilt. Encryption and Repair Archive were not tried; they write like the others | None |
| Remember a ZIP password in Keychain | The [installed development app](../screenshots/mac-app-store-access/README.md#remembered-zip-password) saved a fixture password, used it after relaunch, forgot it, and prompted again after a second relaunch. | [#635](https://github.com/stokaro/arcforge/issues/635), also for [items of another variant](#beside-another-variant) |

## Files

The sandbox grants the files and folders that the user names in a system panel,
by a drop or by opening them from Finder. A grant for a file does not cover its
folder. Where an operation needs a folder that the user has not named, ArcForge
shows an open panel as a sheet, at that folder, with one sentence that says what
for. Allow grants access for this run. ArcForge keeps the grant for later
runs when the filesystem provides a reliable directory identity. If it cannot
keep the grant, ArcForge asks again when the folder needs authorization after
relaunch. Cancel ends the command before anything is written, with the archive
and staged edits intact. Save in place asks for the archive file if it needs
write access.

| Operation | App Store | Adapted by |
| --- | --- | --- |
| Open an archive in the Open panel, also while another one is open | Seen | None |
| Browse and preview entries in nested archives | The [native replay](../screenshots/mac-app-store-access/README.md#preview-and-navigate-nested-archives) opens a ZIP within a ZIP and a TAR.GZ named `Travel.dat`. Back and Command-Up restore the selected child. | None |
| Open from Finder, `open -a ArcForge file` | Seen | None |
| Drop an archive on the window | The paid development app on macOS 15 and 26 opened a ZIP dropped from Finder in the empty workspace and preserved the original ZIP bytes. [Native replay](../screenshots/mac-app-store-access/README.md#open-and-add-files-by-dropping-from-finder) | None |
| Drop files into an open archive | A file dragged from a separate Finder folder opens the native Add and Replace review. Cancel preserves the source and archive. Confirming and saving writes the exact original and added entries and preserves the disk file. [Native replay](../screenshots/mac-app-store-access/README.md#open-and-add-files-by-dropping-from-finder) | None |
| Paste files copied in Finder into an open archive ([#55](https://github.com/stokaro/arcforge/issues/55)) | The paid development app on macOS 15 and 26 uses the Finder file URL without an extra access prompt. Canceling the Add and Replace sheet leaves the archive clean and preserves both source files; accepting and saving writes the exact reviewed payload. [Native replay](../screenshots/mac-app-store-access/README.md#finder-clipboard) | None |
| Copy an archive entry to Finder (#55) | The paid development app on macOS 15 and 26 sends the exact entry bytes to a Finder folder and preserves the archive. [Cut between windows](../screenshots/mac-app-store-access/README.md#cut-between-archive-windows) stages the source removal only after saving the destination. Saving the source completes the move. [Native replay](../screenshots/mac-app-store-access/README.md#finder-clipboard) | None |
| Extract into a folder chosen in the panel | Seen | None |
| Save in place | Seen, without a question. The new version is staged in the folder macOS makes for replacing the archive, then checked and renamed over it, as in the full variant. The folder of the archive is not read | #634 |
| Save As, under a new name or over another file | Seen, without a question: the save panel names the file | #634 |
| A save that the file system refuses | In a read-only folder the original ZIP stays intact, the rename stays staged, and the status points to a verified copy. [Cancel and relaunch](../screenshots/mac-app-store-access/README.md#recover-after-a-refused-save) offers that copy again. Recover saves the renamed entry in a folder the user chooses. The earlier replay also verified Save after restoring write access | #634 |
| Extract beside the archive, which the preset Beside does | Seen: one question for the folder; none after a restart. Cancel leaves the folder and the archive as they were | #634 |
| Open an archive that has data in files beside it: volumes and parts of ACE, ARJ, InstallShield, WIM and Valve archives, the data of a CUE or MDS disc image, of Egosoft catalogs and of Ren'Py | Opening asks once for the folder. The CI scene `file-sets` opens fourteen such sets, first with Cancel and then with Allow, and tests them. A list that is of use alone, such as that of a Valve archive, opens at once and asks then. Until December 27, 2026 it said that the files were missing | #639 |
| Open a RAR volume set or a split ZIP | Seen: one question for the folder of the set. Cancel leaves the alert about the missing volume with Choose File…. After Allow the set opens and tests intact, also after a restart without a question. The [native split ZIP replay](../screenshots/mac-app-store-access/README.md#split-zip-folder-access) also verifies that a replacement folder at the same path requires a new grant | #634 |
| Rebuild Volumes from recovery volumes | Seen: one question for the folder of the set; the rebuilt volume is the lost one byte for byte | #634 |
| Open a path from an argument or in Open by Path | The system preselects the requested file. Cancel leaves the workspace empty. A different file is refused with a message naming the requested one. The direct edition opens the path without a grant. [Native comparison](../screenshots/mac-app-store-access/README.md#open-by-path-in-the-paid-editions) | #634 |
| Files in the sidebar | Seen: the user's Desktop, Documents and Downloads. Each asks once when it is opened, and the answer stays after a restart. Cancel leaves the folder closed | #634 |
| A pinned folder in Files | Seen: kept and watched for new archives. The [native replay](../screenshots/mac-app-store-access/README.md#pinned-folder-after-relaunch) verifies the saved folder identity, observes an added, renamed and deleted ZIP after relaunch, and opens the original ZIP without another Allow panel | #634 |
| Recent archives after a restart | Seen: the original file and the ZIP published by an in-place Save both reopen through Open Recent without another question. If the bookmark cannot be read, Cancel leaves the same ZIP closed. Allow renews access through the next launch. A replacement at the old path needs Allow even if it has identical ZIP bytes. Cancel leaves the workspace empty and both files unchanged. [Replay and captures](../screenshots/mac-app-store-access/README.md#recent-archives) | #634 |
| Rename the archive file, Move To…, Move to Trash | Seen: rename in the save panel and Move To in the folder panel, each without another question. The Trash works with the grant for the file | #634 |
| Presets with a folder for the result or for the archive afterward | Seen: one question for each folder the first time, none later. A preset that moves the archive to the Trash afterward needs none | #634 |
| New Archive beside its files | The CI scene `create` chooses three files in the panel. Create asks once for their folder. Cancel writes nothing and keeps the answers. After Allow the ZIP holds the exact files, and after a restart the same folder needs no question. A folder from **Choose Folder…** needs none at all | #1124 |
| A setting reaches Quick Look | The CI scene `preview-setting` signs a copy with the entitlements of the signature for App Store Connect. Finder shows a ZIP, "zip" goes into **Not archives** in Settings, and Finder shows the ZIP no longer. It passes on macOS 15, 26 and 27 | #636 |
| New Archive in several parts | In the same scene: a split ZIP goes into the allowed folder without another question, and another program joins the parts to the same file | #1125 |
| New Archive with volumes, into the folder of a preset | Seen: one question for the folder, because a set has more files than the one named. Cancel returns to New Archive and writes nothing. After Allow the four volumes are written | #634 |
| Update from Disk | The installed paid development app on macOS 15 and 26 synchronized a ZIP root from the folder selected in the native panel. Cancel preserved the ZIP and input files. Canceling the Save review also preserved the staged edit, and confirming Save published the exact reviewed additions, replacements, and removals. [Native replay](../screenshots/mac-app-store-access/README.md#synchronize-a-zip-from-disk) | None |
| A volume that is not the startup disk | Seen on ExFAT: save in place without a question, extraction after one question for the volume. macOS leaves an empty `.TemporaryItems` folder at the root of such a volume | #634 |
| Extracted programs and scripts | An extraction gives files the permissions of the archive, less the umask, so execute bits stay ([#1159](https://github.com/stokaro/arcforge/issues/1159)). An earlier build left them off unless the metadata was approved, and its [signed sandbox replay](../screenshots/mac-app-store-access/README.md#reviewed-extraction-permissions) measured `0600` and `0755` for the same `0777` text fixture: the sandbox lets ArcForge set execute bits. The replay has not been repeated with the new rule, which expects `0755`. Separate launch checks observed that a downloaded archive passed its mark to the output and Gatekeeper stopped the app as in the full variant. | #634 |
| A kept folder that was moved, renamed or deleted | ArcForge checks the saved directory identity before restoring or reusing a folder grant. A [replacement at the old path](../screenshots/mac-app-store-access/README.md#pinned-folder-after-relaunch) needs fresh permission. Cancel leaves it closed through a restart. Allow saves the new identity and lets Files open its ZIP after the next restart | #634 |
| Cancel an extraction | Seen with a job that had its folder from a bookmark only: Stop ends it, the sheet names the incomplete file, the new folder keeps the completed files as in the full variant, and the archive is unchanged | #634 |

## macOS integration

| Capability | App Store now | Adapted by |
| --- | --- | --- |
| Open an entry in its application, and Open With | Seen: Open in Default App opens a private copy in TextEdit. The [native Open With replay](../screenshots/mac-app-store-access/README.md#open-with-and-finder-reveal) chooses TextEdit for an HTML entry whose default is Safari. Cancel leaves no copy, and the unmodified copy is absent after a normal quit | #635 |
| Watch the copy and stage its changes | Seen: TextEdit replaced the private session copy, Update staged the change, and Save wrote the edited entry. An independent ZIP reader verified the result. [Replay and captures](../screenshots/mac-app-store-access/README.md#external-editor) | #635 |
| Show in Finder | Seen with the settings file and the failed-open alert for a source with a ZIP extension. [Finder selects the original file](../screenshots/mac-app-store-access/README.md#open-with-and-finder-reveal) | None |
| Quick Look preview of archives | Finder displays the ZIP entries without Open in ArcForge and leaves the ZIP unchanged. After the test removes its own bundle, the handler and provider are absent on Apple silicon and Intel. [Replay and capture](../screenshots/mac-app-store-access/README.md#finder-quick-look) | #635 |
| Always Open with ArcForge | Seen on macOS 26, which asks the user. When Launch Services refuses permission in the sandbox, Formats points to Finder’s Get Info and Change All | #635 |
| Finder Services: Compress, Extract and Test with ArcForge | Seen: registered as in the full variant. On macOS 15.8.3 the sandboxed package's Test read the ZIP that Finder handed over without asking, Extract asked for a destination and Compress showed both selected files. [Replay and captures](../screenshots/mac-app-store-access/README.md#finder-services) | None |
| Open Recent | Seen: the [recent archives replay](../screenshots/mac-app-store-access/README.md#recent-archives) reopens an archive from its bookmark without a question, and asks again for a moved one | None |
| The Dock | ArcForge has no Dock menu or badge in any variant, so nothing differs | None |
| Notifications after an operation | Not seen in the sandbox. ArcForge asks macOS for permission first, as in the full variant, and needs no entitlement for it; the hosted desktops cannot answer that question. The TestFlight build is checked in [#639](https://github.com/stokaro/arcforge/issues/639) | #639 |
| Programs after an extraction or a save | [Left out](#what-is-left-out). Test tool: a program of macOS runs, inside the sandbox. A user's own program is not found | #635, for example with scripts in the folder macOS has for them, `~/Library/Application Scripts/com.stokaro.arcforge` |
| Trash the sources afterward | Seen with a preset | None |
| Midnight Commander integration | The packaged direct CLI extracted the selected ZIP into the other panel’s directory. [Helper verification](../screenshots/mac-app-store-access/README.md#open-by-path-in-the-paid-editions) | #635 |

## Settings and temporary files

The sandbox puts the home folder of the process into
`~/Library/Containers/com.stokaro.arcforge/Data`. ArcForge asks macOS for its
folders, so nothing had to change.

| What | Full | App Store |
| --- | --- | --- |
| Settings and presets | `~/Library/Application Support/ArcForge` | The same path in the container. Seen |
| Temporary copies and their recovery | `arcforge-{uid}` in the user's temporary folder | The same name in the container's `tmp`. The [native crash-recovery replay](../screenshots/mac-app-store-access/README.md#edited-copy-after-an-unexpected-exit) recovers an edited copy to a selected folder without replacing an existing file or changing the archive |
| Folders the user allowed | None | `folder-access.json` beside the settings: the directory identity, path, and security-scoped bookmark of each, the 128 used last |
| A save's stage | `.arcforge-save-…` beside the archive | The same when the folder is allowed. Otherwise in the folder macOS makes for replacing that file, on its volume, which macOS clears after some days |
| `ARCFORGE_PORTABLE_HOME` | Any folder | Only one that ArcForge may write, such as a folder of the container |

## The command-line tool

The paid store package ships the desktop application and its Quick Look
extension. An earlier development bundle carried an inherited-sandbox CLI.
A sandboxed test parent ran `afc version`, while launching it from
Terminal ended with signal 5. The desktop app uses the archive core directly,
so the CLI served neither an in-app workflow nor terminal users there. Both
direct distributions of ArcForge provide the CLI and its Midnight Commander
integration. The store package verifier checks the exact file list and rejects
an embedded or standalone CLI.

## Entitlements

The files are in [`release/app-store`](../release/app-store), and those of the
signature for App Store Connect in
[`distribution`](../release/app-store/distribution) in the same folder. Signing
uses them as they are, and `verify-package --variant app-store` and the check of
the finished package fail on one more or one less.

| Executable | Entitlement | Reason |
| --- | --- | --- |
| All | `com.apple.security.app-sandbox` | The store requires it for every executable |
| Application, signed for App Store Connect | `com.apple.application-identifier`, `com.apple.developer.team-identifier` | They tie the application to its provisioning profile. TestFlight needs them |
| ArcForge and its extension, signed for App Store Connect | `com.apple.security.application-groups` with `G663WAP3L2.com.stokaro.arcforge.store-preview` | The extension reads the list of file types that the user does not want as archives. It also reads the purchased level and trial deadline for previews. [A group with the prefix of the team](https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.security.application-groups) needs no registration and no profile |
| Application | `com.apple.security.files.user-selected.executable` | [Apple documents this entitlement](https://developer.apple.com/documentation/security/accessing-files-from-the-macos-app-sandbox) for writing executables to a user-selected location. ArcForge uses it to extract programs and scripts when users approve their permissions. It gives no general folder access. The ordinary extraction path leaves execute bits off, and the archive’s download mark still applies. |
| Application | `com.apple.security.files.user-selected.read-write` | Open, change and create the files the user names |
| Extension | `com.apple.security.files.user-selected.read-only` | Read the file that Quick Look shows. The same as in the full variant |

There is no network entitlement, because ArcForge makes no connection. Links open
in the browser, and the agent of macOS for the App Store makes the connections for
purchases ([how this was checked](../crates/store-macos/README.md#the-network)). There is none for Downloads or other standard folders either: the
user names a folder once, and ArcForge keeps a bookmark of it. Security-scoped
bookmarks need no entitlement since macOS 10.7.3; they need a signature, so a
package signed ad hoc makes them and one without a signature does not.

## Purchases

The trial, Pro, Ultimate and the upgrade are bought inside of the application
([how it works](../crates/store-macos/README.md)). The CI scene `purchases` uses the
packaged application against the local test store of Apple, which needs no account
and moves no money. It opens a RAR without a purchase and follows the alert to the
prices and starts the trial. A second trial expires while the application
runs. The replay tests a declined upgrade before either refund order.
The XCTest host checks that the upgrade has no prior transaction in
the test ledger or StoreKit 2. It then verifies a pending Ask to Buy
request while the window stays at Pro. The app quits before the host
declines the upgrade.
Xcode 27.2 can report the same request as failed in StoreKitTest and as
an active, verified purchase in StoreKit 2. The host waits up to ten
seconds for the exact request to disappear or lose its confirmation flag.
macOS 15 can leave that record in the deferred state after decline.
For a failed record the host also polls StoreKit 2 for up to two
seconds before deleting it. If a transaction appears it must be verified
and match both the product and the request identifier. The host checks
the test ledger again after the asynchronous read. It removes only a
failed or deferred test record with the flag cleared.
It refuses to remove a purchase. The host checks that the account is
empty after reset, then checks for Pro as the only purchase before both
launches. Each check requires the test ledger and two consecutive reads
of all four products in StoreKit to agree within 30 seconds. Both reads
must identify the same verified grants. In a separate Xcode test a new
client briefly saw missing or stale grants while the ledger showed just
Pro. ArcForge must reopen at Pro on the first attempt. The host checks
the ledger and the active grants again after relaunch. The replay then
buys Pro and its upgrade and checks both refund orders. After refunding
Pro first, it relaunches the app and buys Pro again to complete the pair.
A live decline
still needs an Apple sandbox account. For a separate request, the replay
clicks the same offer twice in one window and checks the informational
response and outstanding request. Approval must dismiss that message
and grant Ultimate in the open window. The local store also
simulates a network failure so the app must keep Pro without offering
stale prices. A separate [sandboxed client](../crates/store-macos/test-store/CancellationControl.swift)
checks all four fixture prices, syncs, refreshes the prices and tries
to buy Pro. This keeps the purchase out of the XCTest process that
provides the store. On macOS 27.0.1 a purchase made from that process
stalled for two minutes. The replay verifies the ledger and grants
before and after the independent attempt, resets the test account and
configures the same cancellation before launching the package. The app
must clear its previous restore message, keep Free and offer a retry.
A cancellation must be silent. On macOS
27.0.1 the package has shown “Unable to Complete Request” instead. Count
this only as a service failure if the control reports the same StoreKit
error. A mismatch fails the replay. The macOS 15 job always requires a
cancellation. Neither a visible error nor an empty ledger proves one. The
host rejects a current entitlement or a pending request. It accepts
either empty history or one failed, unrefunded attempt for the same
product, as observed on macOS 15. A live confirmation sheet still
needs a sandbox tester. The toolbar follows the trial without a restart.

The replay buys Ultimate directly on a fresh test account before any Pro
attempt. The host checks that the app finished delivery, with exactly one
unrefunded purchase and two matching verified snapshots. It checks again
in the new process before Restore Purchases and after a single sync. All
three checks require the same product, transaction ID and purchase time.
The app must show both paid cards as bought on each side of the restore.
The replay checks an empty account separately, then cancels and retries
Pro in the same window and verifies that transaction independently.

On macOS 15 the local store has sometimes kept Ultimate in its ledger
without a current grant after sync, even on a fresh account. This fails
the replay. The host reports the verification state of the most recent
transaction for diagnosis only. A transaction in history cannot satisfy
the grant check. The test never repeats the purchase or sync.

Other scenes that require Ultimate use the local store’s purchase date.
The host checks the ledger and waits for two identical verified snapshots
with only Ultimate active before launching the app. A failed signature
check cannot grant access. Dated purchases stay explicit in tests of
trial expiration and purchase history.

A small Xcode project opens the test store with the bundle ID of ArcForge. StoreKit
then serves it to the packaged application as well. The products of App Store
Connect, a real Apple Account and Family Sharing show only with a sandbox tester
and TestFlight ([steps](mac-app-store-setup.md#12-an-account-for-trying-a-purchase)).

## What the sandbox refused

The lines are from the system log of the runs above, without the time. macOS
does not log every refusal, so the driver also recorded the refused calls of
ArcForge with `fs_usage`. With #634 each refusal is expected: ArcForge tries
before it asks, or uses another way.

| Operation | What was refused | What ArcForge does |
| --- | --- | --- |
| Save in place, Save As | `deny(1) file-read-data` of the archive's folder; `open` of the folder for reading, `access` for writing and `mkdirat` of the stage in it | Opens the folder for searching only and stages in the replacement folder |
| Open a volume set | `deny(1) file-read-data` of the set's folder | Asks for the folder |
| Extract beside, Files, a path argument | The same for the folder or the file | Asks for it |
| Always Open with ArcForge, macOS 15 | Launch Services returns `NSOSStatusErrorDomain` −54, `permErr`. The current default remains selected by the system | Formats explains how to change the association in Finder. [Replay and capture](../screenshots/mac-app-store-access/README.md#default-application-permission-denied) · [Apple’s Finder instructions](https://support.apple.com/guide/mac-help/mh35597/mac) |
| Each start, macOS 15 | `deny(1) hid-control` for `arcforge` and `arcforge-quicklook` | Nothing; no effect seen |
| Some starts | `deny(1) iokit-open-user-client AppleNVMeEANUC` | Nothing; no effect seen |
| Each start of the extension, macOS 26 | `arcforge-quicklook deny(1) mach-lookup com.apple.backboard.hid-services.xpc` | Nothing; no effect seen |

A sandboxed test parent running the CLI from an older development bundle
received `deny(1) file-read-data` for a file without a grant (#633).

## Updates and code from outside

App Review lets the Mac App Store alone deliver the updates of a store
application and forbids downloading code that adds functions
([guidelines 2.4.5 (iv), (vii) and 2.5.2](https://developer.apple.com/app-store/review/guidelines/#2.4.5)).
`BuildVariant::may_update_itself` and `BuildVariant::may_load_outside_code` are
false for the store application and Unpacker, and true for the full and
free variants, which keep the planned updater ([#100](https://github.com/stokaro/arcforge/issues/100))
and plugins ([#114](https://github.com/stokaro/arcforge/issues/114)). Those
features ask them before they offer anything. Packaging checks the store packages
as well: their Info.plist has no updater feed keys, their entitlements have no
network access, no library validation exception and no temporary exception, and
`verify-package` refuses a `Frameworks` or plugin bundle that is not in their
layout (`store_packages_have_no_updater_and_cannot_load_outside_code` in
`xtask/src/package/tests.rs`, `inspection_refuses_the_other_variant` in
`xtask/src/release/tests.rs`). `BuildVariant::installs_command_line_tool` keeps
Install Command-Line Tool out of Help in the same two editions.

## Beside another variant

The full variant, the free build on GitHub and the store application have the
bundle ID `com.stokaro.arcforge`, because it is registered for the store and the
other builds already use it. Unpacker gets `com.stokaro.arcforge.unpacker`
with [#643](https://github.com/stokaro/arcforge/issues/643). Two applications with
one bundle ID on a Mac are not a supported installation. What follows from the
shared ID:

- Both are named ArcForge.app and replace each other in Applications. From two
  folders, macOS chooses the copy that opens a file and the copy whose Quick Look
  extension, `com.stokaro.arcforge.quicklook` in both, shows the preview.
- Settings, presets and recent archives are not shared: the store application
  keeps its own in the container, and nothing is moved over by itself. A
  container migration manifest would move the files of the full variant into the
  container at the first start, so a full variant still installed elsewhere
  would lose them, and the sandbox gives the store application no way to read
  them otherwise without a question about a folder in Library. Presets move by
  **Settings > Presets > Export…** in one variant and **Import…** in the other
  ([presets](presets.md#import-and-export)). The other settings are few and set again; recent
  archives come back as archives are opened.
- Remembered passwords are generic items of the service
  `org.stokaro.arcforge.archive-password` in the login keychain, which every
  variant uses, so there is nothing to migrate. macOS ties an item to the
  signature of the application that made it. Another variant, signed by Developer
  ID instead of the store or by another ad hoc build, finds the item and macOS
  asks the user whether it may use it. Deny or Cancel answers the call with
  `errSecAuthFailed` or `errSecUserCanceled`: ArcForge reports that the keychain
  is locked, asks for the password of that archive, and leaves the item as it
  was (`a_locked_or_missing_store_says_so_and_keeps_nothing` in
  `crates/core/src/archive/credentials.rs`). Always Allow adds the variant to the
  item's access list. No variant deletes an item it cannot read. The [native
  Keychain replay](../screenshots/mac-app-store-access/README.md#remembered-zip-password)
  verified remembering, using and forgetting a fixture password across launches
  of the same installed development app. The final App Store signature and an
  item made by the Developer ID variant are checked with the TestFlight build in
  [#639](https://github.com/stokaro/arcforge/issues/639).
- The container stays when the user changes to the full variant, which does not
  read it. From macOS 14 on, a container belongs to the signature of its
  application, so a test package with another signature makes macOS ask before it
  may use the container of the store application.
