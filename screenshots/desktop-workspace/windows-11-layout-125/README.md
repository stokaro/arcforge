# Windows 11 ARM64 workspace at 125 percent

The [original artifact](https://github.com/stokaro/arcforge/actions/runs/47347982998/artifacts/15850610037)
contains ten unaltered composed frames with the integrated Windows caption,
window buttons, menu, and ArcForge workspace. Windows 11 ARM64 reports build
26200, and `GetDpiForWindow` returned **120 DPI** for each window in the replay.

| Scene | Light | Dark |
| --- | --- | --- |
| 1200 × 780 points, startup | [Empty workspace](light-1200-empty/01-empty-workspace.png) | [Empty workspace](dark-1200-empty/01-empty-workspace.png) |
| 1200 × 780 points, PNG selected | [Image inspector](light-1200-archive/02-image-inspector.png) | [Image inspector](dark-1200-archive/02-image-inspector.png) |
| 900 × 660 points, startup | [Empty workspace](light-900-empty/01-empty-workspace.png) | [Empty workspace](dark-900-empty/01-empty-workspace.png) |
| 900 × 660 points, PNG selected | [Image inspector](light-900-archive/02-image-inspector.png) | [Image inspector](dark-900-archive/02-image-inspector.png) |
| 900 × 660 points, after scrolling | [Ratio and image inspector](light-900-archive/03-trailing-column.png) | [Ratio and image inspector](dark-900-archive/03-trailing-column.png) |

The table gives the requested window sizes. The extended DWM window bounds
measure 1484 × 967 and 1109 × 817 pixels. The displayed captions and menus, Windows Shell file icons,
selected row, image, and collapsed metadata are legible in both appearances.
All five column headings fit at normal width. The compact frames show Name and
Modified before scrolling, with the selected filename shortened in its cell.
Horizontal input exposes Size, Kind, and Ratio. The full filename stays visible
in the path and Inspector, and the same PNG and CRC32 result remain visible.

## Source and replay

Use the [Windows ARM64 release-profile package](https://github.com/stokaro/arcforge/actions/runs/47330331935)
from clean source `0adc1ee12e8ae55ed121ffc1012001b15a324184`.
The [package record](package.json) names the build and its checked ZIP.
Generate the fixture with `python3 scripts/generate_ui_fixture.py workspace-demo.zip --images`
and verify SHA-256 `eef9fd6de48a3e465ab99dae9cdb5df13353e25056fe9365584d9e722d0da70e`.

The [probe source](https://github.com/stokaro/arcforge/tree/116f4cad8279819e20258af272537c0e211b4d47)
sets 125 percent through Windows Display Settings and verifies the effective
per-monitor DPI. It switches to a disposable Win32 desktop and uses fresh
portable preferences in each scene. After startup, it opens the fixture,
expands Photos by keyboard, selects the PNG, and sends horizontal pointer
input over the archive outline. It verifies the Ratio header and unchanged
archive, then restores the original desktop, display mode, and 96 DPI.
[Scale selection](scale.json), [display mode](display.json),
[replay](replay.json), and [restored scale](scale-restored.json).

Other Windows scales and moving an existing window between monitors need
separate verification. The independent typography comparisons remain in
[#186](https://github.com/stokaro/arcforge/issues/186).
