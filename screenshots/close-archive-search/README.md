# Close archive search

On the Windows and Linux command surface, Close search hides the search row
and clears the archive filter. Ctrl+F opens an empty search again. The same
action is available when the main command strip is hidden. macOS exposes
its archive search through the AppKit toolbar.
[Design decision](../../docs/reference/betterzip-6.md#windows-and-linux-desktop-controls--2026-12-02)

## GNOME and Plasma Wayland ARM64

The sessions ran the ordinary binary from
[`919bb22`](https://github.com/stokaro/arcforge/commit/919bb22e3527a24ae4116d3f204ce69cf917056d),
built with `CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p arcforge`.
GNOME Shell 46.0 and Mutter 46.2 ran on Ubuntu 24.04.5. Plasma Shell and KWin
6.3.6 ran on Debian 13.8 nested in Weston 14.0.2. Both used a 900 × 700
light client at scale 1, a 1440 × 900 Wayland output, and a 1600 × 1000 Xvfb
desktop at 96 DPI. The original frames include window decoration and the
composed desktop.

| State | GNOME Shell with the command strip shown | Plasma with the command strip hidden |
| --- | --- | --- |
| Search for `readme`. Only `Readme.txt` appears | [Frame](gnome-wayland-arm64/01-active-filter.png) | [Frame](plasma-wayland-arm64/01-active-filter.png) |
| Click Close search. Both entries return and the row disappears | [Frame](gnome-wayland-arm64/02-search-closed.png) | [Frame](plasma-wayland-arm64/02-search-closed.png) |
| Press Ctrl+F. The editor is empty and both entries remain visible | [Frame](gnome-wayland-arm64/03-search-reopened.png) | [Frame](plasma-wayland-arm64/03-search-reopened.png) |

Use a Stored `Search.zip` with `Readme.txt` and `Guide.txt`, each containing
the text `ArcForge synthetic search marker.` and a newline. In a disposable
light profile, open the archive, press Ctrl+F, and follow the table. Use
View → Hide toolbar to check the second command-strip state. The replays
read archive rows and the focused Search editor with AT-SPI. The application
received native Wayland pointer and keyboard events. The fixture remained
byte-identical.
[GNOME replay](gnome-wayland-arm64/replay.json) · [GNOME package versions](gnome-wayland-arm64/versions.txt) ·
[Plasma replay](plasma-wayland-arm64/replay.json) · [Plasma package versions](plasma-wayland-arm64/versions.txt)

The compact layout keeps the Search editor and close action visible in both
states. The breadcrumb, column headings, and Archive Info remain readable
through the transition. Trailing archive columns still require horizontal
scrolling at the tested width.

## Windows Server 2025 x64

The [Windows replay](https://github.com/stokaro/arcforge/actions/runs/47138800936)
built the same source with Rust 1.100.1, the locked workspace and the
ordinary Glow renderer. The runner used Windows Server 2025 build 26100
at 96 DPI, light appearance and a hidden command strip. The original DWM
window measures 946 × 652, including the caption and system buttons. The
fixture contains Stored `Readme.txt` and `Guide.txt`, each with `Sample` and
a newline.

| State | Original frame |
| --- | --- |
| Ctrl+F and `readme` filter the archive to `Readme.txt` | [Active filter](windows-server-2025-x64/01-active-filter.png) |
| A real pointer click on Close search hides the row and restores both files | [Search closed](windows-server-2025-x64/02-search-closed.png) |
| Ctrl+F reopens to the `Search archive` placeholder and both entries remain visible | [Final observed frame](windows-server-2025-x64/last-frame.png) |

The automated observer confirmed the first two states. Its final full-window
OCR missed the Close search button after Ctrl+F. The fallback frame shows
the empty editor, the button and both entries. The observer retains its
timeout status. [Observer report](windows-server-2025-x64/history.json) ·
[Windows artifact](https://github.com/stokaro/arcforge/actions/runs/47138800936/artifacts/15743395776)
