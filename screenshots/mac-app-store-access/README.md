# ZIP access in the Mac App Store variant

The installed App Store build offers to recover a ZIP when publication of an
edited copy fails. For Extract Beside, the native Allow panel grants access to
the containing folder. The replay verifies that Cancel leaves the folder and
archive unchanged, successful extraction writes both entries, and the saved
grant works after restarting ArcForge.

| System | Recovery offer | Extraction complete |
| --- | --- | --- |
| macOS 15.8.3 (24H241) | [Recovery alert](macos-15/01-save-recovery.png) | [Status and unchanged source](macos-15/02-extracted-beside.png) |
| macOS 26.7.3 (25G342) | [Recovery alert](macos-26/01-save-recovery.png) | [Status and unchanged source](macos-26/02-extracted-beside.png) |

These are original whole-display PNGs, including macOS chrome, from two hosted
Apple silicon runners. The AppKit workspace is about 1,280 × 800 points on a
1,480 × 960 point display at 2× backing scale in light appearance. The recovery
alert stays centered above the dimmed workspace. The extraction result is shown
in the lower-left status bar with the original archive still open.

## Reproduce

1. Build with `cargo xtask package --target aarch64-apple-darwin --variant app-store`
   and check with `cargo xtask verify-package --target aarch64-apple-darwin --variant app-store`.
   Install the ad hoc-signed bundle in Applications and launch it.
2. Create two independent ZIP fixtures named `sample.zip` using Python's
   `zipfile`. Give each `Guide.txt` and `Notes.txt` with the UTF-8 bytes
   `guide\n` and `notes\n`, respectively.
3. Open one fixture using a file grant. Rename `Notes.txt`, deny replacement
   by removing the containing folder's write permission, and save. Restore
   write permission and retry. The report checks source preservation after
   the failure and the renamed entry after retry. The next launch shows the
   native recovery offer for the retained copy from the failed save.
4. Open the other ZIP using a file grant. Run Extract with the Beside preset
   and cancel the containing-folder panel. Start again, choose Allow, and
   accept Extract With Metadata. The completion capture shows two extracted
   files. The replay reads both output payloads, closes ArcForge, and removes
   the fixture's output folder. After a restart it extracts again without
   another grant panel and compares the payloads and original archive again.

The [hosted replay](https://github.com/stokaro/arcforge/actions/runs/49010337046)
packaged source `891923a68ad36d7ea524ddecb5121a1d93652bd6`. This was
`eecc85b36` with the replay-only workflow and driver added. The
[macOS 15 report and captures](https://github.com/stokaro/arcforge/actions/runs/49010337046/artifacts/16633185905)
and
[macOS 26 report and captures](https://github.com/stokaro/arcforge/actions/runs/49010337046/artifacts/16633016166)
record the same clean App Store bundle. The
[capability matrix](../../docs/mac-app-store-capabilities.md) covers the other
App Sandbox operations.

## Reviewed extraction permissions

The same inert text file in the same ZIP came out with different modes.
Ordinary Extract wrote `Documents/Readme.txt` as `0600`. After Review
Metadata and Extract with Metadata, the file was `0755`. The review showed
the archived `0777` and the proposed `0755` before anything was written.
The completion sheet reported two applied permissions. The replay checked
the actual modes and bytes on disk without running any extracted file.

| AppKit, Apple silicon, light appearance, 1× | Before approval | After extraction |
| --- | --- | --- |
| macOS 15.8.3 (24H241), 1,024 × 681 window | [Review](macos-15/10-review-permissions.png) | [Result](macos-15/11-applied-permissions.png) |
| macOS 26.7.3 (25G342), 1,024 × 674 window | [Review](macos-26/10-review-permissions.png) | [Result](macos-26/11-applied-permissions.png) |

These are original window captures, including the native sheets and title
bars. The hosted displays were 1,024 × 768. The generated destination name
wraps, and both actions and the permissions for each file remain visible.
macOS 26 shortens the archive title in the background.

1. Package and verify the App Store variant as above. Check the installed
   app's signature and entitlements for App Sandbox, user-selected read/write
   access and user-selected executable files.
2. On a disposable desktop run `xcrun swift scripts/capture_macos_settings_activity.swift "$APP" "$OUTPUT" app-store-extraction`.
   [The observer](../../scripts/capture_macos_settings_activity.swift)
   creates a temporary `Extraction Fixture.zip` with `Notes.txt` and the
   nested text file marked as a regular file with mode `0777`.
3. Cancel the destination panel, extract normally in a new location, then
   review metadata in a different location. Inspect the native sheet before
   approving and the report after completion. Check that the ZIP, the
   canceled destination and an unrelated sentinel are unchanged.

[Both runs](https://github.com/stokaro/arcforge/actions/runs/49937487352)
used the ad hoc-signed sandboxed package at
`206cc1233ba53b29f33d7c25134775f54c30351b`, which adds only the
replay workflow to `4987452d913e759ffd4c4dab3a1f0c443bc99f87`.
The [macOS 15 evidence](https://github.com/stokaro/arcforge/actions/runs/49937487352/artifacts/17063003701)
and [macOS 26 evidence](https://github.com/stokaro/arcforge/actions/runs/49937487352/artifacts/17063378271)
include the signed entitlements and the measured modes. This covers the
permission choices in development builds. App Review and distribution
signing remain separate.

## External editor

The [TextEdit replay](https://github.com/stokaro/arcforge/actions/runs/49524008602/artifacts/16870338026)
used the ad hoc-signed App Store package from clean source `6f7ea9582` and
the driver at `e25e95f48`. It opened a synthetic two-entry ZIP through Launch
Services and used Open in Default App on `Synthetic Editor Notes.txt`.
TextEdit replaced the file in ArcForge's private container session. The source
ZIP stayed byte-identical until ArcForge saved the staged edit, then Python's
`zipfile` confirmed the new text, the untouched entry, and the archive CRCs.

| Scene | Original capture |
| --- | --- |
| Native alert offering to stage the changed copy | [Update watched copy](macos-15/03-editor-update.png) |
| Archive after Save with the updated 56-byte entry and the untouched entry | [Verified ZIP](macos-15/04-editor-saved.png) |

Apple silicon, macOS 15.8.3 (24H241), light appearance. The display is
1,024 × 768 points at 1×. The first capture shows the modal sheet over the
workspace and the second shows the 1,024 × 681 point window with its title bar.
The fixture and input sequence are in `captureAppStoreEditor` in
[`capture_macos_settings_activity.swift`](../../scripts/capture_macos_settings_activity.swift).

## Finder Services

The Intel scene `finder-services` of the [candidate run](https://github.com/stokaro/arcforge/actions/runs/49968143487)
ran [the Finder replay](../../scripts/check_macos_finder_services.swift) on the
universal ad hoc App Store package from `c48724c62` (#635), with the observer from
the same commit, on macOS 15.8.3 x86_64. The frames are original 1,920 × 1,080
desktop PNGs at 1×, including the menu bar and Dock, in light appearance. The
fixture is `-Finder café 日本.zip` with one entry, `-First Finder file.txt`, made
by the replay with `/usr/bin/zip`.

| Scene | Capture |
| --- | --- |
| Finder's Services menu offers Compress, Extract and Test with ArcForge for the ZIP | [Services menu](macos-15-intel/30-01-finder-archive-services.png) |
| Test starts the sandboxed app, which reads the ZIP that Finder handed over without asking for it and verifies its entry | [Test result](macos-15-intel/30-02-finder-test-result.png) |
| Extract asks for a destination; the replay cancels | [Destination panel](macos-15-intel/30-03-finder-extract-destination.png) |
| Compress shows both selected text files in New Archive; the replay cancels | [New Archive](macos-15-intel/30-04-finder-compress-selection.png) |
| Help > Desktop Setup reports the Finder Services of the bundle | [Desktop Setup](macos-15-intel/30-05-desktop-setup.png) |

The replay checked that the ZIP and its default application were unchanged
afterward, and that Finder offered no archive command for the two text files.

## Recent archives

The [native Open Recent replay](https://github.com/stokaro/arcforge/actions/runs/49522264230/artifacts/16869919958)
used the ad hoc-signed App Store package from clean source `c453a2d62`. It opened
`Recent Ledger.zip`, with one synthetic `Ledger Summary.txt` entry, through the
native Open panel. After quitting and relaunching, `File > Open Recent` opened
the ZIP without another panel. The replay then moved the original, wrote a
byte-identical ZIP at the old path, and relaunched again. Open Recent requested
Allow for the replacement. Cancel left the workspace empty and both archives
byte-identical to the original fixture.

| Scene | Original capture |
| --- | --- |
| Original ZIP reopened after relaunch | [Reopened from history](macos-15/05-recent-reopened.png) |
| Native Allow panel for the replacement ZIP | [Reauthorization](macos-15/06-recent-reauthorize.png) |

Apple silicon, macOS 15.8.3 (24H241), light appearance, 1,024 × 768 point display
at 1×. The workspace capture includes its native title bar. The file panel
capture shows the native sheet over the application window. The fixture and
input sequence are in `captureAppStoreRecents` in the same driver.

The [save replay](https://github.com/stokaro/arcforge/actions/runs/49529586232/artifacts/16873299400)
adds an in-place rename and Save. It independently verifies the ZIP entry and
that Save published a new file, quits, and reopens the saved archive via Open
Recent with no Allow panel. The subsequent byte-identical replacement
still requires Allow. The [saved archive after relaunch](macos-15/07-recent-after-save.png)
shows the renamed entry on the same macOS 15.8.3, Apple silicon, 1× setup.
The development package and driver are from `af11377527fb`.

The [read-only bookmark replay](https://github.com/stokaro/arcforge/actions/runs/49548782852/artifacts/16884319382)
used package source `7fd3fd2460f5`, the CI merge of PR head `c203dedcf`.
Open Recent reopened the original ZIP without a question. Save asked for
permission on the exact file when ArcForge lacked write access. Cancel kept
the original bytes and the staged rename. A second Save with Allow published
the verified ZIP, which opened again after relaunch. Replacing it with an
identical ZIP still required permission.

The [Save permission sheet](macos-15/09-save-file-access.png) is a 1,024 × 713
pixel screen region with the native menu bar and sheet visible on the same
macOS 15.8.3, Apple silicon, 1× light setup.

The [unusable bookmark replay](https://github.com/stokaro/arcforge/actions/runs/49680720393)
kept the path, file identifier, and contents of the saved ZIP. With ArcForge
stopped, the driver replaced only the synthetic bookmark data in the test
account. Open Recent displayed the [native Allow panel](macos-15/38-recent-renew-access.png).
Cancel left the archive closed. Allow on the next attempt opened the original
file. Open Recent worked in a new process without another question. The driver
checked the file identifier and bytes after each step. This exercises an
unresolvable bookmark. OS revocation of a valid grant remains a separate check.

Package `3fe946241d6c`, driver `b13142826009`, and the same fixture passed on
macOS 15.8.3 (24H241) on Intel and Apple silicon and 26.7.3 (25G342) on Apple
silicon. The Intel frame includes the full native window and sheet at 1× in
light appearance on a 1,920 × 1,080 display. To repeat the scene on a disposable
hosted Mac, use `app-store-recents` with `ARCFORGE_EXPECT_RECENT_BOOKMARK=1`,
`ARCFORGE_CHECK_RECENT_SAVE=1`, and `ARCFORGE_CHECK_UNUSABLE_BOOKMARK=1`.

## Finder Quick Look

The [Finder replay](https://github.com/stokaro/arcforge/actions/runs/49530609150/artifacts/16873581605)
used the ad hoc-signed App Store package from `6f7ea958212e` and the driver
from `6f99c53b0b12`. It registered the package's sandboxed extension and
pressed Space in Finder on the synthetic ZIP from
[`native-preview.hex`](../../tests/fixtures/native-preview.hex). The
[native Quick Look panel](macos-15/08-finder-quicklook.png) displays the archive
rows on macOS 15.8.3 (24H241) on Apple silicon. The 770 × 523 pixel capture
includes the panel's native controls. Accessibility and image recognition
confirmed the rendered content and the absence of Open in ArcForge. Escape
closed the panel, and the fixture directory retained just the unchanged ZIP.

The [universal replay](https://github.com/stokaro/arcforge/actions/runs/49650902093)
used the paid ad hoc build from `e78f77dca328` and observer `1362436a0452`.
On macOS 15.8.3 (24H241) on [Intel](https://github.com/stokaro/arcforge/actions/runs/49650902093/artifacts/16929829869)
and [Apple silicon](https://github.com/stokaro/arcforge/actions/runs/49650902093/artifacts/16932036257),
and on [macOS 26.7.3 (25G342) on Apple silicon](https://github.com/stokaro/arcforge/actions/runs/49650902093/artifacts/16931064174),
NSWorkspace offered the installed app for the fixture ZIP. The same Finder
preview checks passed. After explicitly unregistering and removing the test
bundle, two consecutive observations found the bundle gone, no handler at
that path, and no ArcForge preview provider in PlugInKit. The report records
Launch Services database paths separately because a record can outlive
its file. No database entry for the app or extension remained in these
three runs. The App Store install, update, and removal test in
[#668](https://github.com/stokaro/arcforge/issues/668) remains open.

## Pinned folder after relaunch

The [native Files replay](https://github.com/stokaro/arcforge/actions/runs/49587054123/artifacts/16903120937)
used the ad hoc-signed App Store package from `07d2f32ad4db`, the CI merge of
PR head `d7f6f8306`, and the observer from `5497e8101`. The app ran on macOS
15.8.3 (24H241) ARM64 in light appearance. These are the original 1,024 × 681
workspace captures including the native title bar on a 1,024 × 768 point
display at 1×.

Use **Pin Folder to Sidebar** and the native folder panel to select the
synthetic `Pinned Archives` directory. The observer checks that the
App Sandbox container records a bookmark tied to the folder and volume.
Quit and relaunch via Launch Services with no archive path, expand the pinned
folder, then open `Pinned Fixture.zip` from Files. The folder lists the ZIP
and the archive opens without another Allow panel. Its original bytes are
unchanged.

| Scene | Original capture |
| --- | --- |
| Folder pinned through the system picker | [Pin added to Files](macos-15/10-folder-pinned.png) |
| Relaunched workspace lists the pinned folder's ZIP | [Listed after restart](macos-15/11-folder-listed-after-restart.png) |
| ZIP opens from Files after relaunch | [Opened from the bookmark](macos-15/12-pinned-zip-opened.png) |

A second [Files replay](https://github.com/stokaro/arcforge/actions/runs/49655177549)
used the universal development package `e78f77dca328` with observer
`36b94f3a6` on [macOS 15.8.3 on Intel](https://github.com/stokaro/arcforge/actions/runs/49655177549/artifacts/16934496856),
[macOS 15.8.3 on Apple silicon](https://github.com/stokaro/arcforge/actions/runs/49655177549/artifacts/16934875630)
and [macOS 26.7.3 on Apple silicon](https://github.com/stokaro/arcforge/actions/runs/49655177549/artifacts/16934811464).
After restart the observer added `Incoming Notes.zip`, renamed it to
`Revised Notes.zip`, then removed it while the app remained idle. Files
reflected each change without a manual refresh or another access request.
The [Intel window after the rename](macos-15/34-watched-folder.png)
shows both archives. It includes the native title bar in light appearance
on a 1,920 × 1,080 point display at 1× (24H241). The observer finally opened
the original ZIP and verified its unchanged bytes.

The [replacement replay](https://github.com/stokaro/arcforge/actions/runs/49657267893)
used the same package and observer `a034a3cfb` on all three hosts. With
ArcForge closed, move the pinned folder aside and create a different
folder at its old path containing `New.zip`. Cancel the access request
and restart. Files asks again before listing the replacement. Allow
access and check that the saved folder identity changes. After one
more restart, open `New.zip` from Files without a prompt and check for
`New Grant.txt`, which exists only in the new archive. Both ZIPs retain
their original bytes.

The [reopened ZIP](macos-15/35-reopened-replacement.png) shows the
native window in light appearance on [macOS 15.8.3 Intel](https://github.com/stokaro/arcforge/actions/runs/49657267893/artifacts/16934439693)
(24H241, 1,920 × 1,080 points at 1×). The same checks passed on Apple
silicon with [macOS 15](https://github.com/stokaro/arcforge/actions/runs/49657267893/artifacts/16933374239)
and [macOS 26](https://github.com/stokaro/arcforge/actions/runs/49657267893/artifacts/16935635310).

## Open With and Finder reveal

The [native handoff replay](https://github.com/stokaro/arcforge/actions/runs/49591815987/artifacts/16904294974)
used the ad hoc-signed App Store package from `07d2f32ad4db` and observer
`77facd0a6` on macOS 15.8.3 (24H241) ARM64. The captures are original screen
regions from a 1,024 × 768 point display at 1× in light appearance. The menu
and picker regions include native ArcForge chrome. The other regions show
the TextEdit and Finder windows.

1. Open the synthetic `Handoff Fixture.zip` in ArcForge. Right-click
   `Handoff Notes.html` and choose **Open With > Other…**. Cancel the
   application picker and verify that no private copy remains.
2. Open the picker again and choose TextEdit. The replay verifies that Safari
   is the HTML default on this runner, that TextEdit opened the exact bytes
   inside ArcForge's private session, and that the unmodified copy is absent
   after its window closes and ArcForge quits.
3. Open `Unsupported Handoff.zip`, a synthetic text file with a ZIP extension.
   Choose **Show in Finder** in the failure alert and verify Finder selects
   that file. Both original files retain their bytes.

| Scene | Original capture |
| --- | --- |
| Open With lists Safari as the default application | [Open With submenu](macos-15/13-open-with-other.png) |
| The native application picker selects TextEdit | [Choose Application](macos-15/14-choose-textedit.png) |
| TextEdit shows the file handed off from ArcForge | [Private copy in TextEdit](macos-15/15-explicit-textedit.png) |
| Finder selects the source that could not be opened as an archive | [Source selected](macos-15/16-finder-selected-source.png) |

## Edited copy after an unexpected exit

The [native recovery replay](https://github.com/stokaro/arcforge/actions/runs/49593575192/artifacts/16905747420)
used the ad hoc-signed App Store package from `144093c84e54` and observer
`59fd8b87d` on macOS 15.8.3 (24H241) ARM64. The
[startup recovery offer](macos-15/17-crash-recovery-offer.png) is an original
1,024 × 713 screen region including the native application chrome on a
1,024 × 768 point display at 1× in light appearance.

The replay opens the synthetic `Synthetic Editor Notes.txt` member from
`Editor Round Trip.zip` in TextEdit. TextEdit saves the changed copy and
closes it. The observer terminates the disposable ArcForge process before
it can stage the edit. The next launch offers recovery and Cancel preserves
the copy. On another launch, choose **Recover…** and select a folder containing
a file named `Synthetic Editor Notes.txt`. ArcForge recovers the changed bytes
as `Synthetic Editor Notes (recovered).txt`. The existing file and source ZIP
retain their bytes, and the abandoned private session is removed.

## Default application permission denied

The [native Formats replay](https://github.com/stokaro/arcforge/actions/runs/49598131343/artifacts/16907139142)
built and installed the ad hoc-signed App Store package from `6d435dcc8929`
and ran the observer from the same commit on macOS 15.8.3 (24H241) ARM64.
The [Finder instructions](macos-15/18-default-application-finder.png) are an
original 800 × 540 Settings window capture with native chrome. The display is
1,024 × 768 points at 1× in light appearance. This scenario applies to the
macOS App Sandbox.

In **Settings > Formats**, select ZIP and choose **Always Open with ArcForge**.
The system declines the change and Archive Utility remains the default. The
notice gives the Finder path to change it manually: **File > Get Info**, then
**Open with > Change All**. The [baseline replay](https://github.com/stokaro/arcforge/actions/runs/49597411581/artifacts/16906544587)
with package `144093c84e54` reached the same permission refusal and displayed
only the system's generic file-open error.

## Split ZIP folder access

The [native volume replay](https://github.com/stokaro/arcforge/actions/runs/49602943990/artifacts/16910271477)
used the ad hoc-signed App Store package from `2ecba8f3a8dd` and the observer
from `69623fd6f948` on macOS 15.8.3 (24H241) ARM64. These are original light
appearance captures on a 1,024 × 768 point display at 1×. The open workspace
is 1,024 × 681 pixels and includes the native title bar. The panel and alert
frames are 1,024 × 713 screen regions including the system menu bar.

1. Open `Field.zip` through Launch Services with `Field.z01` and `Field.z02`
   beside it. The fixture comes from [`split-zip-sets.hex`](../../tests/fixtures/split-zip-sets.hex).
   The system panel asks to open the other volumes. Cancel leaves the set
   closed and preserves all three files. The alert still offers **Choose File…**.
2. Repeat the open and choose **Allow**. The archive opens. Quit the app, then
   open `Field.zip` again. The saved folder grant covers the other volumes.
   **Test Archive** verifies all 28 entries.
3. Quit and move the folder aside. Put a copy containing identical volume
   bytes at its old path. Opening the ZIP requests a fresh folder grant. Cancel
   leaves the replacement set closed, and all six volume files retain their bytes.

| Scene | Original capture |
| --- | --- |
| Opening one volume requests access to its folder | [Folder access](macos-15/19-split-zip-folder-access.png) |
| The set opens after Allow | [Archive workspace](macos-15/20-split-zip-opened.png) |
| The reopened set passes its integrity checks | [Test Archive after relaunch](macos-15/21-split-zip-verified-after-restart.png) |
| A replacement folder needs its own grant | [New folder access](macos-15/22-split-zip-reauthorize-after-replacement.png) |

## Remembered ZIP password

The [native Keychain replay](https://github.com/stokaro/arcforge/actions/runs/49606959143/artifacts/16911849052)
used the ad hoc-signed App Store package from `2ecba8f3a8dd` and the observer
from `cdc8de5fd6ee` on macOS 15.8.3 (24H241) ARM64. The original 1,024 × 713
screen regions include the native menu bar and sheets on a 1,024 × 768 point
1× display in light appearance. It uses the public `7zip-aes256.zip` entry of
[`zip-method-corpus.hex`](../../tests/fixtures/zip-method-corpus.hex). The replay
uses one installed app identity and only its synthetic archive item.

1. Run **Test Archive**. **Remember this password in my keychain** starts
   unchecked. Enter the fixture password, check the box, and verify all seven
   entries.
2. Quit and reopen the same archive. **Test Archive** verifies all seven
   entries with the remembered password.
3. Choose **File > Forget Remembered Password** and wait for confirmation.
   Quit and reopen again. **Test Archive** asks for the password. Cancel leaves the original ZIP
   byte-for-byte unchanged.

| Scene | Original capture |
| --- | --- |
| Keychain storage is opt-in | [Native password sheet](macos-15/23-keychain-opt-in.png) |
| The new process verifies all entries using the remembered password | [Test Archive after relaunch](macos-15/24-keychain-verified-after-relaunch.png) |
| The new process asks after the password was forgotten | [Password required again](macos-15/25-keychain-password-required-again.png) |

## Finder clipboard

The native replay used the ad hoc-signed paid App Store package from
`bb993f79f8ac` and the observer from `f5d1dc52b57f` on macOS 15.8.3 (24H241)
and macOS 26.7.3 (25G342), both ARM64. Both displays were 1,024 × 768 points
at 1× in light appearance. The two ArcForge window captures include the
native title bar and measure 1,024 × 681 and 1,024 × 674 pixels. The
Finder capture is the full 1,024 × 768 display including its system menu bar.
[macOS 15 report](https://github.com/stokaro/arcforge/actions/runs/49632160638/artifacts/16924430327) ·
[macOS 26 report](https://github.com/stokaro/arcforge/actions/runs/49632160638/artifacts/16924211699)

1. Copy the synthetic `Outside.txt` from Finder and paste it into the open
   `Field Notes.zip`. On both tested versions macOS supplies access through
   the pasteboard and the Add and Replace sheet opens directly.
2. Cancel the review. The sheet closes, focus returns to the archive and
   no edit is staged. Compare the ZIP and original Finder file byte for
   byte. Repeat the paste and stage it. The ZIP changes only after Save, and
   an independent ZIP reader verifies the exact two entry names and payloads.
3. Copy the original `Kept.txt` archive entry and paste it into the empty
   Finder Output folder. Verify its bytes and check that the saved ZIP and
   original Finder file are unchanged.

| Scene | Original capture |
| --- | --- |
| Finder paste opens the Add and Replace sheet | [macOS 15](macos-15/26-finder-paste-review.png) · [macOS 26](macos-26/03-finder-paste-review.png) |
| The copied member arrives in the Finder destination | [macOS 15 Finder](macos-15/27-member-pasted-in-finder.png) |

## Synchronize a ZIP from disk

The native replay used the ad hoc-signed paid App Store package from
`bb993f79f8ac` and observer `ca5d7acc5497` on ARM64 macOS 15.8.3 (24H241)
and 26.7.3 (25G342). The window captures include the native title bar and
measure 1,024 × 681 and 1,024 × 674 pixels respectively. Both runners used
a 1,024 × 768 point display at 1× in light appearance. The replay creates
the synthetic ZIP and disk inputs in `/Users/Shared/ArcForge Update Replay`.
[macOS 15 report](https://github.com/stokaro/arcforge/actions/runs/49638316088/artifacts/16924629979) ·
[macOS 26 report](https://github.com/stokaro/arcforge/actions/runs/49638316088/artifacts/16926091736)

1. Choose **File > Update from Disk > Synchronize Folder…** and select
   **Current Files** in the AppKit panel. The native review proposes adding
   `Checklist.txt`, replacing `Itinerary.txt`, and removing `Obsolete.txt`
   from the ZIP root. Cancel returns to the original, unedited archive.
2. Repeat the command and select **Stage Changes**. The outline shows the
   added and replaced rows and hides the removal. The original ZIP retains
   its bytes. Cancel the native metadata review on Save. The same edits
   remain staged, and the original ZIP still retains its bytes.
3. Save again and confirm the metadata review. An independent ZIP reader
   verifies exactly two root entries, both payloads, and CRCs. The disk
   inputs retain their original bytes and modification times.

On these runners the replacement could not retain the old group of the
archive file. The native Save review disclosed that the new file would use
the current user's default group. ArcForge repeated the notice after saving.

| Scene | Original capture |
| --- | --- |
| Review the addition, replacement, and removal | [macOS 26 synchronization review](macos-26/04-synchronize-review.png) |
| Approve the metadata before publishing the replacement | [macOS 15 Save review](macos-15/28-synchronize-save-review.png) |
| The saved ZIP contains exactly the two expected entries | [macOS 26 saved workspace](macos-26/05-synchronized-zip.png) |

## Open and add files by dropping from Finder

The native replay used the ad hoc-signed paid App Store package from
`e78f77dca328` and observer `fc11f1c1b` on ARM64 macOS 15.8.3 (24H241)
and 26.7.3 (25G342). The window captures include the native title bar and show
the light appearance on a 1,024 × 768 point display at 1×. The package check
confirmed that the application declares ZIP as an editable document type.
[macOS 15 report](https://github.com/stokaro/arcforge/actions/runs/49641934938/artifacts/16927847412) ·
[macOS 26 report](https://github.com/stokaro/arcforge/actions/runs/49641934938/artifacts/16926004482)

1. Open the installed app with its empty workspace. Reveal the synthetic
   `Field Notes.zip` in Finder and drag its icon onto the ArcForge
   workspace. The same window opens the ZIP and shows `Kept.txt`, and
   the source archive retains its original bytes.
2. Drag `Outside.txt` from the separate **File Source** folder in
   Finder onto the open archive. The native Add and Replace sheet names the
   dropped file. Cancel returns to the unedited archive. Repeat the drop
   and stage it. The ZIP does not change until Save.
3. Save the prepared changes and approve the metadata review if the app shows
   it. Independently verify that the ZIP contains exactly `Kept.txt`
   and `Outside.txt` with the expected payloads and CRCs. The original
   Finder file remains byte-identical. The replay inventories the fixture and
   allows only Finder’s own `.DS_Store` metadata alongside the expected files.

| Scene | Original capture |
| --- | --- |
| The ZIP opens after dragging its Finder icon into the empty workspace | [macOS 26 opened ZIP](macos-26/06-opened-by-finder-drop.png) |
| The review names the file dragged from the other Finder folder | [macOS 15 Add and Replace review](macos-15/29-review-finder-drop.png) |
| The saved ZIP contains exactly the original and added entries | [macOS 26 saved workspace](macos-26/07-finder-drop-saved.png) |

## Open by Path in the paid editions

The [native comparison](https://github.com/stokaro/arcforge/actions/runs/49649196893)
ran on macOS 15.8.3 (24H241) on Apple silicon. The observer at `9a70c2d6c8d7`
entered the same kind of plain text path through **File → Open by Path**
in a fresh workspace. Both images include native window chrome and the sheet
in light appearance at 1× on a 1,024 × 768 point display.

| Edition | Result |
| --- | --- |
| [App Store development build](https://github.com/stokaro/arcforge/actions/runs/49649196893/artifacts/16931695628) at `e78f77dca328` | [The system selected the requested ZIP](macos-15/30-open-by-path-allow.png). Cancel preserved its bytes and returned to the empty workspace. Retrying required consent again. Allow opened the expected listing. TextEdit received a session copy in the app container. |
| [Full direct build](https://github.com/stokaro/arcforge/actions/runs/49649196893/artifacts/16933700385) at `9a70c2d6c8d7` | The path opened immediately and appeared in portable settings without a bookmark. TextEdit received a private copy outside the container. [The update sheet](macos-15/31-direct-editor-update.png) offered to stage the change. |

Both runs used a synthetic `Editor Round Trip.zip`. After TextEdit replaced
`Synthetic Editor Notes.txt`, choosing **Update** staged the change and left
the ZIP byte-identical. After **Save**, an independent ZIP reader verified
the exact entry names, both payloads including `Untouched.txt`, and their CRCs.

The full-edition check also sent a two-panel selection to the bundled
`arcforge-cli __mc-extract --other-panel` and verified the extracted bytes
and the unchanged ZIP. This exercises the Midnight Commander helper protocol.
The interactive Midnight Commander menu was outside this run.

## Cut between archive windows

[The transfer replay](https://github.com/stokaro/arcforge/actions/runs/49653879773)
used the universal App Store development app at `e78f77dca328` and the
observer at `8283a0d9983c` on
[macOS 15.8.3 (24H241) on Apple silicon](https://github.com/stokaro/arcforge/actions/runs/49653879773/artifacts/16931699401),
[the same release on Intel](https://github.com/stokaro/arcforge/actions/runs/49653879773/artifacts/16933472180)
and [macOS 26.7.3 (25G342) on Apple silicon](https://github.com/stokaro/arcforge/actions/runs/49653879773/artifacts/16932924678).
Both captures show the whole macOS 15 Apple silicon desktop in light
appearance at 1×, 1,024 × 768 points, including native window chrome.

1. On a disposable desktop, use `scripts/check_macos_file_transfer.swift`
   to paste `Outside.txt` from Finder into `Target.zip` and copy a folder
   back to Finder. Launch Services opens separate instances of ArcForge for
   `Move.zip` and `Target.zip`.
2. Cut `notes.txt` in the source window and paste it into the target.
   Cancel the [Add and Replace sheet](macos-15/32-move-review.png).
   Neither window has an edit and both ZIPs retain their original bytes.
   Paste again and stage the change. Both ZIPs still match their inputs.
3. Save the destination. An independent ZIP reader checks all three names
   and their contents. The source now shows
   [one pending deletion](macos-15/33-cut-removal-staged.png) and still
   has the original bytes on disk. Save the source to finish the move.
   The source ZIP is empty and the destination has not changed.

The same replay verifies that a read-only TAR refuses Paste, that quitting
asks about an edit in a minimized window, and that discarding the edit
leaves no temporary session behind. An unreadable session directory fails
the check.

## Test Archive after Save As

The [sixth paid rehearsal scene](macos-26/08-test-revised-zip.png) comes
from [the original paid capture set](https://github.com/stokaro/arcforge/actions/runs/49656119867/artifacts/16933109398).
It shows the native result sheet and entire window in light appearance on
macOS 26.7.3 (25G342), Apple silicon, at 1,440 × 900 points and 2× scale.
The paid development package was built from `e78f77dca328` and the observer
from `51177c4f9`.

Follow the [Retina rehearsal](../../appstore/screenshots.md#retina-capture-rehearsal).
After extracting `Exhibition Notes.txt`, return to `Design Brief Revised.zip`
and press Command-T. The sheet must identify the revised ZIP and confirm
that both entries are intact. Dismiss the sheet and compare both the original
ZIP and the edited copy with their bytes before extraction.

## Preview and navigate nested archives

The [native replay](https://github.com/stokaro/arcforge/actions/runs/49666705107)
used universal development packages from `3fe946241d6c` and the
[observer at `24b65eb3d`](https://github.com/stokaro/arcforge/blob/24b65eb3d70b461f1f641acd328cad0474a1705b/scripts/capture_macos_settings_activity.swift).
All six jobs passed on macOS 15.8.3 (24H241) on Intel and Apple silicon
and macOS 26.7.3 (25G342) on Apple silicon. The [paid Intel captures](https://github.com/stokaro/arcforge/actions/runs/49666705107/artifacts/16938684561)
below show the original windows with their title bars in light appearance
on a 1920 × 1080 display at 1×.

Run the [Intel verification](../../docs/mac-app-store-setup.md#native-verification-on-intel)
with the `nested-paid` and `nested-unpacker` scenes. The
`app-store-nested` mode creates a synthetic `Fieldwork.zip` in its own
folder and opens it through Launch Services.

1. Select `Observations.zip` and press Command-Down. In the same window,
   select `Greenhouse.txt` and press Space. The [separate preview](macos-15/36-nested-preview.png)
   must display the sentence from the fixture. Press Escape.
2. Go Back, Forward and up to the enclosing archive with Command-Up.
   The original window must show the expected archive at each step.
   Returning to the outer ZIP must restore the selected child.
3. Right-click `Travel.dat` and choose **Open as Archive**. The
   [TAR.GZ inside](macos-15/37-nested-tar-gz.png) lists `Cities.txt`.
   Return to the outer ZIP. [Unpacker Free](../unpacker-free/README.md#inside-an-unencrypted-zip)
   also checks two unsupported children.

The replay compares the original ZIP bytes and the contents of its folder
after navigation and again after Quit. No other file appeared beside it.

## Recover after a refused Save

The [replay](https://github.com/stokaro/arcforge/actions/runs/49674756886)
used the paid universal development package from `3fe946241d6c` and the
[observer at `a27f67adc`](https://github.com/stokaro/arcforge/blob/a27f67adc4962add788c7103b2a7a920b19d202f/scripts/capture_macos_settings_activity.swift).
It passed on macOS 15.8.3 (24H241) on [Intel](https://github.com/stokaro/arcforge/actions/runs/49674756886/artifacts/16941619299)
and [Apple silicon](https://github.com/stokaro/arcforge/actions/runs/49674756886/artifacts/16942649480)
and on [macOS 26.7.3 (25G342)](https://github.com/stokaro/arcforge/actions/runs/49674756886/artifacts/16943560893)
on Apple silicon. The [recovery alert](macos-26/09-recover-zip.png)
shows the original window and system dialog on the last runner, in light
appearance on a 1024 × 768 display at 1×.

Use the `denied-save` scene in [Intel verification](../../docs/mac-app-store-setup.md#native-verification-on-intel).
The `app-store-denied-save` mode works in its own folder under Documents.

1. Open a synthetic `Ledger.zip` and rename its only entry from
   `January.txt` to `February.txt`. Make the enclosing folder read-only
   (mode 0555) while keeping the ZIP writable. Press Command-S.
2. Check that the status says the rename is still staged and identifies
   the retained copy. Quit and choose **Don't Save**.
3. Launch again and cancel recovery. The destination must stay empty.
   Quit and relaunch. Choose **Recover…** and select the empty folder.
4. Verify that only `Ledger.zip` appears there. The recovered ZIP must
   contain only `February.txt`, with the original text and a valid CRC.

The observer compares the source file number, bytes, and folder contents
before Save, after the refusal, after Quit, after Cancel, before choosing Recover, and
after recovery.
The original file remained the only item in its folder throughout.

## New Archive beside its files, and a setting for Quick Look

The packaged development app ran in the App Sandbox on hosted Apple silicon Macs at
1,024 × 768 points and 1× in light appearance. It was built from `9a798b18b`, with
the bundle signed ad hoc ([run](https://github.com/stokaro/arcforge/actions/runs/52117071346)).
The first three pictures are regions of the display with the archive window and its
sheets, the last one is the whole display.

Three files are chosen in the panel, so ArcForge has access to them and not to their
folder. **Create** asks for the folder once. After Cancel nothing is written, and the
page Save says why. After Allow the ZIP is written, and a second archive goes into
the same folder in several parts without a question.

| Scene | macOS 15.8.3 (24H241) | macOS 27.0.1 (26A434) |
| --- | --- | --- |
| Create asks for the folder of the files | [Folder access](macos-15/39-new-archive-asks-for-the-folder.png) | [Folder access](macos-27/39-new-archive-asks-for-the-folder.png) |
| After Cancel the answers are still there | [Page Save](macos-15/40-new-archive-after-cancel.png) | [Page Save](macos-27/40-new-archive-after-cancel.png) |
| The same folder takes a ZIP in several parts | [Page Parts](macos-15/41-new-archive-several-parts.png) | [Page Parts](macos-27/41-new-archive-several-parts.png) |
| "zip" is in **Not archives** in Settings, so Finder shows the ZIP without the preview of ArcForge | [Quick Look](macos-15/42-finder-follows-the-setting.png) | [Quick Look](macos-27/42-finder-follows-the-setting.png) |

For the last scene a copy of the app is signed ad hoc with the entitlements of the
signature for App Store Connect, without the two that a provisioning profile must
allow. Reproduce the scenes on a hosted runner with the App Store variant:

```sh
xcrun swift scripts/capture_macos_settings_activity.swift "$APP" "$OUTPUT" app-store-create
python3 -B scripts/check_macos_store_preview_setting.py --app "$APP" --output "$OUTPUT" --commit "$COMMIT"
```
