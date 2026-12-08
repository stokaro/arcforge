# The macOS Inspector preview


The [macOS 26 image preview](../macos-archive-table/macos-26/02-image-preview-native-window.png)
shows a PNG below the file name in the first Inspector tab. The earlier
macOS 27.2.1 diagnostic client PNGs omitted the AppKit backing. The composed
macOS 26 replay below covers source highlighting, the large system icon, and
**View in Hex**.

Generate the synthetic input with
`python3 scripts/generate_ui_fixture.py preview-demo.zip --utc-only --file-types`.
Append a ZIP entry named `Payload.bin` with `bytes(range(128, 256))`.
Open it in a build made with
`cargo build --locked -p arcforge --features native-capture`.
Select `Image.png` in light appearance. In dark appearance, select
`Payload.bin` and wait for the full-size system icon. The local
`--capture-type` selection hook selected these rows and waited for their
CRC-checked preview and the system icon. The capture hook changed only readiness and selection
in the developer runner.

The regression tests click **View in Hex**, verify the Hex tab with the
same verified data, and click below the archive rows to return to the
archive overview. The separator probe measured the AppKit divider
reservation as 1 pt. With a target pane edge of 858 pt, the right pane began
at 859 pt before subtracting the reservation and at 858 pt afterward.
The folder scan regression injects a delay in the open and first read
longer than the scan budget. The real system consent prompt remains
unverified.

## Source highlighting and unavailable previews

The byte-verified macOS 26.7.2 ARM64 package from CI merge checkout
`fd86f23d3ca2f17f1675302fab1396c2fd5dcbf9` ran on a hosted 1600 × 1200 pt
desktop. The unchanged 1280 × 800 px captures include the AppKit title bar,
toolbar, and Inspector at 1×. Both runs used separate profiles and a synthetic
ZIP with `Sample.go` and `Payload.bin`.

| State | Light | Dark |
| --- | --- | --- |
| Go keyword and string colors in the File tab | [Frame](macos-26/light/01-syntax.png) | [Frame](macos-26/dark/01-syntax.png) |
| Full-resolution system icon and **View in Hex** | [Frame](macos-26/light/02-unsupported-file.png) | [Frame](macos-26/dark/02-unsupported-file.png) |
| Hex tab showing the checked bytes | [Frame](macos-26/light/03-hex.png) | [Frame](macos-26/dark/03-hex.png) |
| Replay | [Report](macos-26/light/replay.json) | [Report](macos-26/dark/replay.json) |

Select `Sample.go` and inspect the purple keywords and green string. Next
select `Payload.bin`, containing bytes `80` through `ff`. The accessibility
link becomes available while the icon worker can still be loading the larger
artwork. Wait for the icon region to settle, click **View in Hex**, then check
the first four bytes in the selected tab. The replays used Quartz HID clicks,
checked the two syntax colors in the rendered Inspector, and compared the ZIP
with its original bytes. Physical display verification remains separate.
[Workflow, fixture recipe, and original captures](https://github.com/stokaro/arcforge/actions/runs/47959197423)
· [Replay source](https://github.com/stokaro/arcforge/blob/d7a5c3b7cbba7ae498a8cbb43afbc408907ae39a/scripts/check_macos_syntax_binary_preview.swift)
