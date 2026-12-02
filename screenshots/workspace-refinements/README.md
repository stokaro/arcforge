# Native workspace refinements

ArcForge's archive workspace at wide and compact window sizes on macOS, with
file-type rendering captured on all three platforms. The PNGs are unchanged
from [native CI run 46529442403](https://github.com/stokaro/arcforge/actions/runs/46529442403).
The capture source was `756536282d020a222549d6b10adea52d4d9fdf8d`, tree
`a174b620579a428c416cb7214eec92e059675138`, also the tree of merged PR #285.

| Scene | Platform and capture area | Image |
| --- | --- | --- |
| 01 Text preview at wide size | macOS 26.7.2 ARM64, AppKit window, 1280 × 884 | [PNG](macos-26-aarch64-apple-darwin/01-wide-toolbar.png) |
| 61 Compact toolbar | macOS 26.7.2 ARM64, AppKit window, 900 × 884 | [PNG](macos-26-aarch64-apple-darwin/02-compact-toolbar.png) |
| 62 Narrow workspace with 2× UI zoom | macOS 26.7.2 ARM64, AppKit window, 900 × 884 | [PNG](macos-26-aarch64-apple-darwin/03-zoomed-workspace.png) |
| File types | macOS 26.7.2 ARM64, client area, 1280 × 832 | [PNG](macos-26-aarch64-apple-darwin/04-file-types.png) |
| File types | Windows Server 2025 x64, build 26100, client area, 1024 × 768 | [PNG](x86_64-pc-windows-msvc/01-file-types.png) |
| File types at 1× | Ubuntu 24.04 x64, X11/Xvfb client area, 1280 × 800 | [PNG](x86_64-unknown-linux-gnu/01-file-types.png) |
| File types at 2× | Ubuntu 24.04 x64, X11/Xvfb client area, 1800 × 1000 | [PNG](x86_64-unknown-linux-gnu/02-file-types-2x.png) |

![Native macOS toolbar over the compact three-pane ArcForge workspace](macos-26-aarch64-apple-darwin/02-compact-toolbar.png)

## What the frames show

- The macOS toolbar runs across the top of the window. Both side panes start
  below it at 1280 and 900 points. AppKit moves toolbar actions into overflow
  at the smaller width. The archive path and Outline remain distinct.
- In the 2× app zoom frame, the archive retains 280 UI points. The narrow
  Favorites pane wraps its heading and clips row labels. Windows at 1× and
  Linux at 2× show a horizontal scrollbar for columns beyond the visible
  outline.
- The file-type scenes show native folder, image, and text icons with the
  native type names. The unfamiliar extension uses the system's generic
  file icon on Windows and ArcForge's fallback on macOS and Linux. The
  typography measurements for the same display scales are recorded in the
  captured artifacts.

All listed images use the light appearance. Native desktop scale is 1×
except in the Linux 2× scene. The macOS zoom scene increases ArcForge's UI
size while the macOS desktop remains at 1×. The Windows GitHub-hosted desktop
could reach 175%. The comparison at 192 DPI (200%) remains open in [#186](https://github.com/stokaro/arcforge/issues/186).
Static captures record pane placement. The timing and scroll behavior require
separate interaction evidence.

## Compact Favorites after the fix

| Scene | Platform and capture area | Image |
| --- | --- | --- |
| 62 Narrow Favorites at 2× UI zoom | macOS 26.7.2 ARM64, AppKit window, 900 × 884 | [PNG](macos-26-aarch64-apple-darwin/05-zoomed-favorites.png) |
| 63 Restored panes after the native commands | macOS 26.7.2 ARM64, AppKit window, 1280 × 884 | [PNG](macos-26-aarch64-apple-darwin/06-restored-panes.png) |

These two unmodified captures are from the `6d649f86bf0786e0ae0b228fdfc4cb43a22da027`
[macOS 26 artifact](https://github.com/stokaro/arcforge/actions/runs/46533680193/artifacts/15433237538).
They use the same synthetic demo, light appearance and a 1× desktop.
The 900-point window at 2× UI zoom gives the archive 280 UI points. Favorites
retains a single heading and disclosure arrows, and shortens long names with
an ellipsis. At 1280 points and 1× UI zoom, regular icons and counts return.
The text preview remains verified in both frames.

The hosted trace reports AppKit Reduce Motion enabled and records immediate
pane transitions through the installed controls. A local macOS 27.2.1
Retina run at the same commit, with Reduce Motion off, recorded 65 samples
and restored both panel widths. See the [scene protocol](../../docs/native-captures.md).

## Outline scroll boundaries

| Scene | Platform and capture area | Image |
| --- | --- | --- |
| First row at the upper edge | macOS 26.7.2 ARM64, AppKit window, 1280 × 884 | [PNG](macos-26-aarch64-apple-darwin/07-outline-top.png) |
| Last row at the lower edge | macOS 26.7.2 ARM64, AppKit window, 1280 × 884 | [PNG](macos-26-aarch64-apple-darwin/08-outline-bottom.png) |

These original frames and the 19-phase input trace are from
`e8a106479789cd71ef1916df213169e7a4b39b58` on a 1× macOS 26 desktop.
The driver used Quartz HID events in the owned window with
`workspace-scroll.zip`, a synthetic archive containing 100 numbered entries.
Both frames use the same owned window and bounds. The measured scroll limit
stayed at 1681 points. Outward momentum held the outline at 0 and 1681 points,
respectively.
The first updated frame after reversal moved to 70 and 1611 points. The
following frames held those offsets. The fixture remained byte-identical.
[Native scroll artifact](https://github.com/stokaro/arcforge/actions/runs/46539804562/artifacts/15435443443).

## Compact and restored Windows and Linux workspaces

| Scene | Platform and capture area | Image |
| --- | --- | --- |
| 62 Narrow Favorites and toolbar at 2× UI zoom | Windows x64, build 26100.33828, client area, 900 × 768 | [PNG](x86_64-pc-windows-msvc/02-zoomed-favorites.png) |
| 63 Restored workspace at 1× UI zoom | Windows x64, build 26100.33828, client area, 1024 × 768 | [PNG](x86_64-pc-windows-msvc/03-restored-workspace.png) |
| 62 Narrow Favorites and toolbar at 2× UI zoom | Ubuntu 24.04 x64, X11/Xvfb client area, 900 × 800 | [PNG](x86_64-unknown-linux-gnu/03-zoomed-favorites.png) |
| 63 Restored workspace at 1× UI zoom | Ubuntu 24.04 x64, X11/Xvfb client area, 1280 × 800 | [PNG](x86_64-unknown-linux-gnu/04-restored-workspace.png) |

The original PNGs are from PR #313 head
`fe726bca8093381517888e9edd6b9e42e4459646`, trial merge
`eb3b2b32f5a731138003c54b4fc467a3f701503b`, and source tree
`526b1ec1ef119e3843f7d3eac871849bee97ac2a`. Both use light appearance,
a 1× desktop, Glow, and the synthetic `workspace-demo.zip` fixture.
[Windows x64 artifact](https://github.com/stokaro/arcforge/actions/runs/46576607387/artifacts/15453052513) ·
[Linux x64 artifact](https://github.com/stokaro/arcforge/actions/runs/46576607387/artifacts/15453336595).

2× zoom keeps both pane toggles, search, extraction, Save, and the action
menu inside the toolbar. The caption elides long text. Favorites prefers
one-line names and retains disclosure. The archive keeps 280 UI points,
the selected `Guide.txt` row, and recognizable platform icons. The narrow
inspector shows fewer metadata and preview lines. Restoring the original
size brings back the full-width panes, type names, and the verified text
preview. The rendered search field and short-window action menu also have
click regressions.

The same source tree reproduced the two AppKit Favorites and restoration
frames byte for byte. Its owned AppKit window passed all 19 nonzero Quartz
phases with presentation receipts, stayed at the two limits, and moved in
the first updated frame after reversal. [macOS 26 artifact](https://github.com/stokaro/arcforge/actions/runs/46576607387/artifacts/15453655329).

## Reproduce

On the recorded source commit, `cargo xtask gui-capture --target
aarch64-apple-darwin --directory target/native-gui/workspace-refinements`
builds ArcForge with `native-capture` and creates the synthetic
`workspace-demo.zip` with `scripts/generate_ui_fixture.py --images`.
Scenes 01, 61, and 62 open Guide.txt and wait for its verified preview and
the wide, compact, and zoomed layouts, respectively.

Use the corresponding Windows target or
`bash scripts/run_linux_gui_capture.sh --target x86_64-unknown-linux-gnu
--directory target/native-gui/workspace-refinements` to reproduce the
Windows and Linux client scenes. Scene 63 restores the starting window size,
zoom, and pane widths with the same selected entry.

For the file-type scenes run `cargo xtask type-capture --target <target>
--directory target/native-gui/workspace-types`. The command creates
`type-demo.zip` with `scripts/generate_ui_fixture.py --utc-only --file-types`
and waits for the file list and Archive Info at the root of the fixture.
On Linux, use `bash scripts/run_linux_gui_capture.sh --type-capture --target
x86_64-unknown-linux-gnu --directory target/native-gui/workspace-types` for
the two X11/Xvfb scales. See the [native capture prerequisites](../../docs/native-captures.md).

The original geometry, display and comparison reports are in the artifacts
for [macOS 26](https://github.com/stokaro/arcforge/actions/runs/46529442403/artifacts/15431950631),
[Windows x64](https://github.com/stokaro/arcforge/actions/runs/46529442403/artifacts/15431106803)
and [Linux x64](https://github.com/stokaro/arcforge/actions/runs/46529442403/artifacts/15432370658).
