# Native file icons during app zoom

ArcForge keeps the nearest system icon already in its macOS cache while AppKit
loads the requested size. The exact size replaces it when available. The
regression test exercises the painted texture before and after the worker reply.

## Replay

Open `property-demo.zip` in Outline with Files and Inspector visible and no file
selected. Wait until the three file names and their icons appear. Use View → Zoom
In repeatedly to reach 2.4× app zoom, then reset zoom with Command-0 on macOS
or use Zoom Out to return to the original size. Check the icon beside `Guide.txt`, `Notes.txt`, and `Readme.txt` wherever its
row is visible. The archive stays byte-identical throughout.

Product source `6c0f75fbd1c7798e41a91129f6323686275f45e3`. The fixture is a ZIP
with those three plain-text files and no directories. The linked drivers record
the fixture generator, exact build commands, and native capture steps.
[Windows and GNOME replay driver](https://github.com/stokaro/arcforge/blob/fc0680c696970bcfebedd8eb48a5aa6a8c1382ba/.github/workflows/native-file-icon-zoom-probe.yml)

## macOS

The packaged ARM64 app ran on a hosted macOS 26.7.2 desktop. The 900 × 660
pixel frames were captured at 1× and include the actual AppKit titlebar and
window controls. The compact screenshot is the first sample with enlarged rows
after the shortcut sequence. Capture readiness uses the size of the file name
and has no condition on the icon worker or icon pixels.

The replay measures the three icon gutters against their row backgrounds. The
original compact light frame in the Inspector review measured zero changed
pixels in all three gutters. In the new compact frames, the three gutters had
732, 557, and 732 changed pixels in light and 1,003, 1,002, and 1,003 in dark.
Both replays restored the original file-label width and icon measurements.
[Original Inspector review](https://github.com/stokaro/arcforge/pull/515) · [macOS replay driver](https://github.com/stokaro/arcforge/blob/0ccdef72142b0f3a1cf8e02e92c7efcfa3e7e66d/.github/workflows/native-file-icon-zoom-probe.yml)

| Appearance | Standard | First enlarged sample | Restored | Measurements |
| --- | --- | --- | --- | --- |
| Light | [Normal](macos/light/01-normal.png) | [Compact](macos/light/02-compact.png) | [Restored](macos/light/03-restored.png) | [Replay](macos/light/replay.json) |
| Dark | [Normal](macos/dark/01-normal.png) | [Compact](macos/dark/02-compact.png) | [Restored](macos/dark/03-restored.png) | [Replay](macos/dark/replay.json) |

The AppKit toolbar stays at its system size and the file names remain legible
at high app zoom. The narrow Files and Inspector panes truncate content in
this snapshot. The compact Inspector can split the title `Archive info`
mid-word. The table scene leaves the archive summary open throughout.
The first dark attempt failed to acquire foreground focus. The isolated retry
used the same packaged build and passed.
[Light artifact](https://github.com/stokaro/arcforge/actions/runs/47491936288/artifacts/15920731989) · [Dark artifact](https://github.com/stokaro/arcforge/actions/runs/47491936288/artifacts/15920424923)

## Windows and GNOME controls

| Platform | Standard | Compact light | Compact dark |
| --- | --- | --- | --- |
| Windows 11 ARM64 | [Normal](windows/light/01-normal.png) | [Light](windows/light/02-compact.png) | [Dark](windows/dark/02-compact.png) |
| GNOME Shell Wayland ARM64 | [Normal](gnome/light/01-normal.png) | [Light](gnome/light/02-compact.png) | [Dark](gnome/dark/02-compact.png) |

Windows 11 build 26200 reported 120 DPI (125%). The original 984 × 736 pixel
captures include the DWM window frame and application menu. The `Name` heading
was 2.45× its original height at high app zoom. The runner restored Windows to
96 DPI after the replay.

GNOME Shell 46.0 and Mutter 46.2 on Ubuntu 24.04.5 ARM64 ran the Wayland client
at 1× in a 1440 × 900 nested compositor. The original 1600 × 1000 pixel captures
include the compositor desktop and GNOME window controls. The `Guide.txt` row
was 28, 67, and 28 pixels high across the three states.

Both platforms show file icons beside the visible rows in both appearances.
The toolbar moves secondary commands to overflow at high zoom. In the compact
Inspector, the baseline title `Archive info` breaks mid-word. The bottom of the
third file row is clipped by the table viewport at this size. These captures
check the visual state after zoom and do not measure icon lookup timing.
[Bounds and archive preservation](portable-replay.json) · [Full run](https://github.com/stokaro/arcforge/actions/runs/47491235471)
