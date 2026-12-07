# Symbolic file icons in Plasma

ArcForge uses the row foreground for GTK symbolic artwork. In the dark
workspace, the unselected folder uses the light text color. In the light
workspace, the unselected folder uses the dark text color. The selected folder
uses the white selection foreground in both appearances.

![Light symbolic file and folder icons in a dark ArcForge workspace](dark-unselected.png)

| Appearance | Before selecting Data | After selecting Data | Sampled Data icon and row colors |
| --- | --- | --- | --- |
| Dark | [PNG](dark-unselected.png) | [PNG](dark-selected.png) | `#DFDFE1` on `#1E1E1E` and `#FFFFFF` on `#1870E8` |
| Light | [PNG](light-unselected.png) | [PNG](light-selected.png) | `#1F2226` on `#FFFFFF` and `#FFFFFF` on `#1870E8` |

## Capture provenance

The [Plasma replay](https://github.com/stokaro/arcforge/actions/runs/47729373018)
used the unpacked Linux x64 package built from
`bf8a94e54e149916c0f5c6e7d6c9386139d60270`. The four original 1440 × 900
frames show Ubuntu 26.04.1 LTS with Plasma 6.6.7 Wayland, a 1× nested KWin
output, and the complete ArcForge window. ArcForge was set to Light or Dark
and the GTK session requested hicolor. The helper identified the folder
artwork as symbolic in both cases. The replay selected the Data row through
AT-SPI and checked that the fixture bytes stayed the same.

The [regular artwork control](https://github.com/stokaro/arcforge/actions/runs/47730575938)
uses the same package and Plasma Wayland workspace. It sets the Breeze icon
theme for the GTK helper on the isolated X11 display so the Wayland settings
portal does not override the test theme. The helper identified the icon as
regular artwork. The sampled folder pixels stay `#232629` when the Data row
changes from [unselected](breeze-unselected.png) to [selected](breeze-selected.png).
The four contrast captures above use the Wayland GTK backend.

## Reproduce

Generate the fixture with
`python3 scripts/generate_ui_fixture.py fixture.zip --images`. Open it in a
Plasma Wayland session whose GTK theme provides symbolic folder artwork.
Inspect the Data row in Light and Dark before and after selecting it. The
[contrast replay source](https://github.com/stokaro/arcforge/tree/aea361b21fd267d8d8057250e3447de741c7b023)
and [regular control source](https://github.com/stokaro/arcforge/tree/dcd4ee356e48eded72b3009296680723a7800d33)
contain the isolated compositor and AT-SPI replay.
