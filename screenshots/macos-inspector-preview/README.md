# The macOS Inspector preview

- [01 — PNG preview below the file name](macos-27/01-image-below-name.png)
- [02 — System file icon and View in Hex for a binary file](macos-27/02-binary-icon-and-hex-link.png)

The presentation code is from `4cf85f0`. Both images are original 2560 × 1600
client frames from the ArcForge desktop window using Glow on macOS 27.2.1
ARM64 at 2×. The native toolbar, tab control, and material beneath the
transparent Inspector are outside the client capture. Files was closed to
keep the captures limited to the fixture. The shell lacked Screen Recording
access for the complete window, and Windows and Linux captures are unverified.

Generate the synthetic input with
`python3 scripts/generate_ui_fixture.py preview-demo.zip --utc-only --file-types`.
Append a ZIP entry named `Payload.bin` with `bytes(range(128, 256))`.
Open it in a build made with
`cargo build --locked -p arcforge --features native-capture`.
Select `Image.png` in light appearance. In dark appearance, select
`Payload.bin` and wait for the full-size system icon. The local
`--capture-type` selection hook selected these rows and waited for their
CRC-checked preview and the system icon before saving the frames. The
capture hook changed only readiness and selection in the developer runner.

The regression tests click **View in Hex**, verify the fourth tab with the
same verified data, and click below the archive rows to return to the
archive overview. The separator probe measured the AppKit divider
reservation as 1 pt. With a target pane edge of 858 pt, the right pane began
at 859 pt before subtracting the reservation and at 858 pt afterward.
The folder scan regression injects a delay in the open and first read
longer than the scan budget. The real system consent prompt remains
unverified.
