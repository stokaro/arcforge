# The macOS Inspector preview


The [macOS 26 image preview](../macos-archive-table/macos-26/02-image-preview-native-window.png)
shows a PNG below the file name in the first Inspector tab. The earlier
macOS 27.2.1 diagnostic client PNGs omitted the AppKit backing. A full-window
capture of the unsupported-file icon and **View in Hex** remains pending.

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
