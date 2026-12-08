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
