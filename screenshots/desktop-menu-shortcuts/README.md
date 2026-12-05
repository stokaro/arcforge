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

## Windows caption access keys at startup

The replay built the [combined #550 tree](https://github.com/stokaro/arcforge/commit/b7488217a3e742cd8fcbc23a133320d7dabf1c09)
with `CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked --target x86_64-pc-windows-msvc -p arcforge`.
The fixture `ViewMenu.zip` stores `Guide.txt` with `ArcForge guide.\n` and
the DOS modification time January 15, 2026 at 10:30. It stayed byte-identical.
The replay used a fresh portable profile and a new process for each state.

With ArcForge in the foreground, the driver sent Win32 key-down and key-up
events for Alt+V. UI Automation identified the native View popup and its
Outline, Files pane, and Info and preview entries. Escape returned to the
workspace. Alt+F opened the native File popup with Open archive and Open by
path. Escape returned to the same window and retained Archive Info when the
ZIP was already open. [Replay script](https://github.com/stokaro/arcforge/blob/20be3f77f3268f6ba967154ed96baa731be55496/scripts/probe_windows_caption_keys.ps1) ·
[Win32 menu access keys](https://learn.microsoft.com/en-us/windows/win32/menurc/about-menus#menu-access-keys)

On Windows Server 2025 x64 build 26100 at 96 DPI, the original 902 × 601 px
workspace frames show the integrated DWM caption and all three panes in
light appearance. In the empty window, Open Archive and New Archive fit
below the drop target. When the archive is open, `Guide.txt` has no selection
and the right pane shows Archive Info and collapsed metadata. The archive
table shows a horizontal scrollbar. The native
popup frames show only the Win32 menu bounds.

| Startup state | Alt+V | Alt+F | After Escape | Report |
| --- | --- | --- | --- | --- |
| Empty workspace | [View](windows-startup-x64/empty-startup/01-alt-v-view.png) | [File](windows-startup-x64/empty-startup/02-alt-f-file.png) | [Workspace](windows-startup-x64/empty-startup/03-workspace.png) | [Result](windows-startup-x64/empty-startup/replay.json) |
| Archive open, no selected entry | [View](windows-startup-x64/archive-open/01-alt-v-view.png) | [File](windows-startup-x64/archive-open/02-alt-f-file.png) | [Workspace](windows-startup-x64/archive-open/03-workspace.png) | [Result](windows-startup-x64/archive-open/replay.json) |

The first run also opened both menus in both states. The loaded window's
right edge extended beyond the test display and prevented the final workspace
capture. The successful replay positioned the window inside the display after
the keyboard steps. [Original run](https://github.com/stokaro/arcforge/actions/runs/47551049836) ·
[Successful replay](https://github.com/stokaro/arcforge/actions/runs/47551524338/job/145772092329)

On the Windows 11 ARM64 image (build 26200), both ArcForge windows were
enabled in the runner's desktop session. Another process retained the
foreground even after the replay used fresh private temporary directories
and tried activation from the ArcForge caption. The driver stopped before
sending keys. Windows 11 startup-menu access remains unverified for this
source. [Empty startup](windows-startup-arm64/empty-startup/replay.json) ·
[Archive open](windows-startup-arm64/archive-open/replay.json) ·
[Windows 11 ARM64 diagnostic](https://github.com/stokaro/arcforge/actions/runs/47552221564/job/145774272179)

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

Consumer Windows, Windows ARM64, and other DPI settings remain unverified
for these shortcut captures.

## GNOME Shell and Plasma Wayland

The Close Archive replay on `5a3b6b365af8184ee7182e9a671bf16663bcc7b6`
showed that the Plasma File menu could open behind the native question.
After Escape, the popup was visible and the staged deletion remained.
KWin recorded the alert importing the parent and requesting modality.
[Baseline Plasma frame after Escape](plasma-wayland-arm64/00-baseline-file-popup-after-escape.png)

The corrected ARM64 binary came from
`102cd2e104c8dbc8bf9604ddb7d15c0557ea11ae`, built with Rust 1.100.1 and
`CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p arcforge`. GNOME used
`arcforge-alert-gtk` from the exact main development package. Plasma used
the installed Debian `arcforge-alert-kde` package built at
`ef36b2b166ba01aa987cadf85009ffa14c026540`. [Main Linux package workflow](https://github.com/stokaro/arcforge/actions/runs/47187818424) · [KDE companion workflow](https://github.com/stokaro/arcforge/actions/runs/47199277057)

The displays ran Ubuntu 24.04.5 ARM64 with GNOME Shell 46.0 and Mutter 46.2,
and Debian 13.8 ARM64 with Plasma 6.3.6, KWin 6.3.6, and Breeze. Both used
light appearance, a 1140 × 740 ArcForge client at 1×, and original 1600 × 1000
desktop PNGs with the window decorations. GNOME's nested-session screen-lock
notification overlaps the top center of the first two GNOME frames.

| State | GNOME Shell | Plasma |
| --- | --- | --- |
| Ctrl+W prompts about the staged deletion | [GTK alert](gnome-wayland-arm64/03-native-unsaved-alert.png) | [Breeze alert](plasma-wayland-arm64/03-native-unsaved-alert.png) |
| Escape leaves the deletion staged and the File popup closed | [After Escape](gnome-wayland-arm64/04-after-escape.png) | [After Escape](plasma-wayland-arm64/04-after-escape.png) |
| File menu exposes Close Archive and Ctrl+W | [File menu](gnome-wayland-arm64/06-file-close-command.png) | [File menu](plasma-wayland-arm64/06-file-close-command.png) |
| Don't Save closes the archive and keeps the window open | [Empty workspace](gnome-wayland-arm64/07-archive-closed-window-still-open.png) | [Empty workspace](plasma-wayland-arm64/07-archive-closed-window-still-open.png) |

In a nested Wayland desktop with an outer X11 test display, run the replay
with the native helper for that desktop. It generates `CloseReplay.zip`
with two stored text entries and starts ArcForge with Wayland as its only
window protocol. The driver uses XTEST pointer events and keyboard input
through the compositor and captures the composed desktop with ImageMagick.
Install `xdotool`, `libXtst`, and Tesseract for the replay. [Replay script](../../scripts/check_wayland_archive_close.py)

```sh
python3 scripts/check_wayland_archive_close.py /path/to/arcforge /tmp/close-replay \
  --source 102cd2e104c8dbc8bf9604ddb7d15c0557ea11ae --helper arcforge-alert-gtk
```

Use `--helper arcforge-alert-kde` in Plasma. The replay verifies that a
click on the parent File heading leaves the question open and the menu
closed after Escape. Ctrl+Z immediately restores the removed row. A second
staged removal followed by File → Close Archive → Don't Save closes the
archive. Both runs verified that the ZIP was unchanged byte for byte.
The Plasma run also recorded `set_parent_of` and `xdg_dialog_v1.set_modal`
for the Breeze dialogs. Additional dialog decisions and desktop versions
are tracked separately under [#210](https://github.com/stokaro/arcforge/issues/210).
