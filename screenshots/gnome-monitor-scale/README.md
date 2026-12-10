# Moving between GNOME monitors with different scales

GNOME Shell runs nested on Wayland with two monitors side by side. The left
monitor is at 100%, the right one at 200%. With `Monitor scale.zip` open and
the archive focused, Super+Shift+Right moves the ArcForge window to the 200%
monitor and Super+Shift+Left moves it back. On each monitor the replay checks
the scale the compositor sends, the scale ArcForge draws at, that all rows are
shown, and that Down moves the selection. Only XTEST keyboard input reaches the
session.

| Frame | Monitor | Compositor scale | ArcForge buffer scale | AT-SPI frame | Selection after Down |
| --- | --- | --- | --- | --- | --- |
| [01-scale-1-monitor.png](01-scale-1-monitor.png) | LVDS1, 100% | 1, fractional 1.0 | 1 | 900 × 520 | Guide.txt |
| [02-scale-2-monitor.png](02-scale-2-monitor.png) | LVDS2, 200% | 2, fractional 2.0 | 2 | 1800 × 1040 | Notes.txt |
| [03-back-on-scale-1-monitor.png](03-back-on-scale-1-monitor.png) | LVDS1, 100% | 1, fractional 1.0 | 1 | 900 × 520 | Readme.txt |

The compositor scale is the `wl_surface.preferred_buffer_scale` and
`wp_fractional_scale_v1.preferred_scale` that ArcForge received after the
surface entered the monitor. ArcForge answered each move with
`wl_surface.set_buffer_scale`, so the 200% frame has twice the pixel density
and the same layout. At native size the 200% text and icons are sharp, with
no scaled-up 100% frame. The Inspector properties scroll below the visible
rows at this window height on both monitors. Mutter runs in physical layout mode, so the AT-SPI extents on the 200% monitor
are in physical pixels.

[replay.json](replay.json) holds the outputs, the per-stage scales and the
client scale requests from the Wayland client trace.

## Setup

| Item | Value |
| --- | --- |
| Product source | `p1/accessibility` `cfad2ae9`. The package was built from probe commit `c2af2411`, whose `crates`, `apps`, `vendor` and `Cargo.lock` trees match `cfad2ae9`. `BUILD-INFO.json` reports a clean tree |
| Build | `cargo xtask package --target x86_64-unknown-linux-gnu`, checksum verified before launch |
| Replay | `scripts/run_linux_desktop_replay.sh gnome` with `scripts/check_gnome_monitor_scale.py` |
| Monitors | `MUTTER_DEBUG_NUM_DUMMY_MONITORS=2`, `MUTTER_DEBUG_DUMMY_MONITOR_SCALES=1,2`, mode 1920 × 1200 each, layout mode physical |
| Fixture | `Monitor scale.zip` with `Guide.txt`, `Notes.txt` and `Readme.txt`, created by the replay |
| Desktop | Ubuntu 24.04.5 x86_64, GNOME Shell 46.0 and Mutter 46.2 nested in Xvfb 21.1.12 |
| Window | Settings 760 × 520, Light. AT-SPI reported 900 × 520 at 100% |
| Frames | 3900 × 1260, the whole Xvfb screen with both monitors, the shell and its native window frame |
| Pointer | The session script moves the pointer once to a corner before launch. The replay sends no pointer input |
| Run | [48565727699](https://github.com/stokaro/arcforge/actions/runs/48565727699), job `gnome-monitors`, artifact `linux-gnome-monitors` |

The same replay passed on main `ae347448` in runs
[48553021248](https://github.com/stokaro/arcforge/actions/runs/48553021248),
[48555372024](https://github.com/stokaro/arcforge/actions/runs/48555372024) and
[48559675991](https://github.com/stokaro/arcforge/actions/runs/48559675991).
The PNGs are the original captures, copied unaltered from the artifact.
