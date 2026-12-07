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

## Other desktops

The native macOS, Windows, and Plasma replays for this source snapshot are
pending. The [earlier Windows replay](../windows-archive-views/README.md#packaged-windows-replay-at-125)
records the clipped icon at 125% before this change.
