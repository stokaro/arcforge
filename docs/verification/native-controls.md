# Native control accessibility verification

The [desktop review and fixture](../../screenshots/desktop-control-review/README.md)
cover keyboard focus after Escape, the Windows contrast appearance, three
Windows display scales, and both GNOME and Plasma on Wayland.

Run the [native desktop capture](../native-captures.md) for the application
commit under test. Keep its original screens and the ownership and fixture
records. Test with the real menu bar and document window. Use the
`workspace-demo.zip` fixture and a disposable destination.

For a keyboard replay, record the starting focus, the key sequence, the
focused control and the result. Inspect the popup selection or dialog
state after moving focus through it. Escape returns focus to the launcher
when the operation has been canceled. The retained archive and destination
are part of the evidence for cancelable operations.

Use VoiceOver's caption panel to record spoken names, roles, and values on
macOS. On Windows, Narrator + Tab reads the current item. On releases that
include speech recap, Narrator + Alt + X opens the transcript. On a release
without speech recap, record the audio or the exact announcements during
the replay. A native screenshot and an accessibility API inspection are
separate evidence from a running screen reader.
[VoiceOver caption panel](https://support.apple.com/guide/voiceover/use-the-braille-and-caption-panel-unac078/mac)
· [Narrator reading commands](https://support.microsoft.com/en-us/accessibility/windows/narrator/chapter-4-reading-text)
· [Narrator speech recap](https://support.microsoft.com/en-us/accessibility/windows/narrator/complete-guide-to-narrator)

| Control | Keyboard replay | Screen reader evidence |
| --- | --- | --- |
| File row and empty-area menus | Open each context menu from its focused workspace item or pane. Move by arrow keys and close with Escape. | The menu items, their enabled state, and focus returned to the file list. |
| Inspector checksum algorithm | Focus the algorithm control, open it, choose SHA-256, reopen it, and cancel. | The control reads as a pop-up button named "Checksum algorithm" with the value "CRC32" (on Linux, named "Checksum algorithm, CRC32"). CRC32 and SHA-256 are separate choices. The selected algorithm and the unavailable state when there is no suitable file are distinguishable. |
| Inspector filename encoding | Focus the encoding control and open it. Move to a different encoding, open the review, and cancel. | The current mode, alternative modes, and cancel action. The original filename remains in the archive. |
| Appearance | Open View > Appearance, select a different appearance, restore the original appearance, and close the menu. | The three modes, the selected mode and the restored selection. |
| Windows menu bar | Access the bar from the keyboard, open File and View, expand a submenu, and press Escape to return. | The top-level menus, submenu relationship and current menu item. |
| Settings | Open Settings from the menu, move between pages, search for "quarantine", change a setting and dismiss the window. | Page names, the setting's name, explanation, role and value, the search result, and the Close action. |
| Activity | Test an archive, open Activity from the status bar, select a row, move to its report, and close the window. | The columns and the selected row, the report as a text field, and the buttons with their state. |
| Find a Command (Windows and Linux) | Press Ctrl+Shift+P, type "unzip", move through the results with the arrow keys and press Enter. Open it again and press Escape. | The number or names of the results, the selected command with its menu and shortcut, and that an unavailable command does not run. |
| Open by Path | Focus the path field, enter and amend a fixture path, and press Escape. Reopen, confirm the retained path, then submit it. | The path field's name, editable value, and Open and Cancel actions. |
| Extraction options | Move through Scope, Where, Placement, conflict policies, and extraction limits. Enter an invalid new-folder name. Restore a valid name, then continue. | Control names and edited values, the validation message, and the enabled state of Continue before and after validation. |
| Extraction conflict review | Navigate both fixture paths, choose Keep both for one row, and leave the other unresolved. Dismiss with Escape. | List rows and file types, the selected row's choice, the decision count, and disabled Extract. The original files remain at the destination. |
| Extraction progress and result | Focus the cancellation action while the destination is checked. Cancel and return to the archive. In a separate completed extraction, dismiss the report. | The progress or checking state, Cancel, and the resulting status. The cancellation replay retains the same archive and destination contents. |

## Drawn controls

- **Linux menus and choice popups.** The workspace is a winit window, and
  the desktop portals supply file and folder selection services. The
  workspace draws its application and context menus, Appearance submenu,
  and the menus of its pop-up buttons: checksum, filename and comment
  encodings, the Settings filename fallback, the extraction policies and
  the per-file extraction choices. There is no GTK or Qt control host
  inside the workspace. On macOS and Windows the same buttons open the
  system menu.
  [Context menus](../../screenshots/archive-context-menu/README.md) ·
  [Checksums](../../screenshots/inspector-checksums/README.md) ·
  [Extraction choices](../../screenshots/zip-extract-into/README.md)
- **Linux Settings and archive panels.** The window manager supplies the
  frame for the separate Settings window. ArcForge uses the workspace
  renderer for Settings, Activity, Find a Command, and the
  extraction form and report. These controls edit ArcForge's own commands
  and state. The desktop portals provide no Settings, command search, or
  extraction-form service. ArcForge can use the native picker or a desktop
  companion for supported file, path, and confirmation dialogs.
  [Settings](../../screenshots/secondary-window-accessibility/README.md) ·
  [Linux Open by Path](../../screenshots/linux-open-by-path/README.md)
- **Windows title bar headings and command strip.** On Windows 11 the
  workspace draws File, Edit, View, Go and Help in the caption row. Windows
  puts a system menu bar on a separate row, and the [placement
  probe](#windows-application-menu-placement) found no frame that keeps it
  beside the caption buttons. Each heading opens a Win32 menu. With the
  standard frame, ArcForge attaches a system menu bar instead. The command
  strip is drawn because the Windows toolbar control cut its labels
  (#334).
  [Design decision](../reference/betterzip-6.md#windows-and-linux-desktop-controls--2026-12-02) ·
  [Title bar captures](../../screenshots/windows-integrated-caption/README.md)
- **macOS without its AppKit shell (#664).** When the shell cannot attach,
  the window draws the menu bar, toolbar and menus that Windows and Linux
  use, and the dialogs use their drawn forms. A native alert reports the
  failure once and offers Quit ArcForge; Copy Diagnostics names the
  reason. This applies to the failure state only.
  [Design decision](../reference/betterzip-6.md#context-menus--2026-11-29)
- **In-list drag badge.** The workspace draws the badge during an internal
  archive-list drag. OS drag images belong to an OS drag session, which
  starts when a file is dragged out of the application.
  [Drag badge captures](../../screenshots/zip-drag-targets/README.md)

The [extraction gallery](../../screenshots/zip-extract-into/README.md), [encoding
picker gallery](../../screenshots/inspector-filename-encoding/README.md),
[Settings and Activity gallery](../../screenshots/settings-and-activity/README.md),
and [Open by Path captures for
macOS](../../screenshots/macos-open-by-path/README.md) and
[Windows](../../screenshots/windows-open-by-path/README.md) identify their
own source checkouts and verified interactions. Use this checklist to
record missing combinations. A result stays pending until the relevant
control and action were exercised on that desktop.

## Appearance and command surfaces

This replay is of the version before #146, which had a Command Availability
window where Find a Command is now.

AppKit exposed the three Appearance choices with Light marked, and
Settings owned the Command Availability sheet. The Openbox X11 replay
recorded Appearance, the checksum picker, and the workspace catalog.
The original catalog fit the rows at 1280 × 800. At 1100 × 620 it clipped
its trailing rows and could not scroll. The compact workspace regression
test and the hosted X11 replay both scroll to the last row, close the
catalog with Escape, and retain the selected file. The X11 replay also
verifies selection highlighting and unchanged ZIP bytes.
[Original captures and replay reports](../../screenshots/native-controls/README.md)

## Windows application menu placement

The [WinUI workspace](../reference/betterzip-6.md#windows-workspace)
uses one More commands button. [Run the monitor check](../../scripts/check_windows_monitor_moves.ps1)
with `-WinUI` to place the window by the edge of each screen. F10 opens
the groups, Right and Left enter and leave File, and Escape closes the
flyout. The [compatibility shell replay](../../scripts/check_windows_document_windows.ps1)
moves the pointer between File and Edit, clicks the active heading,
and uses Alt+F, arrows, F10 and Escape on a single native menu bar.

The earlier Windows 11 window opened a separate popup for each heading
in its title bar. The [comparison](https://github.com/stokaro/arcforge/actions/runs/47830363469)
shows that design next to an attached `HMENU` on its own row.

A small Win32 window probe compared the standard frame with two DWM frame
variations. The baseline preserved the system menu hit target and all
three caption buttons. Clearing the caption style removed the DWM button
bounds. Shortening the non-client area preserved the buttons and left the
custom client covering the menu at its original position. Both variations
failed to produce an operable menu alongside the caption buttons.
[Geometry report and original frames](https://github.com/stokaro/arcforge/actions/runs/47836941062)

### Windows 10 package check

The hosted x64 and ARM64 desktops use newer Windows builds. For #843
and #1164, record the PR commit, tested merge, run and Windows build
from `winver`. Use the matching `arcforge-x86_64-pc-windows-msvc` or
`arcforge-aarch64-pc-windows-msvc` artifact of that CI run. Extract the
whole portable ZIP into a new folder. Close other ArcForge windows and
leave `ARCFORGE_WINUI` unset for the first run.

1. In a temporary folder, make a ZIP containing Agenda.txt and Survey.csv.
   Open it with the extracted executable. On version 1809 expect the
   compatibility menu bar. On 1903 or later expect the command bar and
   More commands. Record any unexpected fallback and the startup message.
2. On the command bar, press F10, Home, Right, Left and Escape. File opens
   and closes inside the flyout. Reopen with the pointer at a narrow width.
   Check the labels and selected row at 100% and 150% display scale, then
   move the window to the right edge of the second display, if available.
3. On the compatibility menu bar, open File, move to Edit and back slowly
   and quickly. The highlight and menu should follow the pointer. Click
   Edit twice to open it and close it. Repeat with Alt+F, Right, Left
   and Escape. To check this path on a newer build, close the app and
   relaunch from a fresh PowerShell session with
   `$env:ARCFORGE_WINUI = '0'`. Close the session afterward.
4. Rename Agenda.txt with F2. Close the document, cancel, then close it
   again and choose Don't Save. Reopen the ZIP and verify both original
   files. Record the active menu and prompt with the native window frame.
   Omit private paths and unrelated windows from the evidence.

## Archive context menus on macOS

Quartz Shift+F10 reached the background and row menus in the open archive.
Escape dismissed each owned AppKit menu. The selected file and source
bytes were preserved. [Original frames and replay](../../screenshots/archive-context-menu/README.md#keyboard-on-macos)

## Extraction progress keyboard replay on macOS

Escape reached the native AppKit progress sheet and canceled its worker
while the destination was checked. The archive and destination stayed
unchanged. [Keyboard result and gallery](../../screenshots/zip-extract-into/README.md#extraction-progress-and-cancellation)

## Extraction progress screen-reader replays

On the isolated Windows 11 ARM64 desktop, Narrator started with the owned
progress dialog in the foreground and the Cancel button focused. The third
readback returned the expected button name and role. The native dialog
observer then canceled the operation and verified that the archive and
destination stayed unchanged. The workflow later failed to capture a
separate editor alert. [Windows replay and evidence](https://github.com/stokaro/arcforge/actions/runs/47818237948)

On macOS 26 ARM64, VoiceOver started and the native sheet initially belonged
to the foreground application. AppKit accessibility reported the sheet
after the keyboard probes, and the application lost foreground focus
before the read command. The run did not capture a spoken caption for
Cancel. [macOS replay and evidence](https://github.com/stokaro/arcforge/actions/runs/47818601061)

The isolated macOS 15 and 26 runners also tested VoiceOver's
[copy last spoken phrase command](https://support.apple.com/en-euro/guide/voiceover/vo2725/mac)
with a standard AppKit button. After accepting Quick Start, the fixture
button had keyboard focus, but the pasteboard did not change and the
observer could not verify continuous foreground and reader ownership. This
checkpoint leaves spoken announcements unverified on both runners.
[Checkpoint reports](https://github.com/stokaro/arcforge/actions/runs/47843306066)
