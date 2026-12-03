# Archive commands and keyboard shortcuts

[Issue #334](https://github.com/stokaro/arcforge/issues/334) tracks desktop
parity. These scenes show the shortcuts beside the actions users can choose
from File, Edit, and View. Both the toolbar and the archive outline remain
visible while a menu is open.

The probes built [`b0507a9`](https://github.com/stokaro/arcforge/commit/b0507a919866634ecfd14c3be10e806a5c70a400)
with Rust 1.100.1, the locked workspace, and `CARGO_PROFILE_DEV_DEBUG=0`.
Use a fresh portable profile in light appearance. Make `Shortcuts.zip`
with two stored text entries, `Marker.txt` and `Notes.txt`.

Open the archive and use Alt+F, Alt+E, and Alt+V to inspect the menu labels.
Dismiss the menu, press Ctrl+F, and type `marker`. Only `Marker.txt` should
remain visible. Press Ctrl+W. The archive and its search row close, and the
empty ArcForge window remains open.

## macOS 26 ARM64

Light appearance on macOS 26.7.2. The 1024 × 674 window capture includes
AppKit window chrome at 1×. Build with `cargo build --locked -p arcforge`.
The replay invokes File → Close Archive through AppKit accessibility. The
window title changes from `Shortcuts.zip` to `Untitled` and the workspace
returns to the drop target.

[Open archive](macos-arm64/01-appkit-open-archive.png) ·
[After closing](macos-arm64/02-appkit-closed-archive.png) ·
[Replay report](macos-arm64/replay.json)

## Windows Server 2025 x64

Light appearance at 96 DPI, with native caption and pop-up menus in the
946 × 652 composed window. Build with
`cargo build --locked --target x86_64-pc-windows-msvc -p arcforge`. The
Windows and macOS replays ran in the same [hosted workflow](https://github.com/stokaro/arcforge/actions/runs/47117282093).

[File shortcuts](windows-x64/01-file-shortcuts.png) ·
[Edit shortcuts](windows-x64/02-edit-shortcuts.png) ·
[View shortcuts](windows-x64/03-view-shortcuts.png) ·
[Ctrl+F results](windows-x64/04-search-shortcut.png) ·
[After Ctrl+W](windows-x64/05-archive-closed.png) ·
[Replay report](windows-x64/replay.json)

The narrow-window File popup overlaps the first part of the archive table
while open. The shortcut column stays readable. The Search frame was taken
as soon as only `Marker.txt` was visible and still shows the filtering
status. The following frame confirms the search row closed with the archive.

## Linux X11 x64

Light appearance on Debian 12.15 with Openbox 3.6.1 and Xvfb at 96 DPI.
The original 1600 × 1000 desktop captures include the window manager's title
bar. Build with `cargo build --locked -p arcforge -p arcforge-alert-gtk`.
The replay uses XTEST key input and a GTK companion for desktop dialogs.

[File shortcuts](linux-openbox-x64/01-file-shortcuts.png) ·
[Edit shortcuts](linux-openbox-x64/02-edit-shortcuts.png) ·
[View shortcuts](linux-openbox-x64/03-view-shortcuts.png) ·
[Ctrl+F results](linux-openbox-x64/04-search-shortcut.png) ·
[After Ctrl+W](linux-openbox-x64/05-archive-closed.png) ·
[Unsaved changes](linux-openbox-x64/07-unsaved-alert.png) ·
[After Cancel and Undo](linux-openbox-x64/08-undo-after-cancel.png) ·
[Replay report](linux-openbox-x64/replay.json)

Ctrl+O opens the owned GTK file picker and reopens `Shortcuts.zip`. Select
`Marker.txt`, press Delete to stage removal, then press Ctrl+W. The native
prompt offers Save, Don't Save, and Cancel. Escape leaves the staged edit
open. Ctrl+Z restores both rows. The synthetic ZIP's bytes match before
and after the replay.

Consumer Windows, Windows ARM64, other DPI settings, and Plasma Wayland
remain unverified for these changes. The GNOME Shell 46.2 Wayland test
session failed during compositor startup before ArcForge opened. The
nested test environment needs a working GNOME session manager for a rerun.
