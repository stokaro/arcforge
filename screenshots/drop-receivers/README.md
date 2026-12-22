# What does the destination receive?

A URI can identify a file that the recipient cannot read. ArcForge
reports path delivery or an unconfirmed drop in the existing status
line. **Extract…** lets the user choose a folder the other app can read.

| Files received the file | Dolphin pasted the folder |
| --- | --- |
| ![Files selects Guide café.txt and reports six bytes.](01-files.png) | ![Dolphin shows both the dragged file and the pasted Docs folder.](02-dolphin.png) |
| The bytes matched. ArcForge reports the paths it sent. | The clipboard transfer preserved both entries in Docs. |

| The editor replaced the file | A sandbox accepted the name |
| --- | --- |
| ![ArcForge asks about updating Guide café.txt after a replacement.](03-watched.png) | ![Text Editor has an empty Notes.txt tab. ArcForge offers Extract in its status line.](04-flatpak.png) |
| **Open in Default App** and a drop in Mousepad lead to the same decision. Only **Update** followed by **Save** writes the change. | The host copy still held the original 11 bytes. The app could not see that path inside its sandbox. The replay read the fallback through AT-SPI. |

## How to reproduce

Use the [X11 workflow](../../.github/workflows/probe-arcforge-x11-drag-out.yml)
on a disposable runner. Dispatch manually to include the Flatpak case.
It runs [the same driver](../../scripts/check_linux_drag_out.py) in a
fresh session per receiver with a synthetic `Drag.zip`. Each session
checks Escape while held, a drag back onto the source and a rejected
destination before release on the target. Thunar also exercises a
name conflict. The editor tests replace the watched file atomically,
then check the saved entry and the rest of the archive.

Original full desktop frames. The Files frame uses Ubuntu's Yaru icons
from [run 50884433661](https://github.com/stokaro/arcforge/actions/runs/50884433661)
at `85f6b3f00`. The other three are from [run 50882215753](https://github.com/stokaro/arcforge/actions/runs/50882215753)
at `9a6084d73`. Ubuntu 24.04.5 x86-64, Openbox 3.6.1 on Xvfb 21.1.12,
1600 × 1000, 96 dpi, 1×, light appearance, with native window frames.
Files 46.4, Dolphin 23.08.5, Thunar 4.18.8, Mousepad 0.6.1 and Flatpak
1.14.6 with GNOME Text Editor `8effd3457368` on GNOME 51. The sandbox
used its published permissions. Each file manager ran as a real X11
client in Openbox. These frames do not show a full Plasma or GNOME session.

## Other native receivers

- [Wayland](https://github.com/stokaro/arcforge/actions/runs/50878607062)
  at `e26ac1df8`. GNOME Shell 46 and Sway 1.9 covered Files and Thunar.
  Only eligible files can be prepared on a hover request. For a folder
  in Thunar use **Extract…** or drop in Files. A canceled hold withdraws
  the offer. A late cancellation after delivery and an accepted release
  must leave the receiver's files intact.
- [Finder](https://github.com/stokaro/arcforge/actions/runs/50878055267)
  and [the Dock and Notepad](https://github.com/stokaro/arcforge/actions/runs/50878100595)
  at `8a336644b`. See the [app and Dock gestures](../archive-app-drop/README.md)
  and [Finder folder behavior](../macos-finder-archive-drop/README.md).
- [File Explorer](https://github.com/stokaro/arcforge/actions/runs/50882412548)
  at `d4598a340`. Windows 11 ARM64 build 26200 and Windows Server 2025
  x64 build 26100 checked the copy and cancellation paths. Regression
  tests hold the temporary file open for 150 ms after the copy,
  then check cleanup with ArcForge still running. Edits and the only
  remaining copy of a missing source survive. See the [Explorer replay](../windows-explorer-archive-drop/README.md).
