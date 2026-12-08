# Dead-key composition on Plasma Wayland

| Scene | Original frame |
| --- | --- |
| The archive search field contains composed `café` | [Search](12-composed-search.png) |
| The inline editor contains `café.txt` before Return | [Rename draft](13-composed-rename-draft.png) |
| The selected row and Inspector show the staged name `café.txt` | [Staged rename](14-composed-rename-staged.png) |

The driver used the US International layout and sent an acute dead key followed
by E. AT-SPI still reported `caf` after the dead key in both fields and reported
the composed text after E. Return staged the rename. AT-SPI reported
`café.txt, Renamed from Guide.txt` on the selected row. Undo restored
`Guide.txt`, and the input ZIP stayed byte-identical.

The replay used the clean [x64 Linux package at 42890c6e](https://github.com/stokaro/arcforge/actions/runs/48057816292)
on hosted Ubuntu 26.04.1 LTS with Plasma and KWin 6.6.7. The light desktop
ran at scale 1. The original 1600 × 1000 frames include the 1440 × 900 nested
Wayland desktop, its window chrome, and the unused parent display area.
ArcForge's client was 1040 × 700. See the [package identification](BUILD-INFO.json),
[replay excerpt](replay-excerpt.json), and [PNG checksums](SHA256SUMS).

To reproduce, open the probe's synthetic `Desktop smoke.zip` with `Guide.txt`
and `Notes.txt`. Use Ctrl+F, type `caf`, press the acute dead key, then E.
Clear the search, select `Guide.txt`, press F2, and repeat the sequence over
the selected stem. Press Return to stage the rename and Ctrl+Z to undo.
The [workflow](https://github.com/stokaro/arcforge/blob/ebc305bc16884849a0a7a110d08ad061d4b8886a/.github/workflows/wayland-dead-keys-41.yml)
and [input driver](https://github.com/stokaro/arcforge/blob/ebc305bc16884849a0a7a110d08ad061d4b8886a/scripts/check_wayland_open_preview_save.py)
contain the fixture and assertions. The [passing Plasma job](https://github.com/stokaro/arcforge/actions/runs/48103205643/job/147607805123)
and [original artifact](https://github.com/stokaro/arcforge/actions/runs/48103205643/artifacts/16186534790)
contain the complete report.

This covers the archive search and inline rename on Plasma. The GNOME job
on the same run recorded a literal apostrophe at the dead-key step.
The [later GNOME replay](../gnome-wayland-dead-keys/README.md) passed after the
nested runner retained its international keyboard layout. Password and preset
fields and candidate-window interaction remain outside these replays.
