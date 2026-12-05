# Compact macOS Inspector Preview action

The AppKit Open Preview Window button stays available when the Inspector's
filename heading is too narrow to fit the title and the button side by side.
AppKit accessibility exposes the button in both arrangements.

The [light](https://github.com/stokaro/arcforge/actions/runs/47404626288/artifacts/15880315192)
and [dark](https://github.com/stokaro/arcforge/actions/runs/47404626288/artifacts/15879012850)
artifacts record the real application on an ARM64 macOS 26.7.2 (25G332)
GitHub-hosted desktop. The workspace window was 900 × 660 points at 1×
display scale. The full display was 1600 × 1200 pixels at 60 Hz. Build the
[product source](https://github.com/stokaro/arcforge/commit/296995d2cf9d931c6128e69abb38d58765c6ce4e)
using `cargo build --locked --release --target aarch64-apple-darwin -p arcforge`.
The [replay source and original fixture command](https://github.com/stokaro/arcforge/commit/a42abfea7c30855e5bb91876e944c99acf3b01a3)
create a ZIP containing one original plain-text file named `Guide.txt`.

| State | Light | Dark | Readiness |
| --- | --- | --- | --- |
| Selected file | [Original](light/00-selected-at-normal-zoom.png) | [Original](dark/00-selected-at-normal-zoom.png) | Select the file. The AppKit Preview button is present in the accessibility tree. |
| Compact Inspector | [Original](light/01-compact-inspector.png) | [Original](dark/01-compact-inspector.png) | Press Command-Plus fourteen times. The label truncates and the button remains visible below it. |
| Detached Preview | [Original](light/02-detached-preview.png) | [Original](dark/02-detached-preview.png) | Click the AppKit button through its accessibility bounds and wait for the separate Preview window title. |
| Returned to Inspector | [Original](light/03-returned-to-inspector.png) | [Original](dark/03-returned-to-inspector.png) | Press Escape and wait for the archive window to regain focus. |

Each appearance includes its `replay.json` and `display.json`. Both runs
identified the native `AXButton` by `ArcForge.InspectorPreview`, checked its
compact hit area, opened the detached Preview, and confirmed focus return and
the original fixture bytes. The earlier [baseline replay](https://github.com/stokaro/arcforge/actions/runs/47396190933)
failed because the drawn sibling exposed no native button through accessibility.

The workspace images include the native titlebar and toolbar. The detached
Preview frames include the desktop and Dock because the zoomed Preview fills
most of the host display. At approximately 2.4× app zoom the toolbar stays
visible and the selected name and button remain readable. Narrow outline
columns and secondary Inspector values still truncate at this scale. This
change exercises a macOS-only control. The portable Windows and Linux paths
have separate [native workflow evidence](../native-archive-workflow/README.md).
