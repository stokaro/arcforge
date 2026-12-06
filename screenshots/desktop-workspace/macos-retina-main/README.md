# Packaged macOS workspace on Retina

The clean ARM64 macOS package from main at
`3798bda8987aff1ca40306a8814a8b8462842e4d` passed 12 startup and archive
scenes on macOS 26.7.2 (25G332). The hosted AppKit session had an isolated
1480 × 960 point display. A separate AppKit process confirmed a 2× backing
scale, and the composed PNGs measure twice each window's width and height in
points. The frames include the AppKit toolbar, window buttons, and corners.

| Window (points) | State | Light | Dark |
| --- | --- | --- | --- |
| 900 × 660 | Empty workspace | [Light](light-900-empty/01-empty-workspace.png) | [Dark](dark-900-empty/01-empty-workspace.png) |
| 900 × 660 | PNG selected | [Light](light-900-archive/02-image-inspector.png) | [Dark](dark-900-archive/02-image-inspector.png) |
| 900 × 660 | Scrolled to Ratio | [Light](light-900-archive/03-trailing-column.png) | [Dark](dark-900-archive/03-trailing-column.png) |
| 960 × 660 | Empty workspace | [Light](light-960-empty/01-empty-workspace.png) | [Dark](dark-960-empty/01-empty-workspace.png) |
| 960 × 660 | PNG selected | [Light](light-960-archive/02-image-inspector.png) | [Dark](dark-960-archive/02-image-inspector.png) |
| 960 × 660 | Scrolled to Ratio | [Light](light-960-archive/03-trailing-column.png) | [Dark](dark-960-archive/03-trailing-column.png) |
| 1280 × 660 | Empty workspace | [Light](light-1280-empty/01-empty-workspace.png) | [Dark](dark-1280-empty/01-empty-workspace.png) |
| 1280 × 660 | PNG selected | [Light](light-1280-archive/02-image-inspector.png) | [Dark](dark-1280-archive/02-image-inspector.png) |

All startup frames show Open Archive and New Archive, plus the Files pane and
empty Inspector. Each archive frame shows the selected PNG, its preview above
the property card, and the collapsed filename and archive metadata disclosure.
At 900 and 960 points, horizontal pointer scrolling reaches Ratio while
preserving the selection and Inspector. The compact toolbar shows the native
overflow affordance and abbreviates the window title. No horizontal rendering
corruption appeared in these frames. The toolbar replay below covers compact
overflow dispatch. [The empty pane-motion replay](../../desktop-pane-motion/README.md#macos-retina-from-the-empty-workspace)
documents the observed transitions in both system motion modes. Physical
Retina hardware and other macOS versions are outside these hosted runs.

## Reproduce and inspect the replay

The workflow downloads the [ARM64 ZIP and checksum](https://github.com/stokaro/arcforge/actions/runs/47575587513/artifacts/15956803508)
from the main build, verifies the ZIP checksum and source manifest, and launches
the packaged app with its default renderer. The
[replay workflow](https://github.com/stokaro/arcforge/blob/a9aa587b/.github/workflows/macos-retina-main-475.yml)
builds the display and input helpers. Generate the same archive with
`python3 scripts/generate_ui_fixture.py workspace-demo.zip --images`.

Use fresh portable settings for each theme, with Files at 220 points and
Inspector at 360. Open the archive in Outline, use the arrow keys to expand
Photos and select `Color-study.png`, then wait for the PNG preview and
properties. Scroll horizontally over the table at the compact widths. The
archive windows restored their requested sizes at startup. The replay resized
the empty windows through AppKit accessibility. Both runs left the fixture
byte-identical.

- Light [report](light/replay.json), [build manifest](light/BUILD-INFO.json),
  [display measurement](light/independent-appkit-screens.json), and
  [original artifact](https://github.com/stokaro/arcforge/actions/runs/47584306277/artifacts/15960026011).
- Dark [report](dark/replay.json), [build manifest](dark/BUILD-INFO.json),
  [display measurement](dark/independent-appkit-screens.json), and
  [original artifact](https://github.com/stokaro/arcforge/actions/runs/47584306277/artifacts/15959698716).

## Compact AppKit toolbar commands

On macOS 26.7.2 ARM64 at a measured 2× backing scale, the clean main package
`f5a38a76e07db9e5632b9d44c16a02553b6c0d44` passed two 900 × 660 point
replays. The portable settings request 330 points for Files and 288 for
Inspector so both Archive and Files groups enter the AppKit overflow menu.
The pointer targets the overflow affordance using its AppKit accessibility
frame and chooses each command from the rendered native submenu.

| State | Light | Dark |
| --- | --- | --- |
| Archive submenu with Test | [Light](toolbar-overflow/light/03-test-submenu.png) | [Dark](toolbar-overflow/dark/03-test-submenu.png) |
| AppKit result for all 14 entries | [Light](toolbar-overflow/light/04-test-result.png) | [Dark](toolbar-overflow/dark/04-test-result.png) |
| Files submenu with Add | [Light](toolbar-overflow/light/06-add-submenu.png) | [Dark](toolbar-overflow/dark/06-add-submenu.png) |
| Escape dismisses Add Files and keeps the selected PNG | [Light](toolbar-overflow/light/08-add-cancelled.png) | [Dark](toolbar-overflow/dark/08-add-cancelled.png) |
| Down Arrow selects README.txt after cancellation | [Light](toolbar-overflow/light/09-keyboard-selection.png) | [Dark](toolbar-overflow/dark/09-keyboard-selection.png) |
| Up Arrow restores the PNG selection and preview | [Light](toolbar-overflow/light/10-selection-restored.png) | [Dark](toolbar-overflow/dark/10-selection-restored.png) |

Select `Photos/Color-study.png`, open the toolbar overflow, and follow
**Archive → Test**. The AppKit result confirms that all 14 entries are
intact. Dismiss it, then choose **Files → Add** in the overflow. The native
Add Files panel opens over the same archive with an isolated synthetic folder.
Press Escape, then Down Arrow and Up Arrow in the archive workspace. Both runs
report unchanged ZIP bytes. The two Archive submenu frames extend the captured
region to the right of the workspace to include the full native menu.

The [probe source](https://github.com/stokaro/arcforge/blob/1238035d22c09bbe009da14d57f0dab911854d39/scripts/probe_macos_workspace_475.swift)
reuses the synthetic ZIP fixture above and the
[verified ARM64 package](https://github.com/stokaro/arcforge/actions/runs/47584726682/artifacts/15960738283).
The picker frames are available in the original job artifacts.

- Light [report](toolbar-overflow/light/replay.json), [build manifest](toolbar-overflow/light/BUILD-INFO.json),
  [display measurement](toolbar-overflow/light/independent-appkit-screens.json), and
  [original artifact](https://github.com/stokaro/arcforge/actions/runs/47621959749/artifacts/15975877979).
- Dark [report](toolbar-overflow/dark/replay.json), [build manifest](toolbar-overflow/dark/BUILD-INFO.json),
  [display measurement](toolbar-overflow/dark/independent-appkit-screens.json), and
  [original artifact](https://github.com/stokaro/arcforge/actions/runs/47621959749/artifacts/15976146874).
