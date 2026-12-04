# Open, preview, and save an archive on the desktop

This replay checks one archive from empty startup through the system file
picker, keyboard selection, detached Preview, and Save As. The original
ZIP stays byte-identical through cancellation and publication of a copy.
[Acceptance issue #477](https://github.com/stokaro/arcforge/issues/477)

## GNOME Shell Wayland

Ubuntu 24.04.5 ARM64 ran GNOME Shell 46.0 and Mutter 46.2 in an isolated
nested Wayland session. ArcForge used a 1040 × 700 light workspace at 1×.
The unaltered 1600 × 1000 desktop PNGs include the GNOME panel and window
decorations. The empty margins on the right and bottom belong to the outer
Xvfb display.

The workflow built the application and its GTK chooser helper from the
clean main revision `42f96c50aa36a2798607625b08d8dc274684c001` with
`cargo build --locked --target aarch64-unknown-linux-gnu -p arcforge -p arcforge-alert-gtk`.
The [pinned driver](https://github.com/stokaro/arcforge/blob/472140b68d2a77b448959aaf24da547b410090e1/scripts/check_wayland_open_preview_save.py)
created `Desktop smoke.zip` with two stored text entries, `Guide.txt` and
`Notes.txt`. It drove the application using XTEST input through the
compositor and observed focus from Wayland and selection from AT-SPI.
[Passing workflow and original trace](https://github.com/stokaro/arcforge/actions/runs/47387800285/artifacts/15868772620)
· [Replay result](gnome-wayland-arm64/replay.json) · [Desktop versions](gnome-wayland-arm64/versions.txt)

| Action | Observed result |
| --- | --- |
| Press Alt+F and click Open archive | [File menu](gnome-wayland-arm64/01-file-menu.png) opens the [GTK file chooser](gnome-wayland-arm64/02-system-open.png). |
| Choose the ZIP, press Down, then Space | [Detached Preview](gnome-wayland-arm64/03-detached-preview.png) receives focus. Ctrl+A and Ctrl+C put all 36 expected bytes of Guide.txt on the clipboard. |
| Press Escape | [The same workspace](gnome-wayland-arm64/04-workspace-focus.png) regains keyboard focus with Guide.txt still selected. |
| Press Down, Delete, and Ctrl+Shift+S | Notes.txt is staged for removal and the [GTK Save As chooser](gnome-wayland-arm64/05-system-save-as.png) opens. |
| Cancel with Escape | [The workspace regains focus](gnome-wayland-arm64/06-save-cancel-preserves-stage.png) with the deletion still pending. The source bytes are unchanged and no destination exists. |
| Reopen Save As and confirm | [The edited copy](gnome-wayland-arm64/07-saved-copy.png) opens in the same workspace. Python's ZIP reader verifies the single remaining entry, its CRC, and its payload. The original archive is unchanged and no save temporary file remains. |

## KDE Plasma Wayland

Debian 13.8 ARM64 ran Plasma and KWin 6.3.6 at 1× in a disposable session
with a 1440 × 900 Wayland output hosted in Weston 14.0.2 with Pixman. The
1040 × 700 light ArcForge client and both Breeze dialogs are visible in
the original 1600 × 1000 composed desktop captures at 96 DPI.

The [native ARM64 build](https://github.com/stokaro/arcforge/actions/runs/47391478334/artifacts/15871395513)
compiled the same clean main revision with the GNOME build command above
and stripped debug information after compilation. The driver used the
same ZIP fixture and assertions in the [nested Plasma
session](../linux-file-chooser/README.md#kde-portal-on-debian-13-arm64).
It detected the KDE portal through AT-SPI and entered the fixture path in
the chooser's Name field with Alt+N. The original source ZIP matched its
starting bytes after both Save As branches.
[Build identity](plasma-wayland-arm64/BUILD-INFO.json) ·
[Replay result](plasma-wayland-arm64/replay.json) ·
[Desktop versions](plasma-wayland-arm64/versions.txt)

| Action | Observed result |
| --- | --- |
| Activate Open archive | [File menu](plasma-wayland-arm64/01-file-menu.png) opens the [Breeze file chooser](plasma-wayland-arm64/02-system-open.png). |
| Open the ZIP, select Guide.txt, and press Space | [Detached Preview](plasma-wayland-arm64/03-detached-preview.png) receives focus and Ctrl+A and Ctrl+C copy all 36 expected bytes. |
| Dismiss Preview by pressing Escape | [Keyboard focus and the selected row](plasma-wayland-arm64/04-workspace-focus.png) return to the same workspace. |
| Stage the deletion of Notes.txt and invoke Save As | The [Breeze Save As chooser](plasma-wayland-arm64/05-system-save-as.png) opens. |
| Press Escape | [The workspace retains the staged deletion](plasma-wayland-arm64/06-save-cancel-preserves-stage.png) with no destination file. |
| Retry Save As and confirm | [The edited copy](plasma-wayland-arm64/07-saved-copy.png) opens. Its only entry is Guide.txt with valid CRC and matching data. No save temporary file remains. |

The full sequence on macOS and Windows is still tracked in #477. Earlier
captures cover individual steps on those platforms.
