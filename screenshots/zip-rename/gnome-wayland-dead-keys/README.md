# Dead-key composition on GNOME Wayland

| Scene | Original frame |
| --- | --- |
| The archive search field contains composed `café` | [Search](12-composed-search.png) |
| The inline editor contains `café.txt` before Return | [Rename draft](13-composed-rename-draft.png) |
| The selected row and Inspector show the staged name `café.txt` | [Staged rename](14-composed-rename-staged.png) |

These are unmodified 1600 × 1000 frames of the light, scale-1 GNOME
Wayland session, including its 1440 × 900 desktop, native window chrome,
and unused parent display area. The replay ran the clean
[x64 package at 42890c6e](https://github.com/stokaro/arcforge/actions/runs/48057816292)
on hosted Ubuntu 24.04.5 LTS, GNOME Shell 46.0, and Mutter 46.2.
See the [build record](BUILD-INFO.json), [replay excerpt](replay-excerpt.json),
and [PNG checksums](SHA256SUMS).

The nested test starts Xvfb with `-noreset` and verifies the retained
[US International keymap](outer-keymap.txt) before launching Mutter.
Use the same [fixture and sequence as Plasma](../plasma-wayland-dead-keys/README.md).
The acute dead key left `caf` in the focused field until E produced
`café`. Return staged the selected `café.txt` row, Undo restored
`Guide.txt`, and the input ZIP stayed byte-identical.
[Workflow and fixture driver](https://github.com/stokaro/arcforge/blob/77cc82238c0fba3d5dcde623b7e7e61eed5e5498/.github/workflows/wayland-dead-keys-41.yml) ·
[Passing GNOME job](https://github.com/stokaro/arcforge/actions/runs/48106095894/job/147618135451) ·
[Original GNOME artifact](https://github.com/stokaro/arcforge/actions/runs/48106095894/artifacts/16186279587)

The same run passed on [Plasma](https://github.com/stokaro/arcforge/actions/runs/48106095894/job/147618135901).
The earlier GNOME failures came from a reset test keymap. The package source
was identical in all three runs. Password and preset fields and
candidate-window interaction remain outside this replay.
