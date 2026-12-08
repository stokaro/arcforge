# Source and binary previews on Windows and Wayland

The Windows and Wayland observers used the release packages built from
`fd86f23d3ca2f17f1675302fab1396c2fd5dcbf9`. The workflows verify the package
hash, target, recorded source, and clean build. The synthetic ZIP contains
`Sample.go` with a Go function and `Payload.bin` with bytes `80` through `ff`.
The [macOS captures](../macos-inspector-preview/README.md#source-highlighting-and-unavailable-previews)
use the same fixture and source.

## Windows in light appearance

Windows Server 2025 x64 and Windows 11 ARM64 ran on isolated desktops at
96 DPI. The original 902 × 621 px frames include the window caption, menu bar,
workspace, and status bar. Win32 pointer input selected the Go row and the
binary row and activated **View in Hex**. Both reports record colored keyword
and string pixels, the expected `80 81 82 83` in the Hex tab, and byte-for-byte
preservation of the ZIP.

| State | Windows Server 2025 x64 | Windows 11 ARM64 |
| --- | --- | --- |
| Source highlighting | [Frame](windows/x64/01-syntax.png) | [Frame](windows/arm64/01-syntax.png) |
| Binary icon and **View in Hex** | [Frame](windows/x64/02-unsupported-file.png) | [Frame](windows/arm64/02-unsupported-file.png) |
| Hex tab | [Frame](windows/x64/03-hex.png) | [Frame](windows/arm64/03-hex.png) |
| Report | [JSON](windows/x64/replay.json) | [JSON](windows/arm64/replay.json) |

[Windows workflows and original evidence](https://github.com/stokaro/arcforge/actions/runs/47960249941)
· [Replay source](https://github.com/stokaro/arcforge/blob/f2e089c3917eedcde8a4ebeedc9ea6fac232935b/scripts/check_windows_preview_samples.ps1)

## GNOME and Plasma in both appearances

GNOME Shell 46.0 and Mutter 46.2 ran on Ubuntu 24.04.5 ARM64. Plasma and
KWin 6.6.7 ran on Ubuntu 26.04.1 x64. Both used a nested 1440 × 900 Wayland
output at 1× and a requested 1180 × 680 client. The original 1600 × 1000 px
captures show the desktop, native window controls, and the archive.

Select `Sample.go` with the arrow keys to see its colored keywords and
string. Move to `Payload.bin` and activate **View in Hex**. The observer
used real keyboard events to select the rows and activated the link through
AT-SPI. It checked the syntax colors in the composed frame, the visible Hex
bytes, and source preservation. Plasma kept its light compositor caption
and panel during the dark application run.

| Desktop and appearance | Source | Binary fallback | Hex | Report |
| --- | --- | --- | --- | --- |
| GNOME Light | [Frame](gnome/light/01-syntax.png) | [Frame](gnome/light/02-unsupported-file.png) | [Frame](gnome/light/03-hex.png) | [JSON](gnome/light/replay.json) |
| GNOME Dark | [Frame](gnome/dark/01-syntax.png) | [Frame](gnome/dark/02-unsupported-file.png) | [Frame](gnome/dark/03-hex.png) | [JSON](gnome/dark/replay.json) |
| Plasma Light | [Frame](plasma/light/01-syntax.png) | [Frame](plasma/light/02-unsupported-file.png) | [Frame](plasma/light/03-hex.png) | [JSON](plasma/light/replay.json) |
| Plasma Dark | [Frame](plasma/dark/01-syntax.png) | [Frame](plasma/dark/02-unsupported-file.png) | [Frame](plasma/dark/03-hex.png) | [JSON](plasma/dark/replay.json) |

[Wayland workflows and original evidence](https://github.com/stokaro/arcforge/actions/runs/47960458865)
· [Replay source](https://github.com/stokaro/arcforge/blob/94e4aa934b6b573ef158497bc624dbd45399628d/scripts/check_wayland_syntax_binary_preview.py)
