# Keep the startup actions visible in a short workspace

The empty ArcForge workspace reserves room for the drop hint and both
archive actions before sizing the drop outline. The existing compact
spacing applies to the portable workspace as well as native AppKit.

| Native scene | Light | Dark | Before |
| --- | --- | --- | --- |
| macOS 26, 900 × 660 at 2.4× app zoom and 100% display scale | [Original frame](macos/light/02-compact-startup.png) | [Original frame](macos/dark/02-compact-startup.png) | [Default zoom](macos/01-default-empty-workspace.png) |
| Windows 11, 900 × 660 at 2.4× app zoom and 125% display scale | [Original frame](windows-11-arm64/light/02-compact-startup.png) | [Original frame](windows-11-arm64/dark/02-compact-startup.png) | [Original frame](windows-11-arm64/light/01-baseline.png) |
| KDE Plasma Wayland, 900 × 660 at 2.4× app zoom and 200% display scale | [Original frame](plasma-wayland/light/01-compact-empty-workspace.png) | [Original frame](plasma-wayland/dark/01-compact-empty-workspace.png) | [Original frame](plasma-wayland/light/00-baseline.png) |
| GNOME Wayland, 900 × 660 at 2.4× app zoom and 100% display scale | [Original frame](gnome-wayland/light/01-compact-empty-workspace.png) | [Original frame](gnome-wayland/dark/01-compact-empty-workspace.png) | — |

## macOS 26 ARM64

The macOS 26.7.2 ARM64 runner replayed the same clean standard CI package
as the Windows source checkout, `126385f2e499b9904240878954dee14df9e74fb0`.
The 900 × 660 originals show the AppKit window over the composed desktop
at 1× display scale. Both appearances show the drop hint and both enabled
native buttons after fourteen Command+= inputs. AppKit accessibility
measured Open Archive at y=460.8–539.6 and New Archive at y=549.6–628.4,
in points relative to the window. The hints and buttons remained visible.
The button labels retain their native text size at high app zoom.
[Measured bounds and source](macos/replay.json) · [Light replay](https://github.com/stokaro/arcforge/actions/runs/47477216141/artifacts/15914810159) · [Dark replay](https://github.com/stokaro/arcforge/actions/runs/47477216141/artifacts/15913634396)

The 1280 × 800 default-zoom image includes the native AppKit chrome. The
separate general native GUI job captured it before timing out on frame 12
of its later Outline scroll sequence.
[General job evidence](https://github.com/stokaro/arcforge/actions/runs/47475046008/artifacts/15913817973)

## Windows 11 ARM64

The Windows 11 build 26200 runner used 120 DPI on a separate Win32 desktop.
The standard CI package recorded clean source
`126385f2e499b9904240878954dee14df9e74fb0`, whose Git tree matches PR head
`13c10d29f20c386e299f34b61ccb9fdaba2fd3e4`. The comparison used main
`0afbfb12ec3cdc7bbc573e77acbd1ff152655fd4`. The original 1109 × 817 DWM
PNG includes the native caption and menu.

In both appearances, at 2.4× app zoom, UI Automation measured the hint at
y=396–444, Open archive at y=477–573 and New Archive at y=588–660. These
coordinates are physical pixels relative to the captured window. The
status footer text starts at y=749 and both buttons are focusable. In the
same 817-pixel-high main window, Open archive started at y=821 and New
Archive at y=932. The runner restored 96 DPI after the replay.
[Measured bounds and sources](windows-11-arm64/replay.json) · [Candidate capture](https://github.com/stokaro/arcforge/actions/runs/47475660603/artifacts/15914188704) · [Baseline capture](https://github.com/stokaro/arcforge/actions/runs/47475660603/artifacts/15913477721)

## KDE Plasma Wayland ARM64

Debian 13.8 ran Plasma and KWin 6.3.6 with Breeze inside Weston 14.0.2.
KScreen reported 2880 × 1800 at 2× and Wayland reported preferred scale
240. The replay used the clean debug executable from
`a8dd26e48ca9f614e9dfbf52628647eef97f7fc3` and the same main baseline as
Windows. The original 3200 × 2200 PNGs include the decorated Breeze
window and the composed desktop.

Both themes reported the toolbar bottom at client y=153.5, drop hint at
y=324–372, Open archive at y=398–474.5, and New Archive at y=487–554. The
footer text began at y=604.5. AT-SPI exposed both buttons as focusable.
On the baseline, the hint overlapped the footer and AT-SPI supplied no
visible bounds for either button.
[Measured bounds and sources](plasma-wayland/replay.json) · [Exact debug executable](https://github.com/stokaro/arcforge/actions/runs/47476016168/artifacts/15914162847)

## GNOME Wayland ARM64

GNOME Shell 46.0 and Mutter 46.2 on Ubuntu 24.04.5 ran the same source
`a8dd26e48ca9f614e9dfbf52628647eef97f7fc3` as Plasma. The nested Wayland
output was 1440 × 900 at 1×. The original 1600 × 1000 PNGs include the
composed GNOME desktop and window controls.

In both appearances the toolbar bottom was at client y=153. The drop
hint was at y=324–372, Open archive at y=398–474, and New Archive at
y=487–554. The status footer text began at y=604. AT-SPI exposed both
buttons as focusable. On the compact Windows and Linux captures, the
narrow Files pane abbreviates the search placeholder and some locations.
[Measured bounds and source](gnome-wayland/replay.json) · [Original captures and replay](https://github.com/stokaro/arcforge/actions/runs/47474558632/artifacts/15913570736)

## Reproduce

Build the recorded revision with `cargo build --locked -p arcforge` or
use the source-bound package for the Windows scene. No archive or fixture
is needed. Launch with a fresh profile and both side panes open. Set a
900 × 660 window on Windows or a 900 × 660 client on Wayland. Press Ctrl+=
fourteen times. In each appearance, check that the drop hint and both
buttons fit above the status footer and that the buttons remain keyboard
focusable. Use 120 DPI on Windows, 200% in Plasma Display Configuration,
and 100% in GNOME. On macOS use Command+= in a 900 × 660 window at 1×
display scale.
[Windows replay workflow](https://github.com/stokaro/arcforge/blob/1d7b754b5a74fd53bb8736de5442df39e9d01f5f/.github/workflows/workspace-layout-475-probe.yml) · [GNOME replay workflow](https://github.com/stokaro/arcforge/blob/71be3b182efc28dc3e570ca19b9563172b698e0f/.github/workflows/gnome-workspace-475-probe.yml)
[AppKit replay workflow](https://github.com/stokaro/arcforge/blob/cb9a383a69ab865ada5dbe88493722e9438b261e/.github/workflows/macos-compact-startup-probe.yml)
