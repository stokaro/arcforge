# Workspace layout on GNOME and Plasma Wayland

These are original composed desktop frames from [the Linux ARM64 development package](https://github.com/stokaro/arcforge/actions/runs/47330331935/artifacts/15838924690). The archive checksum passed. The package manifest identifies a clean checkout of `0adc1ee12e8ae55ed121ffc1012001b15a324184` (tree `63ee8469a5475238618ba332d49dabeb4ea8cba0`). ArcForge used its normal Glow renderer and Wayland window.

The [hosted replay](#hosted-compact-gnome-replay) extends the initial compact GNOME coverage with the dark appearance and scrollbar input in both themes.

| Desktop | Normal, light | Compact, light | Normal, dark | Compact, dark |
| --- | --- | --- | --- | --- |
| GNOME Shell 46.0 and Mutter 46.2, Ubuntu 24.04.5 ARM64 | [Startup](wayland-layout/gnome/light-wide/01-empty-workspace.png) · [PNG inspector](wayland-layout/gnome/light-wide/02-image-inspector.png) | [Startup](wayland-layout/gnome/light-compact/01-empty-workspace.png) · [PNG inspector](wayland-layout/gnome/light-compact/02-image-inspector.png) · [Ratio](wayland-layout/gnome/light-compact/03-trailing-column.png) | [Startup](wayland-layout/gnome/dark-wide/01-empty-workspace.png) · [PNG inspector](wayland-layout/gnome/dark-wide/02-image-inspector.png) | [Startup](wayland-layout/gnome/dark-compact/01-empty-workspace.png) · [PNG inspector](wayland-layout/gnome/dark-compact/02-image-inspector.png) · [Ratio](wayland-layout/gnome/dark-compact/03-trailing-column.png) |
| KDE Plasma and KWin 6.3.6 with Breeze, Debian 13.8 ARM64 | [Startup](wayland-layout/plasma/light-wide/01-empty-workspace.png) · [PNG inspector](wayland-layout/plasma/light-wide/02-image-inspector.png) | [Startup](wayland-layout/plasma/light-compact/01-empty-workspace.png) · [PNG inspector](wayland-layout/plasma/light-compact/02-image-inspector.png) · [Trailing columns](wayland-layout/plasma/light-compact/03-trailing-column.png) | [Startup](wayland-layout/plasma/dark-wide/01-empty-workspace.png) · [PNG inspector](wayland-layout/plasma/dark-wide/02-image-inspector.png) | [Startup](wayland-layout/plasma/dark-compact/01-empty-workspace.png) · [PNG inspector](wayland-layout/plasma/dark-compact/02-image-inspector.png) · [Trailing columns](wayland-layout/plasma/dark-compact/03-trailing-column.png) |

Both use a 1440 × 900 Wayland output at 1×. The complete 1600 × 1000 captures include the outer Xvfb desktop. The client sizes are 1280 × 780 and 900 × 660. GNOME followed the system light/dark setting. KWin used the Breeze light frame with both ArcForge appearances.

## What the replay checks

- At startup, Files and Inspector are visible. The center offers Open archive and New Archive. The Inspector explains what appears there after selection.
- In the open archive, select `Photos/Color-study.png`. The Inspector shows the image, file properties, and a collapsed **Filename and archive metadata** section in that order. The status shows 7,782 bytes and a verified CRC32.
- All five default columns are visible at the normal width. On Plasma, real horizontal wheel input in the compact Outline reveals Size, Kind, and Ratio while keeping the selection and image in the Inspector.
- The fixture is byte-identical in the completed runs. The traces identify keyboard focus in the tested ArcForge windows and server-side decoration in KWin.

Plasma passed all four layout scenes and both compact column checks. GNOME passed the normal-width scenes and rendered the compact light workspace. The nested Mutter session omitted wheel events from the outer X11 replay, so the compact column reachability check remains open on GNOME. The compact dark GNOME scene, Windows 11, macOS, the full command inventory at compact width, and nondefault display scales still need checks. [Tracking issue #475](https://github.com/stokaro/arcforge/issues/475)

## Replay

Start a nested GNOME Shell or Plasma session on a disposable outer X server. Use the same compositor setup as the [caption replay](../wayland-window-captions/README.md#gnome-shell-460-on-ubuntu-24045-arm64) and the [Plasma workspace replay](../plasma-wayland/README.md). Install the bundle's desktop entry and icon in the session's XDG data directory for KWin.

1. Generate `workspace-demo.zip` with `python3 scripts/generate_ui_fixture.py workspace-demo.zip --images`. Its SHA-256 is `eef9fd6de48a3e465ab99dae9cdb5df13353e25056fe9365584d9e722d0da70e`.
2. Set `ARCFORGE_PORTABLE_HOME` to an empty directory for each process. Write `settings.json` with the desired appearance, client width and height, and pane widths of 220 for Files and 360 for Inspector. Launch the package with no archive argument and wait for the startup controls. Capture the outer desktop with `import -window root`.
3. Relaunch with the fixture. From an empty selection in Outline, press Down three times to select Photos, Right to expand it, then Down to select its image. Wait for the image and verified CRC32. Move the pointer off the application before capturing.
4. On Plasma at compact width, move into the Outline and use `xdotool click --repeat 65 --delay 18 7` on the outer display. Wait for Ratio at the right edge of the header and verify that the same image is still selected before capturing.

## Hosted compact GNOME replay

The [ARM64 replay](https://github.com/stokaro/arcforge/actions/runs/47349494883/artifacts/15848192671)
used the same verified release-profile package and archive fixture in a nested
GNOME Shell 46.0 session on Ubuntu 24.04.5 ARM64. The client was 900 × 660
points at 1×. The complete 1600 × 1000 PNGs include GNOME Shell, the Adwaita
window controls, the application menu, and both panes. All six compact GNOME
frames above are original PNGs from this run. [Versions](wayland-layout/gnome/dark-compact/versions.txt),
[light report](wayland-layout/gnome/light-compact/replay.json), and
[dark report](wayland-layout/gnome/dark-compact/replay.json).

In both appearances the empty workspace showed Open and New Archive, and
the keyboard selected `Photos/Color-study.png` in Outline. The preview,
properties, and collapsed metadata were visible in order. Hover over the
horizontal scrollbar above the path bar to reveal its thumb. Drag the thumb
right to show Size, Kind, and Ratio. The Wayland traces confirm button-down,
motion, and button-up. The same PNG and CRC32 result remained visible, and the
archive stayed byte-identical.

This verifies the scrollbar path. The nested compositor did not send a Wayland
pointer axis event for the attempted synthetic horizontal scroll. Fractional
scale and the complete compact command inventory require separate replays.
[Probe source](https://github.com/stokaro/arcforge/tree/64e9fd34).
