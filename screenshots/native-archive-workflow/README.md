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

The full sequence on macOS, Windows, and Plasma Wayland is still tracked
in #477. Earlier captures cover individual steps on those platforms.
