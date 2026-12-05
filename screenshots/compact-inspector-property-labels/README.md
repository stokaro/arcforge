# Compact Inspector property labels

These are original composed captures with system window chrome. The
[candidate packages](https://github.com/stokaro/arcforge/actions/runs/47505094940)
were built from CI merge commit `9dd088a83740c80d5940cfeba7685245a8110a30`,
whose tree matches product commit `8b1172c38ad213d565a65ad4533b6defdcdf9199`.

Generate `property-demo.zip` with the
[fixture script](https://github.com/stokaro/arcforge/blob/e9d440797e5613b587732707dc0cc190ece007fc/scripts/generate_inspector_probe_fixture.py).
Open the ZIP with both panes visible and the File tab showing Archive info.
Leave the selection empty. Increase app zoom until the Inspector stacks
labels over values. Restore app zoom after capture. The replays checked that
the ZIP stayed byte-identical.

| Platform | Original light frame | Original dark frame | Measured result |
| --- | --- | --- | --- |
| macOS 26.7.2 ARM64, 900 × 660 pt, 1× | [Frame](macos/01-light.png) | [Frame](macos/01-dark.png) | `Compressed` on a single line, with the value visible below. Guide.txt text width increased to 2.17× in light and 2.28× in dark, and returned to 1×. |
| Windows 11 ARM64 at 125%, 984 × 736 px outer window | [Frame](windows/01-light.png) | [Frame](windows/01-dark.png) | At the higher app zoom, the caption, toolbar overflow, file icons, and Archive info heading remain visible. The property card begins at the lower fold. |
| GNOME Shell 46 Wayland, Ubuntu 24.04 ARM64, 900 × 660 pt client at 1× | [Frame](gnome/01-light.png) | [Frame](gnome/01-dark.png) | At 2.4× app zoom, the title and file icons remain visible, and the card begins at the lower fold. The frame includes the outer desktop. |
| Plasma 6.3.6 Wayland, Debian 13 ARM64, 900 × 660 pt client at 200% | [Frame](plasma/01-light.png) | [Frame](plasma/01-dark.png) | At 2.4× app zoom, the title, file icons, and native caption are visible. The card begins at the lower fold. The original 3200 × 2200 capture includes the full nested desktop. |
| Plasma property card after scrolling | [Frame](plasma/02-properties-light.png) | [Frame](plasma/02-properties-dark.png) | At 2.19× the normal table header height, the entire `Compressed` caption is visible in both appearances. |

The [initial cross-platform run](https://github.com/stokaro/arcforge/actions/runs/47505257062)
verified the dark macOS frame and both Windows and GNOME appearances.
The first light macOS frame reached a higher measured zoom, where the full
caption was wider than the card and wrapped after “Compresse.” The
[calibrated light replay](https://github.com/stokaro/arcforge/actions/runs/47506961831)
checked the intended width range and recognized the full label. When a word
is wider than the card at a larger zoom, it can still wrap.

On Plasma, use the [200% desktop setup](../plasma-hidpi-workspace/README.md)
and the three-file fixture above. At 2.4× app zoom, decrease zoom twice,
then move the pointer into the Inspector and scroll down until the
Compressed caption appears. The two captures preserve that scrolled
position.
