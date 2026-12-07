# Japanese input during inline rename on Linux X11

| Scene | Native X11 desktop |
| --- | --- |
| Mozc candidates are visible while editing the stem of `notes.txt` | [Pending candidate](01-pending-candidate.png) |
| A click on `other.txt` closes the candidate, preserves `notes.txt`, and selects the clicked row | [Canceled rename](02-click-away.png) |

These are complete 1280 × 900 light-mode desktop captures at scale 1, with
Openbox window decorations and the IBus Mozc candidate window on X11. The
[hosted Ubuntu 24.04 x64 replay](https://github.com/stokaro/arcforge/actions/runs/47760116175)
built the application with the unmodified locked Winit 0.30.13 crate.
It used source commit [`c2449ac9`](https://github.com/stokaro/arcforge/commit/c2449ac918519b2c80020fcd660b1a4d74720730)
and the [synthetic ZIP and XTEST driver](https://github.com/stokaro/arcforge/blob/c2449ac918519b2c80020fcd660b1a4d74720730/scripts/probe_linux_x11_rename_ime.py).

Press F2 on `notes.txt`, use Mozc to enter `かな`, and click `other.txt`.
The driver checks that the actual candidate window closes before sending any
further input. Reopen Rename and enter `かな` again. The first Return accepts
the candidate, and the second stages `かな.txt`. The source ZIP remains
byte-identical. The [original artifact](https://github.com/stokaro/arcforge/actions/runs/47760116175/artifacts/16033788536)
includes the later stages and the machine-readable result.
