# Window titles on Linux Wayland

GNOME delegates window decorations to the client. The previous fallback
frame accepted the title from ArcForge through Winit and painted only buttons
and a bar. Linux desktop builds enable Winit's Adwaita frame for that case.
KWin assigns server-side decorations to the same build. The protocol and
rendered frames verify each path independently.

## Source and session

The control is `58435a5c90d203fab01c7485d9974903fa48c0af`. The updated
build is `4e9727d4c4c6045494ca0ce4ffd57a4952c76bcb`. Build both with the
pinned Rust 1.100.1 on Linux ARM64 using
`CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p arcforge`.
The original fully composed images are 1600 × 1000 pixels with both
application and desktop chrome. The workspace requested a 1040 × 700
client and Settings requested 500 × 500. Both compositors used software
rendering, 1× scaling, and a 96 DPI Xvfb outer display.

- [GNOME Shell 46.0 and Mutter 46.2 on Ubuntu 24.04.5](../gnome-archive-accessibility/README.md#gnome-wayland)
  used a nested session with Xwayland disabled. The probe disabled screen
  locking and notification banners before starting the nested shell.
- [Plasma Shell and KWin 6.3.6 on Debian 13.8](../plasma-wayland/README.md#reproduction-boundaries)
  used the QPainter compositor nested in Weston 14.0.2 with Breeze light.

## Reproduction

Run [the replay](../../scripts/check_wayland_window_captions.py) with
`APP OUTPUT --source COMMIT` and optionally `--appearance dark`. The caller
supplies the outer X11 `DISPLAY` and inner `WAYLAND_DISPLAY`. The replay
generates `caption-demo.zip` with a single stored `Guide.txt` entry, launches
ArcForge with that archive and a fresh portable home, then removes `DISPLAY`
from the application's environment.

1. Wait until the archive window has focus and sends its archive title.
2. Open Settings with Ctrl+, and wait for its own focused Wayland surface.
   Escape destroys that window and restores focus to the archive. For the
   GNOME candidate, use `--settings-close-at 482 49` on this fixture to
   activate its caption close button instead. The trace confirms the
   mouse release, Settings destruction, and restored archive focus.
3. Close the archive with Ctrl+W. The same workspace surface sends
   `ArcForge` as its title. Inspect each frame once the composed pixels settle.

| Scene | Evidence |
| --- | --- |
| GNOME control with a blank caption | [Original frame](gnome-wayland/01-control-archive.png) · [Control report](gnome-wayland/control.json) |
| GNOME light archive and empty workspace | [Archive title](gnome-wayland/02-archive.png) · [Empty workspace](gnome-wayland/04-empty-workspace.png) · [Report](gnome-wayland/light.json) |
| GNOME dark Settings over the inactive archive | [Settings title](gnome-wayland/03-dark-settings.png) · [Report](gnome-wayland/dark.json) |
| Plasma Breeze server-side captions | [Settings and archive](plasma-wayland/01-settings.png) · [Control report](plasma-wayland/control.json) · [Updated report](plasma-wayland/light.json) |

GNOME light shows a readable, centered title and a close button matching
the desktop's button layout. In dark appearance the active Settings
caption remains bright while the archive caption dims. The menu and
toolbar stay below the frame, and the archive outline and inspector
remain visible at the requested width. KWin assigns decoration mode 2
to both surfaces on the control and updated builds.

This capture covers the Linux Wayland desktop change. Cargo's macOS and
Windows target graphs exclude the added frame package. The macOS ARM64
workspace gate passed. No updated build was captured on Windows or
macOS in this replay. Title-bar dragging, maximize and restore, and
Wayland fractional scales also need separate verification.
