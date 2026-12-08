# Native control accessibility verification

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
| Inspector checksum algorithm | Focus the algorithm control, open it, choose SHA-256, reopen it, and cancel. | CRC32 and SHA-256 are separate choices. The selected algorithm and the unavailable state when there is no suitable file are distinguishable. |
| Inspector filename encoding | Focus the encoding control and open it. Move to a different encoding, open the review, and cancel. | The current mode, alternative modes, and cancel action. The original filename remains in the archive. |
| Appearance | Open View > Appearance, select a different appearance, restore the original appearance, and close the menu. | The three modes, the selected mode and the restored selection. |
| Windows menu bar | Access the bar from the keyboard, open File and View, expand a submenu, and press Escape to return. | The top-level menus, submenu relationship and current menu item. |
| Settings | Open Settings from the menu, move between pages, traverse a setting and dismiss the window. | Page names, the setting's role and value, and the Close or Cancel action. |
| Command availability | Open the catalog, focus and scroll its content with the keyboard, then dismiss it. | The catalog name, readable command names, and the dismiss action. |
| Open by Path | Focus the path field, enter and amend a fixture path, and press Escape. Reopen, confirm the retained path, then submit it. | The path field's name, editable value, and Open and Cancel actions. |
| Extraction options | Move through Scope, Where, Placement, conflict policies, and extraction limits. Enter an invalid new-folder name. Restore a valid name, then continue. | Control names and edited values, the validation message, and the enabled state of Continue before and after validation. |
| Extraction conflict review | Navigate both fixture paths, choose Keep both for one row, and leave the other unresolved. Dismiss with Escape. | List rows and file types, the selected row's choice, the decision count, and disabled Extract. The original files remain at the destination. |
| Extraction progress and result | Focus the cancellation action while the destination is checked. Cancel and return to the archive. In a separate completed extraction, dismiss the report. | The progress or checking state, Cancel, and the resulting status. The cancellation replay retains the same archive and destination contents. |

## Drawn controls

- **Linux menus and choice popups.** The workspace is a winit window, and
  the desktop portals supply file and folder selection services. The
  workspace draws its application and context menus, Appearance submenu,
  checksum and filename-encoding pickers, and the per-file extraction
  choices. There is no GTK or Qt control host inside the workspace.
  [Context menus](../../screenshots/archive-context-menu/README.md) ·
  [Checksums](../../screenshots/inspector-checksums/README.md) ·
  [Extraction choices](../../screenshots/zip-extract-into/README.md)
- **Linux Settings and archive panels.** The window manager supplies the
  frame for the separate Settings window. ArcForge uses the workspace
  renderer for its Settings content, the command catalog, and the
  extraction form and report. These controls edit ArcForge's own commands
  and state. The desktop portals provide no Settings, command catalog, or
  extraction-form service. ArcForge can use the native picker or a desktop
  companion for supported file, path, and confirmation dialogs.
  [Settings](../../screenshots/secondary-window-accessibility/README.md) ·
  [Linux Open by Path](../../screenshots/linux-open-by-path/README.md)
- **In-list drag badge.** The workspace draws the badge during an internal
  archive-list drag. OS drag images belong to an OS drag session, which
  starts when a file is dragged out of the application.
  [Drag badge captures](../../screenshots/zip-drag-targets/README.md)

The [extraction gallery](../../screenshots/zip-extract-into/README.md), [encoding
picker gallery](../../screenshots/inspector-filename-encoding/README.md),
[command catalog gallery](../../screenshots/command-availability/README.md),
and [Open by Path captures for
macOS](../../screenshots/macos-open-by-path/README.md) and
[Windows](../../screenshots/windows-open-by-path/README.md) identify their
own source checkouts and verified interactions. Use this checklist to
record missing combinations. A result stays pending until the relevant
control and action were exercised on that desktop.

## Appearance and command surfaces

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

The Windows 11 integrated ArcForge title bar exposes Win32 menus below
its workspace-rendered menu headings. The standard menu adapter attaches
an `HMENU` to the archive window. Windows displays its menu items on a
separate row below the title and caption buttons. [ArcForge comparison](https://github.com/stokaro/arcforge/actions/runs/47830363469)

A small Win32 window probe compared the standard frame with two DWM frame
variations. The baseline preserved the system menu hit target and all
three caption buttons. Clearing the caption style removed the DWM button
bounds. Shortening the non-client area preserved the buttons and left the
custom client covering the menu at its original position. Both variations
failed to produce an operable menu alongside the caption buttons.
[Geometry report and original frames](https://github.com/stokaro/arcforge/actions/runs/47836941062)

## Archive context menus on macOS

Quartz Shift+F10 reached the background and row menus in the open archive.
Escape dismissed each owned AppKit menu. The selected file and source
bytes were preserved. [Original frames and replay](../../screenshots/archive-context-menu/README.md#keyboard-on-macos)

## Extraction progress keyboard replay on macOS

Escape reached the native AppKit progress sheet and canceled its worker
while the destination was checked. The archive and destination stayed
unchanged. [Keyboard result and gallery](../../screenshots/zip-extract-into/README.md#extraction-progress-and-cancellation)

## Integrated native controls

The six release targets and the bundle verifier passed for clean source
`ca5a5fa324f27a0ac117b2b1571aec1d4d6a7c5e`.
[Complete CI run](https://github.com/stokaro/arcforge/actions/runs/48108157775)

The macOS 26.7.2 ARM64 capture shows the Extract options in an AppKit
sheet owned by the archive window. The Windows Server 2025 x64 capture
at 96 DPI shows the separate native extraction conflict dialog. In the
recorded case, the first row is set to Keep both and Extract is disabled
while the second row has no decision. The capture manifests confirm the
executables kept the same hashes throughout both replays.
[AppKit original](https://github.com/stokaro/arcforge/actions/runs/48108157775/artifacts/16188843859)
· [Windows original](https://github.com/stokaro/arcforge/actions/runs/48108157775/artifacts/16192682375)

The same macOS job delivered touch and momentum events to the foreground
archive, scrolled the Outline to its end, then recorded a return toward
the start. Keyboard action coverage and spoken output are recorded
separately in this verification record.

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
