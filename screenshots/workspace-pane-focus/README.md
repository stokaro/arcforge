# Keyboard focus between workspace panes

Open the synthetic `FilesDemo.zip` with Files and Inspector visible. The
fixture contains two stored entries, `Guide.txt` with `ArcForge guide.\n`
and `Notes.txt` with `ArcForge notes.\n`.

1. Move forward from the archive contents to Inspector. The Inspector has
   keyboard focus and the archive still has no selection.
2. Move forward again to wrap to Files. Enter `needle` in the focused
   search field. Both archive rows remain visible.
3. Move backward twice to return to the archive. Down selects `Guide.txt`
   and its preview appears in the Inspector.

On macOS, move forward with Option+Command+Right Arrow and backward with
Option+Command+Left Arrow. On Windows and Linux use F6 and Shift+F6.

The replays built product source
`1933f7855fa3d44187f753c6da67d18f33012d38` in debug mode with the pinned
toolchain and `cargo build --locked --target "$TARGET" -p arcforge`.
All frames show light appearance at 100% app zoom and include window controls.

| Desktop session | Inspector focused | Files search focused | Archive navigation |
| --- | --- | --- | --- |
| macOS 26.7.2 ARM64 (25G332), 900 × 660 px at 1× | [01](macos-26-arm64/01-inspector.png) | [02](macos-26-arm64/02-files.png) | [03](macos-26-arm64/03-archive.png) |
| Windows Server 2025 x64 (26100), 902 × 601 px at 96 DPI | [01](windows-server-2025-x64/01-inspector.png) | [02](windows-server-2025-x64/02-files.png) | [03](windows-server-2025-x64/03-archive.png) |
| Ubuntu 24.04.5 ARM64, GNOME Shell 46.0 and Mutter 46.2, 1× | [01](gnome-wayland-arm64/01-inspector.png) | [02](gnome-wayland-arm64/02-files.png) | [03](gnome-wayland-arm64/03-archive.png) |
| Ubuntu 26.04.1 x64, Plasma and KWin 6.6.7 Wayland, Breeze Light at 1× | [01](plasma-wayland-x64/01-inspector.png) | [02](plasma-wayland-x64/02-files.png) | [03](plasma-wayland-x64/03-archive.png) |

The macOS replay sends Quartz input and verifies the AppKit focused element
and field value through Accessibility. Opening Inspector, typing in Files,
and returning to the archive produce just one focus indicator. The compact
window displays Name and Modified. The remaining columns are on the
horizontal scroll surface. [AppKit result](macos-26-arm64/replay.json)

The Windows replay sends keyboard input through the desktop and verifies
focused Inspector, Files search, and archive contents through UI Automation.
The originals capture the composed DWM window, with the final column
available by horizontal scrolling. [Windows result](windows-server-2025-x64/replay.json)

The GNOME replay sends keyboard input to nested Mutter through XTEST and
verifies accessibility focus in the Wayland client through AT-SPI. The
composed frames show the 1440 × 900 Wayland desktop inside a 1600 × 1000
test display. [GNOME result](gnome-wayland-arm64/replay.json)

The Plasma replay uses XTEST keycodes through nested KWin, with the full
Plasma Shell running. The compositor trace confirms delivery of F6 and
Shift+F6 to the focused Wayland surface. AT-SPI confirms the focused
controls, the selected first row, and Files focus after menu activation.
The source ZIP stayed byte-identical. The 1440 × 900 Wayland desktop is
visible inside the 1600 × 1000 capture.
[Plasma result](plasma-wayland-x64/replay.json) ·
[Plasma native replay](https://github.com/stokaro/arcforge/actions/runs/47546787905)

Opening View exposed both commands and their shortcuts. Activating
**Focus Previous Pane** from the archive put focus back in Files with the
same query. The macOS View frame includes the system menu bar and the top
of the archive window. The Windows View frame is the 262 × 429 px native
popup. The Windows replay clicked the item at the screen coordinates
reported by UI Automation.
[AppKit menu](macos-26-arm64/04-view-menu.png) ·
[Windows View menu](windows-server-2025-x64/04-view-menu.png) ·
[GNOME View menu](gnome-wayland-arm64/04-view-menu.png) ·
[Plasma View menu](plasma-wayland-x64/04-view-menu.png)

[View activation on macOS](https://github.com/stokaro/arcforge/actions/runs/47545176650/job/145752114208) ·
[View activation on Windows](https://github.com/stokaro/arcforge/actions/runs/47545959894) ·
[View activation on GNOME Wayland](https://github.com/stokaro/arcforge/actions/runs/47545176650/job/145752114177)

[Keyboard replay on the three desktops](https://github.com/stokaro/arcforge/actions/runs/47544310394)
