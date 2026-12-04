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
macOS in this replay. Wayland fractional scales need separate verification.

## Move, maximize, and restore the archive window

Use the [Linux x64](https://github.com/stokaro/arcforge/actions/runs/47238827119/artifacts/15791610442)
and [Linux ARM64](https://github.com/stokaro/arcforge/actions/runs/47238827119/artifacts/15790567767)
development bundles from merge checkout `93ed302cd232f68e414006620786c2ac5c036b4e`.
Their application source and dependency lock match main at `0f996dd`. Both
downloaded bundles passed their SHA-256 checks.

The [pointer replay](../../scripts/check_wayland_caption_actions.py) creates
`caption-demo.zip` with a single Stored `Guide.txt` entry in an isolated
portable home. It opens the light workspace as a Wayland client and sends
XTEST input through the outer display. Supply the outer X11 `DISPLAY` and the
native compositor's `WAYLAND_DISPLAY`. Use a 1600 × 1000 outer desktop at
96 DPI and a 1440 × 900 compositor output at 1× with a dark desktop
background. Run `python3 -B scripts/check_wayland_caption_actions.py APP OUTPUT
--source COMMIT --compositor SESSION` with `standalone-mutter`, `gnome-shell`,
or `plasma` for `SESSION`. Give the probe a fresh output directory.

### Standalone Mutter 46.2 on Ubuntu 24.04 x64

The package ran on a native Wayland surface. Mutter ran nested inside Xvfb
with software rendering. The light client requested 1040 × 700 points and
the framed window was configured at 1040 × 735 before maximizing.

| Frame | Observed result |
| --- | --- |
| [Before drag](mutter-x64/01-before-drag.png) | The archive title and the three window controls are visible above the menu. |
| [After drag](mutter-x64/02-after-drag.png) | Dragging the caption moved the visible frame 80 pixels right and 64 pixels down, matching the pointer. |
| [Maximized](mutter-x64/03-maximized.png) | A double-click expanded the window to 1440 × 900. The archive, outline, both panes, and title stay visible. |
| [Restored](mutter-x64/04-restored.png) | A second double-click returned to 1040 × 735 at the post-drag position. The original workspace surface retained keyboard focus. |

[Replay report](mutter-x64/replay.json) · [Wayland protocol excerpt](mutter-x64/protocol-excerpt.txt) · [Version](mutter-x64/versions.txt)

In the compact frames the Ratio column still requires horizontal scrolling.
The nested full GNOME Shell 46.0 session on this x64 host could not start.
Its session-manager D-Bus request timed out before ArcForge launched, so this
pointer result covers standalone Mutter. The full Shell replay ran separately
on ARM64.

### GNOME Shell 46.0 on Ubuntu 24.04.5 ARM64

The probe ran under `gnome-session` with the full GNOME Shell and Mutter 46.2.
The native Wayland client used the Adwaita frame. The Shell top panel stays
visible when the workspace maximizes.

| Frame | Observed result |
| --- | --- |
| [Before drag](gnome-arm64/01-before-drag.png) | The archive title and window controls are visible below the GNOME Shell top panel. |
| [After drag](gnome-arm64/02-after-drag.png) | The frame moves 79 pixels right and 64 pixels down for 80 × 64 pixels of pointer motion. |
| [Maximized](gnome-arm64/03-maximized.png) | A double-click gives the window 1440 × 868 pixels. The two panes, Outline, and title stay visible. |
| [Restored](gnome-arm64/04-restored.png) | A second double-click returns to the 1040 × 735 framed size and post-drag position. The original workspace surface retains keyboard focus. |

The Wayland trace shows the client requests to move, maximize, and unset
maximized. The nested compositor delivers `close` after Alt+F4, and the
application exits successfully.
[Replay report](gnome-arm64/replay.json) · [Wayland protocol excerpt](gnome-arm64/protocol-excerpt.txt) · [Package versions](gnome-arm64/versions.txt)

### KDE Plasma 6.3.6 on Debian 13.8 ARM64

Plasma Shell and KWin ran in Weston 14.0.2 with Breeze 6.3.5. Weston used
Pixman and KWin used QPainter. The archive window and its server-side
caption are visible in the composed desktop frames. The native panel stays
visible when the workspace maximizes.

| Frame | Observed result |
| --- | --- |
| [Before drag](plasma-arm64/01-before-drag.png) | KWin draws the archive title and the desktop's three window controls. |
| [After drag](plasma-arm64/02-after-drag.png) | The visible caption moves 80 pixels right and 64 pixels down, matching the pointer. |
| [Maximized](plasma-arm64/03-maximized.png) | A double-click gives the client a 1440 × 832 area. Both side panes and all five default columns are visible. |
| [Restored](plasma-arm64/04-restored.png) | A second double-click restores the 1040 × 700 client and its post-drag position. The original workspace surface retains keyboard focus. |

Clicking the Close control after restoration delivers the Wayland `close`
event and the application exits successfully. The compact frames show the
Outline's horizontal scrollbar with trailing columns beyond the viewport.
[Replay report](plasma-arm64/replay.json) · [Wayland protocol excerpt](plasma-arm64/protocol-excerpt.txt) · [Package versions](plasma-arm64/versions.txt)
