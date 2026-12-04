# Archive images in macOS Quick Look

The [native replay](https://github.com/stokaro/arcforge/actions/runs/47413292599)
ran [ArcForge source `a46a64ee`](https://github.com/stokaro/arcforge/commit/a46a64eedaf920fad981250f084133f67c0b4441)
on hosted ARM64 macOS 26.7.2 (25G332). The light workspace was
1100 × 730 points at 1× on a 1600 × 1200 display. Captures spanning two
windows include the macOS menu bar, Dock, and window shadows. The app ran
from a debug executable built with the developer-only `native-capture`
feature, so the Dock shows the generic executable icon.

Build with `cargo build --locked --features native-capture --target
aarch64-apple-darwin -p arcforge` and generate the original fixture with
`python3 scripts/generate_ui_fixture.py Quick-Look.zip --file-types`.

| State | Original frame | Readiness |
| --- | --- | --- |
| Selected image | [Archive](reduce-motion/00-selected.png) | Click `Image.png` in Outline and confirm the selection. |
| Quick Look | [System panel](reduce-motion/01-quick-look-escape.png) | Press Space. Wait for the focused Quick Look panel to display the image and its title. |
| Returned to archive | [Archive](reduce-motion/02-returned-escape.png) | Press Escape and wait for the same archive window and selection. |
| Text and Hex | [ArcForge Preview](reduce-motion/03-text-preview.png) | Select `README.txt` and press Space. Wait for the detached Preview with its Text and Hex tabs. |

[The replay report](reduce-motion/replay.json) records the runtime Reduce Motion preference,
the two close paths (Escape and Space), and restored workspace focus. The
fixture remained byte-for-byte unchanged. No transition image was supplied
under Reduce Motion. The [first replay](https://github.com/stokaro/arcforge/actions/runs/47410459740)
captured the ArcForge fallback for the same PNG before the native panel
was allowed to claim its responder during presentation.

The [animation replay](https://github.com/stokaro/arcforge/actions/runs/47414295659)
used the same executable source with Reduce Motion disabled. The native
panel requested the same 16 × 16 point file icon rectangle on opening and
closing, with ten source-frame requests and four transition-image requests
across the two cycles. The rectangle at (498, 764) in AppKit screen coordinates
aligns with the file icon in the selected row. The screenshots record the
states before and after the system transition. See the [callback log](motion/app.log),
[replay report](motion/replay.json), and [restored preference](motion/preferences.txt).

[Selected row](motion/00-selected.png) · [Quick Look](motion/01-quick-look-space.png) ·
[Returned to archive](motion/02-returned-space.png)

The system panel centers its image without clipping it and supplies Quick
Look's close, Share, and Open with Preview controls. The workspace remains
visible behind it and the same row is highlighted after dismissal. Windows
and Linux use their existing detached Preview paths. See their
[native workflow captures](../native-archive-workflow/README.md).
