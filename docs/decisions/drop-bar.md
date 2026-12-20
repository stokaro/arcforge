# Decision: Drop Bar and Collect Mode

Status: decided and implemented, 2026-12-17
([#103](https://github.com/stokaro/arcforge/issues/103)).
Contract: [Drop Bar and Collect Mode](../zip-browser.md#drop-bar-and-collect-mode).

## What was missing

A window without an archive had one drop target: a drop opened the archive.
Presets ran only from menus, testing an archive needed it open or a file
manager command, and files from several folders had to be gathered by hand
before New Archive. BetterZip has a Drop Bar of favorite presets and a
Collect mode that takes copied files; the issue asked for both, with a
Drop-to-Test target, an unmistakable indicator, and no clipboard reading
outside an explicitly enabled session.

## Where the files are during a drag

A Drop Bar needs to know which tile the files are over before the drop.
The system holds the pointer during a drag, so winit 0.30 sends no motion
events until the drop, and its `HoveredFile` and `DroppedFile` events carry
no position.

| Option | For | Against |
| --- | --- | --- |
| winit 0.31 and its `DragMoved` event | Upstream API | A major upgrade of the window layer, with the seven fork changes to port and every platform to test again |
| A separate AppKit, OLE and Xdnd drop target per tile | Native hit testing | Three new drop target implementations beside winit's, each of which must hand the drop back to the window |
| Report the drag position from winit's existing drop targets as `CursorMoved` (chosen) | A few lines in each of the three targets; egui sees an ordinary pointer; the 0.30 event set stays the same | One more fork change to carry until the upgrade |

Wayland drops do not go through winit: ArcForge's copy of smithay-clipboard
already receives them and reports the position. The pointer can stop moving
before the file manager finishes sending the list of paths. ArcForge keeps
the latest position until it can deliver it with the list, even if the
button has been released. Leaving the window or starting a new drag clears
the previous position. With no position, the drop goes to the window.

## Watching the clipboard

| Option | For | Against |
| --- | --- | --- |
| Change notifications: `NSPasteboard.changeCount`, `AddClipboardFormatListener`, XFixes selection events | No reads while nothing changes | Three mechanisms, none on Wayland without an X server; a notice still needs a read to learn whether files were copied |
| Read the clipboard's file list about once a second while the mode is on (chosen) | One code path through the file clipboard the window already has; the read asks only for file references, never text | A read each second while the mode is on |

The read uses the same file clipboard as Paste of files (#55), so it works
where Paste of files works and Collect Mode is unavailable, with the reason,
where it does not. The list from the last read is kept, and only a change is
taken: a copy made before the mode started, or the same copy seen twice,
adds nothing. The mode is off in a new window and at every start.

## Bounds and review

The collection holds up to 10,000 items. More would not stay usable in one
list, and New Archive reviews every item. Duplicates are dropped by path.
Creating goes through New Archive with the items as its sources, so the
filter, metadata and conflict rules are those of every new archive, and an
item that disappeared since it was copied is left out and counted.

## Native controls

The Drop Bar's tiles and the list of collected items are drawn in the
window, as the archive list is: no platform offers a drop target strip or a
file reference list for the inside of an application window. They use the
system font at the list sizes, the platform's selection color, and its
file and folder symbols. The buttons under the collection are the window's
AppKit buttons on macOS, retitled while it collects, and the drawn buttons of
the startup screen on Windows and Linux. The command, its checkmark and the
toolbar segment are native menu and toolbar items, and the context menu of
the list is the native one.
