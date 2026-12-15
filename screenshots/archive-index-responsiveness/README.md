# Native workspace with 100,000 archive entries

The [native GNOME and Plasma run](https://github.com/stokaro/arcforge/actions/runs/49422460006)
used the exact packaged Linux x64 build from main at
`194b69f10fe0f8dc6b2cb1d9c12881199aa0eb49`. The original 1600 × 1000 desktop
captures include window controls at 1× in Light appearance. The selected-row
frame captures the result immediately after selection. Preview loading can
still be visible at that point.

| Native desktop | Open 100,000 entries | Filter to one file | Select the exact file | Raw report |
| --- | --- | --- | --- | --- |
| GNOME Shell 46.0, Ubuntu 24.04.5 | [Workspace](gnome/01-large-archive.png) | [Exact result](gnome/02-search-result.png) | [Selected result](gnome/03-selected-result.png) | [Measurements](gnome/replay.json) · [CI artifact](https://github.com/stokaro/arcforge/actions/runs/49422460006/artifacts/16825273453) |
| Plasma 6.6.7, Ubuntu 26.04.1 | [Workspace](plasma/01-large-archive.png) | [Exact result](plasma/02-search-result.png) | [Selected result](plasma/03-selected-result.png) | [Measurements](plasma/replay.json) · [CI artifact](https://github.com/stokaro/arcforge/actions/runs/49422460006/artifacts/16824183061) |

[Measurement scope and reproduction](../../docs/verification/archive-indexing.md#linux-wayland-workspace-benchmark)
