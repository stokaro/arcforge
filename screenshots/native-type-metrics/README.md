# Native type sizes

The workspace with a text preview (scene 01) after #167: each platform's own
body, small, header and monospace sizes, its list row height and icon size, and
glyphs snapped to whole pixels. The values and their sources are in
[`docs/reference/typography.md`](../../docs/reference/typography.md).

| Scene | macOS 26 ARM64 | Windows x64 | Linux x64 |
| --- | --- | --- | --- |
| Outline with Guide.txt previewed | [PNG](macos-26-aarch64-apple-darwin/01-text-preview.png) | [PNG](x86_64-pc-windows-msvc/01-text-preview.png) | [PNG](x86_64-unknown-linux-gnu/01-text-preview.png) |

![The workspace on macOS 26](macos-26-aarch64-apple-darwin/01-text-preview.png)

## Capture details

Same run and checkout as [the staged-change captures](../zip-staged-changes/README.md):
[native CI run 46258370511](https://github.com/stokaro/arcforge/actions/runs/46258370511),
merge checkout `b7190b04186b547bfc8cf7a2b9afdc688a274369`, light mode, scale 1.
Each provenance file records `type_metrics`, the loaded fonts and
`text_subpixel_binning: false`.

| Platform | Rendered area | Body / row | Monospace | Provenance |
| --- | --- | --- | --- | --- |
| macOS 26.7.2 ARM64 | 1280 × 884 including AppKit titlebar and toolbar | SF Pro 13 pt / 24 pt | SF Mono 12 pt | [JSON](macos-26-aarch64-apple-darwin/capture-provenance.json) |
| Windows x64 | 1024 × 768 client area | Segoe UI 12 px / Explorer compact rows | Consolas 13 px | [JSON](x86_64-pc-windows-msvc/capture-provenance.json) |
| Linux x64 | 1280 × 800 X11 client area | 14.67 px (11 pt) / 28 px | Noto Sans Mono 10 pt | [JSON](x86_64-unknown-linux-gnu/capture-provenance.json) |

Known differences: the Linux runner has no complete Noto Sans or Cantarell
pair, so the body uses ArcForge's bundled Open Sans at GNOME's size. Windows
renders with Mesa's software OpenGL in CI. Dark appearance is not captured
(#173).

## Reproduce

Run `cargo xtask gui-capture --directory target/native-gui/type-metrics` in a
[supported desktop session](../../docs/native-captures.md). Scene 01 of the
full sequence produces these images.
