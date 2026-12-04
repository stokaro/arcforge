# Empty Inspector at normal and high zoom

Launch ArcForge without an archive with Files and Inspector visible. Use a
900 × 660 window with a 360-point Inspector at normal zoom. Verify
“Previews and file details appear here.” Press Cmd+= on macOS or Ctrl+=
on Linux and Windows 14 times from 1×. The narrow Inspector should show the
whole words “No archive,” which can wrap onto two lines.

The product tree is `59107c1f85273d9faaf0b676ec3c0c436c576599`. Replay inputs are linked below. The scenes use an empty workspace and the
standard Files locations. The PNGs are the original scene captures.

| Desktop | Window and scale | Light | Dark | Verification |
| --- | --- | --- | --- | --- |
| macOS 26.7.2 ARM64 | 900 × 660 points, 1× display, composed window including AppKit chrome | [Normal](macos-arm64/light/01-default.png) · [Compact](macos-arm64/light/02-compact.png) | [Normal](macos-arm64/dark/01-default.png) · [Compact](macos-arm64/dark/02-compact.png) | [Native replay](https://github.com/stokaro/arcforge/actions/runs/47381226762). Both words recognized in the Inspector region. |
| Ubuntu 24.04.5 ARM64, GNOME Shell 46.0 and Mutter 46.2 on Wayland | 1440 × 900 output at 1×, 1600 × 1000 composed desktop, 2.4× app zoom | [Normal](gnome-arm64/light/01-default.png) · [Compact](gnome-arm64/light/02-compact.png) | [Normal](gnome-arm64/dark/01-default.png) · [Compact](gnome-arm64/dark/02-compact.png) | [Native replay](https://github.com/stokaro/arcforge/actions/runs/47382045765). AT-SPI read the full label and its bounds inside the window in both themes. |

The macOS replay used a release build from `b8bbb7f4` after comparing its
application, dependency, and workspace files to the product tree. The GNOME
replay used the release development bundle from the clean GitHub merge
snapshot `42d229bdaa3771635ca4ab2ecaa203a6357b0fa0`, which has the same
product files. The GNOME frames also show the Files and status footer crowding
tracked separately in [#489](https://github.com/stokaro/arcforge/pull/489).

ArcForge launched on Windows, but the [initial replays](https://github.com/stokaro/arcforge/actions/runs/47382712042)
could not establish keyboard focus. The first isolated run did not capture
images. The [follow-up](https://github.com/stokaro/arcforge/actions/runs/47383667059)
selects the visible workspace by process ID and verifies it owns the temporary
input desktop before replaying the zoom.
