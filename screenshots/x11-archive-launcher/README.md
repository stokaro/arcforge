# Drop an archive file onto an X11 launcher

Drag `Notes.txt` from the generated `Drag.zip` to Mousepad's launcher
in Xfce Panel. The first attempt holds the mouse button over the launcher
until it accepts Copy, then presses Escape before release. ArcForge leaves
no recovery copy and Mousepad stays closed. The second attempt releases
over the same launcher. Mousepad opens the exact file from one new
recorded recovery copy. The ZIP keeps its original bytes.

| Action | Original desktop frame |
| --- | --- |
| Open the archive beside the launcher | [Workspace](01-source-and-launcher.png) |
| Hold the file over the launcher before Escape | [Accepted drag](02-over-launcher-before-escape.png) |
| Drop the file onto the launcher | [Mousepad with Notes.txt](03-mousepad-opened-the-recorded-copy.png) |

[Hosted run 49406077573](https://github.com/stokaro/arcforge/actions/runs/49406077573)
used the Linux x64 package built at `194b69f10` from
[PR #846](https://github.com/stokaro/arcforge/pull/846). It ran Ubuntu 24.04
with Openbox 3.6.1, Xfce Panel 4.18.4, and Mousepad 0.6.1. The light desktop
captures include the native window chrome at 1600 × 1000 pixels and 1×.
The replay hides the Files pane and shows only the filename in Mousepad's
title to keep runner paths out of the pictures.
[Replay result](report.json) ·
[Replay driver](../../scripts/check_x11_archive_launcher.py) ·
[Drop-out acceptance](https://github.com/stokaro/arcforge/issues/540)
