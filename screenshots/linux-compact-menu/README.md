# Scroll the compact Linux View popup

GNOME Shell 46.0 and Mutter 46.2 on Ubuntu 24.04.5 ARM64 ran the debug
application from clean source `91e5cacf`. The nested Wayland display was
1440 × 900 at 1×. The 1600 × 1000 PNGs preserve the original composed output
from the outer display, including GNOME window controls. ArcForge used a
900 × 660 requested client size and 2.4× app zoom. [Original frames and raw replay](https://github.com/stokaro/arcforge/actions/runs/47356101191/artifacts/15851797543)

| Scene | Light | Dark |
| --- | --- | --- |
| View popup with scrollbar | [Frame](light/01-view.png) | [Frame](dark/01-view.png) |
| Last command visible after clicking the scroll track | [Frame](light/02-pointer-scrolled-bottom.png) | [Frame](dark/02-pointer-scrolled-bottom.png) |
| Last command highlighted by arrow navigation | [Frame](light/03-keyboard-revealed-last.png) | [Frame](dark/03-keyboard-revealed-last.png) |
| Settings receives focus after Enter | [Frame](light/04-toolbar-settings-opened.png) | [Frame](dark/04-toolbar-settings-opened.png) |

The original View popup clipped the lower commands at this size. The
candidate keeps the popup inside the window and shows a scrollbar. Clicking
the bottom of the track exposes Customize toolbar. With the pointer over
that item, Down wraps to Outline and Up scrolls back to the last item. Enter
opens a focused Settings window. In both appearances its tab and label area
appears twice at this zoom. The compact workspace also shows overlap in
the Files controls and status footer. Those layout defects remain open.
[Pre-fix captures](https://github.com/stokaro/arcforge/actions/runs/47352973460/artifacts/15851565014) · [Replay summary and PNG hashes](replay.json)

## Reproduce

Use the [GNOME probe at `99137b49`](https://github.com/stokaro/arcforge/tree/99137b49eb099e58611fffd1a5b9114fa489980b).
Compile the pinned source with `cargo build --locked -p arcforge`. Create
the original fixture with `python3 scripts/generate_ui_fixture.py workspace-demo.zip --images`
and verify SHA-256 `eef9fd6de48a3e465ab99dae9cdb5df13353e25056fe9365584d9e722d0da70e`.
Start the app with a fresh profile and the fixture. Use the arrow keys to
expand Photos and select `Color-study.png`. Press Ctrl+= fourteen times.
Open and dismiss More commands and Extract, then click View. Click near the
bottom of the View scrollbar. Hover Customize toolbar and press Down, Up,
and Enter. The test observes AT-SPI names and bounds and the Wayland keyboard
focus of Settings. It confirms the original ZIP bytes remain unchanged.
