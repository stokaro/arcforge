# Exact split ZIP sizes in the compact Inspector

The replay opened `Field.z01` from the complete set in
[`split-zip-sets.hex`](../../../tests/fixtures/split-zip-sets.hex) through the
desktop's file picker. It selected Info with the Inspector set to 300
logical points wide. The original workspace frame includes the window
caption and controls. The app ran in light appearance at 1× app zoom and
1× display scale in a nested Wayland session. The client was configured
at 1040 × 700. Both workspaces used a 1440 × 900 nested display within
a 1600 × 1000-pixel capture.

The replay checked the release archive checksum, the package source and
target, and the executable bytes before and after the replay. It also
checked that the complete and incomplete fixture sets kept their original
bytes. The package was built from `81c1fb039b30a335d2b93e9a5d581f4ad379a98f` for
`x86_64-unknown-linux-gnu`. [Package run](https://github.com/stokaro/arcforge/actions/runs/48102630267)

| Desktop | Original frame | Observed exact sizes in bytes |
| --- | --- | --- |
| GNOME Shell 46.0 on Ubuntu 24.04.5 | [Workspace](gnome-wayland.png) · [Capture and replay log](https://github.com/stokaro/arcforge/actions/runs/48115428091/artifacts/16193460434) | 65,536 · 65,512 · 1,046 · 132,094 total |
| KDE Plasma 6.6.7 on Ubuntu 26.04.1 | [Workspace](plasma-wayland.png) · [Capture and replay log](https://github.com/stokaro/arcforge/actions/runs/48115428091/artifacts/16192949946) | 65,536 · 65,512 · 1,046 · 132,094 total |

The two longest values continue on a second line. All three filenames,
their byte counts, and the total are visible together. The
[previous GNOME replay](https://github.com/stokaro/arcforge/blob/21f07ccd3055e8aa7760a85e784909efd897761b/screenshots/workspace-native-states/gnome-wayland/10-split-zip-read-only.png)
at the same width shows ellipses in place of the first and combined exact
byte counts.
