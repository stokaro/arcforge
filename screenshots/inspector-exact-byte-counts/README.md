# Exact byte counts in the Inspector

In a compact workspace, the Compressed row could cut off the exact byte count
even when the Size row fit. The Inspector keeps both values readable and makes
room for an extra line when needed. The preview stays above the properties,
and the metadata disclosure stays collapsed.

The fixture is a ZIP containing a stored 3200 × 2400 JPEG. Both rows should
show `274.8 KiB (281,346 bytes)`. The replay opens the archive, selects the
image through native pointer input, waits for its colors to appear in the
Inspector, and verifies that the archive bytes are unchanged.

## Native captures

The applications came from the clean product commit
[`03fd7b5a`](https://github.com/stokaro/arcforge/commit/03fd7b5ab1f3725990becfea4e79231a156e4a4e).
The [capture branch](https://github.com/stokaro/arcforge/tree/59435aa749919c2a00819f60edad3cd47058ffd6)
contains the [fixture](https://github.com/stokaro/arcforge/blob/59435aa749919c2a00819f60edad3cd47058ffd6/scripts/fixtures/inspector-bytes.zip),
the native drivers and the build commands. All frames use light appearance and
1× app zoom.

| Desktop | Original frame | Observed result |
| --- | --- | --- |
| macOS 26.7.2 ARM64 at 1× | [1280 × 800 AppKit window](macos-arm64/01-inspector-bytes.png) | Both counts fit on single lines. The image preview and collapsed metadata are visible. |
| Windows Server 2025 x64 at 96 DPI | [902 × 661 composed window](windows-x64/01-inspector-bytes.png) | Both counts fit on single lines in a 900 × 660 client area. The selected image shows CRC32 verified. |
| Plasma 6.3.6 Wayland x64 on Debian 13.8 at 1× | [1600 × 1000 composed desktop](plasma-x64/01-inspector-bytes.png) | Compressed wraps in the 900 × 660 client area and keeps the full count visible. Size stays on one line. The selected preview and collapsed disclosure stay visible. |

The macOS debug [build](macos-arm64/build.json), [display](macos-arm64/display.json),
and [replay](macos-arm64/replay.json) records identify the original capture.
The Windows [release replay](windows-x64/replay.json) verifies the preview.
Its capture harness restores the original Win32 input desktop on exit.
[macOS and Windows artifacts](https://github.com/stokaro/arcforge/actions/runs/47674850825)

Plasma used the [same debug binary](plasma-x64/build.json) after the replay
driver gained the Wayland geometry parser. The [package versions](plasma-x64/versions.txt)
identify the desktop. The [replay](plasma-x64/replay.json) records the focused
client size, native window decoration, rendered image, and unchanged ZIP.
[Plasma replay and original frame](https://github.com/stokaro/arcforge/actions/runs/47676585379)

## One-line rows and collapsed metadata

When both byte counts fit on single lines, they use the same nominal
height as adjacent properties. The test uses four display scales.
The native harness also checks whether the entire collapsed metadata
header fits below the grid.

[CI scene 70](https://github.com/stokaro/arcforge/actions/runs/47682925602)
selected `readings.csv` in the synthetic `Field Notes.rar` fixture at
`115521ea5af0ac3357ee1f6f80d7de1ca4507c4d`. All four captures show
the verified preview above 11 properties and the collapsed header.
Size and Compressed each fit on one line. The runs used light
appearance, 1× app zoom, and 1× display scale.

| Platform | Original frame | Client area |
| --- | --- | --- |
| macOS 15.8.2 ARM64 | [AppKit window](single-line/macos-arm64.png) | 1280 × 800 |
| Windows Server 2025 x64 | [Composed window](single-line/windows-x64.png) | 960 × 640 |
| Windows 11 ARM64 | [Composed window](single-line/windows-arm64.png) | 960 × 640 |
| Ubuntu 24.04 x64 with Openbox on X11 | [Client area](single-line/linux-x64.png) | 1280 × 800 |

[Scene measurements](single-line/measurements.json)
