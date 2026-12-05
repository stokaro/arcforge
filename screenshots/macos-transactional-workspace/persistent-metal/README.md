# macOS persistent Metal presentation

The [hosted replay](https://github.com/stokaro/arcforge/actions/runs/47504016654)
built the release-profile product from commit
`19910808c62385f5890d451a1f8fa56dc0bf05e6` with
`cargo build --locked --release --target aarch64-apple-darwin -p arcforge`.
The [driver](https://github.com/stokaro/arcforge/blob/d5c675287e404ce463dfb9c971881b20ffedcf2c/scripts/check_macos_loaded_divider_motion.swift)
used an isolated Files tree and the synthetic archive from
`scripts/generate_ui_fixture.py --images`.
Both ARM64 hosts ran in the light appearance at 1× and 60 Hz. The
ArcForge window was 994 × 683 points on macOS 15.8.2 (24H232) and
994 × 676 points on macOS 26.7.2 (25G332).

Open the ZIP in Outline with both side panes visible. Hold each divider
and reproduce four successive sweeps toward and away from the table.
The driver checks window ownership before posting real Quartz mouse
events and records composed window frames with ScreenCaptureKit. After
the pointer replay it opens Settings, returns to the archive, selects
README.txt, opens detached Preview, activates Hex, closes and reopens
Preview, and checks that the original archive regains focus.

The alignment values are changes from the first composed frame's fixed
spacing between the two pixel features, during the held drag. Files
compares the AppKit header edge with the archive stripe edge. Inspector
on macOS 26 compares the leading edge of the selected AppKit segment
with the archive stripe edge. macOS 15 uses a white selected segment,
so that replay measures the Inspector material seam. The seam was
5 points from the stripe edge wherever the detector identified that
seam (191 and 195 frames). Two frames per run also exposed a candidate
at the stripe edge itself.

| Host and attempt | Files samples | Files p95 / max (pt) | Inspector samples | Inspector p95 / max (pt) | Raw trace |
| --- | ---: | ---: | ---: | ---: | --- |
| macOS 15, first | 204 | 0 / 0 | — | — | [JSON](macos-15/motion-1.json) |
| macOS 15, second | 206 | 0 / 0 | — | — | [JSON](macos-15/motion-2.json) |
| macOS 26, first | 136 | 0 / 0 | 146 | 1 / 1 | [JSON](macos-26/motion-1.json) |
| macOS 26, second | 156 | 0 / 0 | 187 | 1 / 1 | [JSON](macos-26/motion-2.json) |

| Original composed capture | macOS 15 | macOS 26 |
| --- | --- | --- |
| Archive workspace | [Window](macos-15/01-workspace.png) | [Window](macos-26/01-workspace.png) |
| Detached Preview | [Hex](macos-15/02-preview-hex.png) | [Hex](macos-26/02-preview-hex.png) |
| Settings | [Window](macos-15/03-settings.png) | [Window](macos-26/03-settings.png) |
| Focus and accessibility assertions | [First](macos-15/auxiliary-windows-1.json), [second](macos-15/auxiliary-windows-2.json) | [First](macos-26/auxiliary-windows-1.json), [second](macos-26/auxiliary-windows-2.json) |

These are original window captures, including AppKit chrome and the
ScreenCaptureKit indicator in the workspace caption. The 1× captures
show legible rows and archive properties for the loaded ZIP and readable
Hex content in the focused detached window. At this width, both toolbars
put remaining commands in native overflow. macOS 26 has the system's
rounded toolbar groups. macOS 15 renders the older AppKit style.

The frame pairing establishes alignment on the two hosted desktops.
Retina compositor timing and a pointer-to-divider latency ceiling
remain open. The [physical macOS report](https://github.com/stokaro/arcforge/pull/521)
measures submitted workspace frames for pane toggles. The affected
AppKit/Metal path is specific to macOS.
