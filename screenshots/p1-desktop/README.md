# Archive windows and short forms

## Windows x64, native light appearance

These are unedited desktop captures including the operating system frame. The
[Windows 2025 x64 job](https://github.com/stokaro/arcforge/actions/runs/52291722471/job/161716652379)
built commit `6db5db392` with the base branch, merge
`7d1f64dd609dc59f92b3a4a71fc96df4289d464b`. The process ran on Windows
10.0.26100 at 96 DPI (100%). The top level class was
`WinUIDesktopWin32WindowClass`. The debug build used the same staged Windows
App SDK files as packaging.

Reproduce on a disposable hosted desktop with
[Windows archive workspace](../../.github/workflows/windows-workspace.yml) and
[the input script](../../scripts/check_windows_workspace.ps1). The script
creates Field notes.zip with two text files, a CSV and a Photos folder.
It reads the named rows in the accessibility tree before using the mouse.

| Open the archive | Click More commands |
| --- | --- |
| ![Four items and their sizes in the archive](windows-x64/01-archive.png) | ![The command groups in the flyout](windows-x64/02-more.png) |

The 754 × 512 window leaves room for four readable columns at this width.
The icon column, disclosure area and row labels stay clear of the command bar.
Search is in the title bar. The navigation pane collapses to icons, with the
archive marked by a blue strip. The flyout extends the capture to 788 × 512.
The Inspector is absent in this revision.

| Press Ctrl+N | Choose More options |
| --- | --- |
| ![New archive with the default name selected](windows-x64/03-new-archive.png) | ![The Files page with the six steps](windows-x64/04-files.png) |
| Choose Fewer options | Cancel, select Agenda.txt and choose Settings |
| ![The name is selected again](windows-x64/05-short-again.png) | ![General settings in the same window](windows-x64/06-settings.png) |

The 842 × 613 New archive window uses native dialog controls. Starting
with no files keeps the source list open for adding files. The archive name
receives focus. The purpose and password controls fit above the bottom
buttons. After changing pages the heading, table and button labels repaint
without remnants of the other form. General settings replace the workspace
in the same window. Labels above the wide controls avoid clipping.

The capture run stopped **after** the Settings picture when the UI Automation
client could not focus a combo box. The run also exposed insufficient space
above the footer of the expanded extraction dialog. The later interaction and
geometry checks cover those cases. These frames do not establish high contrast,
live scaling, Narrator output or the Windows 11 comparison.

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

## Windows 11 ARM64, high contrast and two displays

The [Windows 11 ARM64 job](https://github.com/stokaro/arcforge/actions/runs/52308925220/job/161774282732)
ran `715364d1a` merged with the base at
`82a794f563a04c40b8e296c4005ae9ca01a3e6fe` on 25H2 build 26200.10251.
These are screen pixels including the native frame. In the 1024 × 768
desktop, open the four-entry Field notes.zip fixture above and enable
a contrast theme while the list is visible. Open More commands with F10,
dismiss it with Escape, press Ctrl+N, then close the form and restore
the original theme. Both Windows jobs recorded off, on and off again.

| Light, 96 DPI | Contrast, 96 DPI |
| --- | --- |
| ![One More commands button and four names](windows-11-arm/01-archive.png) | ![Contrasting text and column outlines](windows-11-arm/02-contrast.png) |
| ![The selected archive name and short form](windows-11-arm/04-contrast-form.png) | ![The keyboard menu at 144 DPI at the right edge](windows-11-arm/winui-2-second-menu.png) |

The blue mark and folder identify the archive in the compact pane. Four
columns fit without overlap. The disabled Preview icon remains dim. The
contrast theme outlines the column controls and marks the selected name
in the Win32 assistant. This capture predates the WinUI assistant.

For the last frame, use the [monitor replay](../../scripts/check_windows_monitor_moves.ps1)
with its two-entry fixture on two 1920 × 1080 displays. Move the window
with Win+Shift+Arrow and use F10, Home, Right, Left and Escape on each
display. The submenu opens inward against the right edge. Keyboard focus
outlines the first command. Both this job and the
[x64 job](https://github.com/stokaro/arcforge/actions/runs/52308925220/job/161774283162)
observed 96, 144 and 96 DPI in order. Separate tests failed during File
hover and Narrator startup. These pictures provide no speech evidence.

## Compare the Windows 11 desktop

The [ARM64 desktop](https://github.com/stokaro/arcforge/actions/runs/52316200308/job/161798978880)
ran Windows 11 25H2 build 26200.10251 at 1024 × 768 and 96 DPI. The source
was `27ab70ebb` tested as `747bd60c14608e9e1bdda50692455b929e69bc9e`.
These are unedited screen captures including the system frame and, where
applicable, the flyout. Run the [reference capture](../../scripts/check_windows_references.ps1)
on a fresh desktop with empty documents, then the [workspace replay](../../scripts/check_windows_workspace.ps1)
on the four-entry Field notes.zip fixture above. Each scene uses its own
settings directory. The Archive window measures 754 × 512 pixels.

| Windows 11, light | ArcForge, light |
| --- | --- |
| ![Paint 11.2609.441.0, 805 by 607](windows-comparison/Paint.png) | ![Archive actions and list](windows-comparison/01-archive.png) |
| ![Notepad 11.2609.11.0, 758 by 514](windows-comparison/Notepad.png) | ![One More commands button and Settings near the bottom](windows-comparison/02-more.png) |

Paint leaves a row for large tools and groups them by action. Notepad
puts a short editing strip below tabs. ArcForge uses that space for one
command bar and keeps navigation, the archive name and search together
above it. Separate archive windows let two lists sit side by side. The
status line stays below the list. At this width the Inspector covers part
of the list while open. Its Close button restores all four columns.

| Scenario | Result |
| --- | --- |
| In Menu, clear search and move from More commands over File. | ![File opens toward the interior of the screen](windows-comparison/02b-file.png) |
| In Edit, select Agenda.txt, open the row menu, press Escape, then F2 and type Draft. | ![The pending name keeps its extension](windows-comparison/10b-rename.png) |
| In Preview, select Agenda.txt and press Space. | ![The text in a separate window](windows-comparison/05e-preview.png) |
| Close Preview and show Inspector with Ctrl+I. | ![Details beside the selected row](windows-comparison/05f-inspector.png) |
| In Edit, cancel the rename, stage a deletion and close the document. | ![Light unsaved changes](windows-comparison/11-unsaved.png) |
| Repeat in DarkEdit with the app set to dark and the system still light. | ![Dark unsaved changes](windows-comparison/11-unsaved-dark.png) |

Both themes show the same three choices. Save has the accent and Escape
keeps the staged changes. The dark capture also shows black caption glyphs
on a dark title bar. The column labels sit slightly to the right of Type
and Modified. These frames predate the caption theme and alignment changes.

On this desktop and [x64](https://github.com/stokaro/arcforge/actions/runs/52316200308/job/161798978523)
the menu, preview, document identity and both editing sequences passed.
The Narrator replay reached the named ListItem but could not open the short
form. The form, Explorer drop, Settings and fallback tests failed separately.
Neither an accessibility name nor a screenshot establishes spoken output.

## Settings, archive and questions in WinUI

The [Windows 11 ARM64 replay](https://github.com/stokaro/arcforge/actions/runs/52325419500/job/161830541187)
ran `d74983ac7` as `95556bc2b247e513222ee0de5725033f83724cb7` on
25H2 build 26200.10251. Each image contains the 754 × 512 window with
its native frame at 96 DPI on a 1024 × 768 desktop. Use the same
[workspace replay](../../scripts/check_windows_workspace.ps1) and Field
notes.zip as above, with a new profile for each scene.

| In the light system theme | After switching Appearance to Dark |
| --- | --- |
| ![Settings in the archive window](windows-11-controls/06-settings.png) | ![Keyboard focus on Dark](windows-11-controls/07-dark-settings.png) |
| ![Inspector over the right columns](windows-11-controls/05f-inspector.png) | ![Dark archive with visible caption buttons](windows-11-controls/08-dark-archive.png) |

In Settings open Appearance and press End, Enter and then Done. The
caption buttons follow the application theme. Selection stays on Agenda.txt.
The labels of Type and Modified now align with their rows. To see the
Inspector in Preview, open Agenda.txt with Space, dismiss the preview and
press Ctrl+I. At this width close the pane to read all four columns again.

| Drop a local text file onto the list | Open Field samples.rar |
| --- | --- |
| ![Review before staging the file](windows-11-controls/05g-drop.png) | ![Empty password field with focus](windows-11-controls/13-unlock.png) |

In Drop, drag the generated Field notes 日本語.txt from the file fixture.
The review fits both the change summary and its actions. In Unlock the
script copies the repository's encrypted RAR fixture under the sample name.
The password box receives focus and remembering the password starts off.
Escape left the files unchanged in both scenes. No password was entered.

These scenes also passed on [x64](https://github.com/stokaro/arcforge/actions/runs/52325419500/job/161830541775).
The same jobs failed when dragging out to Explorer and checking initial
focus in New Archive. The access keys were verified on the second opening
of the unsaved changes dialog. Its first opening logged a failure.

## Archive and extraction forms in WinUI

These native captures include the window frame on a 1024 × 768 desktop
at 96 DPI. Both jobs ran the debug application at `90f1cd42e` in merge
`d4406912f67d21859ebaed23a1fc657c5c108dc8`. Use the
[workspace replay](../../scripts/check_windows_workspace.ps1) with
Field notes.zip and the separate test folders it creates. No account or
preexisting destination is needed.

On [Windows Server 2025 x64](https://github.com/stokaro/arcforge/actions/runs/52333760355/job/161859199262)
24H2 build 26100.34034, run Forms in light appearance. Ctrl+N selects
only the name before the extension. Enter Trip notes.zip, choose More
options and then Fewer options. The name survives both changes.
Escape returns to the archive. Choose Extract and accept the empty
Field notes Forms destination. Expand the options and limits. Cancel
leaves this folder empty and the source bytes unchanged.

| Initial page | More options |
| --- | --- |
| ![New archive with the name selected](windows-forms/03-new-archive.png) | ![The Files page](windows-forms/04-files.png) |
| ![Folder and proposed name](windows-forms/05b-extract-simple.png) | ![Limits above the fixed action row](windows-forms/05d-extraction-limits.png) |

[After returning to the short form](windows-forms/05-short-again.png)
the field selects Trip notes. The native switch labels align with the name
field. The summary wraps without shifting the action row off the screen.

On [Windows 11 ARM64](https://github.com/stokaro/arcforge/actions/runs/52333760355/job/161859198601)
25H2 build 26200.10251, run LargeText, Contrast and DarkEdit. The name
in the archive row grew from 19 to 26 pixels at 150% text size. The
754 × 512 initial frame left part of Start empty and the password switch
below the scroll boundary. This prompted the change to initial placement.
The extraction controls fit above the footer at that size.

| New archive | Extract |
| --- | --- |
| ![Initial frame at 150% text](windows-forms/03-large-text.png) | ![Expanded choices at 150% text](windows-forms/05c-large-options.png) |

| Windows high contrast | Dark appearance |
| --- | --- |
| ![Selection and field outline in high contrast](windows-forms/04-contrast-form.png) | ![Save prompt on the first attempt](windows-forms/11-unsaved.png) |

The high contrast frame has distinct button outlines and a visible
selection. In DarkEdit the dialog and caption controls follow the theme.
Escape and the access key for Don't Save worked without changing the ZIP.
Both architectures passed the clipboard transfer into Explorer. The ARM64
Forms run lost focus before Ctrl+N at standard text size. Separate checks
of creation, conflicts, dragging out and Narrator failed on both machines
at this revision.

## Opening an archive, creating a ZIP and resolving a conflict

These [Windows Server 2025 x64](https://github.com/stokaro/arcforge/actions/runs/52345982908/job/161901085897)
captures include native chrome on 24H2 build 26100.34034 at 1024 × 768,
96 DPI, light appearance. The debug application at `3877bc029` ran in
merge `b6ba5358a837f4d09b4af04de177b39ae06fb80b`. The start window
measures 754 × 512 and each assistant measures 770 × 601. Use the
[workspace replay](../../scripts/check_windows_workspace.ps1) with these scenes.

| Start | Create |
| --- | --- |
| ![Open an archive from Home](windows-replay/00-start.png) | ![Only Letter.txt is selected in Letter.txt.zip](windows-replay/12-new-from-explorer.png) |

Start opens Field notes.zip through the file picker. In Create, send
`arcforge.exe --compress -- "C:\Field report\Letter.txt"` to the running
application. Press Enter. The replay opened the resulting ZIP with .NET
and read “Ready for review” from its only entry, Letter.txt. The original
file still contained the same text.

| Conflict before a choice | After pressing Space on Skip |
| --- | --- |
| ![Extract is unavailable while Agenda.txt is unresolved](windows-replay/14-review.png) | ![Skip selected and Extract enabled](windows-replay/15-skip.png) |

Conflict places a different Agenda.txt at the destination. The action
row stays in place as Extract becomes available. Escape returns to
the selected entry and leaves the existing file intact.

In LargeText the name in the list grew from 19 to 26 pixels. The
[adjusted window at 150%](windows-replay/03-new-archive.png) fits
Start empty and the password switch above the footer without scrolling.

### Screen reader checks

The [Narrator replay](../../scripts/check_windows_narrator_reading.ps1)
on the same build and on [Windows 11 ARM64](https://github.com/stokaro/arcforge/actions/runs/52345982908/job/161901085286)
25H2 build 26200.10251 recorded “Workspace speech proof.txt” with
“1 of 2, selected”, “Name, edit, Archive.zip” and “More options, button”.
The drag to Explorer timed out on both machines. ARM64 also lost focus
or timed out in Forms, Create, Drop and the two-monitor replay.

On [Linux x64](https://github.com/stokaro/arcforge/actions/runs/52333760174/job/161860126567)
at `90f1cd42e`, all 12 window steps and nine New Archive steps passed.
[Orca](../../scripts/check_x11_form_speech.py) sent “More Options push
button” and “Fewer Options push button” to Speech Dispatcher. Speech
Dispatcher accepted both messages. This checks words and roles up to
the speech service. It does not measure audio quality.
