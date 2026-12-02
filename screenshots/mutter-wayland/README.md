# Archive workspace under Mutter Wayland

Ubuntu 24.04 x64 ran Mutter 46.2 as a nested Wayland compositor with
`--no-x11` and a 1440 × 900 logical output at 1×. The outer Xvfb desktop
was 1600 × 1000 at 96 DPI. The screenshots are unchanged outer desktop
captures of Mutter's composed output. ArcForge ran with `DISPLAY` unset and
used its Wayland socket. The [client protocol excerpt](wayland-events.txt)
records its `xdg_toplevel`, the restored window size, and pointer input.

The [verified development bundle](https://github.com/stokaro/arcforge/actions/runs/46910891606/artifacts/15623895727)
records clean source `b6960bf4b2ef0c320281f7fc703bc81b4e1b67ac`. Create the
100-entry synthetic fixture with
`python3 scripts/generate_ui_fixture.py outline-demo.zip --long-outline`.
The fixture matched its generated checksum after the run. Start ArcForge
with fresh portable settings in the light appearance.

## Menus and pane controls

| Original frame | Input and resulting state |
| --- | --- |
| [View menu](01-view-menu.png) | Click View in the menu bar at `(100, 40)`. The five archive views, Files pane, and Info and preview are visible. |
| [Files closed](02-files-closed.png) | Choose Files pane at `(141, 327)`. The table extends to the left edge and the selected file and preview stay visible. |
| [Inspector closed](03-inspector-closed.png) | Restore Files with its toolbar button at `(53, 74)`, then click Inspector at `(1371, 75)`. The table extends to the right edge. |
| [Workspace restored](04-layout-restored.png) | Click Inspector again. Both panes reappear and `entry-000.txt` still has its verified preview. |

## Rectangle selection and release outside the window

Unmaximize via the caption at `(1400, 16)`. The Wayland window reports
1287 × 831 at outer coordinates `(75, 22)`. Use the empty part of the Name
cell to start the rectangle. Positions below are outer desktop pixels.

| Direction | Gesture | While held | After release |
| --- | --- | --- | --- |
| Down | Press `(471, 205)`, move to `(660, 680)`, then hold at `(660, 879)` outside the window. | 18 selected in the window and [36 after autoscroll](05-held-below.png). | [53 selected](06-released-below.png). The first visible row is `entry-030.txt`. |
| Up | Press `(471, 770)`, move to `(660, 270)`, then hold at `(660, 9)` above the window. | 18 selected in the window and [32 after autoscroll](07-held-above.png). | [49 selected](08-released-above.png). The first visible row is `entry-002.txt`. |

Both release frames matched later screenshots pixel for pixel. Visible file
names and metadata remained legible. The Inspector showed Archive Info once
the multi-selection settled.

## Reproduction and limits

Use `mutter --nested --wayland --no-x11 --sm-disable --wayland-display=arcforge-wayland`
inside an isolated D-Bus session on Xvfb. Set `XDG_RUNTIME_DIR` to the
session's private runtime directory and `MUTTER_DEBUG_DUMMY_MODE_SPECS=1440x900`.
Start ArcForge with `env -u DISPLAY WAYLAND_DISPLAY=arcforge-wayland WAYLAND_DEBUG=client`.
Send motion through `XTestFakeMotionEvent` to outer Xvfb and press or release
with `XTestFakeButtonEvent`. Briefly wait after each move so the inner client
receives `wl_pointer.motion` before the button. The protocol confirmed both
outward moves and releases while the pointer was outside the client surface.
The outer cursor moved with `xdotool mousemove`, but ArcForge received no
corresponding Wayland motion in this run.

The full GNOME Shell nested session timed out while initializing
`org.gnome.SessionManager` and exited before ArcForge opened. This evidence
covers Mutter's native pointer path and the pictured workspace controls.
Full GNOME Shell, KDE Wayland, window material, portal ownership, and
system motion preference changes require their own runs.
[GNOME nested session documentation](https://gjs.guide/extensions/development/debugging.html#running-a-nested-gnome-shell)
