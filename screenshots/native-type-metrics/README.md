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
renders with Mesa's software OpenGL in CI. The dark appearance is in
[Dark appearance](../system-appearance/README.md).

## Reproduce

Run `cargo xtask gui-capture --directory target/native-gui/type-metrics` in a
[supported desktop session](../../docs/native-captures.md). Scene 01 of the
full sequence produces these images.

## Comparison with the native list

`cargo xtask type-capture` draws the name "Documents" in ArcForge's list and
in the platform's own list on the same display, in light and dark, and
measures the first capital in both: its cap height, the width of its stem's
edge and the strength of its stem
([method](../../docs/native-captures.md#type-comparison-with-the-native-list)).
Each `compare-*.png` shows ArcForge on the left and the native list on the
right, enlarged without smoothing.

| Platform | Reference list | Scale | Light | Dark | Measurements |
| --- | --- | --- | --- | --- | --- |
| macOS 26.7.2 ARM64 | AppKit `NSTableView` | 1 | [PNG](comparison/macos-26-aarch64-apple-darwin/compare-light.png) | [PNG](comparison/macos-26-aarch64-apple-darwin/compare-dark.png) | [JSON](comparison/macos-26-aarch64-apple-darwin/comparison.json) |
| macOS 27.2.1 ARM64 | AppKit `NSTableView`, Retina content view | 2 | [PNG](comparison/macos-27-aarch64-apple-darwin/scale-2/compare-light.png) | [PNG](comparison/macos-27-aarch64-apple-darwin/scale-2/compare-dark.png) | [JSON](comparison/macos-27-aarch64-apple-darwin/scale-2/comparison.json) |
| Windows x64 | Win32 `SysListView32`, Explorer theme | 1 | [PNG](comparison/x86_64-pc-windows-msvc/compare-light.png) | [PNG](comparison/x86_64-pc-windows-msvc/compare-dark.png) | [JSON](comparison/x86_64-pc-windows-msvc/comparison.json) |
| Windows ARM64 | same, captured with `PrintWindow` | 1 | [PNG](comparison/aarch64-pc-windows-msvc/compare-light.png) | [PNG](comparison/aarch64-pc-windows-msvc/compare-dark.png) | [JSON](comparison/aarch64-pc-windows-msvc/comparison.json) |
| Linux x64 | GTK 4.8 `ColumnView` | 1 | [PNG](comparison/x86_64-unknown-linux-gnu/scale-1/compare-light.png) | [PNG](comparison/x86_64-unknown-linux-gnu/scale-1/compare-dark.png) | [JSON](comparison/x86_64-unknown-linux-gnu/scale-1/comparison.json) |
| Linux x64 | GTK 4.8 `ColumnView` | 2 | [PNG](comparison/x86_64-unknown-linux-gnu/scale-2/compare-light.png) | [PNG](comparison/x86_64-unknown-linux-gnu/scale-2/compare-dark.png) | [JSON](comparison/x86_64-unknown-linux-gnu/scale-2/comparison.json) |

![ArcForge and the AppKit list on macOS 26, light](comparison/macos-26-aarch64-apple-darwin/compare-light.png)

First capital, ArcForge against native (cap height in px, stem out of 1):

| Platform, scale | Light cap | Light stem | Dark cap | Dark stem |
| --- | --- | --- | --- | --- |
| macOS 15 and 26, 1 | 8.55 / 8.90 | 0.91 / 0.91 | 8.87 / 9.57 | 0.97 / 1.00 |
| macOS 27.2.1, 2 | 18.31 / 18.80 | 1.00 / 1.00 | 18.53 / 18.97 | 1.00 / 1.00 |
| Windows x64 and ARM64, 1 | 8.22 / 8.37 | 0.89 / 0.90 | 8.90 / 8.54 | 0.98 / 0.93 |
| Linux x64 and ARM64, 1 | 10.04 / 10.19 | 0.72 / 0.72 | 10.03 / 10.19 | 0.72 / 0.72 |
| Linux x64 and ARM64, 2 | 21.0 / 21.0 | 1.00 / 1.00 | 21.0 / 21.0 | 1.00 / 1.00 |

The refreshed macOS 2x comparison measures a one-pixel ArcForge stem edge
against AppKit's zero-pixel threshold edge in both appearances. The complete
word is 136 px against AppKit's 135 px, so the fractional-origin difference
stays bounded instead of accumulating across the label. The earlier 2x frame
with gamma-adjusted coverage had a zero-pixel threshold edge but looked heavier
than BetterZip in the live comparison; it is superseded by the raw-coverage
frame here. Other recorded stem edges are 0 px on macOS and Windows and 1 px on
Linux, matching their native list. All seven native CI variants passed in
[run 46288316596](https://github.com/stokaro/arcforge/actions/runs/46288316596)
at merge checkout `3f5836528003ef98b92a0f795905263d6c1f4b6a`;
`type-capture-run.json` in each folder records the build, binary hash,
fixture, display and runtime.

Known differences: the Windows list draws with ClearType, which adds colored
fringes, while egui anti-aliases in gray; the measure works on luma, so both
are compared alike. The Windows ARM64 runner showed a system surface
(`Windows.UI.Core.CoreWindow`) over the reference list, so the helper took the
list's own pixels with `PrintWindow`.

The macOS 2× rows came from a local Retina desktop without changing the
display mode. Source `2c195e89c8329a0c21f7ac690bab46443ff10fb2`,
`cargo xtask type-capture --target aarch64-apple-darwin --directory <output>`.
ArcForge captured its client area and the AppKit helper rendered the
`NSTableView` content view at its real window backing scale. Both used the
13-point system font and 24-point rows. The command completed for light and
dark with the recorded cap, stem, edge, and complete-word tolerances.

### Windows at a measured 125% scale

The [native probe](https://github.com/stokaro/arcforge/actions/runs/47312796226)
checked Windows Server 2025 x64 (build 26100) and Windows 11 ARM64 (build 26200).
On both runners, the standard Settings selector offered at most 125% on the
1024 × 768, 1600 × 1200, and 1920 × 1080 modes. The probe selected 125% at
1024 × 768. A new per-monitor-aware window and the Win32 reference list
reported 120 DPI, and ArcForge reported 1.25 native pixels per point.
An [earlier hosted ARM64 run](https://github.com/stokaro/arcforge/actions/runs/46531264891/artifacts/15432152149)
listed scales through 175% in one mode. The 192 DPI comparison remains open
in [#186](https://github.com/stokaro/arcforge/issues/186).

Both captures used probe commit `f00568ea7ee7466d0b18c5192f06ac212129ab99`,
with product and comparison code identical to `4e741c1c`. ArcForge
rendered the generated `type-demo.zip` scene with the system Segoe UI
font using Mesa software OpenGL. The x64 helper captured the Win32 list's
client area from the desktop. On ARM64 the helper used `PrintWindow`
for the reference. The paired crops were byte-identical across the two
runners. These captures cover client-area text. Native chrome requires a
composed-window capture.

| Appearance | Cap height, ArcForge / native (px) | Stem edge (px) | Stem strength | Word width (px) | Result |
| --- | ---: | ---: | ---: | ---: | --- |
| [Light](comparison/windows-120-dpi/compare-light.png) | 9.46 / 10.09 | 0 / 1 | 0.62 / 0.66 | 74 / 72 | Failed the one-pixel word-width tolerance |
| [Dark](comparison/windows-120-dpi/compare-dark.png) | 10.62 / 10.36 | 0 / 1 | 0.86 / 0.74 | 74 / 73 | Passed all four measures |

[Both measured traces](comparison/windows-120-dpi/measurements.json) ·
[x64 original artifact](https://github.com/stokaro/arcforge/actions/runs/47312796226/artifacts/15829956189) ·
[ARM64 original artifact](https://github.com/stokaro/arcforge/actions/runs/47312796226/artifacts/15830003200)

To reproduce, use the [pinned hosted workflow](https://github.com/stokaro/arcforge/blob/f00568ea7ee7466d0b18c5192f06ac212129ab99/.github/workflows/windows-type-scale-probe.yml)
or set Windows to 125% on an interactive desktop and run
`cargo xtask type-capture --target <native-windows-target> --directory <new-output>`.
Check the recorded DPI on both lists before comparing the images.

#### Rasterization and layout at 120 DPI

The [x64 rasterization experiment](https://github.com/stokaro/arcforge/actions/runs/47313802875)
tested the shipped settings, no font hinting, whole-pixel placement, and
both changes together. All four measured 74 px in ArcForge and 72 px in
Win32 in light appearance. Turning hinting off also lowered ArcForge's
cap height to 9.05 px against 10.09 px. All four dark comparisons passed.
The product keeps the existing rasterization settings.

The [native list experiment](https://github.com/stokaro/arcforge/actions/runs/47316372614)
used [`LVM_GETSTRINGWIDTHW`](https://learn.microsoft.com/en-us/windows/win32/controls/lvm-getstringwidth)
to measure the layout width of `Documents`. Win32 returned 75 px in
both appearances with either smoothing mode. ArcForge's layout rectangle
was 75.43 px wide in both appearances. The native rendered width changed
with smoothing even though the reference layout width stayed at 75 px.

| Native smoothing | Light measured ink (px) | Dark measured ink (px) |
| --- | ---: | ---: |
| ClearType | [72](comparison/windows-120-dpi/win32-smoothing/cleartype-light.png) | [73](comparison/windows-120-dpi/win32-smoothing/cleartype-dark.png) |
| Grayscale | [73](comparison/windows-120-dpi/win32-smoothing/grayscale-light.png) | [74](comparison/windows-120-dpi/win32-smoothing/grayscale-dark.png) |

[Layout and pixel measurements](comparison/windows-120-dpi/win32-smoothing/measurements.json)

The pixel widths use the original half-peak luminance threshold. The
ClearType light capture still exceeds the current word-width tolerance.
