# Compact archive Columns

Opening `Docs` keeps the icon and name of the root entry `Top.txt` in place
and shows `Column.txt` in the adjacent column. Both side panes remain open.
The [source snapshot](https://github.com/stokaro/arcforge/commit/944030f1374f277630620e88c243fadaed8df435)
uses narrower columns when two can fit side by side. Wider layouts use the
standard column width, and narrower or deeper layouts can scroll horizontally.

## GNOME Wayland at 1×

| Appearance | Workspace |
| --- | --- |
| Light | [Selected child and complete parent column](gnome-shell-46-arm64/01-light-columns.png) |
| Dark | [Selected child and complete parent column](gnome-shell-46-arm64/02-dark-columns.png) |

GNOME Shell 46.0 on Ubuntu 24.04.5 ARM64 ran a clean debug build from the
pinned source. The observed window geometry was 900 × 695 points on a
1440 × 900 Wayland output at scale 1. Both frames are unedited desktop
captures showing the window chrome. Their larger 1600 × 1000 capture canvas
also includes the surrounding test desktop.

The [pinned workflow](https://github.com/stokaro/arcforge/blob/2ded0a6c229bfb9cd35655a5729bd02d7ab6b366/.github/workflows/gnome-archive-views-probe.yml)
builds the application and runs the
[fixture and input driver](https://github.com/stokaro/arcforge/blob/2ded0a6c229bfb9cd35655a5729bd02d7ab6b366/scripts/probe_gnome_archive_views.py).
The driver enters Columns with Ctrl+3, clicks the painted folder name, checks
the parent entry's position before and after the click, and selects the file in
the child column. Both runs measured the same parent position before and after
the click. They also opened the detached Preview, copied all 37 fixture bytes,
restored focus with Escape, and returned to the parent with Alt+Up. The ZIP
stayed byte-identical.

The [replay record](gnome-shell-46-arm64/replay.json) includes the observed
positions and the committed frame digests. The
[original artifact](https://github.com/stokaro/arcforge/actions/runs/47757290075/artifacts/16032238596)
also retains the detached Preview frames and reports for List, Flat List, and
Icons.

## Plasma Wayland at 1×

| Appearance | Workspace |
| --- | --- |
| Light | [Selected child and complete parent column](plasma-6.6-x64/01-light-columns.png) |
| Dark client | [Selected child and complete parent column](plasma-6.6-x64/02-dark-columns.png) |

Plasma and KWin 6.6.7 on Ubuntu 26.04.1 x64 ran the same interaction and
clipboard checks in a 900 × 660 point workspace on a 1440 × 900 Wayland
output at scale 1. The capture canvas includes the actual KWin window
decorations and the Plasma panel. The system decorations use the same light
appearance in both captures.

The [pinned workflow](https://github.com/stokaro/arcforge/blob/6fed6b79d6162358debaf1d3ec4af0374b275a6b/.github/workflows/plasma-archive-views-probe.yml)
builds the exact Linux x64 source and runs the fixture in an isolated Plasma
session. The [replay record](plasma-6.6-x64/replay.json) includes the observed
parent position and committed frame digests. The
[original artifact](https://github.com/stokaro/arcforge/actions/runs/47758150069/artifacts/16032652749)
includes the desktop version, Wayland trace, and detached Preview frames.

## Packaged Windows replay at 125%

| Hosted desktop | Light | Dark | Replay record |
| --- | --- | --- | --- |
| Windows Server 2025 x64 | [Columns](windows-x64-125/01-light-columns.png) | [Columns](windows-x64-125/02-dark-columns.png) | [Observed results](windows-x64-125/replay.json) |
| Windows 11 ARM64 | [Columns](windows-arm64-125/01-light-columns.png) | [Columns](windows-arm64-125/02-dark-columns.png) | [Observed results](windows-arm64-125/replay.json) |

Both runners used the unsigned packages from the
[exact source build](https://github.com/stokaro/arcforge/actions/runs/47756850362).
The [pinned workflow](https://github.com/stokaro/arcforge/blob/9a38bd716ae6bfaec6d38da008106b481c2f0893/.github/workflows/windows-archive-views-473.yml)
checked the package digest and set Windows Display Settings to 125%. The two
workspaces measured 900 × 620 DIP, or 1125 × 775 client pixels at 120 DPI.
All four captures include Win32 window chrome.

The test measured the parent's left edge at the same coordinate before
opening the folder and after selecting the child. Both appearances on both
architectures also passed Alt+Up, detached Preview with all 43 fixture bytes
copied through the system clipboard, and focus restoration to the selected
archive row on Escape. Windows restored its original resolution and 96 DPI.
The [original x64 artifact](https://github.com/stokaro/arcforge/actions/runs/47760327177/artifacts/16034175367)
and [original ARM64 artifact](https://github.com/stokaro/arcforge/actions/runs/47760327177/artifacts/16034395098)
include both navigation stages and the detached Preview. The
[earlier Windows replay](../windows-archive-views/README.md#packaged-windows-replay-at-125)
records the clipped icon before this change.

## Packaged macOS 26 replay at 1×

| Appearance | Workspace |
| --- | --- |
| Light | [Open folder and complete parent column](macos-26-arm64/01-light-columns.png) |
| Dark | [Open folder and complete parent column](macos-26-arm64/02-dark-columns.png) |

Both appearances used the same unsigned ARM64 bundle from the
[exact source build](https://github.com/stokaro/arcforge/actions/runs/47756850362)
on macOS 26.7.2. The 900 × 660 point window captures include the AppKit toolbar
and titlebar controls. The hosted display reported a 1× backing scale.

The native input driver opened Columns and clicked `Docs`. The `Top.txt` icon
and name stayed visible in the parent column, and `Column.txt` appeared in the
next column. Both passing appearance runs opened detached Preview, restored
row focus with Escape, and left the ZIP byte-identical. The
[replay record](macos-26-arm64/replay.json) links the original artifacts and
records the measured positions and committed frame digests.

The dark appearance passed in the first workflow run. The light appearance
passed in the second run, which checked the parent entry in a smaller Vision
recognition region. Each workflow reported a recognition failure in its other
appearance, so the two passing appearance records come from separate runs.
