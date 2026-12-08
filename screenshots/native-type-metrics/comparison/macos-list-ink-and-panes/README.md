# macOS list ink and pane scrollbars

The macOS 27.2.1 (26B131) comparison ran on a physical 2× Retina display at
`1b3f5ad6bebb774ace99e4285fef7009b28fac05`. The left image is the ArcForge client
capture and the right image is AppKit's `NSTableView` content. Both use the
synthetic `Documents` label at 13 pt in the system font. The comparison utility
magnifies both crops without smoothing the glyphs. Both appearances passed.

| Appearance | Comparison | ArcForge / AppKit stem sample | Word width |
| --- | --- | --- | --- |
| Light | [Image](compare-light.png) | 0 / 6 | 136 / 135 px |
| Dark | [Image](compare-dark.png) | 255 / 250 | 136 / 135 px |

Ink samples are 8-bit sRGB extremes from the first capital. Before the switch
to the system list text color, the ArcForge samples were 37 in Light and 222 in
Dark. The raster edge still spans one extra display pixel in ArcForge.

Reproduce with `cargo xtask type-capture --target aarch64-apple-darwin` on a
Retina desktop. The command records the actual scale and generates the fixture,
original client and reference frames, side-by-side crops, and measurements.

The [composed Files and preview window](files-and-preview.png) was captured on
hosted macOS 26.7.2 (25G332) in Light at 1×. The original frame is 1280 × 800
pixels. It shows the thin trackless scrollers
against both panes. The workflow checked merge commit `b7c0e2df`, whose tree
matches the branch at `1b3f5ad6`. This scene shows the list at rest.
[The separate Retina scroll replay](../../../sidebar-resize/README.md#files-scroll-beneath-the-titlebar)
shows rows under the live AppKit titlebar in Light and Dark. The Files edge
tests exercise the paint and input bounds.
[Hosted native verification](https://github.com/stokaro/arcforge/actions/runs/47871267141/job/146811400335)
