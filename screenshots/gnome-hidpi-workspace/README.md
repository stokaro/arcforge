# GNOME Wayland workspace at 200%

The [native replay](https://github.com/stokaro/arcforge/actions/runs/47416657743)
used the Linux ARM64 development package from
[run 47402743828](https://github.com/stokaro/arcforge/actions/runs/47402743828).
The package checksum and [build metadata](build-info.json) identify clean
source [c5887be8](https://github.com/stokaro/arcforge/commit/c5887be8997b8d6e28f7d653d8d5187a2055a198).

Ubuntu 24.04.5 LTS hosted GNOME Shell 46.0 and Mutter 46.2 on ARM64.
Mutter ran as a nested Wayland compositor with a
[2880 × 1800 monitor at scale 2](display-config.txt), and ArcForge ran as a
Wayland client. The original, uncropped 3000 × 1940 PNGs show the composed
GNOME desktop and ArcForge chrome inside the outer Xvfb display. The client
reported fractional preferred scale 240 and attached 2× buffers in every
scene. See the [package versions](versions.txt) and the [light](light/replay.json)
and [dark](dark/replay.json) client reports.

| Scene | Light | Dark | Readiness |
| --- | --- | --- | --- |
| Normal startup | [Frame](light/normal/empty/01-empty-workspace.png) | [Frame](dark/normal/empty/01-empty-workspace.png) | The menu, command strip, Files, Open and New Archive, and empty Inspector message are visible. |
| Normal image inspection | [Frame](light/normal/archive/02-image-inspector.png) | [Frame](dark/normal/archive/02-image-inspector.png) | The selected image, Ratio column, preview, properties, and collapsed metadata are visible. |
| Compact startup | [Frame](light/compact/empty/01-empty-workspace.png) | [Frame](dark/compact/empty/01-empty-workspace.png) | The menu, commands, and both side panes remain visible. |
| Compact image inspection | [Frame](light/compact/archive/02-image-inspector.png) | [Frame](dark/compact/archive/02-image-inspector.png) | The image, properties, and collapsed metadata fit. Trailing table columns extend beyond the viewport. |
| Compact trailing column | [Frame](light/compact/archive/03-trailing-column.png) | [Frame](dark/compact/archive/03-trailing-column.png) | Dragging the table scrollbar brings Ratio into view. The preview and selected row remain visible. |

Generate the fixture with `python3 scripts/generate_ui_fixture.py workspace-demo.zip --images`.
With GNOME at 200%, start ArcForge on an empty workspace and repeat with the
fixture. The replay requested 1280 × 800 and 900 × 660 logical client sizes.
Mutter's size events included 1280 × 835 and 900 × 695 logical units with the
window chrome. Expand Photos and select Color-study.png, then drag the
horizontal table scrollbar to the right in the compact window. Check the
filename, image, property card, and closed metadata. Repeat using GNOME's
light and dark appearance. The fixture remained byte-for-byte unchanged.

The [pinned workflow](https://github.com/stokaro/arcforge/blob/cd8c200d/.github/workflows/gnome-workspace-475-probe.yml)
sets the monitor scale through Mutter and checks the Wayland client trace.
In the compact scenes an XTEST drag delivered through the nested compositor
revealed Ratio. Horizontal wheel delivery, menu command reachability, and
physical DisplayPort or laptop panel behavior are outside this replay.
This evidence covers the GNOME Wayland 200% scenes in
[#475](https://github.com/stokaro/arcforge/issues/475) and
[#476](https://github.com/stokaro/arcforge/issues/476).
