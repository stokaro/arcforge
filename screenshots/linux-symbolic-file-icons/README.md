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

GTK returned symbolic artwork for the Breeze control in that Wayland
session as well. A separate control sets the GTK icon theme on the isolated
X11 display. The contrast captures above were taken with the Wayland GTK
backend.

## Reproduce

Generate the fixture with
`python3 scripts/generate_ui_fixture.py fixture.zip --images`. Open it in a
Plasma Wayland session whose GTK theme provides symbolic folder artwork.
Inspect the Data row in Light and Dark before and after selecting it. The
[capture branch](https://github.com/stokaro/arcforge/tree/aea361b21fd267d8d8057250e3447de741c7b023)
contains the isolated compositor and AT-SPI replay.
