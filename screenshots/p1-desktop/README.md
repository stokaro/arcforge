# Archive windows and short forms

## View in Free and Full on macOS 15

These are 1180 × 90 pixel crops of the native title bar and toolbar.
Both jobs ran on Apple silicon with macOS 15.8.3 (24H241), in Light
at 1×. They used the development packages built from
`1ca310407cd401f075f6a8933321195f1efc141b` (head `36c9f9587`).
Run [the toolbar check](../../scripts/check_macos_toolbar_overflow.swift)
with the packaged ArcForge.app and an empty output directory on a
disposable Mac. It opens Overflow.zip, requests 1180 × 700 points and
saves the top 90 points before exercising the overflow menu.

[Free](https://github.com/stokaro/arcforge/actions/runs/52544924699/job/162573136904)

![Free toolbar with a single View button beside Archive](mac-toolbar/free.png)

[Full](https://github.com/stokaro/arcforge/actions/runs/52544924699/job/162572238353)

![Full toolbar with View between Add and Delete in Files](mac-toolbar/full.png)

Free centers View under one icon. AppKit exposes it directly as
`AXButton View`. Full keeps the Files caption under Add, View, Delete
and New Folder. In both crops the text fits below the icons and Search
stays clear of the group to its left. The checks resize to 1050, 900
and 1050 points and compare the available commands with the overflow
menu. These crops do not show the archive rows or the full Inspector.

## ArcForge Unpacker on macOS 15 and 26

The [native runs](https://github.com/stokaro/arcforge/actions/runs/52291722309)
used the same ARM64 development package from merge
`7d1f64dd609dc59f92b3a4a71fc96df4289d464b` (head `6db5db392`).
Both hosted displays were 1024 × 768 points at 1×. On each system,
[the Swift driver](../../scripts/capture_macos_settings_activity.swift)
recorded 88 steps and no failures. To reproduce, run the two Unpacker
jobs in [CI](../../.github/workflows/ci.yml). They run the driver with the
packaged app, an empty output directory and the `unpacker` argument.
The driver makes Trip Photos.zip, Field Data.rar and a 7-Zip sample
named Packed Data.zip to exercise content detection.

| macOS 15.8.3 (24H241) | macOS 26.7.3 (25G342) |
| --- | --- |
| ![Light startup window with the ArcForge line below the drop target](unpacker-15/01-empty-window-light.png) | ![Dark startup window with the same link](unpacker-26/01-empty-window-dark.png) |
| ![Help menu in dark mode](unpacker-15/06-menu-help-dark.png) | ![File menu in light mode](unpacker-26/04-menu-file-light.png) |
| ![RAR refusal in dark mode](unpacker-15/15-rar-refused-dark.png) | ![7-Zip refusal in light mode](unpacker-26/23-seven-zip-refused-light.png) |

The startup frames (1024 × 681 and 1024 × 674) include native chrome.
The quiet line fits beside the icon on one baseline below the main
action. It leaves the toolbar and Inspector unchanged. Both appearances
expose one accessibility link named “ArcForge creates ZIP files. Pro
opens RAR and 7z. View in App Store”. The menu details (894 × 420 and
760 × 420) show the enabled creation link over actual archive rows.
The alert regions (1024 × 716 and 1024 × 709) include system chrome.
The default action is OK, and the optional store action has a separate
label. Both identify the detected format even with a misleading extension.

### Unpacker with Increase Contrast

The subsequent [macOS 15](https://github.com/stokaro/arcforge/actions/runs/52316200456/job/161799214929)
and [macOS 26](https://github.com/stokaro/arcforge/actions/runs/52316200456/job/161811652376)
runs completed 92 steps each, including extraction and dismissal of the
completion sheet. They used head `27ab70ebb` and package merge
`747bd60c14608e9e1bdda50692455b929e69bc9e` with the same fixtures, OS
builds and display geometry as above. The macOS 26 job also runs the
driver with `unpacker-contrast` after enabling Increase Contrast.
All four extra steps passed. The driver read back the system setting and
found one named link.

| Light | Dark |
| --- | --- |
| ![Dark text and underlined store link](unpacker-26/contrast/01-empty-window-light.png) | ![White text and underlined store link](unpacker-26/contrast/01-empty-window-dark.png) |

These full window captures (1024 × 674) show stronger toolbar outlines,
a clear underline and the complete sentence aligned with the icon.
The sidebar, Open button and Inspector retain their positions.

### Larger text and VoiceOver on macOS 26

The [next packaged replay](https://github.com/stokaro/arcforge/actions/runs/52325419563/job/161844364731)
used `d74983ac7` as `95556bc2b247e513222ee0de5725033f83724cb7` on
macOS 26.7.3 (25G342), Apple silicon, 1024 × 768 at 1×. Both screenshots
include the 1024 × 674 window and toolbar. Start with no archive, enable
Increase Contrast, press Command-= six times and reset with Command-0.

| Light | Dark |
| --- | --- |
| ![The complete underlined link in the larger layout](unpacker-26/contrast/02-larger-text-light.png) | ![The enlarged link and icon below the open button](unpacker-26/contrast/02-larger-text-dark.png) |

In each appearance the link grew from 28 to 75.8 points tall. The text
wraps to three lines without clipping or covering Open Archive. The icon
stays beside it. The wider sidebar labels can scroll horizontally. The
window still has one link. All eight contrast steps and the 92 ordinary
steps passed. The [macOS 15 replay](https://github.com/stokaro/arcforge/actions/runs/52325419563/job/161830774194)
also passed the 92 ordinary steps.

On the same macOS 26 build, the [VoiceOver driver](../../scripts/check_macos_voiceover_row.swift)
read the [Unpacker link](https://github.com/stokaro/arcforge/actions/runs/52325419563/job/161844364668)
after the pointer command left the cursor on the toolbar. Moving to
keyboard focus produced one complete label with the link role. The
[New Archive run](https://github.com/stokaro/arcforge/actions/runs/52325419563/job/161844365523)
recorded “More Options button” once. The driver did not follow the link.
The public product page still requires a check after publication.

## Short and full forms on macOS 26

The [native GUI job](https://github.com/stokaro/arcforge/actions/runs/52298443566/job/161739249409)
built `3ae01c168` with the base branch, merge
`ef23aa674621534580865f9073b266acc3db4008`, on macOS 26.7.3 (25G342)
ARM64. The display was 1600 × 1200 at 1× in light appearance. These are
unaltered AppKit window captures, including the surrounding document for
sheets. The debug build used Metal and the native-capture feature.

Run the macOS 26 capture step in [CI](../../.github/workflows/ci.yml)
with an empty output directory named Field notes. The fixture generator
creates workspace-demo.zip with images. New Archive uses the synthetic
Agenda.txt, Linked Notes and Station Log inputs. One link points outside
the selection, so both pages show its warning. The short page selects
the suggested filename. The count opens the Files page.

| New Archive (660 × 516) | Files (660 × 516) |
| --- | --- |
| ![Name, destination, purpose and password](forms-macos-26/192-new-archive-simple.png) | ![The same inputs on the Files page](forms-macos-26/172-new-archive-files.png) |

The name has keyboard focus and the primary button remains at bottom
right. The long link warning wraps above the buttons. The full form uses
the same footprint and scrolls the detailed content separately from
the sidebar and footer.

| Extract (1280 × 800) | More Options (1280 × 800) |
| --- | --- |
| ![Destination and placement for one selected folder](forms-macos-26/193-extract-simple.png) | ![Scope, conflicts and the disclosure for limits](forms-macos-26/35-extract-options.png) |

Select Documents and choose Projects as the destination. The expanded
sheet keeps that destination and selection. Its policy labels and
controls fit without obscuring the warning or footer. The folder name
is disabled for direct placement. The archive rows, toolbar and
Inspector dim behind the sheet.

A subsequent, separate outline-scroll check stopped when WindowServer
did not return an image at the lower edge. These four frames predate that
failure. They do not establish VoiceOver speech or large-text behavior.

## New Archive on a Mac display with few points

AppKit does not enlarge the text of a window, so large text on a Mac means
a display with fewer points. A disposable Apple silicon Mac with macOS
27.3 (26C62) had its display set to 1024 × 576 at 1×, in Light. That is
lower than the 1024 × 640 points of a small MacBook at its largest text.
The app was the Free package of
[run 53240486658](https://github.com/stokaro/arcforge/actions/runs/53240486658),
commit `db904af82`. Choose File > New Archive…, then More Options.

| Short form | Full form |
| --- | --- |
| ![Files, name, More Options and Create above the Dock](forms-small-mac-display/new-archive-short.png) | ![The Files page with Fewer Options, Continue and Create](forms-small-mac-display/new-archive-full.png) |

Accessibility reported every button of both footers inside the part of the
screen that the menu bar and the Dock leave free. The pages scroll above
the footer. The lower edge of the full form is behind the Dock by 4 points.

## Unpacker listing at 2×

The [listing rehearsal](https://github.com/stokaro/arcforge/actions/runs/52298443637/job/161749062538)
used the packaged Unpacker from merge
`ef23aa674621534580865f9073b266acc3db4008` (head `3ae01c168`) on macOS
26.7.3 (25G342) ARM64. Run the Unpacker listing job in the
[Mac App Store workflow](../../.github/workflows/mac-app-store-candidate.yml)
to reproduce the five scenes. The light desktop was 1480 × 960 points,
the window 1440 × 900 points (2880 × 1800 pixels).

![Empty Unpacker with one link below the drop target](retina/00-empty-window-light.png)

The original window capture includes the toolbar. The small ArcForge icon
and one line fit between the sidebar and Inspector, below the Open button.
The accessibility report found one link with the full description. Later
scenes used Trip Photos.zip. The driver reported no failures and both
sample archives were unchanged. This is a development reference. The
workflow made no change to the public listing.

## ArcForge purchases on macOS 27

The [packaged purchase test](https://github.com/stokaro/arcforge/actions/runs/52298443566/job/161755313181)
ran on macOS 27.0.1 (26A434) ARM64, in light appearance on a 1024 × 768
display at 1×. It used the same merge
`ef23aa674621534580865f9073b266acc3db4008` (head `3ae01c168`). The
prices below come from the local Xcode test store. They are test values.

Run the purchases job in [CI](../../.github/workflows/ci.yml) to reproduce
the scenes. [The test host](../../scripts/check_macos_store_purchases.py)
starts a local session for the development app. The Swift driver opens a
copy of multifile.rar and a Notes.zip with one text file. It visits the
levels window from the RAR alert and the application menu.

| Before starting the trial (720 × 544) | After buying Pro (720 × 570) |
| --- | --- |
| ![All three levels with one trial button](store-27/01-levels-and-prices-light.png) | ![Pro marked as bought and the upgrade price](store-27/03-pro-bought-light.png) |
| After upgrading (720 × 483) | After refunding the upgrade and disconnecting (720 × 501) |
| ![Ultimate ownership in the native window](store-27/04-ultimate-bought-light.png) | ![Pro remains available and prices can be reloaded](store-27/05-no-network-light.png) |

These are unedited window captures including the AppKit title bar. The
three columns keep their labels and price buttons aligned. The footer
remains visible as the trial and network messages change height. The
underlying archive toolbar gained commands during the trial and lost them
at expiration. All 30 recorded steps passed on this system. A separate
trial frame showed a duplicate end date, addressed in the follow-up.
The macOS 15 run stopped at the final repurchase after a refund. Neither
run used a live store account.

### Restore Purchases on two macOS versions

Both [macOS 15.8.3 (24H241)](https://github.com/stokaro/arcforge/actions/runs/52345982888/job/161917159632)
and [macOS 27.0.1 (26A434)](https://github.com/stokaro/arcforge/actions/runs/52345982888/job/161917159697)
passed 50 steps each on head `3877bc029` in merge
`b6ba5358a837f4d09b4af04de177b39ae06fb80b`. Both ran the packaged ARM64
application with the fixtures above at 1024 × 768, light appearance and
1× scale. Each capture includes the system title bar.

| Restored on macOS 15 (720 × 475) | Restored on macOS 27 (720 × 483) |
| --- | --- |
| ![Restored Ultimate after restarting ArcForge](store-15/04-ultimate-restored-light.png) | ![The same verified purchase on macOS 27](store-27/04-ultimate-restored-light.png) |
| Trial on macOS 15 (720 × 480) | First launch offline on macOS 27 (720 × 501) |
| ![One trial deadline below the three columns](store-15/02-trial-runs-light.png) | ![Unavailable prices, Try Again and no trial offer](store-27/05-first-use-offline-light.png) |

Buy Ultimate directly, quit, reopen and choose Restore Purchases. The
test host counted one Ultimate purchase before and after the restore.
Both paid columns show the included features as bought. No upgrade or
trial button remains. Clear the test account and restore again. No
transaction appears and the app stays at Free.

With the test store offline at first launch, the two-line explanation
leaves room for Try Again. After an earlier Pro purchase, Pro stays
available offline. Both runs also checked expiration, refunds, parental
approval and a simulated purchase on another device. The trial date
appears once. Prices are local fixtures. The [account checks](../../appstore/review-notes.md)
still require a signed build.

### Declining an upgrade

![Pro stays available after an upgrade request is declined](store-27/06-declined-upgrade-light.png)

The [packaged purchase replay](https://github.com/stokaro/arcforge/actions/runs/52405672935/job/162119031069)
ran on macOS 27.0.1 (26A434) ARM64 at 1024 × 768 and 1× in light appearance.
The 720 × 544 capture includes the native title bar. The package used
`108fa7d0e25e3ed4d808f39ac9068cc48b39ee73` (head `13b52b78b`).

In the Xcode store, buy Pro and request its upgrade with Ask to Buy on.
Quit, decline in the test host, verify the remaining purchase and relaunch.
Pro alone shows Bought. The upgrade price, trial and Restore Purchases
remain available. No waiting message or success notice covers the footer.
The separate approval step also passed. The later cancellation step in
this run showed an error and failed. This capture covers only the relaunch.

## Listing examples on macOS 26

The [ArcForge](https://github.com/stokaro/arcforge/actions/runs/52397914820/job/162091684807)
and [Unpacker](https://github.com/stokaro/arcforge/actions/runs/52397914820/job/162091684709)
listing jobs ran on macOS 26.7.3 (25G342) ARM64. Both used the development
packages from `13310e362bcfc0ff6477f87d71bc8b8ba34ff70b` (head
`49ac94700`). These light window captures include the native toolbar,
1440 × 900 points at 2×.

| ArcForge with Design Assets.zip | Unpacker with Trip Photos.zip |
| --- | --- |
| ![New Archive with both files summarized and the ZIP and password controls visible](retina/03-create-zip-light.png) | ![Unpacker showing Color-study.png from Photos in the Inspector](retina/01-unpacker-browse-zip-light.png) |

Run the two listing jobs in the [candidate workflow](../../.github/workflows/mac-app-store-candidate.yml).
The ArcForge driver checks the two input names, collapses Files and
selects the proposed output name. The summary, folder, ZIP choice,
password switch and both action buttons fit without scrolling.
In Unpacker the highlighted row, path and image agree. Both sample ZIPs
passed an independent CRC check and contain no file from the unknown
type test. All eleven listing scenes measured 2880 × 1800 pixels.

## Short and full forms on Linux ARM64

The [native Linux job](https://github.com/stokaro/arcforge/actions/runs/52298443566/job/161739728923)
used head `3ae01c168` in merge `ef23aa674621534580865f9073b266acc3db4008`.
The desktop ran Ubuntu 24.04.5 LTS, Xvfb, Openbox and Mesa software
OpenGL, with the light theme, one pixel per point and 100% zoom.
Reproduce with [the Linux capture script](../../scripts/run_linux_gui_capture.sh)
using `--target aarch64-unknown-linux-gnu --directory "Field notes"` on
a clean hosted desktop. Use the same demo ZIP and inputs as on macOS.

| New Archive | Files |
| --- | --- |
| ![Name selected and the link warning above it](forms-linux/192-new-archive-simple-native-window.png) | ![The six steps and original files](forms-linux/172-new-archive-files-native-window.png) |

These 802 × 665 X11 captures include Openbox decorations. The name
selection and focus ring are visible. Opening Files keeps the window
size and the bottom action row stable. This leaves extra space under
the password switch on the first page.

| Extract | More Options |
| --- | --- |
| ![Direct placement of the selected folder](forms-linux/193-extract-simple.png) | ![The same destination with all policies](forms-linux/35-extract-options.png) |

These 1280 × 800 client captures omit window decorations. The archive
selection, sidebar, toolbar and Inspector stay in place. The destination
keeps its final folder visible while the longer path is shortened on the
left. The policy controls and explanation fit above the bottom buttons.

The capture suite finished. A later XTEST replay created a ZIP from the
name field, canceled a separate run and created multiple parts. It then
found that New Archive could lose keyboard focus to an existing owner
window. The static frames do not establish keyboard or Orca behavior.

### Screen reader checks

On [Linux x64](https://github.com/stokaro/arcforge/actions/runs/52333760174/job/161860126567)
at `90f1cd42e`, all 12 window steps and nine New Archive steps passed.
[Orca](../../scripts/check_x11_form_speech.py) sent “More Options push
button” and “Fewer Options push button” to Speech Dispatcher. Speech
Dispatcher accepted both messages. This checks words and roles up to
the speech service. It does not measure audio quality.

## Windows title menus

Open South archive.zip from the
[document replay](../../scripts/check_windows_document_windows.ps1),
click File, then move the pointer to Edit. The driver locates the
two headings through UI Automation and reads the native popup's item
labels. These light, 1024 × 720 window captures include the system
caption buttons on a 1024 × 768 Windows 11 ARM64 desktop (25H2,
build 26200.10251, 100%). Both use a debug build of the Win32 desktop.

| Before, head `89dd31882` | After, head `bfb190909` |
| --- | --- |
| ![New archive and New window remain after hovering over Edit](menus-windows/01-stale-file.png) | ![Edit stays highlighted above Undo and Redo](menus-windows/02-edit.png) |

[Before the change](https://github.com/stokaro/arcforge/actions/runs/52368914067/job/161979747651),
File remained open after five seconds with the pointer at (66, 16).
[Afterward](https://github.com/stokaro/arcforge/actions/runs/52372153889/job/161990867557),
both slow and fast moves switched menus, as did a click after keyboard
navigation. Edit lines up with its popup. File loses its hover fill,
the archive rows stay in place and the centered title and toolbar keep
their previous spacing. This replay subsequently failed on standalone
Alt. The pictures establish the pointer behavior only.

### Two displays

[The display check](https://github.com/stokaro/arcforge/actions/runs/52372142218/job/161990817074)
used merge `23d2a8a37` of `bfb190909` on Windows Server 2025 x64
(24H2, build 26100.34034). Run the
[monitor replay](../../scripts/check_windows_monitor_moves.ps1) with
`-CaptionMenus` on the two hosted 1920 × 1080 displays. The second is
a virtual display to the right of the primary. With a requested width of
640, the app kept its minimum 900-pixel client width at 96 DPI. Both
light captures include the frame, native popup and empty workspace.

| 100%, 902 × 521 | 150%, 1356 × 783 |
| --- | --- |
| ![Edit on the primary display](menus-windows/03-edit-100.png) | ![Edit after dragging to the second display](menus-windows/04-edit-150.png) |

The popup followed the heading at 96, 144 and 96 DPI. Its shortcuts
stay in a separate right column. It opened above the heading near the
bottom edge at 144 DPI, entirely inside the working area. The four
monitor steps passed. The separate Narrator step in this job could
not read the edit value through UI Automation.

### Keyboard and Extract

The [ARM64](https://github.com/stokaro/arcforge/actions/runs/52373782993/job/161996485459)
and [x64](https://github.com/stokaro/arcforge/actions/runs/52373782993/job/161996485473)
document replays at `557de3233` passed all 19 steps, including standalone
Alt, F10, Alt+F, both arrows, Escape and wrapping from File through Help
to Archive. The [display replay](https://github.com/stokaro/arcforge/actions/runs/52373784573/job/161996481237)
passed at both scales on merge `18098d3d6`.

To reproduce the two frames below, run the
[document replay](../../scripts/check_windows_document_windows.ps1) with
the debug build. It chooses Extract all from Archive for South archive.zip,
selects the empty Extract here directory, expands More options, collapses
the dialog and cancels. The directory stayed empty. Both pictures are
from the Windows 11 ARM64 run (25H2, build 26200.10251, 1024 × 768,
100%, light) and include the native frame.

| Extract, 601 × 298 | More options, 601 × 420 |
| --- | --- |
| ![New folder and destination above Extract](forms-windows/03-extract.png) | ![The same destination and name with scope and limits](forms-windows/04-extract-options.png) |

The name and placement stay on the same baselines. The warning wraps
without clipping in both views. The extra rows and limits move the action
buttons down without changing their order.

### New archive with Narrator

The [Narrator run](https://github.com/stokaro/arcforge/actions/runs/52376016201/job/162004114055)
used merge `b0ec7321c` of `1193d49b0` on Windows Server 2025 x64
(24H2, build 26100.34034, 1024 × 768, 100%, light). Run the
[speech check](../../scripts/check_windows_narrator_reading.ps1) with
`ARCFORGE_NARRATOR_NEW_ARCHIVE=1`. It opens Field notes.txt with
`--compress`, reports the focused Edit, tabs to More options and presses
Space. The speech recap included the name, its value and the button role.

| New archive, 632 × 366 | Files, 842 × 613 |
| --- | --- |
| ![Name selected with Password off and Create ready](forms-windows/01-new.png) | ![Six pages with the original file selected](forms-windows/02-new-options.png) |

Both frames include the system caption and the blue Narrator cursor.
In the second frame the cursor outline is still moving to the relocated
button. The row labels and file details fit, and the exposed space next
to the list is clear. On `557de3233` this space still contained part of
the previous name and folder. The replay now checks that strip of pixels.
