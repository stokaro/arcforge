# Mac archive windows

These are original Mac windows from [the second workspace run](https://github.com/stokaro/arcforge/actions/runs/52413464317)
for [#1203](https://github.com/stokaro/arcforge/issues/1203). The clean
checkout used merge `47685b2c53dffc35e6be4fd9f749c3bfb7879711` of
`943324448` with `2b22194e6`. Use the [state index](../../docs/verification/macos-workspace.md)
to find the corresponding interaction and the separate outcome tests.

## B20 and M09 on Apple silicon

The [Inspector replay](../../docs/verification/macos-workspace.md#repeat-on-a-packaged-intel-or-apple-silicon-mac)
at `f7d3336fc` ran against the clean Full direct package from
`33860f24ee7aae1b4e596552594e83332d8717f1`. Run the keyboard driver
with `--workspace-inspector` in a disposable macOS 27.3 (26C62) guest.
Both frames show the entire 1280 × 800 window including native chrome
at 1× on a 1920 × 1080 display in Light appearance.

- [B20, Information](inspector/01-information-macos-27.png). Select
  Guide.txt in Desktop smoke.zip and hide the Inspector. Choose View →
  Inspector → Information using the keyboard. The selected segment and
  checksum sit below the toolbar. Hiding and showing the pane again kept
  this page and the same blue selection.
- [M09, return from Preview](inspector/02-return-macos-27.png). On
  Overview, move from the list to the Inspector with Option-Command-Right.
  Tab twice and press Space. Escape closed the separate Guide.txt preview
  and returned the focus ring to the small button beside the title.
  The selected row, its path and the ZIP bytes stayed unchanged.

The [compact Information page](inspector/03-compact-macos-27.png)
and [return from Preview](inspector/04-compact-return-macos-27.png)
use the clean Full package at `3ad5e6a8de53c53e188017573deea61470a9ffe9`
with the expanded inspector driver on the same guest configuration.
Run `--workspace-inspector` as described in the
[keyboard check](../../docs/development.md#macos-keyboard-check).
Both 900 × 580 point captures include native chrome. The toolbar sends
secondary commands to overflow. The three page segments, the checksum
control, the two archive rows and the selected name fit at this width.
The focus ring stays inside the Inspector.

On the first launch, Tab reached Overview and then Open Preview Window.
On the second, with Keyboard navigation off, it skipped those two stops.
The accessibility action still opened Guide.txt. Escape returned to the
archive list. The replay checked the window identities, selection, ZIP
bytes and restoration of the original keyboard setting. Speech requires
the separate hosted VoiceOver run.

## B12 and B26 on Apple silicon

These Full direct builds opened the generated Field notes.zip in Outline.
Each capture includes the full document and its title bar at 1×. Use the
[keyboard replay](../../scripts/check_macos_keyboard_workflow.swift) with the
[packaged workspace recipe](../../docs/verification/macos-workspace.md#repeat-on-a-packaged-intel-or-apple-silicon-mac).

| Environment and revision | Independent searches | Large List Icons |
| --- | --- | --- |
| [macOS 15.8.3 (24H241)](https://github.com/stokaro/arcforge/actions/runs/52597688935/job/162755413638), Light, 1092 × 666, merge `b28c58ac06b5f9a2dfc091ad50d056ad3bf1c2e3` | [B12](B12-macos-15.png) | [B26](B26-macos-15.png) |
| [macOS 26.7.3 (25G342)](https://github.com/stokaro/arcforge/actions/runs/52597689892/job/162755198817), Dark, 900 × 580, `0ac0384c86763bffdb65ff8bf8ac0a694e6e456f` | [B12](B12-macos-26.png) | [B26](B26-macos-26.png) |

In B12 the toolbar search has focus and the selected row is inactive.
Refreshing Projects added New maps.zip beside Maps.zip. The archive query
stayed at `alpine`. The Inspector retained the full name and color chart
of Alpine lake.png. The narrower Files pane scrolls horizontally. In B26
the list has keyboard focus. Both replays measured a 20 → 36 → 20 point
row pitch while the original selection, preview and ZIP bytes stayed
intact. The narrower toolbar shows More. The separate VoiceOver runs on
26 stopped before Appearance in the longer View menu on this revision.

## M07 on macOS 27

[Hover on the first report](M07-hover.png) shows the whole 900 × 800
window in Light at 1× with 200% UI zoom. The Full debug executable from
`33671a356982c70d7ac18e10184a3739c7552455` ran in the same kind of
temporary bundle and VM as M14 below. Run the [two-screen replay](../../scripts/check_macos_display_moves.swift)
with `--workspace` and the M15 ZIP. After restoring normal icons it
sets the window width and presses Command-= ten times on the 1× screen.

Files had 60.75 layout points. Disclosure arrows remained without the
decorative icons or counts. The status path kept the last component.
The first two rows both read “Report …me.txt”. The tooltip and accessible
help gave the full path of Report number 1. Down switched the Inspector
to Entry 2 and Up restored Entry 1. The preview button remained visible.
The [layout test](../../crates/ui-egui/src/tests/layout.rs) also checks
the two distinct tooltip strings over identical abbreviated labels.
All fourteen steps passed, including returning to normal zoom and moving
the window back to 2×.

## M14 on macOS 27

[The first report with Increase Contrast and Reduce Transparency](M14-contrast.png)
shows the entire 1280 × 800 window in Light at 1×. The selected row has a
white inset outline. The Inspector shows the full name and Entry 1.
The [display replay](../../scripts/check_macos_display_moves.swift) ran on
an Apple silicon VM with macOS 27.3 (26C62), the same ZIP and the two
displays described below. It used the Full debug executable built by
`cargo xtask check` at `722bc7f311f58a170a399c1f6f44a9425e963008`
in a temporary high-resolution app bundle.

The [pixel check](../../scripts/check_macos_workspace_pixels.swift) detected
the outline only with the settings on. It rejected the ordinary frame,
both large-row frames and the earlier Free build with both settings on.
The click and return checks below also passed on this debug build. This
capture does not establish the packaged result or Dark appearance.

[The packaged Full window after a live resize](M14-resized-macos-27.png)
uses the same fixture, display pair and system version with the clean
direct package from `3ad5e6a8de53c53e188017573deea61470a9ffe9`.
On the 1× display, drag the lower right corner up before changing
the settings. The complete window went from 1280 × 800 to 1280 × 731
points. Its height and width stayed fixed through both changes.
The upper left moved from (1812, 117) to (1812, 118) and back. The
selected report, white inset outline and Entry 1 in the Inspector
remain visible. The pixel check detected the outline only on the
contrast frame. Down and Up visited the second report and returned to
the first. All fourteen display steps passed.

The keyboard replay sizes the document through Accessibility. On the
same package, toggling Reduce Transparency reset that programmatic size
to the launch dimensions. Its later frame restoration is separate from
the pointer check above, which never sets the frame during M14.

## M15 on two virtual displays

The [direct Free package](https://github.com/stokaro/arcforge/actions/runs/52573318307)
from clean merge `22c4b17e24d44e50ab090f77ae0e662b917250a8` ran in Light on
macOS 27.3 (26C62), Apple silicon. The [display replay](../../scripts/check_macos_display_moves.swift)
used the M15 steps before the subsequent cleanup and menu timeout changes
in `722bc7f31`. Follow the [two-screen recipe](../../docs/verification/macos-workspace.md#regression-cases)
with `--workspace`. The ZIP contained eight long report names under Documents
and 13 desktop picture files from the guest. The full window, including
the system toolbar and title bar, measured 1280 × 800 points.

| Screen | Rows and panes |
| --- | --- |
| [1920 × 1080 at 1×](M15-large-standard.png) | The first report stayed selected when the row pitch changed from 20 to 36 points. The Inspector measured 424 points. |
| [1512 × 982 at 2×](M15-large-retina.png) | The capture measured 2560 × 1600 pixels. Row pitch stayed at 36 points. The Inspector measured 423.5 points and the toolbar stayed at 52 points. |

On each screen a click four points above the bottom of the second row
showed Entry 2, then Up returned to Entry 1. The first report stayed
selected after moving back and restoring the 20-point pitch. The table
abbreviates the similar names in the middle. The Inspector shows the full
selected name and the text preview. All ten original display checks passed.
This run does not cover physical display cadence or the later M14 outline.

## I02 on macOS 27

[Postcards.zip during preparation](I02.png) shows the whole 1092 × 666
point window with the native toolbar and a Stop button at the bottom.
Run [the keyboard driver](../../scripts/check_macos_keyboard_workflow.swift)
with `--workspace-preparing` in a fresh disposable guest. The fixture
has Cover.txt and 96,000 compressed entries in Cards. Command-Period
stopped preparation, Cover.txt could be selected again and no archive
volume remained mounted. The ZIP matched its original bytes.

The capture used the ad hoc Full debug build of
`8639027716f92ff76c501bd3bb4ed34612df902d` on Apple silicon,
macOS 27.3 (26C62), Light, 1920 × 1080 at 1×. The hosted check repeats
the route on the packaged app.

## I06 on Apple silicon

[A program waiting for Late.txt](finder/03-waiting-macos-27.png)
shows the original 1920 × 1080 desktop of a disposable macOS 27.3
(26C62) VM at 1× in Light. The 1280 × 800 window includes AppKit
chrome. A Quick Look installation notification is visible outside
the document. The [Free package](https://github.com/stokaro/arcforge/actions/runs/52573318307)
came from clean merge `22c4b17e24d44e50ab090f77ae0e662b917250a8`.

Use the [Finder VM recipe](../../docs/development.md#macos-archive-folders)
with this app and `check_macos_finder_folders.py check_long_read`.
The generated Backup.tar.xz stores Late.txt after 2,000,000,000
bytes of Front.bin in one compressed block. The bottom row showed
the name, progress, Stop and Extract. Stop returned a read error
after 2.7 seconds. After a second mount the extraction sheet opened
while the original read was pending. Cancel dismissed the sheet
and that read returned all four bytes, `late`. Eject removed the
mount and the disk image. The test waits for both system operations
and never detaches a device itself.

## Finder previews on macOS 15

The [Full package](https://github.com/stokaro/arcforge/actions/runs/52797709541/job/163427256741)
and [App Store package](https://github.com/stokaro/arcforge/actions/runs/52797709541/job/163451602294)
ran on Apple silicon, macOS 15.8.3 (24H241), Light, at
`16841faccb163c2ed7efa6409dc002aec6d0ad15`. Press Space on each file
in Finder as in the [extension checks](../../docs/verification/macos-workspace.md).
The Full images show the 1024 × 768 pixel desktop with native chrome.
The Store capture shows only the 770 × 523 pixel Finder panel. Its
point bounds match the capture at 1×. The Full report does not give
a separate display scale.

- [I11, Trip Photos.zip](I11.png) shows two folders and Readme.txt.
  The outline took focus. Open in ArcForge started the app with Cold
  Open.zip and the same process kept that file open while receiving
  Warm Open.tar.gz. The 30 Finder scenes matched their expected states
  and recorded closure. This run used Escape to dismiss ordinary previews.
- [I13, Encrypted Names.rar](I13.png) shows a password explanation.
  The extension reported zero rows. The password belongs in the app.
- [I14, Volumes.part01.rar](I14.png) shows Other Volumes Needed even
  with the rest of the set beside it. Previewing a lone first part
  produced the same message and zero rows.
- [I15, Store Preview.zip](I15.png) shows the outline without Open in
  ArcForge. The Store replay verified closure and unchanged bytes.
  The separate Finder open after dismissal and the second Space in
  the Full replay are later checks.

## I17 and I19 on Apple silicon

The [Finder and Spotlight recipes](../../docs/verification/macos-workspace.md#regression-cases)
use a fresh macOS 27.3 (26C62) guest with a clean direct download
in Applications. The first two runs use Full. The captures include native chrome at 1× in Light
appearance. The desktop and Finder sidebar are outside each frame.

- [I17, four inputs](finder/05-share-macos-27.png) shows the 660 × 548
  point draft from `3ad5e6a8de53c53e188017573deea61470a9ffe9`.
  The extension's activation rule accepted file URLs and excluded plain
  text and web links. Share four generated TIFFs from Finder with
  Existing.zip already open. Expand the summary. All four names, sizes
  and types fit above the destination controls. The focused name and
  fixed footer remain visible. Cancel, quit and repeat from Finder.
  Both launches produced one foreground draft. The TIFFs and Existing.zip
  were byte-identical after cancellation.
- [I19, search result](finder/06-spotlight-macos-27.png) shows the
  1280 × 800 point document from the same package in a second guest
  after repeating both Share launches. Spotlight found plain.tar.xz
  by an inner name. Open that result and search for Itinerary.txt.
  The toolbar search field keeps the keyboard and Outline shows the
  matching name under Reports. The Inspector stays on archive properties
  with no implicit selection. Escape restored the other rows. Command-W
  returned the same window to Untitled with the TAR.XZ unchanged.
  The importer check included registration, last-member lookup, temporary
  and protected inputs, changed and deleted archives, and removal. This
  run copied the bundled importer into the guest account. The separate
  K09 and K10 checks exercise the application menu.
- [I19, Free](finder/07-spotlight-free-macos-27.png) shows the same
  1280 × 800 point search in the [Free package](https://github.com/stokaro/arcforge/actions/runs/52635414476)
  at `954369a0b467ccb59fce38d86e0fee1d597017d1`, before the toolbar
  change. Run the Spotlight recipe with the Free importer and a Full
  `afc` for fixture preparation. The [check](../../scripts/macos_spotlight_check.py)
  at `f6c82a0ef` requested indexing of second.tar.xz again. Both
  TAR.XZ files and the ZIP were found. No 7z or RAR names appeared.
  The selected result opened in ArcForge. The original TAR.XZ stayed
  byte-identical. Replacing the second archive changed the search hit.
  Deleting the first removed it. After importer removal only the ZIP
  remained searchable through macOS.

## Finder Services and drops on macOS 15

The [packaged checks](../../docs/verification/macos-workspace.md) used
`f09a89460cd753402e621fdeac44061db05fd9df` on Apple silicon,
macOS 15.8.3 (24H241), Light.

- [I16 Services](I16.png) and the [cold Test result](I16-intact.png)
  are full 1600 × 1200 pixel desktop captures with native chrome. The
  [Free job](https://github.com/stokaro/arcforge/actions/runs/52772847510/job/163342889861)
  did not report the backing scale for these two frames. With ArcForge
  still running, Extract opened the destination panel and Compress
  started one draft for two selected text files. Both were canceled.
  The ZIP bytes and the default handler stayed unchanged.
- In the [App Store replay](https://github.com/stokaro/arcforge/actions/runs/52772847510/job/163357824248),
  Finder [opened the ZIP](I23-open.png) and [I23](I23.png) shows
  the review for Outside.txt. Cancel preserved both inputs. After
  staging and saving, [the archive](I23-saved.png) contains the
  original Kept.txt and the added Outside.txt with their expected
  bytes. The status line reports that macOS denied preservation of
  the original file group. These are 1024 × 684 point document
  windows including the toolbar at 1×.
- The [I24 App Store transfer](https://github.com/stokaro/arcforge/actions/runs/52772847510/job/163357824168)
  checked both pasted files in Finder and then session cleanup.
  That build predates the additional byte comparison after Quit.
  The [next Store replay](https://github.com/stokaro/arcforge/actions/runs/52797709541/job/163451602524)
  at `16841faccb163c2ed7efa6409dc002aec6d0ad15` verified both files again
  after Quit, checked the original Out.zip and found no session copy.

## I18 on Apple silicon

The [Finder replay](https://github.com/stokaro/arcforge/actions/runs/52584098075)
used the packaged App Store edition at
`89bfd6e74f446e393d36ad054ce51c71d15ffb5c`. Both disposable Macs used Light
at 1×. The 1024 × 768 screen captures include the 900 × 440 document
window, Finder, menu bar and Dock. Run the [workflow](../../.github/workflows/probe-p1-outbound-finder.yml)
with `app_store=true`. The [driver](../../scripts/probe_macos_archive_outbound_drop.swift)
uses synthetic ArchiveDrop.zip and LargeDrop.zip.

- [Stop on macOS 15.8.3 (24H241)](finder/01-stop-macos-15.png).
  Drag Large Payload to the open folder and allow access. Stop left two
  complete 1 GiB files and 702,352,928 bytes of Part 3. The two status
  lines name that part and confirm the cancellation. The selected folder
  and its size remain visible. A second drop delivered Guide.txt. The ZIP
  and the stopped folder were unchanged by the second drop.
- [Keep Both on macOS 26.7.3 (25G342)](finder/02-keep-both-macos-26.png).
  Drop Guide.txt on a folder containing a different Guide.txt. Finder
  selects the 12-byte Guide 2.txt beside the 27-byte original. The
  Inspector behind Finder previews the selected member. The narrow
  sidebar search hint fits beside Refresh in both captures.

On both systems the replay verified the bytes after Keep Both and
replacement, including the canceled permission and confirmation steps.
The separate Stop attempt on macOS 26 did not report cancellation in
this run. The Keep Both image covers only the successful collision case.

The [next packaged replay](https://github.com/stokaro/arcforge/actions/runs/52595048321)
at `f27c17f07ca5cf1a4652f197b9ad40d644a61d72` repeated both drops on
the same systems at the same scale. The observer read the Stop button
and progress in one pass. [Stop on macOS 26](finder/04-stop-macos-26.png)
shows both status lines and the selected 4 GiB folder. Two parts were
complete and Part 3 contained 403,339,840 bytes. On macOS 15 the first
part was complete and Part 2 contained 970,470,688 bytes. Each subsequent
drop delivered Guide.txt and preserved the original ZIP and partial files.

## I25 on Apple silicon

These are complete document windows on macOS 27.3 (26C62), 1920 × 1080
at 1×. Use the clean Full direct package from
`3ad5e6a8de53c53e188017573deea61470a9ffe9` and the
[keyboard replay](../../scripts/check_macos_keyboard_workflow.swift)
from `3c3ccebef8f25a4e8228698676eabf2b9496ec2e` with
`--workspace-light` and `--workspace-dark` in separate disposable Macs.
Follow [D01 and I25](../../docs/verification/macos-workspace.md#regression-cases)
in Field notes.zip. Select the three images in Illustrations and press
Share beside Inspector.

- [Light, 1092 × 666](finder/07-share-picker-light-macos-27.png).
  The picker points to Share beside the expanded toolbar. Its header
  identifies Field notes as a ZIP archive. Overview still lists three items.
- [Dark, 900 × 580](finder/08-share-picker-dark-macos-27.png).
  Several commands have moved into overflow. The picker remains attached
  to the visible Share segment and clears the search field.

In both runs the system presented the picker despite AXPress returning
`-25205`. The replay checked the anchor and available services before
pressing Escape. No service was selected. The document, selection,
Inspector page and archive bytes were unchanged.

## N09 and G14 on Apple silicon

The [repeat on both systems](https://github.com/stokaro/arcforge/actions/runs/52597721630)
at `0ac0384c86763bffdb65ff8bf8ac0a694e6e456f` preserved the final write
from the editor and both ZIP entries. The optional Finder application
icon check still failed. The ordinary file opened. Finder delivered the
promised Notes.txt beside the receiver app. The [Dock and receiver
window](../archive-app-drop/README.md) opened the recorded copies.

The [editor handoff replay](https://github.com/stokaro/arcforge/actions/runs/52559621042)
used `21248eec2987a9199ebaf91bb0a39ae944f946f2`. Both disposable Macs
ran the direct debug build with `native-capture`, in Light at 1×. The
1024 × 768 screen captures include the menu bar and native window chrome.
The first archive window measures 900 × 440 points. Recovery opens
the archive across the available desktop.

| [macOS 15.8.3 (24H241)](https://github.com/stokaro/arcforge/actions/runs/52559621042/job/162623094160) | [macOS 26.7.3 (25G342)](https://github.com/stokaro/arcforge/actions/runs/52559621042/job/162623093568) |
| --- | --- |
| ![Busy Notes.txt before Cancel](recovery/15-n09-busy-cancel.png) | ![Busy Notes.txt before Quit Anyway](recovery/26-n09-quit-anyway.png) |
| ![Recovery offered again after Cancel](recovery/15-g14-after-cancel.png) | ![First launch after Quit Anyway](recovery/26-g14-after-quit-anyway.png) |

Run [Archive drops onto apps](../../.github/workflows/probe-arcforge-app-drop.yml)
with `finder_app_icon=true`. The [driver](../../scripts/probe_macos_archive_app_drop.swift)
opens Notes.txt from App Drop.zip in TextEdit and holds a writer on
the working copy. Cancel leaves the document open. After Try Again,
Update in Archive keeps the second edit. On the next quit, choose
Quit Anyway, reopen and write the last line after the recovery prompt
appears. Cancel and reopen once more. Both systems kept that final
line in the private copy and the expected bytes in both ZIP members.

Both alerts name the file. The primary button and both alternatives
fit on separate lines, including the longer temporary storage warning.
The archive remains dimmed, with both rows visible. A separate drop
on the receiver's icon in a Finder folder left Notes.txt beside the
receiver. This failed both overall jobs, as recorded in their logs.

## Selection, edits and recovery

[Native capture](https://github.com/stokaro/arcforge/actions/runs/52413464317/artifacts/18100298455)
ran on a hosted Apple silicon Mac with macOS 26.7.3 (25G342), eframe
Metal, a 1600 × 1200 display at 1× and the AppKit shell. The build was
`cargo build --locked --target aarch64-apple-darwin -p arcforge --features native-capture`.
The original window PNGs include native chrome and attached sheets.
All are 1280 × 800 points in Light appearance except where noted.

On a disposable hosted Mac, set `ARCFORGE_CAPTURE_TEXTEDIT=1` and
`ARCFORGE_VERIFY_OUTLINE_SCROLL=1` and run
`cargo xtask gui-capture --target aarch64-apple-darwin --directory "$out"`
in a fresh output directory. The capture creates `workspace-demo.zip`
with [the image fixture](../../scripts/generate_ui_fixture.py) and
`--images`. The scene numbers refer to `capture-run.json`. The source
revision and native frame digests were checked before copying the files.

| Scene | Action and visible result |
| --- | --- |
| [01 · Image](01-image.png) | In scene 02, rename Guide.txt and select Photos/Color-study.png. Wait for all nine tiles. The inactive window shows the path and one count beside it. The status shows the edit and verification. |
| [02 · Compact](02-compact.png) | In scene 61, narrow the window to 900 × 800 with Guide.txt selected. The toolbar overflows and the preview action stays beside the title. The path shortens before the filename. |
| [03 · Staged changes](03-staged.png) | In scene 41, switch to Dark, show only staged changes and select README.txt. The edited dot, move, new folder and copy survive filtering. The text preview and the 226-byte total refer to the highlighted item. |
| [04 · Source conflict](04-source-changed.png) | In scene 30, stage a deletion in workspace-save.zip, change the file outside the app and request Save. The Reopen banner and the pending deletion remain. The run separately verified that the external bytes survived. |
| [05 · Damaged entry](05-damaged.png) | In scene 46, test Damaged.zip, a copy with a byte inverted in Documents/Guide.txt. Wait for one damaged member and 13 intact members. The sheet offers Select Damaged Entries. The [selection test](../../crates/ui-egui/src/tests/testing.rs) checks what happens after that choice. |
| [06 · Password retry](06-password.png) | In scene 81, open a copy of the [encrypted RAR fixture](../../tests/fixtures/rars/rar50/header_encrypted.rar) and enter a wrong password. The retry has an empty focused secure field. Remember is unchecked. |
| [07 · Background work](07-operations.png) | In scene 120, select Documents with two operations active. The path strip shows one folder and 615 B. The status strip has a separate operations control and two pending edits. The progress indicator varies by frame. |

The wide outline leaves roughly half the window to the archive. The
system font, row stripes and separators remain distinct at 1×. The
inactive selection in 01 is gray. The active selection in 03 is blue.
In 02 the middle pane is about 284 points wide. The modified date is
partly visible at the scrolling edge. The shorter toolbar title and
intermediate path components leave room for the member name. Neither
the count nor the small metadata text overlaps the image or its action.

## Packaged keyboard run

[08 · Outline in Dark appearance](08-outline-dark.png) is from the
[direct package replay](https://github.com/stokaro/arcforge/actions/runs/52413464317/job/162131163433)
on macOS 15.8.3 (24H241), Apple silicon, 1024 × 768 at 1×. The capture
includes the entire 1024 × 684 window. The runner built and verified
the full direct download using `cargo xtask package` and
`cargo xtask verify-package`, both with `--target aarch64-apple-darwin`.
The [integration script](../../scripts/check_macos_full_integration.sh)
creates Field notes.zip with [the workspace fixture](../../scripts/macos_workspace.py).
In Outline, press Down to Illustrations, Right, then Down. The selected
Alpine lake.png row, nine tiles, path and 7.6 KiB count agree. The
rightmost Kind column is partially visible at the edge.

Only the first step passed in this run. The next assertion expected the
leaf name in List, which exposes the full path. The earlier capture also
showed that the app restored its own frame. The revised driver requests
the two sizes through Accessibility and checks them before capture.
The images here do not establish later keyboard steps, Intel behavior,
VoiceOver speech or motion cadence. This change targets only macOS.

## Restoring purchases and keeping Pro on macOS 27

The [local store job](https://github.com/stokaro/arcforge/actions/runs/52746100089/job/163265137256)
ran the packaged `app-store` variant and driver at
`517a925a53a658df7efdc1d1ab1720cd847b046e` on macOS 27.0.1 (26A434),
Apple silicon, Light, 1024 × 768 points at 1×. Run
[the purchase replay](../../scripts/check_macos_store_purchases.py)
with Xcode's test store. These are native windows including title bars.
All prices and dates come from that store and machine.

| Frame | Size in points | What to check |
| --- | --- | --- |
| [L12](L12.png) | 720 × 570 | Restore an empty account. The message above Restore Purchases distinguishes an empty result from a failed check. The trial remains available. |
| [L13 with a trial](L13-trial.png) | 720 × 529 | Buy Pro with 75 seconds left in an Ultimate trial. Pro shows Bought. The original deadline and the level retained afterward fit below the cards. |
| [L13 after expiry](L13.png) | 720 × 457 | Keep the same window open through expiry. At 77.3 seconds the trial message was gone, Pro still showed Bought and the upgrade still cost the difference. |

This run does not establish production account behavior or access to an
already open Ultimate document after expiry.

## Levels and Unpacker on macOS 15

The [packaged tests](https://github.com/stokaro/arcforge/actions/runs/52729770704)
used `3e547242f71555584a1c39b081c5e746ca30274d` for the apps and drivers.
The hosted Apple silicon Macs ran macOS 15.8.3 (24H241) at 1024 × 768
points and 1×. Use `cargo xtask package` and `cargo xtask verify-package`
with `--target aarch64-apple-darwin` and the appropriate variant.
Frames include native chrome. Light appearance unless marked Dark.

Run [the purchase replay](../../scripts/check_macos_store_purchases.py)
with the `app-store` package and Xcode's local store on a disposable Mac.
The dates and prices belong to this test. The host checks transactions
and grants separately from the visible cards.

| Frame | Size in points | What to check |
| --- | --- | --- |
| [L02](L02.png) | 1024 × 716 | Open Field Data.rar at Free. The alert names Pro and offers a trial. The capture includes the menu bar and edge of the Dock. |
| [L03](L03.png) | 720 × 536 | Follow the offer. The Pro card has a blue border, the trial has a separate button and the terms explain what happens at expiry. |
| [L04](L04.png) | 720 × 480 | Start the trial. A local date and time replace the trial button. |
| [L06](L06.png) | 720 × 536 | After a declined upgrade, reopen the window. Pro remains bought and only the difference is offered. |
| [L07](L07.png) | 720 × 475 | Relaunch after buying Ultimate and restore it. Both cards show Bought and the confirmation fits above Restore Purchases. |
| [L08](L08.png) | 720 × 493 | With Pro owned, inject the test store network failure. The unavailable price and Try Again leave ownership clear. |
| [L09](L09.png) | 720 × 568 | Refund the base while retaining the upgrade. Pro features remain available and the offer names the missing base. |

Use the `unpacker-free` variant for the `unpacker` scene in the
[capture driver](../../scripts/capture_macos_settings_activity.swift).
Compare the [empty document](L15.png) with [Trip Photos.zip in Dark](L16.png),
both 1024 × 681. The referral below the drop target disappears. The
Inspector shows the selected text and the archive stays read-only.
The [File menu](L17.png) crop includes the system menu bar and measures
760 × 420. Create Archives with ArcForge is separate from Open.
Continue with [protected documents](#unpacker-and-protected-documents).

## Repeated upgrade request

[09 · Request already sent](09-already-requested.png) is the
[L05 purchase replay](https://github.com/stokaro/arcforge/actions/runs/52413464317/job/162144075169)
on macOS 27.0.1 (26A434), Apple silicon, 1024 × 768 at 1×. The native
window in Light appearance measures 720 × 570 points including its title
bar. The same source revision was built with
`cargo xtask package --target aarch64-apple-darwin --variant app-store`
and checked with the matching `verify-package` command.

Use the [local test store](../../scripts/check_macos_store_purchases.py)
on a disposable runner. Buy Pro, enable Ask to Buy, request the upgrade
twice and wait for the information icon. Pro alone shows Bought. The
message fits above Restore Purchases without covering the trial or price.
The host counted exactly one pending request. It then approved the request
and verified both purchases. Both cards reflected ownership in the open
window. The later confirmation sheet test failed before it could cancel.
The prices belong to Xcode's test store.

## Five views and document previews

The [third workspace run](https://github.com/stokaro/arcforge/actions/runs/52418862237/artifacts/18102608968)
used a verified direct package at `5695992e0ba7440d19f90c56701caa9219c8ff4d`
on macOS 26.7.3 (25G342), Apple silicon, 1×. Run the
[packaged route](../../docs/verification/macos-workspace.md#repeat-on-a-packaged-intel-or-apple-silicon-mac)
on a disposable runner. These unmodified captures include each AppKit
window's chrome. The full-screen viewer has no visible title bar.

With Field notes.zip, the Light run used 1092 × 666 points on a 1280 × 960
display. Expand Illustrations, select Alpine lake.png and run the five
view commands. The AX row, path and count agreed with the Inspector.
The pixel check found the nine expected tiles in each of the five views.

| Window | Reproduction and observation |
| --- | --- |
| [B02](B02.png) and [B02 in Dark](B02-dark.png) | Use Outline. The dark frame is 900 × 580 on a 1024 × 768 display with Reduce Motion. At both widths the path ends in Alpine lake.png. The last visible column can be clipped at the right scroll edge. |
| [B04](B04.png) | Press Command-1. The selected row shows the full path in List. |
| [B05](B05.png) | Press Command-3. Columns selects the parent folder and highlights the member in the next column. |
| [B06](B06.png) and [B07](B07.png) | Press Command-4, then Command-5. The same image stays selected through Icons and Flat List. |
| [M04](M04.png) | Return to Outline with Command-2 and hide both side panes. The active selection spans the table. The status shows the same 7.6 KiB. |
| [C10](C10.png) | Restore both panes. Space shows a 780 × 572 window. The selected row returned at the same vertical coordinate after Escape. |
| [C11](C11.png) | Choose Browse Images in Full Screen and press Right. Blue hour.png fills the viewer at 1280 × 960 with a white marker on the left. |
| [D01](D01-selection.png) | Escape twice, move up, then Shift-Down twice. The count, total and filenames agree with all three visible thumbnails. The window had unexpectedly grown to 1280 × 800. |

The frame change after full screen also clipped the Dark window, so the
Dark run stopped before the range selection. This run predates the fix
for the document frame. Pointer, speech and exit checks failed separately.

The [document replay](../../scripts/check_macos_workspace_documents.sh)
passed in four independent processes. On the original 1024 × 768 desktop,
both 780 × 572 Light preview windows keep the document below the controls.
[Pages.pdf](large-pdf.png) shows the first red page of the stored PDF with
a 120 MiB middle page. [Note.rtf](formatted-rtf.png) preserves the red
heading and italic text. The replay checked Hex and the return to formatted
content, resizing and cleanup. A separate relaunch checked the saved viewer.

## Editing an archive changed by another writer

[The packaged run](https://github.com/stokaro/arcforge/actions/runs/52426635218)
used `28c962eee1fd71d80717617ab8d2a1e456ac743a` with the native AppKit
shell and Metal on two hosted Macs. These original 1× frames include
the title bar and sheets. The Light windows measure 944 × 628 on
[Apple silicon](https://github.com/stokaro/arcforge/actions/runs/52426635218/artifacts/18106694794)
with macOS 26.7.3 (25G342) at 1024 × 768 and 1174 × 700 on
[Intel](https://github.com/stokaro/arcforge/actions/runs/52426635218/artifacts/18107518128)
with macOS 15.8.3 (24H241) at 1920 × 1080.

Run the [packaged workflow](../../scripts/check_macos_full_integration.sh)
on a disposable Mac with the workspace checks enabled. The
`--workspace-save` pass creates a fresh Field notes.zip using the
[fixture generator](../../scripts/macos_workspace.py).

| Step | Evidence |
| --- | --- |
| [G03](G03.png) and [G04](G04.png) | Press Return on Alpine lake.png, rename it to Braies.png and show only staged changes. The path and count agree with the highlighted row. |
| [G05](G05.png) | Undo the rename. The highlighted row returns to Alpine lake.png. The inspector still asks for a selection after both the edit and Undo. |
| [G07](G07.png) and [Intel](G07-intel.png) | Redo, append a member outside ArcForge and press Command-S. The bar explains why Save stopped. The staged name stays visible. |
| [G07 Revert](G07-revert.png) | Choose Reopen and cancel the attached confirmation. Preserve the other writer's ZIP before restoring the fixture and using Save As. |
| [H01](H01.png) and [Intel](H01-intel.png) | Reopen Revised.zip and press Command-T. Both alerts report 89 intact entries. The independent ZIP comparison also passed. |

[D01 on Intel](D01-dark-intel.png) shows the separate Dark keyboard
pass with Reduce Motion. After returning from full screen, extend the
selection with Shift-Down twice. The 900 × 580 window shows three
thumbnails and a matching total. The table leaves little space for
the last column. This frame predates the pane sizing change. The same
full-screen return failed on Apple silicon in this run.

## Empty second window

[A01 · Compact window](A01.png) comes from the
[packaged workspace run](https://github.com/stokaro/arcforge/actions/runs/52441937440/job/162226864249)
at `3093cb04cf2085a83416dcf386d8d8d26b6189c1`. The hosted Apple silicon
Mac ran macOS 26.7.3 (25G342) in Light appearance, 1024 × 768 points at
1×. The full direct package ran the `--workspace-documents` route from
[the integration script](../../scripts/check_macos_full_integration.sh).
Open Field notes.zip, select Alpine lake.png, press Option-Command-N
and resize the new window to 900 × 440 points.

The capture includes the native title bar. Both actions fit below the
drop target, the Inspector is empty and the toolbar keeps Search visible
beside overflow. The driver verified two enabled AppKit buttons inside
the measured frame. The subsequent M13 attempt showed the right archive
but did not select its row. This capture covers only the empty window.

## Reopening, reviewing paths and switching windows

These are unmodified frames from the full direct package in Light
appearance at 1× on a 1024 × 768 point display. Use the
[integration script](../../scripts/check_macos_full_integration.sh) and
[synthetic ZIPs](../../scripts/macos_workspace.py). Paths under
`/private/tmp/ArcForge.*` identify a fresh disposable fixture directory.

The [macOS 26.7.3 (25G342) Apple silicon run](https://github.com/stokaro/arcforge/actions/runs/52448638260/job/162249022700)
used `680adedb51c723119c6c057e9b09640ca1dd0f32`. The opening and
extraction frames include the title bar of the 944 × 628 window.

| Route and frame | What to check |
| --- | --- |
| `--workspace-opening` · [A09](A09.png), [A11](A11.png) | Select Alpine lake.png. Open Protected.7z with a wrong password, then cancel. The empty retry field has focus and Keychain remains unchecked. Open Partial.zip. Both questions keep the previous image and row behind the sheet. |
| [A17](A17.png) | Cancel once, open Partial.zip again and scan. The result reports 89 recovered entries and read-only access. The count sits below the warning. |
| `--workspace-extract` · [D03](D03.png), [D06](D06.png), [D07](D07.png) | Select three images and choose Projects. Show All lists the destinations and two decisions. Keep both versions of Alpine lake.png. One choice remains. |
| [D08](D08.png), [D09](D09.png) | Choose Replace if newer for Blue hour.png. After review, create a directory at First light.png. The two prior decisions remain and only one new decision appears. Scroll to inspect the last path. Both Cancel and completion passed independent file checks. |
| `--workspace-batch` · [F20](F20.png) | Add Rain.txt and Route.csv. Advance to Save and choose one archive for each item. The 660 × 516 sheet shows the destination, switch and separate actions. The replay checked both free names in Finder and compared the two ZIPs with their inputs. |

The [macOS 15.8.3 (24H241) Apple silicon replay](https://github.com/stokaro/arcforge/actions/runs/52448635390/job/162249129224)
used merge `d2afa40ecd199bebb56c183a0ded06ab9475d8fe`.
Run `--workspace-documents` and open another Field notes.zip in a
900 × 440 window over the first. [M13](M13.png) shows its own selected
ZIP. The compact title truncates the parent. [N02](N02.png) shows both
full titles and the active checkmark. [A20](A20.png) shows both recent
paths. These three frames include the menu bar and both documents.
Close the second window and move its ZIP. [A14](A14.png) shows the
944 × 628 first window with Locate, removal and Cancel. The replay
confirmed that only the missing recent was removed.

These runs still failed the full-screen return check. On macOS 26 the
second list also failed to select its entry. The macOS 15 document
sequence above predates the additional Archive menu readiness check.

## Completed extraction and batch conflicts

The [Apple silicon replay](https://github.com/stokaro/arcforge/actions/runs/52461914408/job/162292613041)
ran the full direct download at `54fabddae1347da1373c97b6359de2ea9f730024`
on macOS 26.7.3 (25G342) in Light appearance at 1× on a 1024 × 768
point display. These frames include the window chrome. Use the same
integration script and synthetic inputs as above.

- Run `--workspace-extract` through D09. In [Activity](E11-report.png)
  the 720 × 512 window shows the completed operation, with its source
  and destination below the table. The report and Finder selection
  agreed on Alpine lake 2.png, Blue hour.png and First light 2.png.
  Cancel Clear Log once, then confirm. The [cleared log](E11-cleared.png)
  has an empty detail area and disabled actions. Both the extracted files
  and the source ZIP passed the independent file comparison.
- Run `--workspace-batch` with the two folders and four inputs. Check the
  [Save page](F20-four.png) at 720 × 516. The footer has room for all
  four buttons and the summary scrolls. In the [conflict alert](F21.png)
  both names are visible and the footer no longer reports a check in
  progress. This run failed to return to Save after pressing Cancel.
  Neither frame demonstrates the final batch or its Finder action.

## Preview, output selection and two open archives

These captures come from the [Apple silicon replay](https://github.com/stokaro/arcforge/actions/runs/52468550913/job/162314407571)
at [7591e7bce](https://github.com/stokaro/arcforge/commit/7591e7bce1ae208b6b401b9d0824c0512d2d87df).
Run `scripts/check_macos_full_integration.sh` on a disposable hosted
Mac with the full direct download. The host used macOS 26.7.3 (25G342)
in Light at 1×. The tests use the generated ZIPs, images and batch inputs
from [macos_workspace.py](../../scripts/macos_workspace.py) in a temporary
directory. The regular screen measured 1024 × 768 points. The larger
preview run used 1280 × 960 points.

| Route and frame | Observation |
| --- | --- |
| `--workspace-light` · [C11](C11.png) | Enter full screen and advance to Blue hour.png. This is the entire display with chrome hidden. Escape twice returned to the original archive frame and row. The viewer controls still occupy two short rows. |
| `--workspace-extract` · [E08](E08-finder.png) | Show the completed extraction in Finder. The listing region shows three selected outputs and two unselected preexisting items. |
| `--workspace-batch` · [F24](F24.png) and [Finder](F24-finder.png) | Create four archives, cancel one conflict and resume with Keep Both. The result sheet wraps two paths. The Finder listing region shows both numbered names and the two other outputs selected. |
| `--workspace-save` · [G25](G25.png) | Rename Alpine lake.png to Blue hour.png. The field retains the proposed name. The inspector still identifies the original. The refusal appears at the bottom of the window. Escape and correction both passed. |
| `--workspace-nested` · [G12](G12.png) and [G13](G13.png) | Rename README.txt inside Delivery.zip’s child. The full display shows the separate Save panel. The parent then shows the staged replacement. Its status line truncates at this width. The test checked Undo, Redo and both files after saving the parent. |
| `--workspace-transfer` · [G24](G24.png) | Cut Instructions.txt and switch to Field notes.zip. Both windows and the Documents destination appear on the full display. This run stopped on the next switch to the edited destination. The frame demonstrates the proposed copy only. |

G13 and G25 include the 944 × 628 window and its native chrome. The
735 × 384 Finder regions exclude the sidebar and toolbar. These frames
document individual steps. The job failed the G24 switch described above.

## Saving between documents and reviewing archive commands

These [Apple silicon captures](https://github.com/stokaro/arcforge/actions/runs/52485878866/job/162371623354)
use [b8512d3df](https://github.com/stokaro/arcforge/commit/b8512d3df0b0bdcdb82d0564063effe7b126af11),
macOS 26.7.3 (25G342), Light, 1024 × 768 points at 1×. Run the packaged
workspace job with `workspace=true`. The four groups below passed.
The same job failed the separate G28 relaunch. The menu and transfer
captures show the full display. The other frames include the 944 × 628
window with its native title bar and toolbar.

| Replay with the synthetic archive | Observation |
| --- | --- |
| `--workspace-transfer` · Delivery.zip and Field notes.zip | After verifying the destination, the source shows [one pending deletion](G24-staged.png). [Undo](G24-undo.png) brings Instructions.txt back. The two Window menu switches and both file comparisons passed. |
| `--workspace-tools` · Workshop.zip | Start a 7z conversion. [Neither box](H05.png) and [one box](H05-partial.png) leave Convert disabled. [Both approvals](H05-approved.png) enable it. The two choices stay in view when the explanation scrolls. [Portable Cleanup](H06.png) separates one verified removal from four uncertain entries. |
| `--workspace-names` · Headings.zip | [Conflicting headers](H24.png) leave Apply disabled. [Choosing the local name](H24-local.png) changes the proposal to South.txt. The header details scroll at this height. The choice and both paths remain visible together. |
| `--workspace-names` · Postcards.zip | Inspect [CP850](H07.png), [review the UTF-8 headers and comment](H08-review.png) and open [Routes.zip](H08-saved.png). Both names fit. The trailing column is partly outside the compact list beside the inspector. |
| `--workspace-listing` · Field list.zip | Rename Pairs to Plums and open [Export Listing](H14.png). The format submenu opens next to Selection. Left returns to Selection. Escape closes the menu and retains the edit. The selection CSV had two records, the current view text file two and the full archive CSV four. |

## Quick Look outline

[I12](I12.png) is the extension controller at
[9561646c8](https://github.com/stokaro/arcforge/commit/9561646c8e0de39336af1a45c80dbf30f8b2e490)
on macOS 27.3 (26C62), Apple silicon, Light. Follow the
[offscreen replay](../../docs/verification/macos-workspace.md#regression-cases)
with Trip Photos.zip. The 760 × 480 point client area is rendered at 2×.
It excludes Finder, the panel title bar and the host process. The button
to open the archive is inactive outside the containing application.

Trip Photos and Beach stay open. The 10-byte readme.txt remains selected
below the 6-byte one. Name stays visible when Packed Size appears. Both
size columns fit, the dates use the local short format and the footer
shows all 11 items after the hidden folders appear. Nine rows are visible
because those two folders are collapsed. This run exercises AppKit's
recursive expansion and header action logic. It does not simulate mouse
tracking in Finder or provider election.

## Recovering a verified save on relaunch

The [packaged Apple silicon replay](https://github.com/stokaro/arcforge/actions/runs/52501036807/job/162422952660)
used merge `08abb36a289fa93cd69075433c38d199d38f70c0` of `cec8c1460` into
`7a612e568`. The hosted Mac ran macOS 15.8.3 (24H241) in Light on a
1024 × 768 point display at 1×. [G28](G28.png) shows the whole 944 × 628
point window, including the native toolbar and confirmation sheet.

Run `scripts/check_macos_full_integration.sh` with the full package on
a disposable hosted Mac. The `--workspace-recovery` route uses the
synthetic Field notes.zip. Interrupt a save after verification. Relaunch
with the same document. Its title and 89-entry inspector remain visible
behind the question, which names Revised.zip and keeps the existing file
in place. All three actions fit. Recover has the blue accent and
Discard is marked in red.

Cancel deferred the offer. Recover produced Revised (recovered 2).zip
with all 89 expected entries while preserving both existing files.
Discard removed only the next unpublished save. The replay checked the
source bytes and required one document on relaunch.

## Read-only archive folders

The [packaged workspace job](https://github.com/stokaro/arcforge/actions/runs/52501035806/job/162422747308)
ran on Apple silicon at [cec8c1460](https://github.com/stokaro/arcforge/commit/cec8c14603bfaefe1758bdc452701cf1c53cb16c)
on macOS 26.7.3 (25G342), Light, 1024 × 768 points at 1×. On a disposable
hosted Mac, run the packaged workflow with `workspace=true`. The
[folder replay](../../scripts/check_macos_workspace_folders.sh) uses
Photos.zip, Replacement.zip and Portfolio.zip. The 1024 × 677 frames
include the document title bar and toolbar. The two Finder crops show
only the 920 × 404 file area.

| Action | Observation |
| --- | --- |
| I01, [I03](I03.png), [I04](I04.png) | Finder lists One.txt and Two.bin. Close the window and choose Show in Finder. The mounted image is the same. Both menu commands fit beside the archive name. |
| [I07](I07.png) | A reader holds Two.bin. The sheet names the reader and explains forced ejection. Cancel leaves the files readable. Close the reader, then Try Again ejects the folder. |
| [I08](I08.png) | Replace Photos.zip. The old handle rejects a read on the original image. The bottom bar offers Open New Version and Dismiss. Opening the new version gives a different image with the two expected members. |
| [I09](I09.png) and [Finder](I09-folder.png) | The archive list shows Private.txt and Public.txt. Finder shows only Public.txt. The status identifies one omission and recommends Extract. |
| [I05](I05.png) | Eject Photos.zip with Portfolio.zip still open. The latter remains readable. Ejecting it leaves no test mounts. The replay compares both source files with the expected bytes. |

The same job verified [I12](I12.png) with the controller at 2× and
reported nine visible rows for eleven items. That earlier frame predates
this hosted run. The controller exercise does not cover Finder activation.

## Folder access in the Mac App Store build

The [extraction job](https://github.com/stokaro/arcforge/actions/runs/52501036807/job/162439213886)
used merge `08abb36a2` of `cec8c1460` into `7a612e568`. Both the replay
and the package reported the same commit. The hosted Mac ran macOS
15.8.3 (24H241) on Apple silicon in Light at 1024 × 768 points and 1×.
[I10](I10.png) is an 804 × 383 pixel crop of the menu bar and document,
including the title bar and the native File menu.

Run the `app-store-extraction` scene in
[`capture_macos_settings_activity.swift`](../../scripts/capture_macos_settings_activity.swift)
on a disposable Mac. Open the sample ZIP and hover over **Open as Folder
in Finder**. The command is dimmed. The tooltip fits on three lines and
explains that browsing and extraction remain available. **Quick Look**
remains in File and **Archive Folders** is absent. After dismissing the
menu, Cancel preserved both the source and destination. Confirming
extraction produced Documents/Readme.txt and Notes.txt.

## Unpacker and protected documents

The [Unpacker replay](https://github.com/stokaro/arcforge/actions/runs/52532817119/job/162530609149)
reported the same source in the app and the test, merge `c8aa22395`
of `ac1e89d49` into `3cdd92536`. The hosted Apple silicon Mac ran
macOS 15.8.3 (24H241) at 1024 × 768 points and 1×. Run the
`unpacker` scene in [the capture driver](../../scripts/capture_macos_settings_activity.swift)
with the verified Unpacker package on a disposable Mac.

| Frame | What to check |
| --- | --- |
| [L18](L18.png) | Dark, 1024 × 716. The native alert identifies an encrypted ZIP. It names Free, offers an optional App Store link and asks for no password. |
| [L19](L19.png) | Light, 1024 × 716. The dialog identifies Postcards.zip as RAR, names Pro and Ultimate and keeps OK as the default. The separate KWAJ test has no referral. |
| [L20](L20.png) | Light, 1024 × 681. The Inspector explains why the encrypted Overview.pdf cannot be previewed. The link underneath is visible at this width. |
| [L20 in Hex](L20-hex.png) | The same window, selection and geometry after activating the link. The verified bytes start with the PDF signature. The replay extracted only Overview.pdf and compared it with the original. |

The first two frames include the menu bar, title bar and modal sheet.
The last pair includes the document title bar and toolbar. The screenshots
use synthetic archives. The run compared all source archives before and
after the 121 recorded steps.

## B01, B03, B08 and B13 to B15 on macOS 27

Use [Field notes.zip](../../docs/verification/macos-workspace.md#reproduce-the-first-route)
with the [keyboard driver](../../scripts/check_macos_keyboard_workflow.swift).
These are separate runs of the ad hoc Full direct package from
`601cea8e5a67ef2cb5a511dcf6d32dfde7a2f269` on Apple silicon in a
disposable macOS 27.3 (26C62) guest, Light, 1920 × 1080 at 1×.
The document captures include the native title bar and measure 1092 × 666
points. The menu captures show the system menus at their original size.

| Replay | Observed behavior |
| --- | --- |
| `--workspace-files` at `c66e7ddfb` | [Projects](B13.png) offered Refresh Folder. Finder revealed the folder and then the original ZIP. [The open ZIP](B14.png) offered Show Archive Info, which [cleared the selection](B14-info.png). |
| Pending changes and unpinning | Rename and Move to Trash each asked [whether to save](B14-save.png). Cancel kept the deletion staged. One Undo restored the member. [Unpin Folder](B13-unpinned.png) removed the pin. Both ZIPs still matched their input bytes. |
| `--workspace-context` at `9079b9de6` | [View](B03.png) marked Outline while Icons was highlighted. Escape kept the selected image. After clicking the space below the rows, [the Inspector](B01.png) showed the archive. Command-R offered Extract Archive. Cancel returned to the list without a selection. |
| `--workspace-columns` at `9079b9de6` | [View > Columns](B08.png) kept Name checked and disabled. A manual resize from 170 to 148 points survived relaunch. Auto Size Columns restored 170 points with Alpine lake.png still selected. |
| `--workspace-help` at `9079b9de6` | The [Archive menu](B15-archive.png) showed Shift-Command-R for Extract Selected. The [Help search](K05.png) found that command. Escape left the selection and queries unchanged. Return on the [single result](K05-selected.png) opened a destination panel, which the check canceled. |

The pointer rested over the Files rows when the menus and the save
question opened. No path hint covered the menu, archive list or panel.
The [keyboard tests](../../crates/ui-egui/src/tests/keyboard.rs) verify
the refresh target independently of automatic directory updates.

## B18, J14 and J24 on macOS 27

Run the [keyboard driver](../../scripts/check_macos_keyboard_workflow.swift)
from `a7d1a720d` with `--workspace-filter` and
[Field notes.zip](../../docs/verification/macos-workspace.md#reproduce-the-first-route).
These captures show the Full direct package from
`2d20ebd65570f028271ad7965fe749525c7aac5b` with ad hoc signing
on Apple silicon in a disposable macOS 27.3 (26C62) guest, Light,
1920 × 1080 at 1×. Both the 640 × 772 point filter window and the
1092 × 666 point document include the native title bar.

| Step | Result |
| --- | --- |
| [B18 · Preview](B18.png) | The three matching paths appear in the preview. Escape left README.txt selected. |
| [J14 · Select](J14-selected.png) | The archive search field changed from `readme` to empty. The list regained focus with exactly the three PNG files selected. |
| [J14 · Delete](J14-staged.png) and [Undo](J14-undo.png) | Canceling the extraction plan left Projects unchanged. Delete staged three removals. One Command-Z restored the folder and all three matches in the preview. |
| [J24 · Invalid size](J24.png) | The field explains why `-1` is invalid. All three actions are disabled. Reopening kept the draft. |
| [J24 · Correction](J24-corrected.png) and [Start Over](J24-reset.png) | Only Alpine lake.png exceeded 2 KiB. Start Over restored the saved PNG illustrations rule and all three paths. |

The replay compared the ZIP and Projects against the initial fixture.
This capture predates the follow-up changes to discard queued archive
queries and wait 250 ms after an archive edit or rule change.

## C21 to C23 and C26 on macOS 27

Run the [document modes](../../scripts/check_macos_workspace_documents.sh)
on a disposable Mac with the [generated PDFs and RTF](../../scripts/macos_workspace.py)
in matching Stored ZIPs. The guest ran macOS 27.3 (26C62), Apple silicon,
Light, 1920 × 1080 at 1×. The clean ad hoc Full direct build came from
`ef129ca821885ae40df563fc9ae321d2feacb003`. The [driver](../../scripts/probe_macos_embedded_pdf.swift)
captures the preview window with its native title bar at 780 × 572 points,
or 652 × 476 after resizing.

- [Quick Look](C21.png) shows Pages.pdf beside Hex. [Use Built-In Viewer](C22.png)
  in the resized window kept that window and removed the private file.
  Turning off system previews in Settings also persisted on
  [the next launch](C22-relaunch.png).
- [Formatted RTF](C23.png) shows the heading and emphasis. Text and Hex
  remain available. The read-only copy matched all 253 original bytes.
- [Reload Quick Look](C26.png) is available after preparing the large PDF.
  A new native view replaced the old one in the same window, using the
  same read-only file. [Hex](C26-bytes.png) returned to byte offset 4096
  on page two. All 256 rows matched the next 4096 original bytes on three
  visits. Moving between tabs did not replace the viewer. The [smaller
  window](C26-resized.png) still showed the red page. Closing released
  the file and returned focus to the archive. The first page rendered
  before Reload here. This run does not demonstrate recovery from an
  actual system viewer timeout.

## C26 after a source change

The [document replay](../../scripts/probe_macos_embedded_pdf.swift)
with `--large-change` used the ad hoc Full direct debug build from
`79de304b9698d216683ea2828520096484af196a` on a disposable Apple silicon
Mac running macOS 27.3 (26C62). These are native 1280 × 800 windows
including the title bar in Light at 1× on a 1920 × 1080 display.

1. Prepare the large Pages.pdf, reload it and switch between Quick Look
   and Hex. On the third visit to Hex, replace the open copy of Pages.zip
   with the generated Note.zip and choose Next. [The archive window](C26-change.png)
   keeps the previous listing, warns that the file changed and offers
   Reopen. The preview closed, the viewer detached and the private PDF
   disappeared.
2. Choose [Reopen](C26-reopened.png). The window ID stayed the same.
   The listing now contains Note.rtf (253 bytes) and the stale warning
   is gone. The working ZIP matched Note.zip and both fixtures kept
   their original bytes.

## C24 and C25 on macOS 27

The ad hoc Full direct build from `8b7a9ab0a667b4f7595c97665202555995f5b8db`
ran on a disposable Apple silicon Mac with macOS 27.3 (26C62), Light,
1920 × 1080 at 1×. The native Preview window including its title bar
measured 780 × 572 points. Make the [document fixtures](../../scripts/macos_workspace.py)
in a fresh directory, then run the [document driver](../../scripts/probe_macos_embedded_pdf.swift)
with `--large-stop` inside `large` using the same environment as
[the hosted replay](../../scripts/check_macos_workspace_documents.sh).

1. Select the Stored PDF, press Space and choose Hex. [Page two](C24.png)
   starts at offset 4096 and shows “Partial preview · Checksum unchecked”.
   The driver checked all 256 rows against Pages.pdf. No Preview.pdf
   or attachment to Quick Look was present.
2. Click Open in Quick Look and then Stop while the copy is in progress.
   Repeat with Hex instead of Stop. The [two resulting frames](C25.png)
   were byte-for-byte identical. The driver also checked all 4096 bytes
   and offsets again after each cancellation. Both attempts left the
   viewer detached, the private file absent and Open in Quick Look enabled.
3. Finish the third attempt. The original read-only copy matched the
   PDF and the red first page appeared in that same window. Reload
   reused the file. The three following Hex visits returned to page two.
   The timing check fails if a click misses the live Stop control.

## D14 on macOS 27

Use the [Surveys.7z recipe](../../docs/verification/macos-workspace.md#regression-cases)
with 360,000 files and 49 directories. Run `--workspace-plan` with
the [driver](../../scripts/check_macos_keyboard_workflow.swift) from
`ada4122c6` on the clean ad hoc Full direct package from
`4aa8b9e4135001d890aaeb2a31007d2522c9c264`. The disposable Apple
silicon guest ran macOS 27.3 (26C62), Dark, 1920 × 1080 at 1×.
The 1092 × 666 point captures include the native document frame.

- [Check the destination](D14.png). Accessibility reported 283,648
  checked entries. The count advanced before the capture. The progress
  bar stayed indeterminate and the sheet showed no percentage.
- [Browse after Cancel Extraction](D14-browsing.png). Cancel returned
  to the draft. After dismissing it, Right expanded 2018 in the same
  document. Projects stayed empty, the original 7z bytes matched and
  no late review took the keyboard.

## C01 to C03 on macOS 27

Run `--workspace-checksum` with the [keyboard driver](../../scripts/check_macos_keyboard_workflow.swift)
and [standard fixtures](../../docs/verification/macos-workspace.md#reproduce-the-first-route)
in a fresh disposable guest. The images here used the locally built
debug app from `642c1b12a20d6bc4156ff3d87049e9f81146ff77` on macOS
27.3 (26C62), Apple silicon, Light, 1920 × 1080 at 1×. The document
frame includes native chrome at 1092 × 666 points.

- [Information](C01-recorded.png) shows the original 960 × 640 image
  and recorded CRC32. Compare the eight digits copied from this view
  with the ZIP record. Open the [native menu](C01-menu.png) and choose
  [SHA-256](C01.png) with the keyboard. Copy remains disabled.
- [Compute](C02-result.png) returns a complete digest. The CRC in the
  card still comes from the original record. The earlier CRC copy notice
  is still visible until its timer expires or another copy replaces it.
- [Copy SHA-256](C03.png) replaces the notice. The clipboard matched the
  independent SHA-256 of Illustrations/Alpine lake.png, without spaces
  or line breaks. The selection stayed on that member and the ZIP bytes
  were unchanged.

## C17 and C20 on macOS 27

Run `--workspace-context` in the [keyboard driver](../../scripts/check_macos_keyboard_workflow.swift)
with the [standard fixtures](../../docs/verification/macos-workspace.md#reproduce-the-first-route).
These images include the 1092 × 666 point document and native chrome
from the debug app at `a606930f21a4c09e4ae16a5e3dd2af93434a15db` in a disposable macOS 27.3 (26C62)
guest on Apple silicon, Light, 1920 × 1080 at 1×.

- Select [Illustrations](C20-folder.png) and Command-click
  [Blue hour.png](C20-overlap.png). Both selections total 8.5 KiB.
  Shift-Command-R, Projects and Show All reveal the [three files](C20-path.png).
  Two already exist. The third is new. Cancel keeps the two selected rows.
- Select Blue hour.png alone. Control-click it and expand [Open With](C17.png).
  Preview is the default in this guest. Other opens an application picker.
  Escape leaves the same file selected in ArcForge.

## C18 on macOS 27

Run the [context menu replay](../../scripts/check_macos_keyboard_workflow.swift)
with the [standard setup](../../docs/verification/macos-workspace.md#reproduce-the-first-route).
It creates Private.zip containing a single encrypted text file.
The [decrypted copy warning](C18.png) includes the 1092 × 666 point
window and native chrome from the debug app at
`71713b9467eedaa35411ae108f587a4435d66b3e` in a disposable macOS 27.3 (26C62)
guest on Apple silicon, Light, 1920 × 1080 at 1×.

Choose Open in Default App. Return cancels the warning. Repeat and
choose Open Copy. A secure password field receives focus. Escape
cancels the password prompt. The archive and selected row survive
both cancellations. The [isolated editor tests](../../crates/ui-egui/src/tests/temporary_copies.rs)
cover the subsequent handoff and download mark.

## C19 on macOS 27

Continue the [checksum replay](../../scripts/check_macos_keyboard_workflow.swift)
in Field notes.zip using the [same fixtures](../../docs/verification/macos-workspace.md#reproduce-the-first-route).
These images include the 1092 × 666 point document and native chrome
from the debug app at `a606930f21a4c09e4ae16a5e3dd2af93434a15db` in a disposable macOS 27.3 (26C62)
guest on Apple silicon, Light, 1920 × 1080 at 1×.

Scroll down in Information and expand [Filename and Archive Metadata](C19.png).
The three rows contain all 29 bytes of Illustrations/Alpine lake.png.
Open [Filename Encoding](C19-review.png), check the path and central
directory bytes, then cancel. Shift-Command-E opens the same review.
Escape returns to the selected image. The test compares the ZIP with
its contents before inspection.

## C29 on macOS 27

Continue the [checksum replay](../../scripts/check_macos_keyboard_workflow.swift)
with Keyboard navigation on. After closing Filename Encoding, switch to
Overview and focus Alpine lake.png in Field notes.zip. Press
Option-Command-Right and Tab twice to reach
[Open Preview Window](C29.png). Press Return to open
[the image](C29-preview.png). Escape restores the button and Tab
moves on with the same file selected.

The 1092 × 666 point document and the 780 × 572 point preview include
native chrome. The debug app at `71713b9467eedaa35411ae108f587a4435d66b3e` ran on a
disposable macOS 27.3 (26C62) Apple silicon guest in Light appearance,
1920 × 1080 at 1×. Use the [standard setup](../../docs/verification/macos-workspace.md#reproduce-the-first-route).

## C04 and C05 on macOS 27

Use the [keyboard driver](../../scripts/check_macos_keyboard_workflow.swift)
with `--workspace-reading` and the [standard setup](../../docs/verification/macos-workspace.md#reproduce-the-first-route)
in a fresh disposable guest. The driver creates Survey.zip next to the
fixture folder. These frames include native window chrome from the debug
app at `4ad8bde4601e2f2fd02fb3c3d906df13329501b1` on Apple silicon,
macOS 27.3 (26C62), Light, 1920 × 1080 at 1×. The document measures
1092 × 666 points and the separate window measures 780 × 572.

- Select Notes.txt and choose [Hex](C04.png). Eight bytes fit beside
  each original offset. Press Copy All Hex and scroll to the
  [last row](C04-end.png) at 00015f28. Space opens the
  [Hex window](C04-window.png). Its sixteen-byte rows and ASCII column
  match the clipboard format. Both copies matched an independent listing.
- Press Escape, choose [Overview](C05.png) and press Space again.
  The [text window](C05-window.png) starts at the same UTF-8 heading.
  Select All and Copy returned all 89,904 bytes, including text beyond
  the first 1,024 lines. A click on Other.txt replaced the old preview
  without modifying the ZIP.

## C06, C07, C15 and C27 on macOS 27

Continue the [reading replay](../../scripts/check_macos_keyboard_workflow.swift)
in Survey.zip. The driver creates it from [the standard fixtures](../../docs/verification/macos-workspace.md#reproduce-the-first-route)
with `--workspace-reading`. These captures include the 1092 × 666 point
document and native chrome on a disposable Apple silicon Mac, macOS 27.3
(26C62), Light, 1920 × 1080 at 1×. The debug app came from
`9ea7e6b490bdd62344ae03b3e8355d0c945a53ae`.

- In [Overview.pdf](C06.png), the return ticket follows the error on
  page two. The [incomplete PDF](C06-error.png) offers View in Hex.
  The page numbers and error appeared in the accessibility tree.
- [Rendered Markdown](C07.png) shows the heading and link text.
  [Text](C07-source.png) shows the original markup and link target.
- The [cut image](C15.png) retained the top row of tiles and part of
  the next. The PNG lacks 329 rows. The [original bytes](C15-hex.png)
  still passed the ZIP check.
- [Profile.dat](C27.png) has verified data without a visual renderer.
  View in Hex opens the [same member](C27-hex.png). For all five files
  the clipboard matched an independent Hex listing of the saved data.

## C08, C09 and C12 to C14 on macOS 27

Use the [keyboard driver](../../scripts/check_macos_keyboard_workflow.swift)
with `--workspace-budgets` and an empty, private temporary directory as
described in the [regression cases](../../docs/verification/macos-workspace.md#regression-cases).
The driver creates Surveys.zip. These captures include native chrome
on the 1092 × 666 point document and the 780 × 572 point Preview window.
The debug app at `9ea7e6b490bdd62344ae03b3e8355d0c945a53ae` ran in a
fresh Apple silicon guest, macOS 27.3 (26C62), Light, 1920 × 1080 at 1×.

- [Index.csv](C12.png) is 180 MiB. The [first page](C13.png) starts
  at zero. Next shows the [second page](C13-second.png) at 00001000.
  The [text view](C13-text.png) keeps that offset. Both copies contain
  just this page and the checksum remains unchecked.
- [Stations.csv](C08.png) needs an explicit read. With focus in the
  Inspector, start the [42 MiB read](C09.png). Stop restores
  [the offer](C09-stopped.png) and keeps focus there. A second request
  [reads the entire member](C09-loaded.png).
- [Survey.log](C14-offer.png) needs a separate preparation. Stop
  [while the copy is growing](C14.png). The private file was gone by
  the [retry](C14-stopped.png). The [checked copy](C14-loaded.png)
  matched all 150,994,944 bytes and disappeared after Escape.

## N08 on macOS 27

The [private copy replay](../../docs/verification/macos-workspace.md#regression-cases)
used `--workspace-private-quit` and the public password_aes.rar fixture
as Private.rar on Full direct `8b7a9ab0a667b4f7595c97665202555995f5b8db`
with ad hoc signing. The disposable Apple silicon guest ran macOS
27.3 (26C62), Light, 1920 × 1080 at 1×. Both 1092 × 666 captures
include native document chrome.

- [After TextEdit saved the file](N08-change.png), choose Not Now.
  The alert identifies the archive and explains why it cannot be
  updated. The listing behind the alert shows the public sample name.
- [At quit](N08.png), Keep opens Save. Escape returns to the question.
  A second Escape cancels Quit. The same 25 bytes remained in the
  working copy. A second Command-Q and Keep saved them in Kept.txt,
  removed the working copy and left the RAR unchanged.

## N07 on macOS 27

Run `--workspace-progress-close` with the [Survey.zip Deflate variant](../../docs/verification/macos-workspace.md#regression-cases)
and Delivery.zip in a fresh guest. This was the ad hoc Full direct build
from `3bf087ff8138ed81ff5b8980c418e056b66f4b1f`, macOS 27.3 (26C62)
on Apple silicon, Light, 1920 × 1080 at 1×. Both frames include native
window chrome.

- [Survey.zip at 69%](N07.png) shows the three selected files in the
  1092 × 666 document. Close this window while it writes 03.raw.
- [Activity in Delivery.zip](N07-activity.png) shows the single canceled
  extraction in a 720 × 512 window. The detail continues below the fold.
  Copy included all three names and the 126,409,607 bytes written to
  03.raw. Python compared the two complete files and the entire prefix
  of 03.raw with the ZIP. Both archives stayed unchanged and Field notes.zip
  kept its selection in Delivery.zip after Activity closed.

## E01–E03 and E06–E07 on macOS 27

Run `--workspace-progress` and `--workspace-progress-stop` with the
[Mac keyboard driver](../../scripts/check_macos_keyboard_workflow.swift)
and the [Survey.zip fixture](../../docs/verification/macos-workspace.md#regression-cases)
in separate disposable guests. Both ran macOS 27.3 (26C62) on Apple
silicon, Light, 1920 × 1080 at 1×. The ad hoc Full direct package came
from `aa2bab1e5e3086133cab9cc11eabbc451bb198b0`. The document
captures include native chrome at 1092 × 666 points. The separate
Activity window is 720 × 512 points.

- [Review](E01-review.png) lists the three selected files before any
  extraction. [Foreground](E01.png) shows the first member and a measured
  rate. The [background operation](E02.png) continues while the Inspector
  follows Blue hour.png. In [Activity](E03.png) the full detail below the
  selected row shows 02.raw and the rate. Closing Activity left the image
  selected. All three GiB matched the ZIP after completion.
- [Before Stop](E06.png) the first two files have finished and the third
  is growing. The [report](E07.png) after Command-Period shows two complete
  files and 115,078,136 bytes of 03.raw. Both files and every byte retained
  in 03.raw matched the original. The archive and the original selection
  stayed intact. Each run recorded one extraction in Activity.

The third run used `--workspace-progress-switch` and the level 9
[Survey.zip variant](../../docs/verification/macos-workspace.md#regression-cases)
on Full `13d07f83d3bb68c0ef3809938462e06b34697b4f`. The guest, scale,
appearance and frame sizes matched the first two runs.

- [Delivery.zip](E03-delivery.png) shows Field notes.zip selected while
  the background job still writes 01.raw from Survey.zip.
- [Activity](E03-switched.png) shows the original archive at 38% on
  02.raw. Command-W closed Activity during the transfer.
- [After completion](E03-returned.png) the same document kept its keyboard
  focus and selection. Both archives stayed unchanged. Python verified all
  3 GiB and the single completed extraction in the history.

## E04 on macOS 27

The last phase of the [Keychain replay](../../docs/verification/macos-workspace.md#disposable-keychain-replay)
used an ad hoc signed Full debug app from `5e04dcd6177e3b0ebdbae11404fbd686f068fcf5` in a disposable
Apple silicon guest on macOS 27.3 (26C62), Light, 1920 × 1080 at 1×, with
a throwaway keychain. The 1280 × 800 document and 720 × 512 Activity
windows include native chrome. All names and passwords are synthetic.

- [Activity](E04-activity.png) shows Survey.7z waiting for its password
  after the remembered one did not open it. Nothing was written.
- [Review](E04-question.png) asks over Previous.zip, which stays the open
  archive with the same selection. The field is empty and focused, and
  Remember needs a new consent.

## E05 on macOS 27

The [two Activity runs](../../docs/verification/macos-workspace.md#regression-cases)
used separate disposable Apple silicon Macs running macOS 27.3 (26C62),
Light, 1920 × 1080 at 1×. Both used the ad hoc Full direct debug build
from `2f220bdce1cdf654674ee3c61256fe58c88f1733`. The 1092 × 666
document and 720 × 512 Activity captures include native chrome. The
destination is a synthetic folder in the guest.

- [Activity](E05-activity.png) lists Survey.zip while Delivery.zip is
  open. Guide.txt appeared after the first path review. The [conflict
  sheet](E05-conflict.png) identifies Survey.zip and Projects above the
  single row. Back left that row waiting for a decision in Activity.
- In `--workspace-waiting`, Review reopened the same question. The
  [new plan](E05-resolved.png) shows Guide 2.txt, the original Guide.txt
  and their sizes. After Extract, [Delivery.zip](E05-returned.png) still
  had Field notes.zip selected. All 24,001 files matched the members
  of Survey.zip. The existing Guide.txt kept its original bytes.
- In `--workspace-waiting-stop`, [Stop in Activity](E05-stopped.png)
  canceled the job before the first write. The Result column shortens
  the last word. The full accessibility value and the single history
  record both reported that nothing was written. Only the original
  Guide.txt remained. See E06 and E07 above for stopping during a write.

Both source ZIPs stayed byte-identical in each run. The job history
named the original archive and destination. The earlier build from
`79de304b9` preserved the files but omitted Survey.zip from the review
over Delivery.zip.

## F12 on macOS 27

Run `--workspace-split-stop` with the [Mac keyboard driver](../../scripts/check_macos_keyboard_workflow.swift)
and the [standard fixtures](../../docs/verification/macos-workspace.md#reproduce-the-first-route)
in a fresh directory. The clean ad hoc Full direct package came from
`ada4122c682c3ce1dc04eb1a83a154d81eb55ebb`. The disposable Apple
silicon guest ran macOS 27.3 (26C62), Light, 1920 × 1080 at 1×.
Both 1092 × 666 point captures include the native title bar and toolbar.

- [Writing the proposed set](F12.png). The assistant has closed. The
  bottom row shows Stop and the proposed opening filename. The three
  images in Field notes.zip remain selected behind the operation.
- [After Command-Period](F12-stopped.png). Activity recorded one canceled
  creation at the new path. Both occupied names and the 600,000,000
  input bytes matched their original contents. No part or staging
  file remained. The same three images were selected again.

## F13, F22 and F23 on macOS 27

The [large split ZIP replays](../../docs/verification/macos-workspace.md#regression-cases)
used separate disposable macOS 27.3 (26C62) Apple silicon guests, Light,
1920 × 1080 at 1×. The clean ad hoc Full direct package came from
`13d07f83d3bb68c0ef3809938462e06b34697b4f`. The [keyboard driver](../../scripts/check_macos_keyboard_workflow.swift)
selected three images in Field notes.zip and added Print to New Archive.
Two names were taken. Use Free Name chose Alpine prints (2).zip.

- [Opening](F22.png) keeps the original title, selection and Inspector.
  The bottom row has a spinner and Stop, with no percentage for the
  opening phase. Command-Period stopped the automatic open.
- [The report](F13.png) confirms creation and names both volumes.
  [Show in Finder](F13-finder.png) selected just those two. Returning
  to ArcForge restored the three images. A separate debug build from
  the same source also returned to that selection through Done.
- [Successful open](F23-large.png) shows the Print folder, no selection
  and 110,111 entries including folders. In both Full runs, Activity
  recorded one successful creation. The input tree, occupied names and
  Field notes.zip were unchanged. 7-Zip verified both sets, including
  111 folders, 110,000 files and all 24,200,000 original bytes per run.

The 1092 × 666 point document captures include the native title bar and
toolbar. The 743 × 384 point Finder capture shows the content area only.

## Move, Rename and Trash on macOS 27

The [file operation replays](../../docs/verification/macos-workspace.md)
used separate copies of Field notes.zip and the ad hoc Full debug app
at `8639027716f92ff76c501bd3bb4ed34612df902d`. The disposable Apple silicon
guests ran macOS 27.3 (26C62), Light at 1×. Document frames include
the 1092 × 666 point window and native chrome. Panel, menu and Finder
crops omit the sidebar and desktop.

- In `--workspace-relocation` cancel [H17 Rename](H17.png) and retain
  Alpine lake.png. Apply [Travel notes.zip](H17-renamed.png) and check
  the ZIP bytes and Open Recent.
- [H16 Move To](H16.png) shows the destination panel at 710 × 448 points.
  Choose Projects on a second volume. With removal denied,
  [H26](H26.png) names both locations and opens the verified copy.
  [Show in Finder](H26-finder.png) selects the original in the file
  area (743 × 384 points). Both match the input byte for byte.
- In `--workspace-trash` use [Move to Trash](H18-menu.png) on the
  archive. Check the [closed document](H18-closed.png) and empty
  recent list. Use Finder's [H18 Put Back](H18.png) in the native
  menu and [reopen the restored file](H18-restored.png). The
  original path and all archive bytes survived the round trip.

## Update and Freshen on macOS 27

The [disk update replay](../../docs/verification/macos-workspace.md) used
`--workspace-updates` with the Full debug app signed ad hoc at
`9599a9148a1c3285b09e5de2448ba42702902f92` in a disposable Apple silicon guest on
macOS 27.3 (26C62), Light at 1×. [H20](H20.png) shows the native
Archive menu and its submenu cropped to 474 × 571 points. Each review
includes the 1092 × 666 point document window and native chrome.

- [Update Files](H20-update.png) adds Extra.txt and replaces Latest.txt.
  [Freshen Files](H20-freshen.png) explains why Extra.txt is skipped.
- [Update Folder](H20-update-folder.png) and [Freshen Folder](H20-freshen-folder.png)
  keep Prints as a folder and apply the same rules inside it. Cancel
  returns to Latest.txt each time. Proofs.zip and the disk inputs
  remained unchanged.

## MacBinary forks on macOS 27

The [fork replay](../../docs/verification/macos-workspace.md) used
`--workspace-forks` with the Full debug app signed ad hoc at
`9599a9148a1c3285b09e5de2448ba42702902f92` in a disposable Apple silicon guest on
macOS 27.3 (26C62). All four Light frames include window chrome at
1092 × 666 points and 1×. The [Mac fixture manifest](../../tests/fixtures/mac-files/manifest.txt)
supplied the expected data, resource and AppleDouble file digests.

- [H23](H23-item.png) shows the data file selected. Scrolling
  [Overview](H23.png) shows the companion name, TEXT type, ttxt creator
  and 347-byte resource fork in the same document.
- [Apply to Files](H23-apply.png) produced one 406-byte data file with
  the verified resource fork and Finder fields. [Keep as ._ Files](H23-keep.png)
  produced 873 bytes in two files, including the 467-byte metadata file.
  The original MacBinary file remained unchanged.

## ZIP settings and passwords on macOS 27

The [Archive menu replay](../../docs/verification/macos-workspace.md)
ran with `--workspace-policies` and an ad hoc signed Full debug app at
`9599a9148a1c3285b09e5de2448ba42702902f92`. The disposable Apple silicon guest ran
macOS 27.3 (26C62), Light at 1×. All nine 1092 × 666 point captures
include window chrome. Private.zip and both field values are synthetic.

- [H09](H09.png) shows Standard after a change from No Limits.
  [H10](H10.png) explains the four metadata options. Ask survives
  canceling the next question.
- [H11](H11.png) offers change and removal separately. Return in
  [H13](H13.png) chooses Cancel. Explicitly choosing Stage Removal shows
  [Edited](H13-staged.png) and Command-Z clears it.
- [H12 with a mismatch](H12-mismatch.png) disables Stage Change until
  [both entries match](H12.png). Return stages the change. Undo restores
  the clean document.
- In Direct Mode, [removal](H13-direct.png) and [change](H12-direct.png)
  identify the immediate write and loss of Undo. Return canceled removal.
  Escape canceled the new password. The ZIP stayed byte-for-byte intact.

## Finder drops on macOS 27

Both replays used the Full direct debug build from
`79de304b9698d216683ea2828520096484af196a`, signed ad hoc. The disposable
Apple silicon guests ran macOS 27.3 (26C62), Light, blue accent, at
1920 × 1080 and 1×. The document frames include the native title bar
and measure 1092 × 666 points. Activity measures 720 × 512.

Use a fresh guest for each [keyboard and pointer replay](../../scripts/check_macos_keyboard_workflow.swift).
Prepare [Field notes.zip](../../docs/verification/macos-workspace.md#reproduce-the-first-route)
under `/private/tmp/ArcForge-A02/Archive fixtures` or
`/private/tmp/ArcForge-A07/Archive fixtures`. Set `REPLAY_FIXTURES` to
that directory, `REPLAY_SOURCE` to the build revision and
`ARCFORGE_DISPOSABLE_MAC=1`. Run the driver with the app executable,
the mode below and a fresh output directory. Both modes use Finder for
the selection and Quartz for the drag.

- **A02.** With `--workspace-drop-test` the driver creates three ZIPs in
  Proofs and enables Make ZIP and Unpack. Compare the [empty window](A02-ready.png),
  [Test](A02-held.png), [regular target](A02-away.png) and
  [return to Test](A02.png) before releasing the pointer. The blue
  pixels on the two left borders changed from (0, 0) to (27, 0),
  (0, 67) and (27, 0). The drag images cover some of the labels but
  leave both sampled edges visible.
- **A03.** Return dismissed [one result](A03-result.png) for all three
  archives. Option-Command-0 opened [Activity](A03.png). Copy All included
  Alpine.zip, Forest.zip and Postcards.zip. The log contained one
  completed Test per path. Proofs still contained exactly the three
  original files with identical bytes.
- **A07.** Before running `--workspace-drop-open`, use 7-Zip to create
  Postcards.7z in the fixture directory. Its only member is Postcard.txt
  containing `A printed postcard.` followed by a newline. Cancel the
  [first drop](A07.png), repeat it and [review one addition](A07-review.png).
  [Stage the file](A07-staged.png) and drop again. Choose Open Archive
  and [cancel the save prompt](A07-guard.png). The [edited ZIP](A07-canceled.png)
  kept README.txt selected and Postcards.7z staged. The first question
  disappeared from the status bar. Undo once, repeat the drop and
  [open Postcards.7z](A07-opened.png). Neither archive changed on disk.

## Collecting and opening files on macOS 27

The [opening and collection replay](../../docs/verification/macos-workspace.md)
ran with `--workspace-collection` in the Full debug app signed ad hoc at
`ff6bb4b690e7fd70096ae4aabf460c829e3e7477`. The disposable Apple silicon guest used
macOS 27.3 (26C62), Light at 1×. All seven 1092 × 666 point captures
include window chrome. Paths under ArcForge-A04 hold synthetic fixtures.

- [A05](A05-return.png) shows README.txt still selected after Escape.
  [A15](A15.png) reports an unknown format without offering ZIP repair.
  Cancel returns to the same selection.
- [A18](A18.png) shows the literal double quotes in the path. After
  [Return](A18-opened.png), Field notes.zip is the one member of the
  newly opened archive. The title also retains both spaces.
- [A04](A04.png) shows three files copied from Finder after collection
  began. Before.txt was already on the clipboard and stayed out. Delete
  removed Sketch.txt from the list. [The draft](A04-create.png) and
  [the window after Escape](A04-return.png) contain Guide.txt and
  Itinerary.txt. Stopping clears the collection and keeps the originals.

## Choosing an archive reader and missing files

The [A10, A12 and A13 replay](../../docs/verification/macos-workspace.md#repeat-on-a-packaged-intel-or-apple-silicon-mac)
ran on a fresh macOS 27.3 (26C62) Apple silicon guest in Light appearance,
1920 × 1080 at 1×. The Full direct debug app used
`cargo build --locked -p arcforge --bin arcforge` at
`2f220bdce1cdf654674ee3c61256fe58c88f1733` in an ad hoc bundle.
ArcForge frames show the 1280 × 800 point document including window
chrome. The Preview window measures 960 × 744 points. Paths
under ArcForge-Open identify synthetic files in the guest.

- [A10](A10.png) asks for the second volume. [Choosing the wrong file](A10-wrong.png)
  produced a message naming both volumes. The long path wraps across
  several lines. Cancel preserved Alpine lake.png in Field notes.zip.
  Choosing Survey.part2.rar in Elsewhere let [Test Archive](A10-verified.png)
  verify random_4k.bin.
- [A12](A12.png) offers the ZIP, the default app and Cancel. Only the
  second choice opened [Cover.png in Preview](A12-image.png). Its nine
  color swatches are visible. ArcForge kept the selected image in Field
  notes.zip on return. Choosing ZIP showed [Caption.txt](A12-open.png)
  with the text “An alpine lake.” Editing and Save As were disabled.
  A second file contains two archives. [Open As](A12-switch.png)
  offers the other format. The same window switched from Index.txt to
  [three RAR members](A12-rar.png).
- [A13](A13.png) reports two missing files. Escape kept Update.wim
  open. [The independent entry](A13-available.png) already displayed
  its four bytes without the base. The [Inspector](A13-deferred.png)
  showed an unknown size and offered Choose File for kept.txt.
  With Base.wim selected, the
  [verified text](A13-loaded.png) replaced the warning in the same
  pane. [Test Archive](A13-verified.png) verified all four entries.

The document title, columns and Inspector are legible at 1×. The
A10 mismatch explanation repeats “out of order.” In A13 the sheet
uses Cancel for deferral. In A12 the image action reads Open in Default
App. The selected text in A13 has its own vertical scroll area.

All eight inputs retained their original bytes. The second volume
stayed in Elsewhere. These checks cover one Full direct guest.
Store sandbox and Intel behavior require separate runs.

## Opening files in the App Sandbox

The package and [native replay](../../scripts/capture_macos_settings_activity.swift)
used `7db3853c295bfd91e86e04def70f287e43b17369` on macOS 15.8.3
(24H241), Light at 1×, 1024 × 768 points. Each 1024 × 716 frame
includes the menu bar and window chrome. The folder suffixes identify
temporary test fixtures.

- [A16](A16.png) requests the folder holding three ZIP volumes.
  After cancellation, the archive remained closed. Allow opened it.
  [Test Archive after restart](A16-verified.png) verified 28 entries.
  [The split ZIP check](https://github.com/stokaro/arcforge/actions/runs/52758822297/job/163311738354)
  required fresh access after folder replacement and compared all six files.
- [A18](A18-grant.png) requests just Editor Round Trip.zip.
  [The path check](https://github.com/stokaro/arcforge/actions/runs/52758822297/job/163311738434)
  verified that Cancel kept the original bytes and returned to the
  same empty window. A second request with Allow opened the file.

## J08 after replacing a favorite

The [App Store favorites check](https://github.com/stokaro/arcforge/actions/runs/52797709541/job/163451602432)
ran `app-store-favorites` in the [native replay](../../scripts/capture_macos_settings_activity.swift)
on macOS 15.8.3 (24H241), Apple silicon, Light, 1024 × 768 points at
1×. The sandboxed package and driver used `16841faccb163c2ed7efa6409dc002aec6d0ad15`.
Pin Pinned Archives and relaunch. Add a copy of the ZIP, rename it and
remove it. The list followed all three changes. Replace the folder and
cancel the renewed access request.
The replacement stayed closed. Grant access and restart once more.
[New.zip](J08-renewed.png) shows New Grant.txt from the replacement
folder. The original ZIP stayed unchanged. The 1024 × 681 frame
includes the document's native title bar.

## External editor on macOS 15

The [App Store editor check](https://github.com/stokaro/arcforge/actions/runs/52746100089/job/163265137038)
ran on macOS 15.8.3 (24H241) at 1× in Light appearance, 1024 × 768 points.
The package and driver used `517a925a53a658df7efdc1d1ab1720cd847b046e`.
Use the editor scene in the [native replay](../../scripts/capture_macos_settings_activity.swift).

- [G10 with TextEdit](G10-textedit.png) includes the menu bar and
  window chrome. TextEdit saved the private document. The original
  ZIP was unchanged when ArcForge offered Update.
- [After Save](G10-saved.png) shows the window with chrome. The
  verified ZIP contains the 56-byte revision and unchanged second entry.
  This run covers TextEdit.

## G10 in Preview on macOS 27

The Full direct debug build from `79de304b9698d216683ea2828520096484af196a`
was signed ad hoc. The disposable Apple silicon guest ran macOS 27.3
(26C62), Light at 1× on a 1920 × 1080 desktop. Both document captures
measure 1092 × 666 points including the native title bar.

Run [the photo replay](../../docs/verification/macos-workspace.md)
in a fresh guest with Preview as the default PNG app. In Field notes.zip,
Control-click Illustrations/Blue hour.png and choose Open in Default
App. Verify the private copy, rotate it left in Preview with Command-L,
then save and close the photo.

| [Before Update](G10-preview.png) | [After Save](G10-saved-photo.png) |
| --- | --- |
| The question identifies both the image and the ZIP. It explains when the archive will change. | Select the image again after saving. The white mark moved from left of center to below center. |

Update left the image selected and marked the document Edited.
The original ZIP remained byte-identical up to Command-S. Python's
`zipfile` then read all 89 members in the same order. Only Blue hour.png
changed. The saved entry matched Preview's 1,299 bytes exactly, with
dimensions of 160 × 180 pixels instead of 180 × 160.

## Moving and copying on macOS 27

Run the [movement check](../../docs/verification/macos-workspace.md)
with `--workspace-movement` and the synthetic Movement.zip. The Full
debug app signed ad hoc at `ff6bb4b690e7fd70096ae4aabf460c829e3e7477`
ran on a disposable Apple silicon guest with macOS 27.3 (26C62),
Light at 1×. All five 1092 × 666 point captures include native chrome.

- [G23](G23.png) shows Illustrations open under a held drag. After
  [release](G23-moved.png), Notes.txt has moved into that folder.
  [Option at release](G23-copy.png) keeps both rows. The Inspector
  explains when Save will write the copy.
- [H19](H19.png) identifies the name already in Photos. After
  [OK](H19-return.png), both images are still selected in Illustrations
  and neither has moved.

## Protected child on macOS 27

Run the [protected child check](../../docs/verification/macos-workspace.md)
with `--workspace-inside`. The Full debug app signed ad hoc at
`d66c7f5b81146cbd252573c5ea32ca0fa013bd1b` ran on a disposable Apple silicon
guest with macOS 27.3 (26C62), Light at 1×. Both 1092 × 666 point
captures include native chrome.

- [G22](G22.png) shows Field notes.zip inside Delivery.zip. The
  Inspector explains why the archive is read-only and links to the
  enclosing archive. The comment editor and editing tools are disabled.
- [Back](G22-back.png) selects Field notes.zip in the same window.
  Forward and the Inspector link repeat the round trip, leaving the
  encrypted file unchanged.

## Adding files and editing comments on macOS 27

Run the [workspace checks](../../docs/verification/macos-workspace.md)
with `--workspace-additions` and `--workspace-comment` on separate
copies of Field notes.zip. These 1092 × 666 point captures include native
chrome from the Full debug app signed ad hoc at `79ffefb62c18ab301c87b1598d7ff5bce1f5deac`
on a disposable Apple silicon guest running macOS 27.3 (26C62), Light at 1×.

- [G01 review](G01.png) lists both files. [Stage Changes](G01-staged.png)
  keeps README.txt selected, adds two green plus signs and leaves the
  ratio blank for the new entries. One Undo removes both.
- [G17 draft](G17.png) shows the edited document and a byte count.
  [Save](G17-staged.png) stages the comment. The field scrolls at
  [65,535 bytes](G17-at-limit.png) and the buttons remain visible.
  [One byte over](G17-limit.png) turns the count red and disables Save.
  Cancel still works. Command-S writes [the new draft](G17-draft.png)
  directly to the archive.

## Member edits on macOS 27

Run the [member replay](../../docs/verification/macos-workspace.md)
with `--workspace-members` on a private copy of Field notes.zip. The
ad hoc signed Full debug app came from `f1c5343c8ddd6cb399933b6140f92725be1d3960`.
These 1092 × 666 point captures include native chrome on a disposable
Apple silicon guest running macOS 27.3 (26C62), Light at 1×.

- [G18](G18.png) and the [second paste](G18-second.png) keep the
  original and add one copy per command. The narrow Name column
  truncates the labels. The Inspector shows each full name and
  describes the source instead of showing an independent preview.
- [G19 before Delete](G19-before.png) shows Blue hour. [Delete](G19.png)
  selects First light with one pending deletion. [Undo](G19-restored.png)
  restores the original position, keyboard focus and blue picture.
  The Inspector color check rejected each of the three captures with
  the opposite picture substituted.
- [G20](G20.png) selects the generated name. [A conflict](G20-collision.png)
  keeps the proposal selected and explains the problem on the field
  and below the list. [Prints](G20-named.png) is still staged.
  Two Undo commands restore the generated name and then remove it.

## Folder of a new archive on macOS 27

[New Archive](F14-folder.png) opens without files. The folder is that of the
first file, so none is known yet, and the pop-up says “Not Chosen”. It was
blank before. The Full debug app came from `dfcc1b1f84cad1139f8138688d6589f7b68d5956`.
The disposable Apple silicon guest ran macOS 27.3 (26C62), Light at 1×. The
capture is the left 1000 points of a 1280 × 800 window with its native
chrome. Press
Command-N with Field notes.zip open. Open and close the form five times with
More Options each time. The form has to stay 660 × 516 points.

## G06 on macOS 27

Run the [closing replay](../../docs/verification/macos-workspace.md)
with `--workspace-close` and Field notes.zip. The ad hoc signed Full
debug app came from `0329f341029af1b362337cd3eb1fe3cbed975672`.
The disposable Apple silicon guest ran macOS 27.3 (26C62), Light at 1×.
Each 1092 × 666 point capture includes native chrome.

1. [The question](G06.png) follows the red button and Command-W. It
   names the archive. Escape keeps Braies.png selected and Undo
   available.
2. [After a save that failed](G06-failed.png) the window is still open
   with the rename. The folder did not accept new files. The bottom of
   the window gives the reason and says that nothing was saved.

## Direct Mode on macOS 27

Use the [Direct Mode replay](../../docs/verification/macos-workspace.md)
with `--workspace-direct` and Field notes.zip. The ad hoc signed Full
debug app came from `9c51f7ac25fa603458713a8053a751f39860fe38`.
The disposable Apple silicon guest ran macOS 27.3 (26C62), Light at
1×. Each 1092 × 666 point capture includes native chrome.

1. [G08 with pending edits](G08-pending.png) offers Save, Don't Save
   and Cancel. Cancel keeps the renamed row and the pending change.
2. [G16](G16.png) names the document and the version that will replace
   the edits. Cancel keeps Undo available. Revert clears the history.
3. [G08 with a clean archive](G08.png) explains immediate writes and
   the loss of Undo. Turn On applies only after confirmation.
4. [G21](G21.png) shows Braies.png between Blue hour.png and First
   light.png, with its preview. The narrow title area clips the
   subtitle. The complete text is available through accessibility.
   The ZIP contains 89 unique members. Only the name changed.
5. [Reopen in the same window](G21-reopened.png). The published name
   distinguishes this ZIP from the untouched fixture. The File menu
   checkmark and document subtitle have cleared without quitting.

## G02 on macOS 15

The [App Store update job](https://github.com/stokaro/arcforge/actions/runs/52746100089/job/163265137062)
ran the [app-store-update replay](../../scripts/check_macos_store_purchases.py)
at `517a925a53a658df7efdc1d1ab1720cd847b046e`. Use the synthetic
Field Notes.zip and Current Files folder on a disposable Mac. The three
frames include window chrome at 1024 × 684 points, Light, Apple silicon,
macOS 15.8.3 (24H241), 1024 × 768 at 1×.

1. [Review the folder](G02.png). Cancel once, confirm the archive is
   unchanged, then open the same review again. It lists an addition,
   a replacement and a removal.
2. [Review Save](G02-save.png). Stage Changes leaves the ZIP untouched.
   Cancel Save once and check that all edits remain pending.
3. [Inspect the saved ZIP](G02-result.png). The independent reader
   found exactly Checklist.txt and Itinerary.txt with the expected bytes.
   The runner could not retain the old group. The warning in the sheet
   and status line remains relevant even after content verification.

## Mac archive assistant on macOS 27

The [creation replay](../../docs/verification/macos-workspace.md)
used an ad hoc signed Full debug build of
`9c51f7ac25fa603458713a8053a751f39860fe38` in a disposable macOS 27.3
(26C62) Apple silicon guest. Run `--workspace-creation` with Field notes.zip.
The images include native chrome, 1092 × 666 points, Light at 1×.
Projects and Prints are synthetic folders. The driver checks their
contents independently of the visible status.

| Frames | What to check |
| --- | --- |
| [F14](F14.png), [F15](F15.png), [F01](F01-ready.png) | Create starts disabled. Add the four TIFFs in Projects. Collapse the list without losing the suggested name or folder. |
| [F02 mismatch](F02.png), [after correction](F02-matched.png) | Change just the confirmation. The secure fields retain their text, Create becomes available and no format change is suggested. |
| [F03](F03.png), [F04](F04.png), [F05](F05.png) | More Options opens Files. Return goes to Purpose. The compression slider and ZIP write limits are separate controls. |
| [F06](F06.png), [F07](F07-review.png) | The protection page explains visible ZIP names and leaves Keychain off. Set 25 MiB parts. The four images fit into one. |
| [F08](F08.png), [summary](F08-summary.png) | Scroll past the output name and folder to read the consequences and reach Save as Preset. |
| [F09](F09.png) | The name question uses the same sheet size. It has spare space below the folder switch. Cancel, Escape and Command-W each restored Save. Return saved just the preset. |
| [F10](F10.png) | The short form scrolls to the retained part size. Show returns to Parts. The replay does not verify how often VoiceOver spoke this notice. |
| [F18](F18.png) | The incompatible TAR blocks creation. Use ZIP recovers the matching password and the previous part size. |
| [F19](F19.png), [Save](F19-save.png) | The RAR backup starts with 5% recovery and no spare volumes. Request 30% spare parts. The summary shows both values and no longer claims the draft matches the saved ZIP preset. No RAR was written. |
| [F16](F16.png), [result](F16-result.png) | The clipped table cell has a full explanation below the row. Prints.zip contains the four readable files. Fog.tiff stays on disk and the result names the omission. |

## Free creation and RAR on macOS 27

The [Free GitHub package](https://github.com/stokaro/arcforge/actions/runs/52746100089)
at `517a925a53a658df7efdc1d1ab1720cd847b046e` passed the ZIP checksum and
build metadata checks. Run `--workspace-create-free` with Field notes.zip
and Field Data.rar in a disposable macOS 27.3 (26C62) Apple silicon guest.
Light, 1×, 1092 × 666 points including the native title bar.

- [F17](F17.png) starts with ZIP. [Purpose](F17-purpose.png) chooses
  TAR with XZ. [Save](F17-save.png) updates the name. The four pages
  omit password and volume controls. Cancel left the four TIFFs intact.
- [L14](L14.png) names RAR and offers About ArcForge Pro and Cancel.
  The menus omitted paid actions. The rewritten settings retained both
  Travel ZIP and Without logs. Escape returned to the selected image.
  The comparison file matched the package revision. This check did
  not follow the link in a browser.

## F07, F11 and F23 on macOS 27

Run `--workspace-split` with [Field notes.zip](../../docs/verification/macos-workspace.md#reproduce-the-first-route)
in a fresh fixture parent. The clean ad hoc Full direct package and
[keyboard driver](../../scripts/check_macos_keyboard_workflow.swift) came
from `ada4122c682c3ce1dc04eb1a83a154d81eb55ebb`. The disposable
Apple silicon guest ran macOS 27.3 (26C62), Light, 1920 × 1080 at
1×. The document frames include the native title bar and measure
1092 × 666 points. The Edit menu is a separate 215 × 379 point capture.

| Step | Result |
| --- | --- |
| [F07 · Parts](F07.png) | Add Print.raw, choose Several parts, then Another size and 64 KiB. The sheet identifies the opening ZIP and its companion. |
| [F11 · Choose a name](F11.png) | With Alpine prints.zip and Alpine prints (1).z01 occupied, Command-Return proposed (2) for the set. |
| [F08 · Back to Save](F11-canceled.png) | Escape selected the original name. The summary continues below the fold. Accessibility confirmed both the part names and the file to open. |
| [F11 · Recheck](F11-rechecked.png) | Place Alpine prints (2).z01 in the folder while the second question is open. Use Free Name asked again for (3). The two questions left the folder unchanged. |
| [F23 · New document](F23.png) and [Edit](F23-history.png) | The archive opened with one unselected row. Undo and Redo were disabled. Command-Z and Shift-Command-Z still worked on a later paste in Search. |
| [F23 · Information](F23-information.png) | Both volume names and the file used to open the archive are present. The old files and source archive were unchanged. `7zz t` verified two volumes and `7zz x -so` reproduced all 100,000 bytes of Print.raw. |

## Compact M12 on macOS 27

Start a disposable Apple silicon guest with just one 1024 × 768 mode
at 1×. Run `--workspace-navigation` with Field notes.zip and the
[driver](../../scripts/check_macos_keyboard_workflow.swift) from
`4ab9fb206`. The ad hoc debug bundle from
`be2c9cbbfe6d1bfb1d9713a51a8f6ffc85bef323` ran on macOS 27.3
(26C62) in Light appearance. Both captures include the native title bar.

- [Return to the 900 × 580 point document](M12-compact-restored.png).
  71.txt stayed 271 points below the top of the list. Up selected
  70.txt and the last row, 79.txt, stayed visible in full screen.
- [Return after clicking 50.txt in full screen](M12-compact-click.png).
  The new selection kept focus. The modified date truncates in the
  narrow column. Both transitions restored the original window bounds.

## D04, D05, D24, D27 and D28 on macOS 27

The [native replay](../../scripts/check_macos_keyboard_workflow.swift)
creates Prints.zip and an empty Projects folder for `--workspace-flat`.
These frames and the Catalog.zip set below come from the debug app at
`76abc9e09bb6c2ed05a3c45cc6a131c2a3585d25` on a disposable Apple silicon
Mac with macOS 27.3 (26C62), Light, 1920 × 1080 at 1×. The complete
document window measures 1092 × 666 points including its native chrome.
Start each run with its own [fixture root](../../docs/verification/macos-workspace.md#reproduce-the-first-route).

- [Print/Final](D05.png) keeps keyboard focus and disables both buttons
  that advance. Correct it to Prints. [Keeping the folders](D04.png)
  removes the repetition rule. [Flattening again](D24.png) brings back
  Keep both without resetting the new folder name.
- Cancel [the metadata question](D28.png). Open [Limits](D27.png) to
  see all three lines above the buttons. The driver compared the free
  space and reserve with the volume containing Projects. It checked the
  16 recorded bytes separately from the space available for writing.
  Closing Limits kept the draft for [the path review](#d10-on-macos-27).

## D16 to D18 and E13 on macOS 27

Run `--workspace-metadata` with the same build and display settings.
The driver prepares Catalog.zip with two paired metadata records and
one ordinary file whose name starts with `._`.

- The [download mark](D17.png) starts enabled. Turning it off produces
  a warning in the [expanded](D17-warning.png) and [compact](D17-compact.png)
  sheets. The driver turned the mark back on before writing.
- [Choose how to handle two pairs](D18.png) and [inspect three sets of
  times and permissions](D16.png). Neither review writes to Projects.
  The mode for Book.txt drops the set-user-ID bit.
- The [finished report](E13.png) shows three files, two applied pairs
  and a retained download mark. Copy Destination matched the output
  folder. After Done, Copy in [Activity](E13-activity.png) included the
  same metadata results. Activity is a separate 720 × 512 point window
  with its own title bar. The driver also checked the files from the
  other two choices. Keep as ._ Files wrote five files. Leave Out wrote
  three. Both retained the unpaired file.

## D12, D25 and D26 on macOS 27

Run `--workspace-presets` on a fresh [fixture root](../../docs/verification/macos-workspace.md#reproduce-the-first-route).
The debug app at `0fbe1c563e5559a18416deee11f3413e253c82ec` ran in Light on
a disposable Apple silicon Mac with macOS 27.3 (26C62), 1920 × 1080 at
1×. The 1092 × 666 point captures include native window chrome.

Select three PNG files in Field notes.zip. Open the [Extract menu](D25.png)
and choose Review Copies. The [compact sheet](D26.png) starts with the
whole archive. [Show All](D26-review.png) lists 89 entries and four
inferred folders. Change [Scope](D12.png) to Selected (3) and check the
[four paths in Projects](D12-review.png). Repeat after typing Pictures
to [keep that folder](D12-named.png). Move Projects away under the
open draft. The [destination alert](D12-offline.png) offers a new
chooser. Canceling left the folder missing and the ZIP unchanged.

## D13 on macOS 27

Use `--workspace-empty` with a fresh [fixture root](../../docs/verification/macos-workspace.md#reproduce-the-first-route).
The debug app at `6c22aeba25f0944ebb8046a6f16f87ab18410b2b` ran in Light on
a disposable Apple silicon Mac with macOS 27.3 (26C62), 1920 × 1080 at
1×. Each frame includes the 1092 × 666 point document and native chrome.

Select Exports in Packages.zip and press Shift-Command-R. Choose Projects.
Leaving out empty folders disables extraction and path review in the
[expanded](D13-expanded.png) and [compact](D13.png) sheets. Include empty
folders again. The [path review](D13-review.png) shows only Exports.
The [report](D13-result.png) counts one directory and zero files. The
driver checked both directories, the source ZIP and the absence of Keep.txt.

## D21 and D23 on macOS 27

Run `--workspace-protection` with the [same fixtures and build](#d04-d05-d24-d27-and-d28-on-macos-27).
Transfer.zip has two members named after the archive and its hard link.
The [native file menu](D23.png) still marks Ask when the pointer
highlights Replace if newer. Dismiss it, then choose Replace.

The [path review](D21-paths.png) still requires two decisions.
[Both names](D21.png) identify the source archive. The bulk buttons and
both menus offered only Keep both and Skip. The [final review](D21-ready.png)
names the extra copy and the skipped link. The driver verified that the
two original paths still referenced one unmodified archive, read the
member independently and compared it with Transfer 2.zip. Ask returned
for the next extraction.

## D02 on macOS 26

[Extract Selected](D02.png) opens the system folder panel over the three
selected images, here at Projects. The frame is from the
[packaged workspace run](https://github.com/stokaro/arcforge/actions/runs/52879281770)
on macOS 26.7.3 (25G342), Apple silicon, Light, 944 × 628 points at 1×
with native chrome, and used the Full direct package from
`cd25ee3f24e363a2d92f99b004426af449cd7b0e`. `--workspace-extract` and
`--workspace-cancel` both take it on Apple silicon and Intel. The second
one cancels and requires the same three rows and keyboard focus.

## D22 on macOS 27

The [share replay](../../docs/verification/macos-workspace.md#regression-cases)
used an ad hoc signed Full debug app from
`122907143d7e53e2d227138d2c94bab816533c93` in a disposable Apple silicon
guest on macOS 27.3 (26C62), Light, 1920 × 1080 at 1×. The 1092 × 666
document and 720 × 512 Activity windows include native chrome. The Finder
frame shows only its file area. Samba 4.25.3 in the same guest served
Projects with `veto files = /._*/`, so macOS could not keep the download
mark of Postcards.zip.

- [The report](D22.png) says that both files were written and names the
  missing mark. The bytes match the ZIP and no file has an attribute.
- [Activity](D22-activity.png) keeps the warning, also in the copied
  report. [Show in Finder](D22-finder.png) selects both files on the share.

The ZIP kept its bytes and its own mark. On such a share `afc` from
`5ca06083f` ended the extraction of a downloaded ZIP with an empty file and
“Operation not permitted”.

## D10 on macOS 27

The [output review](D10.png) shows North/View.png and South/View.png
beside their proposed names in Prints. The question mark is legal on
this volume. The 1092 × 666 point capture includes the native document
frame and sheet. Run `--workspace-flat` with the [driver](../../scripts/check_macos_keyboard_workflow.swift)
from `ff548698e`. It creates Prints.zip in a fresh directory, checks
that review left Projects empty, then compares each output with the
corresponding ZIP member using Python. The original ZIP stayed intact.

The ad hoc Full direct package from
`e1ebea66aed8db3eff54d52ce2d66fff08ad3bce` ran on Apple silicon in a
disposable macOS 27.3 (26C62) guest, Light, 1920 × 1080 at 1×.

## M12 on macOS 27

Run `--workspace-navigation` with the [keyboard driver](../../scripts/check_macos_keyboard_workflow.swift)
from `46c81441e` and [Field notes.zip](../../docs/verification/macos-workspace.md#reproduce-the-first-route).
The ad hoc Full direct package from `acb7589f7f9cc185c38bcdcaff8480fcb59a2c65`
ran in a disposable macOS 27.3 (26C62) Apple silicon guest in Light
appearance, 1920 × 1080 at 1×. The desktop frames include the title bar.
For the [full-screen view](M12.png), the same driver ran on the ad hoc
debug bundle built from the same commit in another guest with identical
display settings. A Quick Look registration banner covered part of the
Inspector in the full-screen capture from the packaged run.

| Step | Result |
| --- | --- |
| [Return to the desktop](M12-restored.png) | Control-Command-F returned to the same 1092 × 666 point frame. The visible rows matched and 71.txt was 357 points below the top of the list before and after the round trip. Up selected 70.txt. |
| [Click in full screen and return](M12-click.png) | Enter full screen again, click 50.txt and exit. The new selection remained visible with keyboard focus. Both transitions kept 79.txt visible in full screen. |

## B19 and B24 on macOS 27

Use the [keyboard driver](../../scripts/check_macos_keyboard_workflow.swift)
from `a7d1a720d` with `--workspace-navigation` and
[Field notes.zip](../../docs/verification/macos-workspace.md#reproduce-the-first-route).
The Full direct package from `96156696111eb900c3060b6d4b64375b1ddf767d`
ran on Apple silicon in a disposable macOS 27.3 (26C62) guest, Light,
1920 × 1080 at 1×. The document captures include the native title bar
and measure 1092 × 666 points. The 405 × 689 point menu capture
contains the View menu and its Sort By submenu.

| Step | Result |
| --- | --- |
| [B24 · Back](B24-back.png) and [Forward](B24-forward.png) | `Command-[` returned to the folder selected at the root. `Command-]` restored Blue hour.png inside Illustrations. Command-Up returned to the root. |
| [B24 · Survey](B24-survey.png) and [restored position](B24-restored.png) | After clicking the archive in the lower path bar and going back, 72.txt was still 377 points below the top of the list. The visible rows matched. Up selected 71.txt. |
| [B19 · Sort By](B19-menu.png) | CRC-32 and Ascending were checked even though the CRC-32 column was hidden. The highlight was on Descending. |
| [B19 · Ascending](B19-ascending.png) and [descending](B19-descending.png) | In ascending order, First light.png came before Alpine lake.png and Blue hour.png. Reversing the order kept Blue hour.png selected. Archive Order put Alpine lake.png first and Blue hour.png second. |

The expected order comes from the three CRC-32 values recorded in the
ZIP. The [view test](../../crates/ui-egui/src/tests/views.rs) checks
for an unexpected hash job. The replay compared the ZIP and Projects
with the original fixture.

## B16, B17 and B21 on macOS 27

These are original window captures of the Full direct package from
`7382aefef6f5d264f70db9101e5936b6deb4c044` on Apple silicon. The
disposable guest ran macOS 27.3 (26C62), Light, 1920 × 1080 at 1×.
The 1092 × 666 point document includes the native title bar and the
open context menu. Run the [keyboard driver](../../scripts/check_macos_keyboard_workflow.swift)
with `--workspace-context` and
[Field notes.zip](../../docs/verification/macos-workspace.md#reproduce-the-first-route).

| Control-click target | Result |
| --- | --- |
| [B16 · Alpine lake.png](B16.png) | The file menu offered Open as Archive, Preview and Extract Selected. Escape kept the image selected and focused. |
| [B17 · README.txt outside the range](B17-other.png) | A border marked README.txt. Preview was available for that file. All three images stayed selected. Escape returned to First light.png. |
| [B17 · Blue hour.png inside the range](B17.png) | Extract Selected opened the plan for entries 1, 2 and 3. The two existing names needed decisions. First light.png was new. Back and Cancel restored the range. |
| [B21 · Empty area](B21.png) | The menu offered New Folder, Paste and Extract All. Extract Selected was absent. Escape left the archive list focused with no selection. |

The ZIP and both files already in Projects matched their original
bytes. The driver also checked for unexpected output.

## B09, B10, B11 and B25 on macOS 27

The Full direct package from `7382aefef6f5d264f70db9101e5936b6deb4c044`
ran in a disposable macOS 27.3 (26C62) guest on Apple silicon, Light,
1920 × 1080 at 1×. Each original document capture includes the native
title bar and measures 1280 × 800 points. Use the
[keyboard driver](../../scripts/check_macos_keyboard_workflow.swift)
from `875d35079` with `--workspace-search` and
[Field notes.zip](../../docs/verification/macos-workspace.md#reproduce-the-first-route).

| State | Result |
| --- | --- |
| [B09 · Collapsed branch](B09-search.png) | Clicking the disclosure triangle cleared the hidden selection. The Inspector returned to Archive Info. Keyboard focus stayed on Illustrations even after expanding it again. |
| [B10 · Image results](B10-search.png) | Command-F and four individual keystrokes produced `.png`. The three images appeared under their parent with no selection. |
| [B11 · No matches](B11-search.png) | Replacing the query with `summit` left Extract All available and disabled Extract Selected. Escape returned focus to the unfiltered list. |
| [B25 · Selected result](B25-search.png) | Clicking Alpine lake.png kept all four rows. The Inspector showed the nine color patches. Show All listed only entry 1 at Illustrations/Alpine lake.png for a decision. |

Back and Cancel returned to the same selection and query. The run
compared the source ZIP and both existing files in Projects with the
fixture and rejected unexpected output.

## B02, B22, B23 and J02 on macOS 27

These are original window captures of the Full direct package from
`0a91c07d8fcb4f3bb378a7043cb126279994b6a4`. Run the
[keyboard driver](../../scripts/check_macos_keyboard_workflow.swift)
with `--workspace-toolbar`, Keyboard navigation enabled and
[Field notes.zip](../../docs/verification/macos-workspace.md#reproduce-the-first-route)
in a fresh disposable guest. The run used macOS 27.3 (26C62), Apple
silicon, Light, 1920 × 1080 at 1×. The document measures 1280 × 800
points including native chrome. The palette extends past the document
on both sides, so its frame includes the guest desktop along the edges.

| State | Result |
| --- | --- |
| [B02 · Icons Only](B02-toolbar.png) | The three groups precede Share, Search and Inspector. Alpine lake.png stays selected in Outline with its nine-tile preview. |
| [B22 · Icons and Text](B22-toolbar.png) | AppKit labels the groups Archive, Files and Modes. The taller toolbar moves the column headings and Inspector down together. |
| [B23 · Text Only](B23-toolbar.png) | Collect and Direct Mode have separate targets. Save and Collect report disabled in all three modes. Hide Inspector and Show Inspector each change the pane and the next available action. |
| [J02 · Customize Toolbar](J02-toolbar.png) | After restoring icons and toggling the toolbar twice, drag Archive past Files, then remove Archive. Test Archive from the menu verified 89 entries. Dragging the standard set back restored the original order and availability. |

All five steps passed. The driver checked the selected row and compared
the ZIP with the original after changing the toolbar. This run used
Accessibility actions and pointer and keyboard events. It did not test
spoken feedback.

## J03 on macOS 27

The [document after the drag](J03-drag.png) and the [Columns page](J03-settings.png)
show the Full direct package at `3ad5e6a8de53c53e188017573deea61470a9ffe9`.
The original window captures include the native title bars. They use
macOS 27.3 (26C62), Apple silicon, Light, 1920 × 1080 at 1× in a disposable VM.
The document measures 1280 × 800 points and Settings measures 800 × 540.

Run [the keyboard driver](../../scripts/check_macos_keyboard_workflow.swift)
with `--workspace-columns` on [Field notes.zip](../../docs/verification/macos-workspace.md#reproduce-the-first-route)
and Keyboard navigation enabled. The drag narrowed the accessible
Modified heading from 170 to 148 points, excluding resize handles.
Size moved to its left. Alpine lake.png remained selected with the same
nine-tile preview. Space hid Size, then Tab and Space moved Modified up.
Name stayed fixed. The off switch below the table kept manual sizing.
Command-W returned to the same selection. In a new process the replay
selected the image again, checked that Size was hidden, showed it and
measured the same 148 points. The source bytes matched.

## Mac Settings and presets on macOS 27

Run [the keyboard driver](../../scripts/check_macos_keyboard_workflow.swift)
with `--workspace-preferences` and
[Field notes.zip](../../docs/verification/macos-workspace.md#reproduce-the-first-route).
These are native windows with title bars from the ad hoc Full debug
build at `e0f2db7094dc324784477653171b159ec02399e5`.
The Apple silicon guest ran macOS 27.3 (26C62), Light, 1920 × 1080 at
1×. Settings and the preset editor are 800 × 540 points. The two
document sheets appear over a 1092 × 666 window. The folder names
belong to fixtures in the disposable guest.

| Action | Observed result |
| --- | --- |
| [J04 Extracting](J04.png) and [J05 Creating and Saving](J05.png) | The next [extraction](J04-expanded.png) opened expanded with Review copies and the download mark checked. New Archive remained compact with Standard ZIP limits. Cancel wrote no output. |
| [J06 Opening Files](J06-draft.png) | [Review](J06-review.png) showed CP850 and 89 paths. Cancel kept the selection and source bytes. |
| [J07 Formats](J07-zip.png) | Sorting and searching for `zip` kept ZIP selected and showed its provider and supported operations. |
| [J08 Places](J08-offline.png) | Proofs moved above Offline. Removing that favorite left Proof.txt intact and Offline still missing. |
| [J09 Filters](J09-copy.png) | The new ID differed. The rules on disk and the JSON copied to the pasteboard matched the original. |
| [J10 Creation](J10.png) and [extraction](J10-default.png) | [J15 Weekly](J15.png) showed Release-Photos.7z. [J19 Review copies](J19.png) used a new folder. Each editor kept changes local until Save. |
| [J16 Invalid record](J16-refused.png), [confirmation](J16-review.png) and [result](J16.png) | The invalid second record and Escape each left the settings file byte for byte unchanged. Confirming selected Weekly 2 and preserved the two defaults. |
| [J20 Before approval](J20.png) and [after a change](J20-edited.png) | Saving a one-minute limit required a new approval. The driver checked the saved timeout and approval separately because the time control is below the visible area. The marker file never appeared. |

## Free and default applications on macOS 15

These are complete native windows of the App Store variant from
`f09a89460cd753402e621fdeac44061db05fd9df` on macOS 15.8.3 (24H241),
Apple silicon, 1024 × 768 points at 1×, Light.

- [L01, Free with Notes.zip](L01-toolbar.png), 1024 × 684. The
  [local store replay](https://github.com/stokaro/arcforge/actions/runs/52772847510/job/163357824211)
  cleared purchases, opened the one-member ZIP and recorded the toolbar
  before the trial. The trial added commands to the same window. This
  frame predates the separate app menu and Settings assertions.
- [J22, ZIP still opens in Archive Utility](J22-denied.png), 800 × 540.
  The [association replay](https://github.com/stokaro/arcforge/actions/runs/52772847510/job/163357824103)
  selected ZIP under Formats and requested the change. macOS denied it.
  The ZIP row remained selected, the system returned the same handler
  and the explanation above the table described the Finder alternative.
  This capture predates the filter check. See the [earlier direct
  package results](../settings-and-activity/README.md#macos) for approval
  and a partially changed TAR family on macOS 26.

## J22 and J23 in the Store build

The [packaged tests](../../docs/verification/macos-workspace.md#j--settings-filters-and-presets)
used `802f4b0ab8dc373ac6a8f5d42fd2fe708bac6a00` on Apple silicon,
1024 × 768 points at 1×, Light. Each native window below measures
800 × 540 including the title bar.

- On macOS 15.8.3 (24H241), [J22](J22-filter.png) shows the `zip`
  filter, selected ZIP and unchanged Archive Utility handler after
  [denial](https://github.com/stokaro/arcforge/actions/runs/52823469066/job/163531627939).
  The full explanation above the table includes the route through Finder.
- For J23, use the test store and the Print handoff preset. Afterward
  shows Remove Programs and the reason the program cannot run. There
  is no approval button. Cancel once and check that the saved preset
  still includes the program. Remove it again and save. Both replays
  checked all 26 steps, including the saved notification, no remaining
  program or approval and identical input files.

| System | Imported | After Remove Programs, before Save |
| --- | --- | --- |
| [macOS 15.8.3 (24H241)](https://github.com/stokaro/arcforge/actions/runs/52823469066/job/163531628138) | [Program disabled](J23-15-restricted.png) | [Notification on](J23-15-removed.png) |
| [macOS 27.0.1 (26A434)](https://github.com/stokaro/arcforge/actions/runs/52823469066/job/163531628234) | [Program disabled](J23-27-restricted.png) | [Notification on](J23-27-removed.png) |

## Settings, Help and installation

These are native windows, menus and alerts from the
[packaged workspace run](https://github.com/stokaro/arcforge/actions/runs/52532814489/job/162530399174)
at `ac1e89d49` on macOS 26.7.3 (25G342), Apple silicon, 1024 × 768 points,
1×, light. Run [the integration script](../../scripts/check_macos_full_integration.sh)
on a disposable hosted Mac with the Full direct package and Field notes.zip.
It uses the keyboard driver’s `--workspace-settings`, `--workspace-help` and
`--workspace-installers` routes. Captures use the bounds of the named
window or menu. The installer checks use a private home folder.

| Frame | What to check |
| --- | --- |
| [J13](J13.png) and [J13 with focus](J13-focus.png) | Down previews Extracting for the query “quarantine” while focus stays in Search. Return moves the focus ring to Leave out the download mark. The switch stays off. |
| [K01](K01.png) and [K04](K04.png) | The Help menu contains the macOS search field and the local support commands. About identifies the direct download, level and version. Command-W closed just About and preserved the selection. |
| [N01](N01.png) | The application menu starts with one install command for each missing component. The checks also inspect the menu after installation and removal. |
| [K06](K06.png), [K07](K07.png) and [K08](K08.png) | Choose the current account, move the application, repair the link and remove it. Confirm the displayed destination at each step. The destructive action leaves Cancel as the default. |
| [K09](K09.png) and [K10](K10.png) | The importer prompts describe the current account, coverage and delayed reindexing. The checks compare the installed files and verify that removal preserves an unrelated file in the same folder. |

This run passed the Settings and installer groups. K01–K04 passed before
the K05 search result check failed. The frames do not establish live
Spotlight indexing or an administrator installation.

## M10 and M11 on both Mac architectures

These Full package captures include native window chrome. On two
GitHub-hosted Macs the [pointer replay](../../scripts/check_macos_marquee.swift)
opened the 200-row long Outline from
[generate_ui_fixture.py](../../scripts/generate_ui_fixture.py).
Both the app and the driver came from
`15bff0d57a59362a5d34699e0732f4e12f6b6e61`. Each ran both
directions with Reduce Motion off and on. These six frames show one
direction from each machine, in Light at 1×.

- [Apple silicon](https://github.com/stokaro/arcforge/actions/runs/52772859257/job/163341821469)
  ran macOS 26.7.3 (25G342) at 1024 × 768 with a 944 × 628 window.
  With normal motion, [start at entry 001](M10-down.png), [hold below
  the window](M10-down-outside.png) and [release](M11-down.png).
  The selection grew from 12 to 81. After release the table showed
  entries 058 to 081 and the Inspector still listed 001 first.
- [Intel](https://github.com/stokaro/arcforge/actions/runs/52772859257/job/163341821486)
  ran macOS 15.8.3 (24H241) at 1920 × 1080 with a 1120 × 700 window.
  With Reduce Motion on, [start at 078](M10-up.png), [hold above the
  window](M10-up-outside.png) and [release](M11-up.png). The selection
  grew from 11 to 65, with 014 first. During the moving capture the
  Inspector showed 62 and the status line 63. Both showed 65 after release.

All four pointer reports recorded both releases. Three subsequent
samples checked the visible rows and selected pixels. This revision
did not measure a full two seconds of stability or assert the text of
the count. The current driver requires both. Other checks in those
jobs failed, including the large PDF replay.

The [revised replay](../../scripts/check_macos_marquee.swift) (Git blob
`a54727c7b210c7948db0c7a43ca7edc65147d493`) scrolls to the bottom
between gestures. These full-window captures use the same 200-row fixture
and a direct Full debug build of `79de304b9698d216683ea2828520096484af196a`
on a disposable Apple silicon Mac running macOS 27.3 (26C62), Light,
1920 × 1080 at 1×, 1120 × 700 window, normal motion.

- [Begin with entry 199 visible](M11-bottom.png). Rows 185 through 195
  have blue backgrounds. Both counts read 11.
- [Hold above the window](M11-bottom-held.png). The visible selection
  starts at 133. The Inspector lists 63 items while the path bar shows
  64. It also occurred with Reduce Motion on.
  [Counts during a held marquee](#counts-during-a-held-marquee) has the
  cause and the fix.
- [Release outside](M11-bottom-release.png). Both counts read 66
  and the rectangle is gone. The row positions, selected rows and
  status count stayed fixed for six samples over 2.29 seconds.
  With Reduce Motion on, five samples covered 2.01 seconds. The
  downward releases held 82 and 83 items respectively for over
  two seconds. Both ZIPs matched the input after exit.

## Counts during a held marquee

[measure_macos_marquee_counts.swift](../../scripts/measure_macos_marquee_counts.swift)
recorded the window with ScreenCaptureKit on a disposable Apple silicon
Mac with macOS 27.3 (26C62), 1920 × 1080 at 1×, 1120 × 700 window, and read
the count of the Inspector and of the path bar in each frame. It drags from
the top of the 200-row Outline to below the window and holds there.

| Build | Run | Frames with both counts | Path bar ahead |
| --- | ---: | ---: | ---: |
| `db904af82`, Free package | 1 | 256 | 97 ([frames](marquee-counts/before.tsv)) |
| With the fix, release build | 1 | 254 | 4 ([frames](marquee-counts/after.tsv)) |
| With the fix, release build | 2 | 265 | 6 |

Before, the path bar had each new count one frame, about 16 ms, before the
rows and the Inspector. A log of the app showed that it sets both to the same
count in one pass, so macOS shows the new text of the AppKit label before the
Metal picture of that pass. The position of the AppKit controls is not early:
the Inspector tabs followed a dragged divider with no lag.

With the fix both counts are equal while the list scrolls, for 170 and 180
frames in a row. The frames that are left are the first jumps of the pointer,
when several passes fall into one frame of the display, and the release.

## Mac divider drags and compact columns

The [divider replay](../../scripts/check_macos_keyboard_workflow.swift)
used the direct Full package built at `13d07f83d3bb68c0ef3809938462e06b34697b4f`
on a disposable Apple silicon Mac running macOS 27.3 (26C62). Each
capture includes the native title bar in Light at 1× on a 1,920 × 1,080
display. Run `--workspace-dividers` with the [Field notes fixture](../../docs/verification/macos-workspace.md#reproduce-the-first-route).
The first three steps keep Alpine lake.png selected. The replay
measured the same vertical offset in Outline and verified the ZIP bytes.

| State | Window in points | Files, archive and Inspector in points |
| --- | --- | --- |
| [M01](M01.png) after dragging Files | 1,092 × 666 | 313, 419, 360 |
| [M02](M02.png) while holding Files closed | 1,092 × 666 | 0, 732, 360 |
| [M05](M05.png) and [the last column](M05-Ratio.png) | 900 × 580 | 260, 280, 360 |
| [M03](M03.png) and [Information after Command-I](M03-restored.png) | 1,092 × 666 | 197, 608, 287 |

Both drags reopened their pane before mouse-up. After collapsing again
and releasing, Command-B restored 313 points and Command-I restored 287
with Information selected. At compact width the date is clipped. Scrolling
reaches Ratio and returns to Name. Widening the window restored the
original 313 and 360 points. The Inspector check used the same image
and appearance throughout. This run measures layout and selection,
leaving display cadence to the physical monitor check.

The repeat included a scrolled folder of 80 entries. Compare Survey
[before](M01-scrolled.png) and [after widening Files](M01-widened.png)
from 197 to 313 points. The selected 72.txt started 377 points below
the list origin in both frames. The visible rows were unchanged, with
79.txt at the bottom. Up then selected 71.txt.
