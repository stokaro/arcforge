# macOS 26 packaged workspace

These are original PNGs of the composed display region with the native AppKit
toolbar, window controls, and corners. The isolated GitHub-hosted desktop ran
macOS 26.7.2 (25G332) on ARM64 at 1× with a 1600 × 1200 display and a neutral
backdrop. Both panes were visible with portable preferences set to 220 points
for Files and 360 points for Inspector.

| Scene | Light | Dark |
| --- | --- | --- |
| 1280 × 780 startup | [Empty workspace](light-1280-empty/01-empty-workspace.png) | [Empty workspace](dark-1280-empty/01-empty-workspace.png) |
| 1280 × 780 archive | [Image inspector](light-1280-archive/02-image-inspector.png) | [Image inspector](dark-1280-archive/02-image-inspector.png) |
| 900 × 660 startup | [Empty workspace](light-900-empty/01-empty-workspace.png) | [Empty workspace](dark-900-empty/01-empty-workspace.png) |
| 900 × 660 archive before selection | [Archive Info](light-900-archive/02-archive-info.png) | [Archive Info](dark-900-archive/02-archive-info.png) |
| 900 × 660 image selected | See capture failure below | [Image inspector](dark-900-archive/02-image-inspector.png) |
| 900 × 660 after horizontal scroll | Pending | [Ratio column and image inspector](dark-900-archive/03-trailing-column.png) |

The [ARM64 ZIP](https://github.com/stokaro/arcforge/actions/runs/47339775637/artifacts/15847490505)
is the development package built in the release profile by `cargo xtask package`
on macOS 15 from clean source `64d6b7abd76e2bede9504b62287c1947d543bac6`.
The probe verified the ZIP checksum and its [build record](build-info.json)
before executing it. The [Mach-O load command](mach-o.txt) reports SDK 26.2
and a minimum OS of 11.0. Runtime appearance in these frames was observed on
macOS 26.7.2.

Generate the fixture with `python3 scripts/generate_ui_fixture.py workspace-demo.zip --images`.
The expected SHA-256 is `eef9fd6de48a3e465ab99dae9cdb5df13353e25056fe9365584d9e722d0da70e`.
The [replay source](https://github.com/stokaro/arcforge/blob/a5e3f5ce/scripts/probe_macos_workspace_475.swift)
uses separate preferences for each scene, sets the frontmost AppKit window size,
and uses `screencapture -x -R` after moving the pointer outside the frame. The
startup check waits for Open Archive and New Archive. The archive check opens
the fixture, waits for Photos in Outline, expands it with the keyboard, and
waits for `Color-study.png` and its PNG properties in the inspector. The fixture
was byte-identical after replay.

The two compact windows were readable with Archive Info open. After selecting
the PNG, both compact captures in the first run showed horizontal corruption
and failed the readiness check. The second run passed the dark image inspector
scene and revealed Ratio after horizontal scrolling while the selected PNG and
its properties stayed visible. The light scene showed horizontal corruption in
both the composed display and the direct window capture. The underlying cause
and the light compact horizontal-scroll scene remain unverified.

[First capture artifact](https://github.com/stokaro/arcforge/actions/runs/47340838835/artifacts/15847550800),
[replay report](replay.json), and [display mode](display.json).
[Second capture artifact](https://github.com/stokaro/arcforge/actions/runs/47344277247/artifacts/15847531878)
and [replay report](replay-compact-retry.json).
